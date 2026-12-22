//! Подготовка базы не должна останавливать обработку событий окна.
use super::{Desktop, TITLE, launch, locked, previous_run, recovery, support, vps};
use mw_server::lock::{self, DataDirLock, LockError};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_dialog::{DialogExt, MessageDialogBuilder, MessageDialogKind};

pub(super) const LABEL: &str = "startup";
pub(super) const SCHEME: &str = "mw-startup";
const DELAY: Duration = Duration::from_millis(1500);

pub(super) fn page(
    context: tauri::UriSchemeContext<'_, tauri::Wry>,
) -> tauri::http::Response<Vec<u8>> {
    let html = if context.webview_label() == previous_run::LABEL {
        context
            .app_handle()
            .state::<previous_run::Notice>()
            .html()
            .into_bytes()
    } else {
        include_bytes!("startup.html").to_vec()
    };
    let mut response = tauri::http::Response::new(html);
    response.headers_mut().insert(
        tauri::http::header::CONTENT_TYPE,
        tauri::http::HeaderValue::from_static("text/html; charset=utf-8"),
    );
    response
}

pub(super) fn show(app: &AppHandle) {
    if !app.state::<Desktop>().preparing.load(Ordering::Acquire) {
        return;
    }
    let url = match tauri::Url::parse(&format!("{SCHEME}://localhost/")) {
        Ok(url) => url,
        Err(e) => {
            tracing::warn!("не удалось задать адрес окна запуска: {e}");
            return;
        }
    };
    if let Err(e) = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::CustomProtocol(url))
        .title(TITLE)
        .inner_size(420., 180.)
        .center()
        .resizable(false)
        .minimizable(false)
        .maximizable(false)
        .closable(false)
        .disable_drag_drop_handler()
        .build()
    {
        tracing::warn!("не удалось открыть окно запуска: {e}");
    }
}

pub(super) async fn drive<T>(
    work: impl Future<Output = T>,
    delay: Duration,
    slow: impl FnOnce(),
) -> T {
    tokio::pin!(work);
    tokio::select! {
        biased;
        value=&mut work=>value,
        _=tokio::time::sleep(delay)=>{
            slow();
            work.await
        },
    }
}

#[derive(Debug)]
pub(super) struct Directory {
    path: PathBuf,
    _lock: DataDirLock,
    notice: Option<previous_run::Notice>,
}

#[derive(Debug)]
pub(super) enum Failure {
    Busy(PathBuf),
    Failed(String, Option<PathBuf>),
    Return { code: String, log_dir: PathBuf },
    Restore { data: PathBuf, problem: String },
}

impl Directory {
    pub(super) fn acquire(path: Result<PathBuf, String>) -> Result<Self, Failure> {
        let path = path.map_err(|e| Failure::Failed(e, None))?;
        let lock = lock::acquire(&path).map_err(|e| match e {
            LockError::Busy { dir, .. } => Failure::Busy(dir),
            error => Failure::Failed(error.to_string(), None),
        })?;
        let notice = previous_run::start(&path);
        Ok(Self {
            path,
            _lock: lock,
            notice,
        })
    }

    /// Только штатный выход. При падении системы или программы отметка остаётся.
    pub(super) fn finish(self) {
        previous_run::finish(&self.path);
    }

    /// Штатный выход возможен уже в окне предупреждения, до открытия базы.
    pub(super) fn hold(mut self, desktop: &Desktop) -> Option<previous_run::Notice> {
        let notice = self.notice.take();
        *locked(&desktop.directory) = Some(self);
        notice
    }

    pub(super) fn previous(&self) -> bool {
        self.path.join(launch::LOCAL_FILE).is_file()
    }

    /// После подтверждённого возврата сначала захватываем новую папку,
    /// только затем освобождаем старую. Базу пока не открываем.
    pub(super) async fn recover(&mut self) -> Result<(), Failure> {
        loop {
            let next = vps::recover(&self.path)
                .await
                .and_then(|_| vps::resolve(&self.path))
                .map_err(|code| Failure::Return {
                    code,
                    log_dir: self.path.join("logs"),
                })?;
            if next == self.path {
                return Ok(());
            }
            let next = Self::acquire(Ok(next))?;
            std::mem::replace(self, next).finish();
        }
    }
}

impl Failure {
    pub(super) fn show(self, app: &AppHandle) {
        match self {
            Self::Busy(dir) => {
                tracing::warn!("папка данных {} занята другой копией", dir.display());
                let handle = app.clone();
                message(
                    app,
                    format!(
                        "Программа уже запущена с папкой данных {}.\nПереключитесь на её окно.",
                        dir.display()
                    ),
                )
                .title(TITLE)
                .kind(MessageDialogKind::Info)
                .show(move |_| handle.exit(0));
            }
            Self::Failed(message, dir) => super::startup_failed(app, &message, dir.as_deref()),
            Self::Return { code, log_dir } => {
                tracing::error!("Не удалось завершить возврат базы с VPS · {code}");
                super::startup_failed(app, super::return_failure(&code), Some(&log_dir));
            }
            Self::Restore { data, problem } => {
                let logs = data.join("logs");
                recovery::offer(app.clone(), data, problem, logs);
            }
        }
    }
}

/// Не теряем родительское окно до ответа на системный диалог.
pub(super) fn message(app: &AppHandle, text: String) -> MessageDialogBuilder<tauri::Wry> {
    let dialog = app.dialog().message(text);
    match app.get_webview_window(LABEL) {
        Some(window) => dialog.parent(&window),
        None => dialog,
    }
}

struct MainWindow {
    data: PathBuf,
    url: String,
    profile: Option<[u8; 16]>,
}

async fn prepare(app: AppHandle, mut directory: Directory) -> Result<MainWindow, Failure> {
    let result = directory.recover().await;
    let data = directory.path.clone();
    let log_dir = data.join("logs");
    let desktop = app.state::<Desktop>();
    *locked(&desktop.directory) = Some(directory);
    // Даже неудавшийся возврат с VPS должен назвать журнал в своей папке.
    *locked(&desktop.log) = super::logging(Some(&log_dir));
    result?;
    tracing::info!("папка данных {}", data.display());
    super::order_file::clear_previews(&data);
    let ui = app
        .path()
        .resource_dir()
        .map_err(|e| Failure::Failed(e.to_string(), Some(log_dir.clone())))?
        .join("ui");
    let running = launch::start(&data, &ui).await.map_err(|error| {
        support::app(true, format!("Ошибка запуска MyWork · {error}"));
        if recovery::can_offer(&data, &error) {
            Failure::Restore {
                data: data.clone(),
                problem: error.to_string(),
            }
        } else {
            Failure::Failed(error.to_string(), Some(log_dir))
        }
    })?;
    support::started(&running.network, &running.url).await;
    let window = MainWindow {
        data,
        url: running.url.clone(),
        profile: running.profile,
    };
    let network = running.network.clone();
    *locked(&desktop.running) = Some(running);
    app.manage(network);
    Ok(window)
}

fn finish(app: &AppHandle, result: Result<MainWindow, Failure>) {
    let opened = result.and_then(|window| {
        super::open(app, &window.data, &window.url, window.profile).map_err(|error| {
            support::app(true, format!("Ошибка запуска MyWork · {error}"));
            Failure::Failed(error.to_string(), Some(window.data.join("logs")))
        })
    });
    if let Err(failure) = opened {
        // Пока диалог не вызовет exit с явным кодом, закрытие последнего окна
        // не должно завершить программу раньше выбора копии.
        failure.show(app);
        return;
    }
    app.state::<Desktop>()
        .preparing
        .store(false, Ordering::Release);
    dismiss(app);
}

pub(super) fn dismiss(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL)
        && let Err(e) = window.destroy()
    {
        tracing::warn!("не удалось закрыть окно запуска: {e}");
    }
}

pub(super) fn begin(app: &AppHandle, notice: Option<previous_run::Notice>) {
    if let Some(notice) = notice {
        match notice.show(app) {
            Ok(window) => {
                // Кнопка и системный крестик закрывают одно и то же окно. До этого
                // момента можно забрать файлы даже при повторном сбое открытия базы.
                let handle = app.clone();
                window.on_window_event(move |event| {
                    if matches!(event, tauri::WindowEvent::Destroyed) {
                        start(&handle);
                    }
                });
                return;
            }
            Err(error) => tracing::warn!("не удалось показать журналы прошлого запуска: {error}"),
        }
    }
    start(app);
}

fn start(app: &AppHandle) {
    let desktop = app.state::<Desktop>();
    let Some(directory) = locked(&desktop.directory).take() else {
        return;
    };
    let handle = app.clone();
    let task = tauri::async_runtime::spawn(async move {
        // Отдельная задача оставляет таймеру ход даже при синхронном чтении файлов.
        let work = tauri::async_runtime::spawn(prepare(handle.clone(), directory));
        let result = drive(work, DELAY, || {
            let app = handle.clone();
            if let Err(e) = handle.run_on_main_thread(move || show(&app)) {
                tracing::warn!("не удалось показать ход запуска: {e}");
            }
        })
        .await
        .unwrap_or_else(|e| {
            Err(Failure::Failed(
                format!("подготовка базы прервана: {e}"),
                None,
            ))
        });
        // Только передаём работу в очередь. Главный поток при выходе сам ждёт эту задачу.
        let app = handle.clone();
        if let Err(e) = handle.run_on_main_thread(move || finish(&app, result)) {
            tracing::error!("не удалось передать результат запуска окну: {e}");
            handle.exit(1);
        }
    });
    *locked(&desktop.preparation) = Some(task);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::oneshot;

    #[test]
    fn previous_run_marks_only_the_owner_and_keeps_the_flag_on_interruption() {
        let home = tempfile::tempdir().unwrap();
        let acquire = || Directory::acquire(Ok(home.path().to_owned()));
        let flag = home.path().join("logs/running.flag");
        let owner = acquire().unwrap();
        assert!(owner.notice.is_none());
        assert!(flag.is_file());
        std::fs::write(&flag, b"owner").unwrap();
        assert!(matches!(acquire(), Err(Failure::Busy(_))));
        assert_eq!(std::fs::read(&flag).unwrap(), b"owner");
        drop(owner);
        assert!(flag.is_file());
    }

    #[test]
    fn previous_run_quit_while_the_notice_is_open_clears_the_flag() {
        let home = tempfile::tempdir().unwrap();
        let data = home.path();
        previous_run::start(data);
        let desktop = Desktop::default();
        let directory = Directory::acquire(Ok(data.to_owned())).unwrap();
        let notice = directory.hold(&desktop);
        assert!(notice.is_some());
        assert!(data.join("logs/running.flag").is_file());
        crate::stop_desktop(&desktop);
        assert!(!data.join("logs/running.flag").exists());
        assert!(locked(&desktop.directory).is_none());
    }

    #[test]
    fn previous_run_warns_once_after_interruption_but_not_after_normal_shutdown() {
        let home = tempfile::tempdir().unwrap();
        assert!(previous_run::start(home.path()).is_none());
        let interrupted = Directory::acquire(Ok(home.path().to_owned())).unwrap();
        assert!(interrupted.notice.is_some());
        interrupted.finish();
        assert!(!home.path().join("logs/running.flag").exists());
        assert!(previous_run::start(home.path()).is_none());
    }

    #[tokio::test]
    async fn slow_preparation_reports_once_and_fast_one_stays_silent() {
        let delay = Duration::from_millis(50);
        let calls = AtomicUsize::new(0);
        let (finish, waiting) = oneshot::channel::<u8>();
        let (report, reported) = oneshot::channel();
        let slow = drive(waiting, delay, || {
            calls.fetch_add(1, Ordering::Relaxed);
            report.send(()).unwrap();
        });
        let signal = async {
            tokio::time::timeout(Duration::from_secs(3), reported)
                .await
                .unwrap()
                .unwrap();
            tokio::time::sleep(delay * 2).await;
            finish.send(17).unwrap();
        };
        let (value, ()) = tokio::join!(slow, signal);
        assert_eq!(value.unwrap(), 17);
        let fast = drive(std::future::ready(Err::<(), _>("сбой")), delay, || {
            calls.fetch_add(1, Ordering::Relaxed);
        })
        .await;
        assert_eq!(fast, Err("сбой"));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }
}
