//! У каждой редакции одна неизменяемая запись рядом с уже проверенным
//! экспортом. Для повтора мастер указывает сам файл. Путь из содержимого
//! очереди никогда не открывается, даже если его контрольная сумма верна.
mod reference;
use super::{Destination, Workshop};
use crate::{
    Order, Stage, Uuid,
    report::{SaveError, SavedRevision, store},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};
use thiserror::Error;

const MAX_RECORD: u64 = 8192;

#[derive(Debug, Error)]
pub enum QueueError {
    #[error("Выберите локальный файл .mwdiag и папку без ссылок")]
    UnsafePath,
    #[error("Сохранённый файл не найден")]
    MissingFile,
    #[error("Файл изменён или повреждён. Проверьте исходную редакцию")]
    ChangedFile,
    #[error("У этой редакции нет записи в очереди")]
    NotQueued,
    #[error("Запись очереди повреждена или относится к другой копии")]
    InvalidRecord,
    #[error("Сверьте заказ. Запись относится к другому номеру или штрихкоду")]
    OrderConflict,
    #[error("У этой редакции уже выбрана другая мастерская")]
    DestinationConflict,
    #[error("Проверьте мастерскую и заказ")]
    InvalidDestination,
    #[error("Не удалось подтвердить запись очереди. Проверьте носитель")]
    Uncertain,
    #[error(transparent)]
    Media(#[from] SaveError),
}

impl From<std::io::Error> for QueueError {
    fn from(error: std::io::Error) -> Self {
        Self::Media(error.into())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingSend {
    pub snapshot: SavedRevision,
    pub target: Destination,
    pub stage: Stage,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    file: String,
    report_id: Uuid,
    revision: u32,
    sha256: String,
    workshop: Workshop,
    target_order: Order,
    stage: Stage,
    state: String,
    #[serde(deserialize_with = "Option::deserialize")]
    receipt: Option<()>,
    record_sha256: String,
}

fn filename(snapshot: &SavedRevision) -> Result<&str, QueueError> {
    let path = &snapshot.path;
    let name = path
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or(QueueError::UnsafePath)?;
    if !path.is_absolute()
        || !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("mwdiag"))
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
        || name.len() > 1024
    {
        return Err(QueueError::UnsafePath);
    }
    Ok(name)
}

pub fn record_path(snapshot: &SavedRevision) -> Result<PathBuf, QueueError> {
    filename(snapshot)?;
    Ok(snapshot.path.with_file_name(format!(
        ".mwdiag-{}-r{}.pending.json",
        snapshot.key.report_id, snapshot.key.revision
    )))
}

fn validated_directory(path: &Path) -> Result<Vec<File>, QueueError> {
    let dir = path.parent().ok_or(QueueError::UnsafePath)?;
    #[cfg(windows)]
    {
        use crate::win::elevation::{directory_chain, local_volume};
        local_volume(dir).ok_or(QueueError::UnsafePath)?;
        directory_chain(dir).ok_or(QueueError::UnsafePath)
    }
    #[cfg(not(windows))]
    {
        for parent in dir.ancestors() {
            if !fs::symlink_metadata(parent)?.is_dir() {
                return Err(QueueError::UnsafePath);
            }
        }
        Ok(vec![])
    }
}

fn local_file(path: &Path) -> Result<File, QueueError> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() {
        return Err(QueueError::UnsafePath);
    }
    #[cfg(windows)]
    {
        crate::win::elevation::locked_file(path).ok_or(QueueError::UnsafePath)
    }
    #[cfg(not(windows))]
    {
        let file = File::open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if file.metadata()?.nlink() != 1 {
                return Err(QueueError::UnsafePath);
            }
        }
        Ok(file)
    }
}

fn missing(error: &QueueError) -> bool {
    matches!(error, QueueError::Media(SaveError::Io(e)) if e.kind()==ErrorKind::NotFound)
}

fn valid_target(order: Option<&Order>, target: &Destination) -> Result<(), QueueError> {
    if !target.workshop.valid() || !super::intent::valid_order(&target.target_order) {
        return Err(QueueError::InvalidDestination);
    }
    if order.is_some_and(|value| *value != target.target_order) {
        return Err(QueueError::OrderConflict);
    }
    Ok(())
}

impl Record {
    fn encode(&self) -> Result<Vec<u8>, QueueError> {
        serde_json::to_vec(self).map_err(|_| QueueError::InvalidRecord)
    }

    fn from_item(item: &PendingSend) -> Result<Vec<u8>, QueueError> {
        let s = &item.snapshot;
        let mut record = Self {
            file: filename(s)?.into(),
            report_id: s.key.report_id,
            revision: s.key.revision,
            sha256: hex(&s.sha256),
            target_order: item.target.target_order.clone(),
            workshop: item.target.workshop.clone(),
            stage: item.stage,
            state: "pending".into(),
            receipt: None,
            record_sha256: String::new(),
        };
        // От случайной порчи реквизитов. Авторство файла эта сумма не доказывает.
        record.record_sha256 = hex(&Sha256::digest(record.encode()?));
        record.encode()
    }

    fn read(path: &Path, snapshot: &SavedRevision) -> Result<Self, QueueError> {
        let file = local_file(path).map_err(|e| {
            if missing(&e) {
                QueueError::NotQueued
            } else {
                e
            }
        })?;
        let mut bytes = Vec::new();
        file.take(MAX_RECORD + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_RECORD {
            return Err(QueueError::InvalidRecord);
        }
        let mut record: Self =
            serde_json::from_slice(&bytes).map_err(|_| QueueError::InvalidRecord)?;
        let seal = std::mem::take(&mut record.record_sha256);
        if record.report_id != snapshot.key.report_id
            || record.revision != snapshot.key.revision
            || record.file != filename(snapshot)?
            || record.sha256 != hex(&snapshot.sha256)
            || record.state != "pending"
            || record.receipt.is_some()
            || seal != hex(&Sha256::digest(record.encode()?))
        {
            return Err(QueueError::InvalidRecord);
        }
        Ok(record)
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            use std::fmt::Write;
            write!(s, "{b:02x}").unwrap();
            s
        })
}

fn check_file(
    snapshot: &SavedRevision,
) -> Result<(File, Stage, Option<Order>, Vec<u8>), QueueError> {
    let file = local_file(&snapshot.path).map_err(|e| {
        if missing(&e) {
            QueueError::MissingFile
        } else {
            e
        }
    })?;
    let (report, bytes) = snapshot.checked().map_err(|e| match e {
        SaveError::Conflict | SaveError::Damaged | SaveError::Report(_) => QueueError::ChangedFile,
        _ => QueueError::Media(e),
    })?;
    Ok((file, report.stage, report.order, bytes))
}

impl PendingSend {
    fn read(snapshot: SavedRevision) -> Result<(Self, Vec<u8>), QueueError> {
        let path = record_path(&snapshot)?;
        let _dir = validated_directory(&path)?;
        let (_file, stage, order, bytes) = check_file(&snapshot)?;
        let record = Record::read(&path, &snapshot)?;
        if record.stage != stage {
            return Err(QueueError::InvalidRecord);
        }
        let target = Destination {
            workshop: record.workshop,
            target_order: record.target_order,
        };
        valid_target(order.as_ref(), &target)?;
        Ok((
            Self {
                snapshot,
                target,
                stage,
            },
            bytes,
        ))
    }

    /// Проверка по выбранному файлу, в том числе после перезапуска.
    pub fn open(snapshot: SavedRevision) -> Result<Self, QueueError> {
        Self::read(snapshot).map(|(item, _)| item)
    }

    /// Повтор проверяет оба файла заново и возвращает уже сверенные байты.
    pub fn read_verified(&self) -> Result<Vec<u8>, QueueError> {
        let (stored, bytes) = Self::read(self.snapshot.clone())?;
        stored.matches(self)?;
        Ok(bytes)
    }

    fn matches(&self, desired: &Self) -> Result<(), QueueError> {
        if self.target.target_order != desired.target.target_order {
            return Err(QueueError::OrderConflict);
        }
        if self.target.workshop.address != desired.target.workshop.address {
            return Err(QueueError::DestinationConflict);
        }
        if self.stage != desired.stage || self.snapshot != desired.snapshot {
            return Err(QueueError::InvalidRecord);
        }
        Ok(())
    }
}

/// Сохранение самого архива уже успешно завершено. Здесь публикуется только
/// запись очереди, даже если другая попытка опередила нас после проверки.
pub fn prepare(snapshot: SavedRevision, target: Destination) -> Result<PendingSend, QueueError> {
    let path = record_path(&snapshot)?;
    let _dir = validated_directory(&path)?;
    let (_file, stage, order, _) = check_file(&snapshot)?;
    valid_target(order.as_ref(), &target)?;
    let desired = PendingSend {
        snapshot,
        target,
        stage,
    };
    let bytes = Record::from_item(&desired)?;
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => {
            let temp = store::stage(path.parent().unwrap(), &bytes)?;
            if let Err(e) = temp.persist_noclobber(&path)
                && e.error.kind() != ErrorKind::AlreadyExists
            {
                return Err(QueueError::Uncertain);
            }
        }
        Err(e) => return Err(e.into()),
        Ok(_) => (),
    }
    let stored = PendingSend::open(desired.snapshot.clone())?;
    stored.matches(&desired)?;
    Ok(stored)
}
