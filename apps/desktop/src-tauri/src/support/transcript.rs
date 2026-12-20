//! Копия хода работы VPS. Управляющий ответ и журнал идут по разным каналам.
//! Позиция дозагрузки равна длине файла в байтах, в том числе посреди UTF-8.
use super::{Log, Stored, journal, locked, now, operation, random_id};
use crate::vps::{Remote, valid_id};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

const WEEK: i64 = 7 * 86_400_000;
static DOWNLOAD: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
tokio::task_local! { static LIVE: Mutex<Live>; }

enum Live {
    Open(File),
    Waiting(Arc<Log>, String),
    Unavailable,
}

impl Live {
    fn write(&mut self, line: &[u8]) -> io::Result<()> {
        if let Self::Waiting(log, action) = self {
            let file = log
                .begin_remote(&random_id(), action, "")
                .and_then(|capture| capture.open_tail(&log.files));
            *self = Self::Unavailable;
            *self = Self::Open(file?);
        }
        if let Self::Open(file) = self {
            file.write_all(line)
        } else {
            Err(io::Error::other("Нет файла журнала VPS"))
        }
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Capture {
    host: String,
    trace: String,
    action: String,
    row: Stored,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    local_end: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct CommandResult {
    trace: String,
    action: String,
    #[serde(flatten)]
    reply: WorkerReply,
}

#[derive(Clone, Deserialize, Serialize)]
struct WorkerReply {
    ok: bool,
    error: Option<String>,
    issue: Option<crate::vps::Issue>,
}

#[derive(Deserialize)]
struct Line {
    trace: Option<String>,
    action: Option<String>,
    message: String,
    at_ms: i64,
    failed: bool,
    ms: Option<u64>,
    stream: Option<String>,
    api_attempt: Option<u8>,
    #[serde(default)]
    success: bool,
    #[serde(default)]
    done: bool,
}

impl Line {
    fn api_attempt(&self) -> Option<(u8, bool)> {
        if self.stream.is_some() {
            return None;
        }
        if let Some(attempt) = self.api_attempt {
            return Some((attempt, self.success && !self.failed));
        }
        // Существующие файлы до появления api_attempt. Принимаем только
        // служебные строки проверки адреса и прав, не произвольный вывод.
        let (port, check) = self
            .message
            .strip_prefix("HTTP 127.0.0.1:")?
            .split_once(" · попытка ")?;
        port.parse::<u16>().ok()?;
        let (n, detail) = check.split_once(" · ")?;
        Some((
            n.parse().ok()?,
            !self.failed && detail == "/api/v1/about · HTTP 401, ожидался 401",
        ))
    }
}

fn regular(path: &Path) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(stat) if stat.is_file() => Ok(true),
        Ok(_) => Err(io::Error::other("Ожидался файл журнала")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

impl Capture {
    fn filename(&self, dir: &Path) -> std::path::PathBuf {
        dir.join(format!("{}.jsonl", self.trace))
    }

    pub(super) fn open_tail(&self, dir: &Path) -> io::Result<File> {
        let path = self.filename(dir);
        let exists = regular(&path)?;
        let mut options = OpenOptions::new();
        options.append(true).create_new(!exists);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(path)
    }

    pub(super) fn finish_locally(&mut self, log: &Log, note: &str) -> io::Result<()> {
        self.local_end = Some(note.to_owned());
        let mut tmp = tempfile::NamedTempFile::new_in(&log.files)?;
        serde_json::to_writer(&mut tmp, &self)?;
        tmp.flush()?;
        tmp.persist(log.files.join(format!("{}.json", self.trace)))?;
        Ok(())
    }

    fn complete(&self, dir: &Path) -> io::Result<bool> {
        if self.local_end.is_some() {
            return Ok(true);
        }
        let path = self.filename(dir);
        if !regular(&path)? {
            return Ok(false);
        }
        let mut file = File::open(path)?;
        let start = file.metadata()?.len().saturating_sub(4096);
        file.seek(SeekFrom::Start(start))?;
        let mut last = Vec::new();
        file.read_to_end(&mut last)?;
        Ok(last
            .strip_suffix(b"\n")
            .and_then(|bytes| bytes.rsplit(|b| *b == b'\n').next())
            .and_then(|bytes| serde_json::from_slice::<Line>(bytes).ok())
            .is_some_and(|line| line.done))
    }

    fn show(&self, dir: &Path, rows: &mut Vec<Stored>) -> io::Result<()> {
        let path = self.filename(dir);
        let mut complete = false;
        let mut part = None;
        let mut first = None;
        let mut verified = false;
        let mut latest = self.row.entry.at;
        let mut retries = Vec::<usize>::new();
        rows.push(self.row.clone());
        if regular(&path)? {
            let mut file = BufReader::new(File::open(path)?);
            let mut buf = Vec::new();
            let mut index = 0;
            loop {
                buf.clear();
                if file.read_until(b'\n', &mut buf)? == 0 {
                    break;
                }
                let mut item = self.row.clone();
                item.entry.at = latest;
                item.entry.id = format!("{}-{index}", self.trace);
                index += 1;
                let Ok(line) = serde_json::from_slice::<Line>(&buf) else {
                    item.entry.message = format!(
                        "Неполная строка журнала VPS · {}\n{}",
                        self.trace,
                        String::from_utf8_lossy(&buf)
                    );
                    item.entry.failed = true;
                    rows.push(item);
                    part = None;
                    retries.clear();
                    continue;
                };
                complete = line.done && buf.ends_with(b"\n");
                // Установщик сохраняет JSON ответа до отправки по SSH. Для
                // сводки берём только его служебную строку из этого запуска.
                if index == 1 {
                    verified = line.stream.is_none()
                        && line.trace.as_deref() == Some(&self.trace)
                        && line.action.as_deref() == Some(&self.action);
                } else if verified
                    && line.stream.is_none()
                    && buf.ends_with(b"\n")
                    && let Some(raw) = line.message.strip_prefix("Результат · ")
                    && let Ok(reply) = serde_json::from_str::<WorkerReply>(raw)
                    && reply.ok != line.failed
                {
                    item.entry.command_result = Some(Box::new(CommandResult {
                        trace: self.trace.clone(),
                        action: self.action.clone(),
                        reply,
                    }));
                    verified = false;
                }
                // Часы VPS могут отличаться от часов рабочего места. Показываем
                // локальное начало плюс прошедшее время, сохраняя и метку VPS.
                let delta = line.at_ms.saturating_sub(*first.get_or_insert(line.at_ms));
                latest = latest.max(self.row.entry.at.saturating_add(delta));
                item.entry.at = latest;
                if line.stream.is_some()
                    && part.as_ref() == Some(&(line.at_ms, line.stream.clone()))
                    && let Some(prev) = rows.last_mut()
                {
                    prev.entry.message.push_str(&line.message);
                    continue;
                }
                let mut confirmed = false;
                if let Some((attempt, ok)) = line.api_attempt() {
                    if attempt == 1 {
                        retries.clear();
                    }
                    if line.failed {
                        retries.push(rows.len());
                    } else if ok {
                        confirmed = true;
                        for index in retries.drain(..) {
                            rows[index].entry.recovered_by = Some(item.entry.id.clone());
                        }
                    }
                } else if line.stream.is_none() {
                    retries.clear();
                }
                part = Some((line.at_ms, line.stream.clone()));
                let stamp = chrono::DateTime::from_timestamp_millis(line.at_ms)
                    .map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
                    .unwrap_or_else(|| line.at_ms.to_string());
                let stream = line
                    .stream
                    .as_ref()
                    .map(|s| format!("{s} · "))
                    .unwrap_or_default();
                let duration = line.ms.map(|ms| format!(" · {ms} мс")).unwrap_or_default();
                item.entry.message = format!(
                    "{} · VPS {stamp} · {stream}{}{duration}",
                    self.action, line.message
                );
                item.entry.failed = line.failed;
                item.entry.succeeded = line.success || confirmed;
                rows.push(item);
            }
        }
        if !complete {
            let mut end = self.row.clone();
            end.entry.at = latest;
            end.entry.id = format!("{}-pending", self.trace);
            end.entry.message = if let Some(note) = &self.local_end {
                format!("{} · {} · {note}", self.action, self.trace)
            } else if self.host.is_empty() && !matches!(self.action.as_str(), "inspect" | "status")
            {
                format!(
                    "Поток журнала по SSH прерван · {} · {}",
                    self.action, self.trace
                )
            } else if self.host.is_empty() {
                format!(
                    "Осмотр прерван · {} · {}. До согласия на установку запись есть только на этом компьютере.",
                    self.action, self.trace
                )
            } else {
                format!(
                    "Завершение записи на VPS не подтверждено · {} · {}. При восстановлении SSH повторите выгрузку.",
                    self.action, self.trace
                )
            };
            rows.push(end);
        }
        Ok(())
    }
}

impl Log {
    pub(super) async fn inspect<F: Future>(&self, action: &str, work: F) -> F::Output {
        let id = random_id();
        let file = self
            .begin_remote(&id, action, "")
            .and_then(|capture| capture.open_tail(&self.files));
        match file {
            Ok(file) => LIVE.scope(Mutex::new(Live::Open(file)), work).await,
            Err(error) => {
                *locked(&self.warning) = Some(format!(
                    "Не удалось сохранить осмотр VPS в отдельный файл · {error}"
                ));
                work.await
            }
        }
    }

    // В штатном случае у службы свой файл, второй не нужен. Если VPS
    // передал продолжение по SSH, не смешиваем его с ещё не полученным началом.
    pub(super) async fn relay<F: Future>(self: &Arc<Self>, action: &str, work: F) -> F::Output {
        LIVE.scope(
            Mutex::new(Live::Waiting(self.clone(), action.to_owned())),
            work,
        )
        .await
    }

    fn prepare_files(&self) -> io::Result<()> {
        fs::create_dir_all(&self.files)?;
        if !self.files.symlink_metadata()?.is_dir() {
            return Err(io::Error::other("Некорректная папка журналов"));
        }
        Ok(())
    }

    pub(super) fn store_file(&self, name: &str, value: &impl Serialize) -> io::Result<()> {
        self.prepare_files()?;
        self.expire_files();
        let mut temp = tempfile::NamedTempFile::new_in(&self.files)?;
        serde_json::to_writer(&mut temp, value)?;
        temp.flush()?;
        temp.persist_noclobber(self.files.join(name))?;
        Ok(())
    }

    /// Удаляем устаревшие файлы даже у тех, кто не открывает выгрузку.
    /// При чтении сверяем также дату события внутри файла.
    pub(super) fn expire_files(&self) {
        let day = now() / 86_400_000;
        if self
            .last_cleanup
            .swap(day, std::sync::atomic::Ordering::Relaxed)
            == day
        {
            return;
        }
        if !self.files.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return;
        }
        let Ok(files) = fs::read_dir(&self.files) else {
            return;
        };
        for file in files.flatten() {
            let path = file.path();
            let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if !matches!(
                path.extension().and_then(|s| s.to_str()),
                Some("json" | "jsonl")
            ) || !valid_id(name.strip_prefix("large-").unwrap_or(name))
            {
                continue;
            }
            if let Ok(stat) = file.metadata()
                && stat.is_file()
                && stat
                    .modified()
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_some_and(|age| age.as_secs() > 7 * 86400)
                && let Err(e) = fs::remove_file(&path)
            {
                *locked(&self.warning) =
                    Some(format!("Не удалось удалить старый журнал {name} · {e}"));
            }
        }
    }

    pub(super) fn begin_remote(
        &self,
        trace: &str,
        action: &str,
        host: &str,
    ) -> io::Result<Capture> {
        let op = operation().unwrap_or_else(|| trace.to_owned());
        let mut row = self.native(
            "vps",
            &op,
            false,
            &format!("Журнал VPS · {action} · запуск {trace}"),
        );
        row.entry.id = trace.to_owned();
        let capture = Capture {
            host: host.to_owned(),
            trace: trace.to_owned(),
            action: action.to_owned(),
            row,
            local_end: None,
        };
        self.store_file(&format!("{trace}.json"), &capture)?;
        Ok(capture)
    }

    fn files(
        &self,
        mut visit: impl FnMut(Capture) -> io::Result<()>,
        mut large: Option<&mut Vec<Stored>>,
        warnings: &mut Vec<String>,
    ) -> io::Result<()> {
        if !self.files.try_exists()? {
            return Ok(());
        }
        self.prepare_files()?;
        let cutoff = now() - WEEK;
        for file in fs::read_dir(&self.files)? {
            let file = file?;
            let path = file.path();
            if !file.file_type()?.is_file() || path.extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            let name = path.file_stem().and_then(|x| x.to_str()).unwrap_or("");
            let result = (|| -> io::Result<()> {
                if name.strip_prefix("large-").is_some_and(valid_id) {
                    let Some(rows) = large.as_deref_mut() else {
                        return Ok(());
                    };
                    let row: Stored = serde_json::from_reader(BufReader::new(File::open(&path)?))?;
                    if row.entry.at < cutoff {
                        fs::remove_file(&path)?;
                    } else {
                        rows.push(row);
                    }
                } else if valid_id(name) {
                    let capture: Capture = serde_json::from_reader(File::open(&path)?)?;
                    if capture.trace != name {
                        return Err(io::Error::other("Изменён номер журнала"));
                    }
                    if capture.row.entry.at < cutoff {
                        let body = capture.filename(&self.files);
                        if regular(&body)? {
                            fs::remove_file(body)?;
                        }
                        fs::remove_file(&path)?;
                    } else {
                        visit(capture)?;
                    }
                }
                Ok(())
            })();
            if let Err(error) = result {
                warnings.push(format!(
                    "Не удалось прочитать файл журнала {name} · {error}"
                ));
            }
        }
        Ok(())
    }

    pub(super) fn load_files(
        &self,
        rows: &mut Vec<Stored>,
        warnings: &mut Vec<String>,
    ) -> io::Result<()> {
        let mut large = Vec::new();
        self.files(|c| c.show(&self.files, rows), Some(&mut large), warnings)?;
        rows.append(&mut large);
        Ok(())
    }

    pub(super) fn pending(
        &self,
        host: &str,
        profile: &str,
        setup: Option<&str>,
    ) -> io::Result<Vec<Capture>> {
        let mut result = Vec::new();
        self.files(
            |c| {
                let own = !profile.is_empty() && c.row.profile == profile;
                let installation = c
                    .row
                    .setup
                    .as_ref()
                    .is_some_and(|(id, _)| Some(id.as_str()) == setup);
                if c.host == host && (own || installation) && !c.complete(&self.files)? {
                    result.push(c);
                }
                Ok(())
            },
            None,
            &mut Vec::new(),
        )?;
        Ok(result)
    }
}

/// Проверяем указатель на прежний архив и незавершённые команды до
/// обращения к хранилищу реквизитов и создания соединения.
pub(crate) fn needs_resume(
    data: &Path,
    host: &str,
    profile: &str,
    installation: &str,
) -> Result<bool, String> {
    Log::previous(data)
        .and_then(|log| log.pending(host, profile, Some(installation)))
        .map(|list| !list.is_empty())
        .map_err(|e| e.to_string())
}

pub(crate) fn begin(remote: &Remote, action: &str) -> Option<Capture> {
    let log = journal()?;
    let id = random_id();
    if !valid_id(&id) {
        return None;
    }
    match log.begin_remote(&id, action, &remote.journal_host()) {
        Ok(capture) => Some(capture),
        Err(error) => {
            *locked(&log.warning) =
                Some(format!("Не удалось сохранить номер запуска VPS · {error}"));
            None
        }
    }
}

pub(crate) async fn inspect<F: Future>(action: &str, work: F) -> F::Output {
    if let Some(log) = journal()
        && operation().is_some()
    {
        log.inspect(action, work).await
    } else {
        work.await
    }
}

pub(crate) async fn relay<F: Future>(action: &str, work: F) -> F::Output {
    if let Some(log) = journal() {
        log.relay(action, work).await
    } else {
        work.await
    }
}

pub(crate) fn inline(line: &[u8]) -> bool {
    match LIVE.try_with(|file| locked(file).write(line)) {
        Ok(Ok(())) => true,
        Ok(Err(error)) => {
            if let Some(log) = journal() {
                *locked(&log.warning) = Some(format!("Ошибка записи потока VPS · {error}"));
            }
            false
        }
        Err(_) => false,
    }
}

impl Capture {
    pub(crate) fn id(&self) -> &str {
        &self.trace
    }

    pub(crate) async fn finish(&mut self, note: &str) -> Result<(), String> {
        let Some(log) = journal() else { return Ok(()) };
        let _guard = DOWNLOAD.lock().await;
        self.finish_locally(&log, note).map_err(|e| e.to_string())
    }

    pub(crate) async fn download(&mut self, remote: &Remote) -> Result<(), String> {
        let Some(log) = journal() else {
            return Ok(());
        };
        let _guard = DOWNLOAD.lock().await;
        if self.host != remote.journal_host() {
            return Err("Не совпадает ключ журнала VPS".into());
        }
        if self.complete(&log.files).map_err(|e| e.to_string())? {
            return Ok(());
        }
        let mut output = self.open_tail(&log.files).map_err(|e| e.to_string())?;
        let offset = output.metadata().map_err(|e| e.to_string())?.len();
        if remote
            .read_journal(&self.trace, offset, &mut output)
            .await?
        {
            return Ok(());
        }
        // Пока служба запускается, файл может ещё появиться на сервере.
        if now().saturating_sub(self.row.entry.at) <= 5 * 60_000 {
            return Err("Файла журнала на VPS пока нет. Повторите проверку позже.".into());
        }
        let note = if offset == 0 {
            "Файла журнала на VPS нет. Вероятно, команда не дошла до установщика"
        } else {
            "Файл журнала на VPS больше недоступен. Показана полученная часть"
        };
        self.finish_locally(&log, note).map_err(|e| e.to_string())
    }
}

pub(crate) async fn resume(
    remote: &Remote,
    profile: &str,
    installation: &str,
    background: bool,
) -> Result<(), String> {
    let Some(log) = journal() else {
        return Ok(());
    };
    let host = remote.journal_host();
    let mut errors = Vec::new();
    if background {
        match remote.background_journals(installation).await {
            Ok(list) => {
                for (id, (action, at)) in list {
                    if !valid_id(&id)
                        || !matches!(action.as_str(), "scheduled" | "rollback" | "boot")
                    {
                        continue;
                    }
                    let name = format!("{id}.json");
                    if log.files.join(&name).exists() {
                        continue;
                    }
                    let mut row = log.native(
                        "vps",
                        &id,
                        false,
                        &format!("Задание VPS · {action} · запуск {id}"),
                    );
                    row.profile = profile.to_owned();
                    row.setup = None;
                    row.entry.at = at;
                    row.entry.id.clone_from(&id);
                    let capture = Capture {
                        host: host.clone(),
                        trace: id,
                        action,
                        row,
                        local_end: None,
                    };
                    if let Err(err) = log.store_file(&name, &capture)
                        && err.kind() != io::ErrorKind::AlreadyExists
                    {
                        errors.push(err.to_string());
                    }
                }
            }
            Err(err) => errors.push(err),
        }
    }
    let pending = log
        .pending(&host, profile, Some(installation))
        .map_err(|e| e.to_string())?;
    for mut capture in pending {
        if let Err(error) = capture.download(remote).await {
            errors.push(format!("{} · {error}", capture.id()));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}

/// После восстановления связи добираем уже запрошенные команды этой установки.
/// Поиск фоновых заданий выполняется только при явной выгрузке владельцем.
pub(crate) async fn reconnected(remote: &Remote, installation: &str) {
    let Some(log) = journal() else { return };
    let profile = super::maintenance_profile().unwrap_or_else(|| locked(&log.profile).clone());
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        resume(remote, &profile, installation, false),
    )
    .await;
    let warning = match result {
        Ok(Ok(())) => return,
        Ok(Err(reason)) => reason,
        Err(_) => "Истекло время чтения журнала VPS".to_owned(),
    };
    if let Some(id) = operation() {
        log.record(
            "vps",
            &id,
            false,
            &format!("Дозагрузка журнала прервана · {warning}"),
        );
    }
}
