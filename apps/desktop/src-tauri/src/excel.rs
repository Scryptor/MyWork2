//! Открытие только что сохранённой выгрузки. Окно не задаёт путь к файлу.
use crate::locked;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::{Url, ipc::Channel};

const LIMIT: usize = 8;
const MISSING: &str = "Файл недоступен. Проверьте, не перемещён ли он.";
const NO_VIEWER: &str = "Не удалось открыть таблицу. Проверьте приложение для файлов XLSX.";

/// Для каждого экспорта интерфейс создаёт собственный адрес blob. Даже если окно
/// перезагрузили или скачивание отменилось без ответа, число записей ограничено.
#[derive(Default)]
pub(super) struct ExcelExports {
    waiting: VecDeque<(Url, Channel<String>)>,
    saved: VecDeque<(Url, PathBuf)>,
}

impl ExcelExports {
    fn watch(&mut self, url: Url, saved: Channel<String>) -> Result<(), String> {
        if url.scheme() != "blob"
            || self.waiting.iter().any(|(id, _)| id == &url)
            || self.saved.iter().any(|(id, _)| id == &url)
        {
            return Err("Не удалось определить выгрузку Excel.".into());
        }
        if self.waiting.len() == LIMIT {
            self.waiting.pop_front();
        }
        self.waiting.push_back((url, saved));
        Ok(())
    }

    /// Вызывается только для загрузок, принятых обработчиком своего окна.
    pub(super) fn finish(&mut self, url: &Url, path: Option<&Path>) -> Option<Channel<String>> {
        let index = self.waiting.iter().position(|(id, _)| id == url)?;
        let (id, saved) = self.waiting.remove(index)?;
        let path = path.filter(|p| {
            p.is_absolute()
                && p.extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("xlsx"))
        })?;
        if self.saved.len() == LIMIT {
            self.saved.pop_front();
        }
        self.saved.push_back((id, path.to_owned()));
        Some(saved)
    }

    fn take(&mut self, url: &Url) -> Option<PathBuf> {
        let index = self.saved.iter().position(|(id, _)| id == url)?;
        self.saved.remove(index).map(|(_, path)| path)
    }
}

fn openable(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|info| info.is_file())
}

#[tauri::command]
pub(super) fn watch_excel_export(
    exports: tauri::State<'_, Mutex<ExcelExports>>,
    url: Url,
    saved: Channel<String>,
) -> Result<(), String> {
    locked(&exports).watch(url, saved)
}

#[tauri::command]
pub(super) async fn open_excel_export(
    exports: tauri::State<'_, Mutex<ExcelExports>>,
    url: Url,
) -> Result<(), String> {
    let path = locked(&exports).take(&url).ok_or(MISSING)?;
    tokio::task::spawn_blocking(move || {
        if !openable(&path) {
            return Err(MISSING.to_owned());
        }
        open::that_detached(path).map_err(|_| NO_VIEWER.to_owned())
    })
    .await
    .map_err(|_| NO_VIEWER)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn blob(id: &str) -> Url {
        Url::parse(&format!("blob:http://127.0.0.1:51312/{id}")).unwrap()
    }

    fn listen(exports: &mut ExcelExports, url: &Url) {
        exports
            .watch(url.clone(), Channel::new(|_| Ok(())))
            .unwrap();
    }

    #[test]
    fn only_a_completed_export_opens_once_and_uses_its_final_name() {
        let home = tempfile::tempdir().unwrap();
        let other = home.path().join("Касса.xlsx");
        let path = home.path().join("Касса (2).XLSX");
        fs::write(&path, b"table").unwrap();
        fs::write(&other, b"other table").unwrap();
        let mut exports = ExcelExports::default();
        let first = blob("first");
        let second = blob("second");
        listen(&mut exports, &first);
        listen(&mut exports, &second);
        assert!(exports.take(&first).is_none());
        assert!(exports.finish(&blob("unknown"), Some(&path)).is_none());
        assert!(exports.finish(&second, Some(&path)).is_some());
        assert!(exports.finish(&first, Some(&other)).is_some());
        assert_eq!(exports.take(&first), Some(other));
        assert_eq!(exports.take(&second), Some(path));
        assert_eq!(exports.take(&second), None);
    }

    #[test]
    fn failed_downloads_and_unrelated_paths_cannot_be_opened() {
        let mut exports = ExcelExports::default();
        let url = blob("file");
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("Касса.xlsx");
        fs::write(&path, b"table").unwrap();
        listen(&mut exports, &url);
        assert!(exports.finish(&url, None).is_none());
        assert!(exports.finish(&url, Some(&path)).is_none());
        assert!(exports.take(&url).is_none());
        let wrong = home.path().join("Касса.xlsx.exe");
        fs::write(&wrong, b"not a table").unwrap();
        for bad in [wrong, PathBuf::from("relative.xlsx")] {
            listen(&mut exports, &url);
            assert!(exports.finish(&url, Some(&bad)).is_none());
            assert!(exports.take(&url).is_none());
        }
        listen(&mut exports, &url);
        assert!(exports.finish(&url, Some(&path)).is_some());
        fs::remove_file(&path).unwrap();
        assert!(!openable(&exports.take(&url).unwrap()));
        assert!(
            exports
                .watch(
                    Url::parse("file:///tmp/file.xlsx").unwrap(),
                    Channel::new(|_| Ok(()))
                )
                .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn replaced_link_is_not_a_saved_spreadsheet() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("Касса.xlsx");
        let other = home.path().join("Другое.xlsx");
        fs::write(&other, b"other").unwrap();
        std::os::unix::fs::symlink(other, &path).unwrap();
        assert!(!openable(&path));
    }
}
