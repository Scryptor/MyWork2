//! Настройки копий: файл `backup-settings.json` в папке данных и проверка папки копий.

use std::io::Write;
use std::path::Path;

use mw_domain::validation::FieldError;
use tempfile::NamedTempFile;

use super::{BackupSettings, KEEP_MAX, SETTINGS_FILE};

/// Читает настройки; нет файла или он испорчен — умолчания.
pub(crate) fn read(data_dir: &Path) -> BackupSettings {
    let mut settings: BackupSettings = std::fs::read(data_dir.join(SETTINGS_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    settings.keep = settings.keep.clamp(1, KEEP_MAX);
    settings
}

/// Пишет настройки во временный файл рядом и переименовывает его.
pub(crate) fn write(data_dir: &Path, settings: &BackupSettings) -> std::io::Result<()> {
    let mut tmp = NamedTempFile::new_in(data_dir)?;
    let bytes = serde_json::to_vec_pretty(settings).map_err(std::io::Error::other)?;
    tmp.write_all(&bytes)?;
    tmp.persist(data_dir.join(SETTINGS_FILE))?;
    Ok(())
}

/// Папка копий: полный путь к существующей папке вне папки данных, в которую можно писать.
pub(crate) fn check_folder(data_dir: &Path, folder: &str) -> Result<(), FieldError> {
    let path = Path::new(folder);
    if !path.is_absolute() {
        return Err(FieldError::new("folder", "folder_relative"));
    }
    if !path.is_dir() {
        return Err(FieldError::new("folder", "folder_missing"));
    }
    let inside = match (std::fs::canonicalize(path), std::fs::canonicalize(data_dir)) {
        (Ok(folder), Ok(data)) => folder.starts_with(data),
        _ => path.starts_with(data_dir),
    };
    if inside {
        return Err(FieldError::new("folder", "folder_inside_data"));
    }
    NamedTempFile::new_in(path)
        .and_then(NamedTempFile::close)
        .map_err(|_| FieldError::new("folder", "folder_read_only"))
}
