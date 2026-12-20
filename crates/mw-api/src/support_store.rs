//! Журнал для поддержки с ограничением срока и объёма.
use serde_json::Value;
use std::{
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

const DAY: i64 = 86_400_000;
const PARTS: usize = 20;
const LIMIT: u64 = 1024 * 1024;

/// Один владелец на папку. Чтение и запись вызываются из блокирующего потока.
pub struct Archive {
    dir: PathBuf,
    parts: usize,
    lock: Mutex<Option<i64>>,
    incomplete: AtomicBool,
}

fn size(path: &Path) -> io::Result<u64> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(meta.len()),
        Ok(_) => Err(io::Error::other("Ожидался файл журнала")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(0),
        Err(e) => Err(e),
    }
}

impl Archive {
    pub fn new(dir: PathBuf) -> Self {
        Self::with_parts(dir, PARTS)
    }

    pub(crate) fn with_parts(dir: PathBuf, parts: usize) -> Self {
        assert!(parts > 0);
        Self {
            dir,
            parts,
            lock: Mutex::new(None),
            incomplete: AtomicBool::new(false),
        }
    }

    /// В процессе обнаружены оборванные строки или записи вытеснены по размеру.
    pub fn incomplete(&self) -> bool {
        self.incomplete.load(Ordering::Relaxed)
    }

    /// Обработчик паники не может ждать блокировку, которую держит текущий поток.
    pub fn busy(&self) -> bool {
        self.lock.try_lock().is_err()
    }

    fn file(&self, n: usize) -> PathBuf {
        self.dir.join(format!("events-{n:02}.jsonl"))
    }

    fn rotate(&self, now: i64) -> io::Result<()> {
        for n in (0..self.parts).rev() {
            let from = self.file(n);
            if size(&from)? == 0 {
                continue;
            }
            if n == self.parts - 1 {
                self.incomplete.store(true, Ordering::Relaxed);
                // Сохраняем дату до удаления. Обрыв между этими действиями
                // может дать лишнее предупреждение, но не скроет потерю.
                let temp = self.dir.join("rotation.tmp");
                if temp.try_exists()? {
                    fs::remove_file(&temp)?;
                }
                OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .open(&temp)?
                    .write_all(&now.to_le_bytes())?;
                fs::rename(temp, self.dir.join("rotation"))?;
                fs::remove_file(from)?;
            } else {
                fs::rename(from, self.file(n + 1))?;
            }
        }
        Ok(())
    }

    fn prepare(&self, now: i64) -> io::Result<std::sync::MutexGuard<'_, Option<i64>>> {
        let mut last = self
            .lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *last != Some(now / DAY) {
            fs::create_dir_all(&self.dir)?;
            if !fs::symlink_metadata(&self.dir)?.is_dir() {
                return Err(io::Error::other("Неверная папка журнала"));
            }
            let marker = self.dir.join("rotation");
            if marker.try_exists()? {
                let mut bytes = [0; 8];
                let lost = size(&marker)? != 8
                    || fs::File::open(&marker)?.read_exact(&mut bytes).is_err()
                    || i64::from_le_bytes(bytes) >= now.saturating_sub(7 * DAY);
                self.incomplete.store(lost, Ordering::Relaxed);
                if !lost {
                    fs::remove_file(marker)?;
                }
            }
            // Сегмент может содержать и свежие, и устаревшие записи.
            for n in 0..self.parts {
                let path = self.file(n);
                if size(&path)? > 0 {
                    Self::expire(&path, now)?;
                }
            }
            *last = Some(now / DAY);
        }
        Ok(last)
    }

    fn expire(path: &Path, now: i64) -> io::Result<()> {
        let mut bytes = Vec::new();
        fs::File::open(path)?.take(LIMIT).read_to_end(&mut bytes)?;
        let mut kept = Vec::new();
        for line in bytes.split_inclusive(|b| *b == b'\n') {
            if let Ok(entry) = serde_json::from_slice::<Value>(line)
                && entry["at"]
                    .as_i64()
                    .is_some_and(|at| at < now.saturating_sub(7 * DAY))
            {
                continue;
            }
            kept.extend_from_slice(line);
        }
        if kept == bytes {
            return Ok(());
        }
        if kept.iter().all(u8::is_ascii_whitespace) {
            return fs::remove_file(path);
        }
        let temp = path.with_extension("tmp");
        if temp.try_exists()? {
            fs::remove_file(&temp)?;
        }
        let mut opts = OpenOptions::new();
        opts.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&temp)?;
        file.write_all(&kept)?;
        file.sync_all()?;
        drop(file);
        fs::rename(temp, path)
    }

    fn load_part(&self, path: &Path, now: i64) -> io::Result<Vec<Value>> {
        let mut bytes = Vec::new();
        fs::File::open(path)?.take(LIMIT).read_to_end(&mut bytes)?;
        Ok(bytes
            .split(|b| *b == b'\n')
            .filter(|line| !line.iter().all(u8::is_ascii_whitespace))
            .filter_map(|line| {
                serde_json::from_slice::<Value>(line)
                    .inspect_err(|_| self.incomplete.store(true, Ordering::Relaxed))
                    .ok()
            })
            .filter(|entry| {
                entry["at"]
                    .as_i64()
                    .is_some_and(|at| at >= now.saturating_sub(7 * DAY))
            })
            .collect())
    }

    pub fn append(&self, entries: &[Value], now: i64) -> io::Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let _lock = self.prepare(now)?;
        let path = self.file(0);
        let mut len = size(&path)?;
        let mut buf = Vec::new();
        for entry in entries {
            if entry["at"]
                .as_i64()
                .is_none_or(|at| at < now.saturating_sub(7 * DAY))
            {
                continue;
            }
            let mut line = vec![b'\n']; // Отделяет запись и после оборванной строки при падении.
            serde_json::to_writer(&mut line, entry)?;
            line.push(b'\n');
            if line.len() as u64 > LIMIT {
                return Err(io::Error::other("Слишком длинная запись журнала"));
            }
            if len + line.len() as u64 > LIMIT {
                Self::flush(&path, &buf)?;
                buf.clear();
                self.rotate(now)?;
                len = 0;
            }
            len += line.len() as u64;
            buf.extend_from_slice(&line);
        }
        Self::flush(&path, &buf)
    }

    fn flush(path: &Path, bytes: &[u8]) -> io::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        let mut opts = OpenOptions::new();
        opts.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        opts.open(path)?.write_all(bytes)
    }

    pub fn read(&self, now: i64) -> io::Result<Vec<Value>> {
        let _lock = self.prepare(now)?;
        let mut entries = Vec::new();
        for n in (0..self.parts).rev() {
            let path = self.file(n);
            if size(&path)? > 0 {
                entries.extend(self.load_part(&path, now)?);
            }
        }
        Ok(entries)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parts_limit_the_archive() {
        let tmp = tempfile::tempdir().unwrap();
        let archive = Archive::with_parts(tmp.path().to_owned(), 2);
        for i in 1..=10 {
            archive
                .append(&[json!({"at":i,"message":"a".repeat(512 * 1024)})], i)
                .unwrap();
        }
        let entries = archive.read(10).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1]["at"], 10);
        assert!(!archive.file(2).exists());
    }

    #[test]
    fn a_mixed_segment_drops_expired_records_on_disk() {
        let home = tempfile::tempdir().unwrap();
        let store = Archive::new(home.path().to_owned());
        store
            .append(
                &[
                    json!({"at":1,"message":"старая"}),
                    json!({"at":DAY,"message":"новая"}),
                ],
                DAY,
            )
            .unwrap();
        let entries = store.read(7 * DAY + 2).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(
            !std::fs::read_to_string(store.file(0))
                .unwrap()
                .contains("старая")
        );
    }

    #[test]
    fn restart_and_unfinished_record_do_not_hide_the_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("archive");
        let now = 1_800_000_000_000_i64;
        let failure = json!({"at": now, "message":"Сбой 192.0.2.3:8443"});
        Archive::new(dir.clone())
            .append(std::slice::from_ref(&failure), now)
            .unwrap();
        let file = std::fs::read_dir(&dir)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        std::fs::OpenOptions::new()
            .append(true)
            .open(file)
            .unwrap()
            .write_all(b"{\"unfin")
            .unwrap();
        let reopened = Archive::new(dir);
        let success = json!({"at":now+1,"message":"Повтор"});
        reopened
            .append(std::slice::from_ref(&success), now + 1)
            .unwrap();
        assert_eq!(reopened.read(now + 1).unwrap(), [failure, success]);
        assert!(reopened.incomplete());
        assert!(reopened.read(now + 7 * 86_400_000 + 2).unwrap().is_empty());
    }

    #[test]
    fn rotation_limits_storage_even_for_a_burst_and_recovers_after_io_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("logs");
        let archive = Archive::new(dir.clone());
        std::fs::write(&dir, "занято").unwrap();
        assert!(archive.append(&[json!({"at":1000})], 1000).is_err());
        assert_eq!(std::fs::read_to_string(&dir).unwrap(), "занято");
        std::fs::remove_file(&dir).unwrap();
        let message = "A".repeat(12_000);
        for i in 1..=1900 {
            archive
                .append(&[json!({"at":i,"message":message})], i)
                .unwrap();
        }
        let entries = archive.read(1900).unwrap();
        assert!(archive.incomplete());
        let reopened = Archive::new(dir.clone());
        reopened.read(1900).unwrap();
        assert!(
            reopened.incomplete(),
            "после перезапуска остаётся предупреждение о ротации"
        );
        reopened.read(1900 + DAY * 8).unwrap();
        assert!(!reopened.incomplete(), "срок вытесненных записей уже истёк");
        assert!(entries[0]["at"].as_i64().unwrap() > 1);
        assert_eq!(entries.last().unwrap()["at"], 1900);
        assert!(
            std::fs::read_dir(dir)
                .unwrap()
                .map(|e| e.unwrap().metadata().unwrap().len())
                .sum::<u64>()
                <= 20 * 1024 * 1024
        );
    }

    #[test]
    fn reopening_does_not_rewrite_the_message_on_disk_or_in_the_report() {
        let home = tempfile::tempdir().unwrap();
        let store = Archive::new(home.path().to_owned());
        let id = "bc".repeat(16);
        let message = format!(
            "HTTP 404 · /api/v1/intake-drafts/example-draft/attachments · 123 мс\n\
             C:\\attachments\\drafts\\draft-D\\2.jpg · token=ошибка разбора · SHA-256 {}",
            "ab".repeat(32)
        );
        let row = json!({"at":DAY,"requestId":id,"message":message});
        let original = format!("{row}\n");
        fs::write(store.file(0), &original).unwrap();
        let entries = store.read(DAY).unwrap();
        assert_eq!(entries[0]["requestId"], id);
        assert_eq!(entries[0]["message"], message);
        assert_eq!(fs::read_to_string(store.file(0)).unwrap(), original);
    }

    #[test]
    fn interrupted_marker_does_not_block_the_next_rotation() {
        let home = tempfile::tempdir().unwrap();
        let archive = Archive::new(home.path().to_owned());
        fs::write(home.path().join("rotation"), []).unwrap();
        fs::write(archive.file(PARTS - 1), b"{\"at\":1}\n").unwrap();
        archive.read(2).unwrap();
        assert!(archive.incomplete());
        archive.rotate(3).unwrap();
        assert_eq!(
            fs::read(home.path().join("rotation")).unwrap(),
            3_i64.to_le_bytes()
        );
    }

    #[test]
    fn reopening_a_full_segment_with_short_draft_keys_preserves_the_last_record() {
        let home = tempfile::tempdir().unwrap();
        let store = Archive::new(home.path().to_owned());
        let row = |i: usize| {
            json!({
                "at": DAY,
                "requestId": format!("{i:032x}"),
                "message": format!("POST /intake-drafts/x/attachments · HTTP 201 · {}", "A".repeat(300))
            })
        };
        let count = LIMIT as usize / (serde_json::to_vec(&row(0)).unwrap().len() + 2);
        let rows = (0..count).map(row).collect::<Vec<_>>();
        store.append(&rows, DAY).unwrap();
        let path = store.file(0);
        // Падение сразу после последнего JSON, до завершающего перевода строки.
        let original = size(&path).unwrap() - 1;
        OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(original)
            .unwrap();
        drop(store);

        let reopened = Archive::new(home.path().to_owned());
        let records = reopened.read(DAY).unwrap();
        assert_eq!(records.len(), count);
        assert_eq!(
            records.last().unwrap()["requestId"],
            rows.last().unwrap()["requestId"]
        );
        assert!(!reopened.incomplete());
        assert_eq!(size(&path).unwrap(), original);
        for (record, row) in records.iter().zip(rows) {
            assert_eq!(record, &row);
        }
    }
}
