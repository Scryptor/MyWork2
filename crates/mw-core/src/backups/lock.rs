//! Один процесс копирует данные или заменяет их при импорте.
//! Основной замок программы не нужен: команда backup работает рядом с ней.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::{Mutex, OwnedMutexGuard};

use super::BUSY;
use crate::CoreError;

/// Держим оба замка до публикации копии или окончания переноса файлов импорта.
#[derive(Debug)]
pub struct BackupGuard {
    _local: OwnedMutexGuard<()>,
    _file: Option<File>,
}

impl BackupGuard {
    pub(super) fn acquire(mutex: Arc<Mutex<()>>, dir: Option<&Path>) -> Result<Self, CoreError> {
        let local = mutex.try_lock_owned().map_err(|_| busy())?;
        let file = dir.map(lock_file).transpose()?;
        Ok(Self {
            _local: local,
            _file: file,
        })
    }
}

fn busy() -> CoreError {
    CoreError::InUse(BUSY.to_owned())
}

fn lock_file(dir: &Path) -> Result<File, CoreError> {
    let path = dir.join("backup.lock");
    let io = |error| {
        CoreError::Internal(format!(
            "Не удалось занять файл {}: {error}",
            path.display()
        ))
    };
    std::fs::create_dir_all(dir).map_err(io)?;
    // Файл мог создать администратор. Для блокировки достаточно чтения.
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .or_else(|write_error| File::open(&path).map_err(|_| write_error))
        .map_err(io)?;
    if !file.metadata().map_err(io)?.is_file() {
        return Err(CoreError::Internal(format!(
            "Вместо файла {} обнаружен каталог или специальный файл",
            path.display()
        )));
    }
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(busy()),
        Err(TryLockError::Error(error)) => Err(io(error)),
    }
}
