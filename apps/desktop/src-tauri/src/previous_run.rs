//! Отметка живёт от захвата папки данных до штатного завершения MyWork.
use crate::{CRASH_FILE, TITLE, startup};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

const FLAG: &str = "running.flag";
pub(super) const LABEL: &str = "previous-run";

#[derive(Debug)]
pub(super) struct Notice {
    folder: PathBuf,
    files: Vec<String>,
}

/// Список нужен до запуска журнала, иначе после полуночи в него попадёт новый день.
pub(super) fn start(data: &Path) -> Option<Notice> {
    let folder = data.join("logs");
    let flag = folder.join(FLAG);
    // У старой записи и отметки может совпасть время. В crash.txt только
    // дописываем, поэтому для обнаружения новой записи достаточно размера.
    let crash_size = folder
        .join(CRASH_FILE)
        .symlink_metadata()
        .ok()
        .filter(|m| m.is_file())
        .map_or(0, |m| m.len());
    let previous = flag
        .symlink_metadata()
        .ok()
        .filter(|m| m.is_file())
        .map(|m| {
            let size = fs::read_to_string(&flag)
                .ok()
                .and_then(|s| s.parse::<u64>().ok());
            (
                m.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                size.unwrap_or(0),
            )
        });
    if let Err(e) = fs::create_dir_all(&folder)
        .and_then(|()| crate::files::replace_synced(&flag, crash_size.to_string().as_bytes()))
    {
        tracing::warn!("не удалось поставить отметку запуска: {e}");
    }
    let (since, old_size) = previous?;
    let mut files = Vec::new();
    if crash_size > old_size {
        files.push(CRASH_FILE.to_owned());
    }
    files.extend(latest_log(&folder, since));
    Some(Notice { folder, files })
}

fn latest_log(folder: &Path, since: SystemTime) -> Option<String> {
    fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let day = name.strip_prefix("mywork.")?.strip_suffix(".log")?;
            if day.len() != 10 || day.parse::<chrono::NaiveDate>().is_err() {
                return None;
            }
            let file = entry.metadata().ok()?;
            (file.is_file() && file.modified().ok()? >= since).then_some(name)
        })
        .max()
}

pub(super) fn finish(data: &Path) {
    if let Err(e) = fs::remove_file(data.join("logs").join(FLAG))
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("не удалось убрать отметку запуска: {e}");
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Load,
    Open(PathBuf),
    Close,
    Unavailable,
}

impl Notice {
    pub(super) fn html(&self) -> String {
        let mut content = String::new();
        if self.files.is_empty() {
            content.push_str("<p>Журналы прошлого запуска не найдены.</p>");
        } else {
            let what = if self.files.len() == 1 {
                "этот файл"
            } else {
                "оба файла"
            };
            content.push_str(&format!(
                "<p>Если произошёл сбой, отправьте разработчику {what}.</p><ul>"
            ));
            // Сюда попадают только crash.txt и имя с календарной датой.
            for (index, name) in self.files.iter().enumerate() {
                content.push_str(&format!(r#"<li><a href="/file/{index}">{name}</a></li>"#));
            }
            content.push_str("</ul>");
        }
        include_str!("previous_run.html").replace("<!-- files -->", &content)
    }

    fn action(&self, path: &str) -> Action {
        match path {
            "/" => Action::Load,
            "/close" => Action::Close,
            "/folder" if self.folder.symlink_metadata().is_ok_and(|m| m.is_dir()) => {
                Action::Open(self.folder.clone())
            }
            _ => path
                .strip_prefix("/file/")
                .and_then(|index| index.parse::<usize>().ok())
                .and_then(|index| self.files.get(index))
                .map(|name| self.folder.join(name))
                .filter(|file| file.symlink_metadata().is_ok_and(|m| m.is_file()))
                .map_or(Action::Unavailable, Action::Open),
        }
    }

    pub(super) fn show(self, app: &AppHandle) -> tauri::Result<WebviewWindow> {
        let url = Url::parse(&format!("{}://localhost/", startup::SCHEME))
            .map_err(tauri::Error::InvalidUrl)?;
        app.manage(self);
        let handle = app.clone();
        WebviewWindowBuilder::new(app, LABEL, WebviewUrl::CustomProtocol(url))
            .title(TITLE)
            .inner_size(490., 294.)
            .min_inner_size(380., 260.)
            .center()
            .maximizable(false)
            .disable_drag_drop_handler()
            .on_navigation(move |url| {
                match handle.state::<Self>().action(url.path()) {
                    Action::Load => return true,
                    Action::Close => {
                        if let Some(window) = handle.get_webview_window(LABEL) {
                            let _ = window.close();
                        }
                    }
                    Action::Open(path) => {
                        let app = handle.clone();
                        tauri::async_runtime::spawn_blocking(move || {
                            if open::that_detached(path).is_err() {
                                unavailable(&app);
                            }
                        });
                    }
                    Action::Unavailable => unavailable(&handle),
                }
                false
            })
            .build()
    }
}

fn unavailable(app: &AppHandle) {
    app.dialog()
        .message("Не удалось открыть журнал или папку. Проверьте, доступны ли они.")
        .title(TITLE)
        .kind(MessageDialogKind::Warning)
        .show(|_| {});
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_the_latest_daily_log_and_the_original_crash_file() {
        let home = tempfile::tempdir().unwrap();
        let data = home.path();
        let logs = data.join("logs");
        assert!(start(data).is_none());
        for name in [
            "mywork.2026-12-19.log",
            "mywork.2026-12-20.log",
            "mywork.2026-12-32.log",
            "mywork.2026-12-21.log.old",
            "crash.txt",
        ] {
            fs::write(logs.join(name), "исходный файл").unwrap();
        }
        fs::create_dir(logs.join("mywork.2026-12-23.log")).unwrap();
        let next = start(data).unwrap();
        fs::write(logs.join("mywork.2026-12-22.log"), "новый запуск").unwrap();
        assert_eq!(next.files, ["crash.txt", "mywork.2026-12-20.log"]);
        assert_eq!(
            fs::read_to_string(logs.join("crash.txt")).unwrap(),
            "исходный файл"
        );
    }

    #[test]
    fn ignores_reports_from_older_runs() {
        let home = tempfile::tempdir().unwrap();
        let data = home.path();
        let logs = data.join("logs");
        fs::create_dir(&logs).unwrap();
        for name in [CRASH_FILE, "mywork.2026-12-19.log"] {
            fs::File::create(logs.join(name))
                .unwrap()
                .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(86_400))
                .unwrap();
        }
        assert!(start(data).is_none());
        assert!(start(data).unwrap().files.is_empty());
        fs::write(logs.join("mywork.2026-12-20.log"), "журнал").unwrap();
        assert_eq!(start(data).unwrap().files, ["mywork.2026-12-20.log"]);
    }

    #[test]
    fn crash_detection_uses_new_bytes_even_when_file_times_coincide() {
        let home = tempfile::tempdir().unwrap();
        let data = home.path();
        let logs = data.join("logs");
        fs::create_dir(&logs).unwrap();
        let crash = logs.join(CRASH_FILE);
        crate::append_crash(&crash, "старая запись\n").unwrap();
        assert!(start(data).is_none());
        let equal_times = || {
            let time = logs.join(FLAG).metadata().unwrap().modified().unwrap();
            fs::File::options()
                .write(true)
                .open(&crash)
                .unwrap()
                .set_modified(time)
                .unwrap();
        };
        equal_times();
        assert!(start(data).unwrap().files.is_empty());
        crate::append_crash(&crash, "новая запись\n").unwrap();
        equal_times();
        assert_eq!(start(data).unwrap().files, [CRASH_FILE]);
        assert_eq!(
            fs::read_to_string(crash).unwrap(),
            "старая запись\nновая запись\n"
        );
    }

    #[test]
    fn a_replaced_folder_is_not_an_openable_log_folder() {
        let home = tempfile::tempdir().unwrap();
        let data = home.path();
        start(data);
        let notice = start(data).unwrap();
        fs::rename(&notice.folder, data.join("old")).unwrap();
        fs::write(&notice.folder, "это уже не папка").unwrap();
        assert_eq!(notice.action("/folder"), Action::Unavailable);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_replacing_the_named_file_is_no_longer_the_crash_report() {
        let home = tempfile::tempdir().unwrap();
        let data = home.path();
        start(data);
        let file = data.join("logs").join(CRASH_FILE);
        fs::write(&file, "отчёт").unwrap();
        let notice = start(data).unwrap();
        let other = data.join("another.txt");
        fs::rename(&file, &other).unwrap();
        std::os::unix::fs::symlink(other, file).unwrap();
        assert_eq!(notice.action("/file/0"), Action::Unavailable);
    }

    #[test]
    fn resolves_only_files_from_the_previous_run_and_its_folder() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join(CRASH_FILE);
        fs::write(&file, "полный текст").unwrap();
        let notice = Notice {
            folder: home.path().to_owned(),
            files: vec![CRASH_FILE.to_owned()],
        };
        assert_eq!(notice.action("/file/0"), Action::Open(file.clone()));
        assert_eq!(
            notice.action("/folder"),
            Action::Open(home.path().to_owned())
        );
        assert_eq!(notice.action("/file/1"), Action::Unavailable);
        assert_eq!(notice.action("/file/other.log"), Action::Unavailable);
        fs::remove_file(file).unwrap();
        assert_eq!(notice.action("/file/0"), Action::Unavailable);
    }

    #[test]
    fn can_always_continue_startup_without_a_log_file() {
        let home = tempfile::tempdir().unwrap();
        let notice = Notice {
            folder: home.path().to_owned(),
            files: Vec::new(),
        };
        assert_eq!(notice.action("/"), Action::Load);
        assert_eq!(notice.action("/close"), Action::Close);
        assert_eq!(notice.action("/file/0"), Action::Unavailable);
        assert_eq!(
            notice.action("/folder"),
            Action::Open(home.path().to_owned())
        );
    }
}
