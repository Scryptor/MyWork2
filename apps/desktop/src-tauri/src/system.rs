//! Команды программы для компьютера: перезапуск и открытие папки в файловом менеджере.
//!
//! Ошибки — строки по-русски: интерфейс показывает их в уведомлении как есть.

use crate::network::Network;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, State};

/// Перезапускает программу после просьбы о восстановлении из копии. Именно `request_restart`: перезапуск идёт через
/// `RunEvent::Exit`, и `shut_down` штатно останавливает сервер и отпускает замок папки данных до запуска новой
/// копии (`restart` на главном потоке события выхода пропускает).
#[tauri::command]
pub fn restart_app(app: AppHandle) {
    crate::geometry::flush(&app);
    app.request_restart();
}

/// Путь из окна нужен для проверки, что сотрудник всё ещё видит актуальные настройки.
#[tauri::command]
pub(crate) async fn open_folder(
    net: State<'_, Arc<Network>>,
    token: String,
    path: String,
) -> Result<(), String> {
    let active = net.backup_folder(&token).await?;
    let folder = backup_folder(&path, &active)?;
    // Finder выделяет объект, не запуская его даже для пакета с нестандартным расширением.
    #[cfg(target_os = "macos")]
    let result = tokio::process::Command::new("/usr/bin/open")
        .arg("-R")
        .arg(folder)
        .status()
        .await
        .and_then(|status| {
            if status.success() {
                Ok(())
            } else {
                Err(std::io::Error::other(status.to_string()))
            }
        });
    #[cfg(not(target_os = "macos"))]
    let result = open::that_detached(folder);
    result.map_err(|e| format!("Не удалось открыть папку: {e}"))
}

fn backup_folder(path: &str, active: &Path) -> Result<PathBuf, String> {
    if active.to_str() != Some(path) {
        return Err("Папка резервных копий изменилась. Обновите список копий".into());
    }
    existing_folder(path)
}

/// Путь получен от ядра, а не из окна. Повторно проверяем, что открываем
/// каталог. Текст системной ошибки с путём к данным в окно не передаём.
pub(crate) fn work_folder_path(path: &Path) -> Result<PathBuf, String> {
    let message = "Выберите обычную папку заказа без ссылок и пакетов приложений";
    if !std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()) {
        return Err(message.into());
    }
    existing_folder(path.to_str().ok_or(message)?).map_err(|_| message.into())
}

/// Пустая подпапка означает саму папку заказа. Абсолютный путь в окне не нужен.
#[tauri::command]
pub(crate) async fn open_work_folder(
    net: State<'_, Arc<Network>>,
    token: String,
    id: i64,
    subfolder: String,
) -> Result<bool, String> {
    let Some(mut folder) = net.work_folder(&token, id, &subfolder).await? else {
        return Ok(false);
    };
    // Завершающий разделитель оставляет путь каталогом даже при подмене файла.
    folder.push("");
    #[cfg(target_os = "macos")]
    {
        let opened = tokio::process::Command::new("/usr/bin/open")
            .args(["-a", "/System/Library/CoreServices/Finder.app"])
            .arg(folder)
            .status()
            .await
            .is_ok_and(|status| status.success());
        if !opened {
            return Err("Не удалось открыть папку заказа в Finder".into());
        }
    }
    #[cfg(not(target_os = "macos"))]
    open::that_detached(folder).map_err(|_| "Не удалось открыть папку заказа")?;
    Ok(true)
}

/// Путь как передан, если это полный путь к существующей папке, иначе «Папки нет: <путь>». Без
/// `canonicalize`: на Windows он даёт `\\?\C:\…`, а такой путь Проводник не открывает.
pub(crate) fn existing_folder(path: &str) -> Result<PathBuf, String> {
    let folder = std::path::Path::new(path);
    if !folder.is_absolute() || !folder.is_dir() {
        return Err(format!("Папки нет: {path}"));
    }
    #[cfg(target_os = "macos")]
    {
        let resolved = folder
            .canonicalize()
            .map_err(|_| format!("Папки нет: {path}"))?;
        if [folder, &resolved].iter().any(|dir| {
            dir.ancestors().any(|part| {
                part.extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| {
                        ["app", "bundle", "pkg", "workflow"]
                            .iter()
                            .any(|suffix| ext.eq_ignore_ascii_case(suffix))
                    })
            })
        }) {
            return Err("Выберите обычную папку вне пакета приложения".into());
        }
    }
    Ok(folder.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_folder_rejects_files_and_links_without_sending_the_path_to_webview() {
        let data = tempfile::tempdir().unwrap();
        let file = data.path().join("test.bin");
        std::fs::write(&file, b"file").unwrap();
        assert!(work_folder_path(data.path()).is_ok());
        let message = work_folder_path(&file).unwrap_err();
        assert!(!message.contains(data.path().to_str().unwrap()));
        assert!(work_folder_path(Path::new(".")).is_err());
        #[cfg(unix)]
        {
            let link = data.path().join("link");
            std::os::unix::fs::symlink(data.path(), &link).unwrap();
            assert!(work_folder_path(&link).is_err());
        }
    }

    #[test]
    fn only_the_current_backup_folder_is_allowed() {
        let current = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let path = current.path().to_str().unwrap();
        assert_eq!(backup_folder(path, current.path()).unwrap(), current.path());
        assert!(backup_folder(path, other.path()).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_packages_and_their_aliases_are_not_folders_to_open() {
        let root = tempfile::tempdir().unwrap();
        for suffix in ["ApP", "bundle", "pkg", "workflow"] {
            let package = root.path().join(format!("Test.{suffix}"));
            std::fs::create_dir(&package).unwrap();
            assert!(existing_folder(package.to_str().unwrap()).is_err());
            let alias = root.path().join(suffix);
            std::os::unix::fs::symlink(&package, &alias).unwrap();
            assert!(existing_folder(alias.to_str().unwrap()).is_err());
        }
    }

    #[test]
    fn existing_folder_accepts_only_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        // Путь открывается как передан: канонический путь Windows (`\\?\C:\…`) Проводник не принимает.
        let ok = existing_folder(dir.path().to_str().unwrap()).unwrap();
        assert_eq!(ok, dir.path());
        let inner = dir.path().join("inner");
        std::fs::create_dir(&inner).unwrap();
        let dotted = dir.path().join("inner").join("..").join("inner");
        assert_eq!(existing_folder(dotted.to_str().unwrap()).unwrap(), dotted);

        let file = dir.path().join("a.txt");
        std::fs::write(&file, b"x").unwrap();
        let path = file.to_str().unwrap();
        let err = existing_folder(path).unwrap_err();
        assert_eq!(err, format!("Папки нет: {path}"));

        assert!(
            existing_folder("relative/dir")
                .unwrap_err()
                .starts_with("Папки нет")
        );
        let missing = dir.path().join("missing");
        assert!(
            existing_folder(missing.to_str().unwrap())
                .unwrap_err()
                .starts_with("Папки нет")
        );
    }
}
