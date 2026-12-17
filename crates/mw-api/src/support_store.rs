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
        Self {
            dir,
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

    fn rotate(&self) -> io::Result<()> {
        for n in (0..PARTS).rev() {
            let from = self.file(n);
            if size(&from)? == 0 {
                continue;
            }
            if n == PARTS - 1 {
                self.incomplete.store(true, Ordering::Relaxed);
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
            // Сегмент может содержать и свежие, и устаревшие записи.
            for n in 0..PARTS {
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
            if let Ok(mut entry) = serde_json::from_slice::<Value>(line) {
                if entry["at"]
                    .as_i64()
                    .is_some_and(|at| at < now.saturating_sub(7 * DAY))
                {
                    continue;
                }
                // При первом открытии старого журнала удаляем ключи и с диска.
                if redact_entry(&mut entry) {
                    serde_json::to_writer(&mut kept, &entry)?;
                    if line.ends_with(b"\n") {
                        kept.push(b'\n');
                    }
                    continue;
                }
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
            .map(|mut entry| {
                redact_entry(&mut entry);
                entry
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
                self.rotate()?;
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
        for n in (0..PARTS).rev() {
            let path = self.file(n);
            if size(&path)? > 0 {
                entries.extend(self.load_part(&path, now)?);
            }
        }
        Ok(entries)
    }
}

fn redact_entry(entry: &mut Value) -> bool {
    if let Some(Value::String(message)) = entry.get_mut("message") {
        return hide_draft_keys(message);
    }
    false
}

fn hide_draft_keys(text: &mut String) -> bool {
    let mut changed = false;
    for prefix in [
        "/intake-drafts/",
        "attachments/drafts/",
        r"attachments\drafts\",
    ] {
        let mut offset = 0;
        while let Some(index) = text[offset..].find(prefix) {
            offset += index + prefix.len();
            let length = text[offset..]
                .bytes()
                .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'%'))
                .count();
            if length > 0 {
                // Подмена в старом журнале не должна удлинять заполненный сегмент.
                let mask = if length < "{key}".len() { "*" } else { "{key}" };
                text.replace_range(offset..offset + length, mask);
                changed = true;
            }
        }
    }
    changed
}

/// Дополнительная защита для текста внешних инструментов. Аргументы с паролями,
/// стандартный ввод, тела HTTP и заголовки не должны попадать сюда вообще.
pub fn scrub(message: &str) -> String {
    let mut private = false;
    let mut lines = Vec::new();
    for line in message.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("-----begin") && lower.contains("private key") {
            private = true;
        }
        if private {
            if lower.contains("-----end") && lower.contains("private key") {
                private = false;
            }
            continue;
        }
        let mut safe = String::new();
        // Удаляем пароль из URI подключения, сохраняя адрес и путь.
        let mut rest = line;
        while let Some((head, tail)) = rest.split_once("://") {
            safe.push_str(head);
            safe.push_str("://");
            let authority = tail
                .split(['/', '?', '#', ' ', '\t'])
                .next()
                .unwrap_or_default();
            if let Some((user, _)) = authority.rsplit_once('@') {
                if let Some((name, _)) = user.split_once(':') {
                    safe.push_str(name);
                    safe.push_str(":***@");
                }
                rest = &tail[user.len() + 1..];
            } else {
                rest = tail;
            }
        }
        safe.push_str(rest);
        hide_draft_keys(&mut safe);
        let lower = safe.to_ascii_lowercase();
        let hidden = [
            "authorization:",
            "bearer ",
            "basic ",
            "passwd",
            "invite",
            "api-key",
            "private-key",
            "cookie:",
            "set-cookie:",
            "mw1.",
            "password",
            "passphrase",
            "private_key",
            "privatekey",
            "secret",
            "api_key",
            "apikey",
            "access_token",
            "token",
            "ticket",
            "invitation",
            "pin",
            "пароль",
        ]
        .iter()
        .filter_map(|&key| {
            lower.match_indices(key).find_map(|(pos, _)| {
                let tail = lower[pos + key.len()..].trim_start_matches(['"', '\'', ' ', '\t']);
                (key.ends_with([':', ' ', '.']) || tail.starts_with([':', '='])).then_some(pos)
            })
        })
        .min();
        let fragment = ["/capture#", "/pair#", "/capture/#", "/pair/#"]
            .iter()
            .filter_map(|key| lower.find(key).map(|pos| pos + key.len()))
            .min();
        let code = ["code=", "код=", "code:", "код:"]
            .iter()
            .filter_map(|key| {
                lower.match_indices(key).find_map(|(pos, _)| {
                    let value = lower[pos + key.len()..]
                        .trim_start_matches([' ', '"', '\''])
                        .split([' ', '&', '"', '\''])
                        .next()?;
                    (value.len() >= 24
                        || value.bytes().filter(u8::is_ascii_digit).count() == 6
                            && value
                                .chars()
                                .all(|c| c.is_ascii_digit() || matches!(c, '-' | '–')))
                    .then_some(pos)
                })
            })
            .min();
        if let Some(pos) = hidden.into_iter().chain(fragment).chain(code).min() {
            safe.truncate(pos);
            safe.push_str("[данные доступа скрыты]");
        }
        lines.push(safe);
    }
    lines.join("\n")
}
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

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
    fn hides_draft_keys_without_losing_the_route_or_technical_context() {
        let line = "HTTP 403 · https://host/api/v1/intake-drafts/draft-A/attachments?name=example.pdf · \
                    DELETE /intake-drafts/draft-B · attachments/drafts/draft-C/1.jpg · \
                    C:\\attachments\\drafts\\draft-D\\2.jpg";
        let expected = "HTTP 403 · https://host/api/v1/intake-drafts/{key}/attachments?name=example.pdf · \
                        DELETE /intake-drafts/{key} · attachments/drafts/{key}/1.jpg · \
                        C:\\attachments\\drafts\\{key}\\2.jpg";
        assert_eq!(scrub(line), expected);
        assert_eq!(scrub(expected), expected);
    }

    #[test]
    fn existing_journals_remove_draft_keys_on_reopening_and_keep_request_ids() {
        let home = tempfile::tempdir().unwrap();
        let store = Archive::new(home.path().to_owned());
        let id = "bc".repeat(16);
        let message = "HTTP 404 · /api/v1/intake-drafts/example-draft/attachments · 123 мс";
        let row = json!({"at":DAY,"requestId":id,"message":message});
        fs::write(store.file(0), format!("{row}\n")).unwrap();
        let entries = store.read(DAY).unwrap();
        assert_eq!(entries[0]["requestId"], id);
        assert_eq!(
            entries[0]["message"],
            "HTTP 404 · /api/v1/intake-drafts/{key}/attachments · 123 мс"
        );
        assert!(
            !fs::read_to_string(store.file(0))
                .unwrap()
                .contains("example-draft")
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
        assert!(
            !fs::read_to_string(path)
                .unwrap()
                .contains("/intake-drafts/x/")
        );
        assert!(records.iter().all(|entry| {
            entry["message"]
                .as_str()
                .unwrap()
                .starts_with("POST /intake-drafts/*/attachments")
        }));
    }

    #[test]
    fn keeps_status_codes_but_not_one_time_links_or_basic_credentials() {
        let text = scrub(
            "HTTP 403 · code=not_allowed\nBasic marker_a\npasswd=marker_b\nhttps://host/pair#marker_c\n/capture#marker_d\ncode=318-476",
        );
        assert!(text.contains("code=not_allowed"));
        assert!(
            !text.contains("marker_") && !text.contains("318-476"),
            "{text}"
        );
    }

    #[test]
    fn preserves_technical_context_but_never_copies_credentials() {
        let err = scrub(
            "ssh://peter:s3cr3t@192.0.2.5:22 /Users/peter/key.pem\nAuthorization: Bearer sk_key\n{\"password\":\"my pass\",\"sudoPassword\":\"another\"}\nhttps://host/capture?ticket=ab012&token=token123\n-----BEGIN PRIVATE KEY-----\nPRIVATEBYTES\n-----END PRIVATE KEY-----\nnginx: invalid directive",
        );
        for secret in [
            "s3cr3t",
            "sk_key",
            "my pass",
            "another",
            "ab012",
            "token123",
            "PRIVATEBYTES",
        ] {
            assert!(!err.contains(secret), "{err}");
        }
        for detail in [
            "192.0.2.5:22",
            "/Users/peter/key.pem",
            "nginx: invalid directive",
        ] {
            assert!(err.contains(detail), "{err}");
        }
    }
}
