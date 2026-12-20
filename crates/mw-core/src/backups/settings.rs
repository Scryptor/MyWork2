//! Настройки копий: файл `backup-settings.json` в папке данных и проверка папки копий.

use std::io::Write;
use std::path::Path;

use mw_domain::validation::FieldError;
use tempfile::NamedTempFile;

use super::{BackupSettings, KEEP_MAX, SETTINGS_FILE};

#[derive(Debug, thiserror::Error)]
pub(super) enum SettingsProblem {
    #[error("не удалось открыть файл настроек копий: {0}")]
    Unreadable(std::io::Error),
    #[error("повреждены настройки копий: {0}")]
    Damaged(serde_json::Error),
}

pub(super) fn read_checked(data_dir: &Path) -> Result<BackupSettings, SettingsProblem> {
    let path = data_dir.join(SETTINGS_FILE);
    let result = match std::fs::read(&path) {
        Ok(bytes) => {
            serde_json::from_slice::<BackupSettings>(&bytes).map_err(SettingsProblem::Damaged)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BackupSettings::default()),
        Err(e) => Err(SettingsProblem::Unreadable(e)),
    };
    result
        .map(|mut settings| {
            settings.keep = settings.keep.clamp(1, KEEP_MAX);
            settings
        })
        .inspect_err(|error| {
            tracing::warn!(path = %path.display(), %error, "Настройки копий не прочитаны");
        })
}

/// Для показа используем умолчания. При изменении и очистке копий нужна проверка ошибки.
pub(super) fn read(data_dir: &Path) -> BackupSettings {
    read_checked(data_dir).unwrap_or_default()
}

/// Повреждённый JSON разрешаем исправить даже при сохранении умолчаний.
/// Недоступный файл может содержать действующие настройки, не заменяем его.
pub(super) fn for_edit(data_dir: &Path) -> Result<(BackupSettings, bool), crate::CoreError> {
    match read_checked(data_dir) {
        Ok(old) => Ok((old, false)),
        Err(SettingsProblem::Damaged(_)) => Ok((BackupSettings::default(), true)),
        Err(e @ SettingsProblem::Unreadable(_)) => Err(crate::CoreError::Internal(e.to_string())),
    }
}

/// Пишет настройки во временный файл рядом и переименовывает его.
pub(crate) fn write(data_dir: &Path, settings: &BackupSettings) -> std::io::Result<()> {
    let mut tmp = NamedTempFile::new_in(data_dir)?;
    let bytes = serde_json::to_vec_pretty(settings).map_err(std::io::Error::other)?;
    tmp.write_all(&bytes)?;
    tmp.as_file().sync_all()?;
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
