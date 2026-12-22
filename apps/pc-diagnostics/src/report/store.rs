//! Один последовательный исполнитель для выбранной папки. В потоке окна используют
//! submit* и опрашивают приёмники через try_recv. Блокирующие save и finish — для других потоков.
use std::{
    collections::{HashMap, VecDeque},
    fs::{self, File},
    io::{self, Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, Weak,
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
};

use sha2::{Digest, Sha256};
use tempfile::{NamedTempFile, TempPath};
use thiserror::Error;

use super::{
    CheckpointDelta, CheckpointStatus, CheckpointStore, MAX_ARCHIVE_BYTES, ReportError, decode,
    encode,
};
use crate::{Baseline, Order, Report, Stage, Uuid};

#[derive(Debug, Error)]
pub enum SaveError {
    #[error("Не удалось записать или прочитать данные на носителе")]
    Io(#[source] io::Error),
    #[error("На носителе недостаточно места")]
    Full,
    #[error("Нет доступа к папке или носитель защищён от записи")]
    Denied,
    #[error("Ожидалась обычная папка или файл без ссылок")]
    UnsafePath,
    #[error("Рабочая копия уже открыта")]
    Busy,
    #[error("В папке уже есть рабочая копия этого осмотра. Сначала проверьте восстановление")]
    Existing,
    #[error("Очередь записи заполнена. Повторите сохранение")]
    QueueFull,
    #[error("Исполнитель записи завершил работу")]
    Closed,
    #[error("Эта редакция уже относится к другому содержимому")]
    Conflict,
    #[error("Не удалось подтвердить публикацию. Проверьте папку после подключения носителя")]
    Uncertain,
    #[error("Записанные данные повреждены или неполны")]
    Damaged,
    #[error("Рабочая копия не соответствует предыдущей точке")]
    Sequence,
    #[error(transparent)]
    Report(#[from] ReportError),
}

impl From<io::Error> for SaveError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Self::Full,
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => Self::Denied,
            _ => Self::Io(error),
        }
    }
}

pub(super) fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn key(report: &Report) -> Baseline {
    Baseline {
        report_id: report.report_id,
        revision: report.revision,
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SavedRevision {
    pub key: Baseline,
    pub path: PathBuf,
    pub sha256: [u8; 32],
}

impl SavedRevision {
    /// Только чтение, в том числе из папки без права записи.
    pub fn open(path: &Path) -> Result<Self, SaveError> {
        Self::open_report(path).map(|(saved, _)| saved)
    }

    pub fn open_report(path: &Path) -> Result<(Self, Report), SaveError> {
        let bytes = read_bounded(path, MAX_ARCHIVE_BYTES)?;
        let report = decode(Cursor::new(&bytes))?;
        let saved = Self {
            key: key(&report),
            path: path.into(),
            sha256: digest(&bytes),
        };
        Ok((saved, report))
    }

    fn original(&self) -> Result<Vec<u8>, SaveError> {
        let bytes = read_bounded(&self.path, MAX_ARCHIVE_BYTES)?;
        if digest(&bytes) != self.sha256 {
            return Err(SaveError::Damaged);
        }
        Ok(bytes)
    }

    fn checked(&self) -> Result<(Report, Vec<u8>), SaveError> {
        let bytes = self.original()?;
        let report = decode(Cursor::new(&bytes))?;
        if key(&report) != self.key {
            return Err(SaveError::Conflict);
        }
        Ok((report, bytes))
    }

    /// Повтор передачи читает именно выбранную редакцию, даже если в папке есть более новая.
    pub fn read_verified(&self) -> Result<Vec<u8>, SaveError> {
        self.checked().map(|(_, bytes)| bytes)
    }

    pub fn read_report(&self) -> Result<Report, SaveError> {
        self.checked().map(|(report, _)| report)
    }
}

pub(super) fn regular(path: &Path, directory: bool) -> Result<(), SaveError> {
    let meta = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(SaveError::UnsafePath);
        }
    }
    if (directory && meta.is_dir()) || (!directory && meta.is_file()) {
        Ok(())
    } else {
        Err(SaveError::UnsafePath)
    }
}

pub(super) fn read_bounded(path: &Path, max: usize) -> Result<Vec<u8>, SaveError> {
    regular(path, false)?;
    let mut bytes = Vec::new();
    File::open(path)?
        .take(max as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(SaveError::Damaged);
    }
    Ok(bytes)
}

pub(super) fn stage(dir: &Path, bytes: &[u8]) -> Result<TempPath, SaveError> {
    let mut file = NamedTempFile::new_in(dir)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    let path = file.into_temp_path();
    if read_bounded(&path, bytes.len())? != bytes {
        return Err(SaveError::Damaged);
    }
    Ok(path)
}

pub fn check_storage(dir: &Path) -> Result<(), SaveError> {
    regular(dir, true)?;
    stage(dir, b"mwdiag")?.close()?;
    Ok(())
}

pub(super) struct Owner {
    pub dir: PathBuf,
    _lock: File,
}

#[derive(Clone, Copy)]
pub(super) struct Reservation {
    pub sha256: [u8; 32],
    suffix: u32,
}

impl Owner {
    pub fn acquire(root: &Path, id: Uuid) -> Result<Self, SaveError> {
        regular(root, true)?;
        let dir = root.join(format!(".mwdiag-{id}"));
        match fs::create_dir(&dir) {
            Ok(()) => (),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => regular(&dir, true)?,
            Err(e) => return Err(e.into()),
        }
        match File::create_new(dir.join("owner.lock")) {
            Ok(_) => (),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
            Err(e) => return Err(e.into()),
        }
        Self::inspect(root, id)
    }

    pub fn inspect(root: &Path, id: Uuid) -> Result<Self, SaveError> {
        let dir = root.join(format!(".mwdiag-{id}"));
        regular(&dir, true)?;
        let path = dir.join("owner.lock");
        regular(&path, false)?;
        let lock = File::open(path)?;
        lock.try_lock().map_err(|error| match error {
            fs::TryLockError::WouldBlock => SaveError::Busy,
            fs::TryLockError::Error(e) => e.into(),
        })?;
        Ok(Self { dir, _lock: lock })
    }

    pub fn reservation(&self, revision: u32) -> Result<Option<Reservation>, SaveError> {
        let path = self.dir.join(format!("r{revision}.sha256"));
        let data = match read_bounded(&path, 36) {
            Ok(bytes) => bytes,
            Err(SaveError::Io(e)) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let (hash, suffix) = data.split_at_checked(32).ok_or(SaveError::Damaged)?;
        Ok(Some(Reservation {
            sha256: hash.try_into().map_err(|_| SaveError::Damaged)?,
            suffix: u32::from_le_bytes(suffix.try_into().map_err(|_| SaveError::Damaged)?),
        }))
    }

    fn reserve(&self, revision: u32, record: Reservation) -> Result<(), SaveError> {
        let path = self.dir.join(format!("r{revision}.sha256"));
        let mut data = record.sha256.to_vec();
        data.extend(record.suffix.to_le_bytes());
        stage(&self.dir, &data)?
            .persist_noclobber(path)
            .map_err(|e| e.error)?;
        Ok(())
    }

    pub fn hold(&self, revision: u32) -> Result<(), SaveError> {
        // Если снимок выделен, но ещё не упакован, его номер переживёт
        // даже потерю целого нового слота состояния.
        if self.reservation(revision)?.is_none() {
            match File::create_new(self.dir.join(format!("r{revision}.held"))) {
                Ok(file) => file.sync_all()?,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    pub fn largest_reservation(&self) -> Result<u32, SaveError> {
        let mut largest = 0;
        for entry in fs::read_dir(&self.dir)? {
            let name = entry?.file_name();
            if let Some(n) = name
                .to_str()
                .and_then(|s| s.strip_prefix('r'))
                .and_then(|s| {
                    s.strip_suffix(".sha256")
                        .or_else(|| s.strip_suffix(".held"))
                })
                .and_then(|s| s.parse::<u32>().ok())
                && n <= i32::MAX as u32
            {
                largest = largest.max(n);
            }
        }
        Ok(largest)
    }
}

/// Две операции, при которых носитель может исчезнуть. Валидация, синхронизация,
/// выбор имени и контроль результата одинаковы для всех носителей.
pub trait ExportMedia: Send + 'static {
    fn write(&self, file: &mut File, bytes: &[u8]) -> io::Result<()> {
        file.write_all(bytes)
    }

    fn publish(&self, source: TempPath, destination: &Path) -> io::Result<()> {
        // На Windows persist_noclobber вызывает MoveFileExW без REPLACE_EXISTING.
        // Жёсткие ссылки на FAT32 и exFAT не требуются.
        source.persist_noclobber(destination).map_err(|e| e.error)
    }
}

struct LocalMedia;
impl ExportMedia for LocalMedia {}

fn filename(report: &Report, suffix: u32) -> String {
    let order = match &report.order {
        Some(Order::Number(number)) => number,
        Some(Order::Barcode(_)) => "barcode",
        None => "no-order",
    };
    let stage = match report.stage {
        Stage::Before => "before",
        Stage::After => "after",
        Stage::Standalone => "standalone",
    };
    let started = report.started_at.format("%Y%m%dT%H%M%SZ");
    let id = report.report_id.as_fields().0;
    let revision = report.revision;
    let extra = if suffix == 0 {
        String::new()
    } else {
        format!("-{suffix}")
    };
    format!("{order}_{stage}_{started}_{id:08x}_r{revision:04}{extra}.mwdiag")
}

type RevisionKey = (Uuid, u32);
type ExportIndex = HashMap<RevisionKey, Option<SavedRevision>>;

// Учитываем и вручную переименованные файлы. Читаем каталог один раз при первой
// записи и повторно при исчезновении ранее зарезервированного имени.
fn index_exports(dir: &Path) -> Result<ExportIndex, SaveError> {
    let mut index = ExportIndex::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mwdiag"))
            && let Ok(saved) = SavedRevision::open(&path)
        {
            index
                .entry((saved.key.report_id, saved.key.revision))
                .and_modify(|old| {
                    if old.as_ref().is_some_and(|old| old.sha256 != saved.sha256) {
                        *old = None;
                    }
                })
                .or_insert(Some(saved));
        }
    }
    Ok(index)
}

fn check_existing(
    saved: &SavedRevision,
    actual: &Report,
    expected: &Report,
    original: Option<&[u8]>,
    reservation: Option<Reservation>,
) -> Result<(), SaveError> {
    if actual != expected
        || reservation.is_some_and(|r| r.sha256 != saved.sha256)
        || original.is_some_and(|bytes| digest(bytes) != saved.sha256)
    {
        return Err(SaveError::Conflict);
    }
    Ok(())
}

struct Writer {
    index: Option<ExportIndex>,
    dir: PathBuf,
    media: Box<dyn ExportMedia>,
    checkpoint: Option<CheckpointStore>,
    // Суммы нужны и при отказе до записи резерва. Архивов и отчётов в таблице нет.
    reserved: HashMap<(Uuid, u32), [u8; 32]>,
    last: Option<(Weak<Report>, SavedRevision)>,
}

impl Writer {
    fn save(
        &mut self,
        snapshot: Arc<Report>,
        original: Option<Vec<u8>>,
    ) -> Result<SavedRevision, SaveError> {
        if let Some((previous, saved)) = &self.last
            && previous.ptr_eq(&Arc::downgrade(&snapshot))
        {
            match saved.original() {
                Ok(_) => return Ok(saved.clone()),
                Err(SaveError::Io(e)) if e.kind() == io::ErrorKind::NotFound => self.index = None,
                Err(e) => return Err(e),
            }
        }
        let id = snapshot.report_id;
        let temporary;
        let owner = if let Some(writer) = &self.checkpoint
            && writer.id == id
        {
            regular(&writer.owner.dir, true)?;
            &writer.owner
        } else {
            temporary = Owner::acquire(&self.dir, id)?;
            &temporary
        };
        let report = &*snapshot;
        // Не создаём путь с номером заказа, пока его синтаксис не проверен.
        if report.order.as_ref().is_some_and(|o| !o.is_valid()) {
            return Err(ReportError::Invalid("order").into());
        }
        let k = (id, report.revision);
        let previous = owner.reservation(report.revision)?;
        let mut suffix = previous.map_or(0, |r| r.suffix);
        let path = loop {
            let candidate = self.dir.join(filename(report, suffix));
            match fs::symlink_metadata(&candidate) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => break candidate,
                Err(e) => return Err(e.into()),
                Ok(_) => {}
            }
            if let Ok((saved, actual)) = SavedRevision::open_report(&candidate)
                && saved.key == key(report)
            {
                check_existing(&saved, &actual, report, original.as_deref(), previous)?;
                self.last = Some((Arc::downgrade(&snapshot), saved.clone()));
                return Ok(saved);
            }
            if previous.is_some() {
                return Err(SaveError::Damaged);
            }
            suffix = suffix.checked_add(1).ok_or(SaveError::Conflict)?;
        };
        if self.index.is_none() || previous.is_some() {
            self.index = Some(index_exports(&self.dir)?);
        }
        if let Some(entry) = self.index.as_ref().and_then(|index| index.get(&k)) {
            let saved = entry.as_ref().ok_or(SaveError::Conflict)?;
            check_existing(
                saved,
                &saved.read_report()?,
                report,
                original.as_deref(),
                previous,
            )?;
            self.last = Some((Arc::downgrade(&snapshot), saved.clone()));
            return Ok(saved.clone());
        }
        let bytes = match original {
            Some(data) => data,
            None => encode(report)?,
        };
        let sha256 = digest(&bytes);
        let known = self
            .reserved
            .entry(k)
            .or_insert_with(|| previous.map_or(sha256, |r| r.sha256));
        if *known != sha256 || previous.is_some_and(|r| r.sha256 != sha256) {
            return Err(SaveError::Conflict);
        }
        if previous.is_none() {
            owner.reserve(report.revision, Reservation { sha256, suffix })?;
        }
        let mut file = NamedTempFile::new_in(&self.dir)?;
        self.media.write(file.as_file_mut(), &bytes)?;
        file.as_file().sync_all()?;
        let temp = file.into_temp_path();
        let data = read_bounded(&temp, MAX_ARCHIVE_BYTES)?;
        if data != bytes || key(&decode(Cursor::new(&data))?) != key(report) {
            return Err(SaveError::Damaged);
        }
        drop(data);
        self.media
            .publish(temp, &path)
            .map_err(|_| SaveError::Uncertain)?;
        let saved = SavedRevision {
            key: key(report),
            path,
            sha256,
        };
        saved.original().map_err(|_| SaveError::Uncertain)?;
        self.last = Some((Arc::downgrade(&snapshot), saved.clone()));
        Ok(saved)
    }

    fn checkpoint(&mut self, delta: CheckpointDelta) -> Result<CheckpointStatus, SaveError> {
        let id = delta.id();
        if self.checkpoint.as_ref().is_none_or(|c| c.id != id) {
            self.checkpoint = Some(CheckpointStore::new(&self.dir, id)?);
        }
        let writer = self.checkpoint.as_mut().unwrap();
        let elapsed_ms = delta.elapsed_ms();
        writer.append(delta)?;
        Ok(CheckpointStatus::Stored {
            rows: writer.rows(),
            elapsed_ms,
        })
    }

    fn run(mut self, queue: Arc<Queue>) {
        while let Some(task) = queue.pop() {
            match task {
                Job::Save(snapshot, tx) => {
                    let _ = tx.send(self.save(snapshot, None));
                }
                Job::Copy(saved, tx) => {
                    let result = saved
                        .checked()
                        .and_then(|(report, data)| self.save(Arc::new(report), Some(data)));
                    let _ = tx.send(result);
                }
                Job::Checkpoint(delta, tx) => {
                    let _ = tx.send(self.checkpoint(*delta));
                }
            }
        }
    }
}

type Reply<T> = Sender<Result<T, SaveError>>;

enum Job {
    Save(Arc<Report>, Reply<SavedRevision>),
    Copy(SavedRevision, Reply<SavedRevision>),
    Checkpoint(Box<CheckpointDelta>, Reply<CheckpointStatus>),
}

#[derive(Default)]
struct State {
    jobs: VecDeque<Job>,
    closed: bool,
}

#[derive(Default)]
struct Queue {
    state: Mutex<State>,
    wake: Condvar,
}

impl Queue {
    fn pop(&self) -> Option<Job> {
        let mut state = self.state.lock().ok()?;
        while state.jobs.is_empty() && !state.closed {
            state = self.wake.wait(state).ok()?;
        }
        state.jobs.pop_front()
    }

    fn push(&self, mut job: Job) -> Result<(), SaveError> {
        let mut state = self.state.lock().map_err(|_| SaveError::Closed)?;
        if state.closed {
            return Err(SaveError::Closed);
        }
        if let Job::Checkpoint(new, _) = &mut job
            && let Some(Job::Checkpoint(previous, tx)) = state.jobs.back_mut()
            && previous.id() == new.id()
        {
            new.prepend(previous)?;
            let _ = tx.send(Ok(CheckpointStatus::Coalesced));
            state.jobs.pop_back();
        }
        if state.jobs.len() >= 8 {
            return Err(SaveError::QueueFull);
        }
        state.jobs.push_back(job);
        self.wake.notify_one();
        Ok(())
    }

    fn close(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.closed = true;
            self.wake.notify_one();
        }
    }
}

pub struct Store {
    queue: Arc<Queue>,
    worker: Option<JoinHandle<()>>,
}

impl Store {
    pub fn new(dir: &Path) -> Result<Self, SaveError> {
        Self::with_media(dir, LocalMedia)
    }

    pub fn with_media(dir: &Path, media: impl ExportMedia) -> Result<Self, SaveError> {
        check_storage(dir)?;
        let queue = Arc::new(Queue::default());
        let writer = Writer {
            index: None,
            dir: std::path::absolute(dir)?,
            media: Box::new(media),
            checkpoint: None,
            reserved: HashMap::new(),
            last: None,
        };
        let shared = queue.clone();
        let worker = thread::Builder::new()
            .name("mwdiag-writer".into())
            .spawn(move || writer.run(shared))?;
        Ok(Self {
            queue,
            worker: Some(worker),
        })
    }

    pub fn submit(
        &self,
        snapshot: Arc<Report>,
    ) -> Result<Receiver<Result<SavedRevision, SaveError>>, SaveError> {
        let (tx, rx) = mpsc::channel();
        self.queue.push(Job::Save(snapshot, tx))?;
        Ok(rx)
    }

    pub fn submit_copy(
        &self,
        saved: SavedRevision,
    ) -> Result<Receiver<Result<SavedRevision, SaveError>>, SaveError> {
        let (tx, rx) = mpsc::channel();
        self.queue.push(Job::Copy(saved, tx))?;
        Ok(rx)
    }

    pub fn submit_checkpoint(
        &self,
        delta: CheckpointDelta,
    ) -> Result<Receiver<Result<CheckpointStatus, SaveError>>, SaveError> {
        let (tx, rx) = mpsc::channel();
        self.queue.push(Job::Checkpoint(Box::new(delta), tx))?;
        Ok(rx)
    }

    pub fn save(&self, snapshot: Arc<Report>) -> Result<SavedRevision, SaveError> {
        self.submit(snapshot)?
            .recv()
            .map_err(|_| SaveError::Closed)?
    }

    pub fn save_copy(&self, saved: &SavedRevision) -> Result<SavedRevision, SaveError> {
        self.submit_copy(saved.clone())?
            .recv()
            .map_err(|_| SaveError::Closed)?
    }

    /// Дождаться уже принятых операций и освобождения рабочей копии вне потока окна.
    pub fn finish(mut self) -> Result<(), SaveError> {
        self.queue.close();
        self.worker
            .take()
            .unwrap()
            .join()
            .map_err(|_| SaveError::Closed)
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.queue.close();
    }
}
