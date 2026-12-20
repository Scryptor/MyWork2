//! Программа MyWork для компьютера: окно Tauri над встроенным сервером.
//!
//! Окно всегда показывает установленный интерфейс с 127.0.0.1. Локально оно обращается
//! к своему ядру, в режиме рабочего места — к API мастерской по HTTPS. Команды Tauri управляют
//! печатью, выбором папок, сетевым режимом и перезапуском. Одна копия на папку данных
//! (`mw_server::lock`), закрытие окна останавливает сервер штатно.

mod admin;
mod files;
mod geometry;
pub mod launch;
pub mod navigation;
mod network;
mod order_file;
pub mod print;
mod recovery;
mod startup;
mod support;
pub mod system;
mod updates;
mod vps;

pub use admin::create_import_admin;
use mw_server::LogGuard;
use mw_server::lock::DataDirLock;
use navigation::Navigation;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::ThreadId;
use tauri::utils::config::WindowConfig;
use tauri::webview::DownloadEvent;
use tauri::{AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

/// Заголовок окна и сообщений.
const TITLE: &str = "MyWork";
/// Метка окна; её же называет `capabilities/default.json`.
const MAIN_WINDOW: &str = "main";
/// Начальный размер окна в логических точках. На маленьком
/// экране — меньше.
const WINDOW_SIZE: (f64, f64) = (1280.0, 800.0);
const WINDOW_MIN_SIZE: (f64, f64) = (480.0, 400.0);
/// Файл сбоев в папке журнала: пишется сразу, без очереди журнала, — успевает и перед аварийным выходом.
const CRASH_FILE: &str = "crash.txt";
/// Предел `crash.txt`: сверх него старые записи отбрасываются, остаются новые (повторяющийся сбой не
/// заполняет диск).
const CRASH_LIMIT: usize = 1024 * 1024;
/// Начало записи о сбое в `crash.txt`: по нему файл обрезается целыми записями.
const CRASH_MARK: &str = "=== ";

/// То, что живёт, пока работает программа; отпускается по порядку в `RunEvent::Exit`.
struct Desktop {
    preparing: AtomicBool,
    preparation: Mutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    running: Mutex<Option<launch::Running>>,
    file_previews: Mutex<Option<order_file::FilePreviews>>,
    lock: Mutex<Option<DataDirLock>>,
    log: Mutex<Option<LogGuard>>,
}

static APP: OnceLock<AppHandle> = OnceLock::new();
static MAIN_THREAD: OnceLock<ThreadId> = OnceLock::new();
/// Окно о сбое показывается один раз: повторяющийся сбой (например, в опрашиваемом запросе) не засыпает
/// человека окнами, всё остальное — в журнале и в `crash.txt`.
static CRASH_SHOWN: AtomicBool = AtomicBool::new(false);

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Окно и команда восстановления доступа всегда используют одну папку установки.
fn installation_data_dir() -> Result<PathBuf, String> {
    std::env::current_exe()
        .map_err(|e| format!("не удалось узнать, где лежит программа: {e}"))
        .and_then(|exe| {
            let exe_dir = exe
                .parent()
                .ok_or("Не удалось определить папку программы")?;
            launch::data_dir(exe_dir).map_err(|e| e.to_string())
        })
}

fn return_failure(code: &str) -> &'static str {
    if matches!(
        code,
        "needs_connection"
            | "ssh_unreachable"
            | "retry"
            | "busy"
            | "host_changed"
            | "store_locked"
            | "sftp_unavailable"
            | "password_rejected"
            | "agent_unavailable"
    ) || code.starts_with("key_")
        || code.starts_with("sudo_")
    {
        "Не удалось завершить возврат базы с VPS. Проверьте интернет, доступ к серверу и хранилищу паролей, затем снова запустите MyWork. Исходная копия сохранена."
    } else {
        "Не удалось завершить возврат базы с VPS. Проверьте диск и доступ к папке данных, подробности в журнале. Исходная копия сохранена."
    }
}

fn logging(log_dir: Option<&Path>) -> Option<LogGuard> {
    let log = match mw_server::init_logging(log_dir) {
        Ok(guard) => Some(guard),
        Err(e) => {
            let guard = mw_server::init_logging(None).ok();
            tracing::warn!("журнал в файл отключён: {e}");
            guard
        }
    };
    if let Some(dir) = log_dir {
        support::initialize(dir);
    }
    install_crash_report(log_dir.map(|dir| dir.join(CRASH_FILE)));
    tracing::info!("MyWork {} для компьютера", mw_server::product_version());

    log
}

/// Запускает программу. Первый замок берём до цикла окон, в том числе при долгом возврате с VPS.
pub fn run() {
    let _ = MAIN_THREAD.set(std::thread::current().id());
    let start = startup::Directory::acquire(installation_data_dir());
    // launch::start создаёт local.json даже при первом открытии.
    let previous = start.as_ref().is_ok_and(startup::Directory::previous);
    let desktop = Desktop {
        preparing: AtomicBool::new(start.is_ok()),
        preparation: Mutex::new(None),
        running: Mutex::new(None),
        file_previews: Mutex::new(Some(order_file::FilePreviews::default())),
        lock: Mutex::new(None),
        log: Mutex::new(if start.is_err() { logging(None) } else { None }),
    };
    let built = tauri::Builder::default()
        .register_uri_scheme_protocol(startup::SCHEME, |_, _| startup::page())
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_updater::Builder::new()
                .pubkey(updates::KEY.trim())
                .build(),
        )
        .manage(std::sync::Arc::new(vps::Controller::default()))
        .manage(updates::Updates::new(previous))
        .invoke_handler(tauri::generate_handler![
            support::support_append,
            support::support_read,
            support::save::support_save,
            print::list_printers,
            print::print_format,
            print::printer_dpi,
            print::print_pdf,
            print::print_pages,
            system::restart_app,
            system::open_folder,
            system::open_work_folder,
            order_file::prepare_order_file,
            order_file::finish_order_file,
            updates::update_status,
            updates::check_update,
            updates::download_update,
            updates::update_progress,
            updates::install_update,
            updates::prepare_manual_update,
            network::network_status,
            network::prepare_transfer,
            network::set_host,
            network::set_lan_http,
            network::ports::check_network_ports,
            network::set_phone_https,
            network::export_phone_ca,
            network::start_desktop_pairing,
            network::cancel_desktop_pairing,
            network::desktop_pairing_active,
            network::find_workshops,
            network::inspect_workshop,
            network::forget_workshop,
            network::use_workshop,
            network::leave_workshop,
            vps::vps_probe,
            vps::vps_choose_key,
            vps::vps_keys,
            vps::vps_check,
            vps::vps_install,
            vps::vps_status,
            vps::vps_resume,
            vps::vps_cancel,
            vps::vps_connect,
            vps::vps_forget,
            vps::vps_https,
            vps::vps_backup,
            vps::vps_restart,
            vps::vps_recheck,
            vps::vps_export_certificate,
            vps::vps_verify_backup,
            vps::vps_download_backup,
            vps::vps_upgrade,
            vps::vps_unlock,
            vps::vps_reopen,
            vps::vps_return_local,
            vps::vps_maintain
        ])
        .manage(desktop)
        .setup(move |app| {
            let _ = APP.set(app.handle().clone());
            match start {
                Ok(directory) => startup::begin(app.handle(), directory),
                Err(failure) => failure.show(app.handle()),
            }
            Ok(())
        })
        .build(tauri::generate_context!());
    match built {
        Ok(app) => app.run(|app, event| {
            if app.state::<Desktop>().preparing.load(Ordering::Acquire) {
                match &event {
                    RunEvent::WindowEvent {
                        label,
                        event: tauri::WindowEvent::CloseRequested { api, .. },
                        ..
                    } if label == startup::LABEL => api.prevent_close(),
                    RunEvent::ExitRequested {
                        code: None, api, ..
                    } => api.prevent_exit(),
                    _ => {}
                }
            }
            if app.state::<updates::Updates>().block_exit() {
                match &event {
                    RunEvent::WindowEvent {
                        event: tauri::WindowEvent::CloseRequested { api, .. },
                        ..
                    } => api.prevent_close(),
                    RunEvent::ExitRequested { code, api, .. }
                        if *code != Some(tauri::RESTART_EXIT_CODE) =>
                    {
                        api.prevent_exit()
                    }
                    _ => {}
                }
            }
            geometry::on_event(app, &event);
            if let RunEvent::Exit = event {
                shut_down(app);
            }
        }),
        Err(e) => {
            tracing::error!("окно программы не создано: {e}");
            eprintln!("Ошибка: окно программы не создано: {e}");
        }
    }
}

/// Сервер уже работает. На главном потоке только создаём и показываем окно.
fn open(
    app: &AppHandle,
    data_dir: &Path,
    address: &str,
    profile: Option<[u8; 16]>,
) -> Result<(), Box<dyn std::error::Error>> {
    let url: Url = address.parse()?;
    tracing::info!("окно открывает {url}");
    let origin = url.origin();
    let own = origin.clone();
    // Куда сохраняется каждая принятая загрузка: macOS в конце пути не сообщает.
    let saved = Mutex::new(HashMap::<Url, PathBuf>::new());
    let builder =
        WebviewWindowBuilder::from_config(app, &main_window_config(url, window_size(app)))?;
    // Отдельное хранилище для каждой мастерской: чужие токены, черновики и настройки
    // не должны попасть в другое рабочее место даже при совпадении портов.
    let builder = match profile {
        Some(id) => builder.data_store_identifier(id).data_directory(
            app.path()
                .app_local_data_dir()?
                .join("workshops")
                .join(hex::encode(id)),
        ),
        None => builder,
    };
    // В WebKit запрос доступа к «Загрузкам» может блокировать поток окна.
    // Сохранение доступно даже при ошибке чтения архива рабочего места.
    #[cfg(target_os = "macos")]
    let builder = builder.initialization_script("window.__MW_SUPPORT_SAVE__ = true;");
    let navigation_app = app.clone();
    let window = builder
        .visible(false)
        .on_navigation(move |to| match navigation::navigation(to, &origin) {
            Navigation::Allow => true,
            Navigation::System => {
                open_in_system(&navigation_app, to);
                false
            }
            Navigation::Block => {
                tracing::warn!("переход не открыт: схема {}", to.scheme());
                false
            }
        })
        // «Сохранить отчёт» и файлы-вложения: WebKit без обработчика загрузку отменяет.
        .on_download(move |webview, event| match event {
            DownloadEvent::Requested { url, destination } => {
                if !navigation::download_allowed(&url, &own) {
                    tracing::warn!("загрузка не со своего сервера отклонена");
                    return false;
                }
                // Имя файла может назвать клиента: в журнал не пишется.
                tracing::info!("файл сохраняется в папку загрузок");
                locked(&saved).insert(url, destination.clone());
                true
            }
            DownloadEvent::Finished { url, path, success } => {
                // Только загрузки, принятые выше.
                let Some(destination) = locked(&saved).remove(&url) else {
                    return true;
                };
                let path = path.unwrap_or(destination);
                let (kind, text) = if success {
                    (
                        MessageDialogKind::Info,
                        format!("Файл сохранён: {}", path.display()),
                    )
                } else {
                    tracing::warn!("файл не сохранён");
                    (
                        MessageDialogKind::Warning,
                        "Не удалось сохранить файл".to_string(),
                    )
                };
                webview
                    .dialog()
                    .message(text)
                    .title(TITLE)
                    .kind(kind)
                    .show(|_| {});
                true
            }
            _ => true,
        })
        .build()?;
    geometry::restore_and_track(&window, data_dir)?;
    vps::show_archive_warning(app, data_dir);
    Ok(())
}

fn main_window_config(url: Url, (width, height): (f64, f64)) -> WindowConfig {
    WindowConfig {
        label: MAIN_WINDOW.into(),
        url: WebviewUrl::External(url),
        title: TITLE.into(),
        width,
        height,
        min_width: Some(WINDOW_MIN_SIZE.0),
        min_height: Some(WINDOW_MIN_SIZE.1),
        center: true,
        // Файлы принимает HTML-зона формы. Обработчик Tauri перехватил бы их до события drop.
        drag_drop_enabled: false,
        // Масштаб программы меняют её собственные клавиши (Ctrl/⌘ + − 0).
        zoom_hotkeys_enabled: false,
        ..Default::default()
    }
}

/// Звонок, письмо, внешний сайт — программой системы. Адрес может назвать клиента (номер, почта): в журнал
/// идёт только схема.
fn open_in_system(app: &AppHandle, url: &Url) {
    #[cfg(not(windows))]
    let app = app.clone();
    #[cfg(windows)]
    let _ = app;
    let url = url.clone();
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "linux")]
        let result =
            open::that_detached_with_timeout(url.as_str(), std::time::Duration::from_secs(3));
        #[cfg(not(target_os = "linux"))]
        let result = open::that_detached(url.as_str());
        if let Err(error) = result {
            // Системный текст ошибки может содержать адрес или номер клиента.
            tracing::warn!(
                "система не открыла адрес со схемой {}: {:?}",
                url.scheme(),
                error.kind()
            );
            #[cfg(not(windows))]
            app.dialog()
                .message(navigation::missing_program(url.scheme()))
                .title(TITLE)
                .kind(MessageDialogKind::Warning)
                .show(|_| {});
        }
    });
}

/// `WINDOW_SIZE`, но не больше 90 % рабочей области основного монитора.
fn window_size(app: &AppHandle) -> (f64, f64) {
    let (width, height) = WINDOW_SIZE;
    match app.primary_monitor() {
        Ok(Some(monitor)) => {
            let scale = monitor.scale_factor();
            let area = monitor.work_area().size;
            (
                width.min(f64::from(area.width) / scale * 0.9),
                height.min(f64::from(area.height) / scale * 0.9),
            )
        }
        _ => (width, height),
    }
}

/// Окно с ошибкой запуска (и путём к журналу, если он есть); по нажатию программа завершается.
fn startup_failed(app: &AppHandle, problem: &str, log_dir: Option<&Path>) {
    tracing::error!("программа не запущена: {problem}");
    let text = match log_dir {
        Some(dir) => format!(
            "Не удалось запустить программу: {problem}\n\nПодробности — в журнале: {}",
            dir.display()
        ),
        None => format!("Не удалось запустить программу: {problem}"),
    };
    let handle = app.clone();
    startup::message(app, text)
        .title(TITLE)
        .kind(MessageDialogKind::Error)
        .show(move |_| handle.exit(1));
}

/// Выход (последнее окно закрыто, ⌘Q, `exit`): окно прячется, чтобы не висеть замершим, сервер
/// останавливается штатно — дожидается начатого (до 30 с, запись импорта — до фиксации) и закрывает базу;
/// затем отпускается замок и дописывается журнал.
fn shut_down(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW)
        && let Err(e) = window.hide()
    {
        tracing::warn!("окно не спрятано: {e}");
    }
    let desktop = app.state::<Desktop>();
    let preparation = locked(&desktop.preparation).take();
    if let Some(task) = preparation
        && let Err(e) = tauri::async_runtime::block_on(task)
    {
        tracing::error!("не удалось завершить подготовку базы: {e}");
    }
    let running = locked(&desktop.running).take();
    drop(locked(&desktop.file_previews).take());
    if let Some(running) = running {
        tracing::info!("программа закрывается: остановка сервера");
        if let Err(e) = tauri::async_runtime::block_on(running.shutdown()) {
            tracing::error!("сервер остановлен с ошибкой: {e}");
        }
    }
    drop(locked(&desktop.lock).take());
    drop(locked(&desktop.log).take());
}

/// Сбой (паника): сразу в `crash.txt` (без очереди журнала — успевает и перед аварийным выходом), в журнал
/// и, если сбой не в главном потоке, одним окном с путём к файлу. Главный поток, упав, окно показать не может.
fn install_crash_report(crash_file: Option<PathBuf>) {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(path) = &crash_file {
            write_crash(path, info);
        }
        tracing::error!("сбой программы: {info}");
        default(info);
        let on_main = MAIN_THREAD.get() == Some(&std::thread::current().id());
        if let Some(app) = APP.get()
            && !on_main
            && !CRASH_SHOWN.swap(true, Ordering::SeqCst)
        {
            let details = match &crash_file {
                Some(path) => format!("Подробности — в файле {}", path.display()),
                None => "Подробности — в выводе программы".to_string(),
            };
            app.dialog()
                .message(format!(
                    "Внутренняя ошибка программы: {}\n\n{details}",
                    panic_text(info)
                ))
                .title(TITLE)
                .kind(MessageDialogKind::Error)
                .show(|_| {});
        }
    }));
}

/// Дописывает сбой в файл: время (UTC, как в журнале), место и текст, стек вызовов.
fn write_crash(path: &Path, info: &std::panic::PanicHookInfo<'_>) {
    let when = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let backtrace = std::backtrace::Backtrace::force_capture();
    let entry = format!("{CRASH_MARK}{when} сбой программы: {info}\n{backtrace}\n\n");
    let _ = append_crash(path, &entry, CRASH_LIMIT);
    support::crash(&entry);
}

/// Дописывает запись в файл сбоев не больше `limit` байт: если не помещается, отбрасываются самые старые
/// записи целиком (запись больше предела остаётся одна).
fn append_crash(path: &Path, entry: &str, limit: usize) -> std::io::Result<()> {
    let old = match std::fs::read(path) {
        Ok(old) => old,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    if old.len() + entry.len() <= limit {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        return file.write_all(entry.as_bytes());
    }
    // Остаются записи, что помещаются вместе с новой: с первого начала записи в последних `room` байтах.
    let room = limit.saturating_sub(entry.len());
    let from = old.len() - room.min(old.len());
    let starts_entry = |at: usize| {
        old[at..].starts_with(CRASH_MARK.as_bytes()) && (at == 0 || old[at - 1] == b'\n')
    };
    let kept = (from..old.len())
        .find(|&at| starts_entry(at))
        .map_or(&[][..], |at| &old[at..]);
    let mut text = Vec::with_capacity(kept.len() + entry.len());
    text.extend_from_slice(kept);
    text.extend_from_slice(entry.as_bytes());
    // Целиком или никак: временный файл рядом и замена переименованием.
    let temporary = path.with_extension("txt.tmp");
    std::fs::write(&temporary, &text).and_then(|()| std::fs::rename(&temporary, path))
}

fn panic_text(info: &std::panic::PanicHookInfo<'_>) -> String {
    let payload = info.payload();
    payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "без описания".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;
    use tauri::utils::acl::RemoteUrlPattern;

    #[tokio::test]
    async fn failed_vps_return_names_the_log_and_the_local_cause() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let pending = serde_json::json!({"installation":"ab".repeat(16),"attempt":"cd".repeat(16),"confirming":false});
        std::fs::write(data.join("vps-return.json"), pending.to_string()).unwrap();
        std::fs::write(data.join("vps.json"), "{").unwrap();
        let mut directory = startup::Directory::acquire(Ok(data.to_owned())).unwrap();
        let failure = directory.recover().await.unwrap_err();
        assert!(
            matches!(failure,startup::Failure::Return{code,log_dir} if code=="check_failed" && log_dir==data.join("logs"))
        );
        assert!(matches!(
            mw_server::lock::acquire(data),
            Err(mw_server::lock::LockError::Busy { .. })
        ));
        assert!(!return_failure("check_failed").contains("интернет"));
        for code in ["needs_connection", "key_changed", "sudo_required"] {
            assert!(return_failure(code).contains("интернет"));
        }
    }

    #[test]
    fn recovery_is_only_offered_for_a_local_database_startup_failure() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let database_error = mw_server::ServerError::Database("Повреждена база".into());
        let config_error = mw_server::ServerError::Config("Нет интерфейса".into());
        assert!(recovery::can_offer(data, &database_error));
        assert!(!recovery::can_offer(data, &config_error));
        let settings = data.join("network.json");
        let pin = "f".repeat(64);
        for invalid in [
            "{".to_owned(),
            serde_json::json!({"host": 8443}).to_string(),
            serde_json::json!({
                "peer": {"address":"127.0.0.1:8443", "pin":pin},
                "pins":{"127.0.0.1:8443":pin}
            })
            .to_string(),
        ] {
            std::fs::write(&settings, invalid).unwrap();
            assert!(!recovery::can_offer(data, &database_error));
        }
        std::fs::write(&settings, "{}").unwrap();
        assert!(recovery::can_offer(data, &database_error));
        // Потерянная или повреждённая отметка не даёт начать новое восстановление.
        std::fs::write(data.join(mw_core::backups::RESTORE_MARKER), b"{").unwrap();
        assert!(!recovery::can_offer(data, &database_error));
    }

    #[test]
    fn the_main_webview_receives_file_drops_from_the_file_manager() {
        let url = Url::parse("http://127.0.0.1:8080").unwrap();
        let config = main_window_config(url, WINDOW_SIZE);
        assert!(!config.drag_drop_enabled);
    }

    #[test]
    fn the_crash_file_keeps_the_newest_whole_entries_within_its_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CRASH_FILE);
        let entry = |n: usize| format!("{CRASH_MARK}сбой {n:02}\nстек\n\n");
        let limit = 5 * entry(0).len();
        for n in 0..5 {
            append_crash(&path, &entry(n), limit).unwrap();
        }
        let all: String = (0..5).map(entry).collect();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), all);
        for n in 5..12 {
            append_crash(&path, &entry(n), limit).unwrap();
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(text.len() <= limit, "{n}: {}", text.len());
            assert!(text.starts_with(CRASH_MARK), "{n}: {text}");
            assert!(text.ends_with(&entry(n)), "{n}: {text}");
        }
        let newest: String = (7..12).map(entry).collect();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), newest);
        // Запись больше предела остаётся одна; временного файла нет.
        let huge = format!("{CRASH_MARK}{}\n\n", "x".repeat(limit));
        append_crash(&path, &huge, limit).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), huge);
        append_crash(&path, &entry(12), limit).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), entry(12));
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from(CRASH_FILE)]);
    }

    /// Права окна — только на адресе встроенного сервера.
    #[test]
    fn the_window_rights_reach_only_the_embedded_server() {
        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        assert_eq!(capability["windows"], serde_json::json!([MAIN_WINDOW]));
        assert!(
            !capability["windows"]
                .as_array()
                .unwrap()
                .iter()
                .any(|label| label == startup::LABEL)
        );
        assert_eq!(
            capability["permissions"],
            serde_json::json!([
                "core:event:allow-listen",
                "core:event:allow-unlisten",
                "dialog:allow-open",
                "allow-support-append",
                "allow-support-read",
                "allow-support-save",
                "allow-list-printers",
                "allow-print-format",
                "allow-printer-dpi",
                "allow-print-pdf",
                "allow-print-pages",
                "allow-restart-app",
                "allow-open-folder",
                "allow-open-work-folder",
                "allow-prepare-order-file",
                "allow-finish-order-file",
                "allow-update-status",
                "allow-check-update",
                "allow-download-update",
                "allow-update-progress",
                "allow-install-update",
                "allow-prepare-manual-update",
                "allow-network-status",
                "allow-prepare-transfer",
                "allow-set-host",
                "allow-set-lan-http",
                "allow-check-network-ports",
                "allow-set-phone-https",
                "allow-export-phone-ca",
                "allow-start-desktop-pairing",
                "allow-cancel-desktop-pairing",
                "allow-desktop-pairing-active",
                "allow-find-workshops",
                "allow-inspect-workshop",
                "allow-forget-workshop",
                "allow-use-workshop",
                "allow-leave-workshop",
                "allow-vps-probe",
                "allow-vps-choose-key",
                "allow-vps-keys",
                "allow-vps-check",
                "allow-vps-install",
                "allow-vps-status",
                "allow-vps-resume",
                "allow-vps-cancel",
                "allow-vps-connect",
                "allow-vps-forget",
                "allow-vps-https",
                "allow-vps-backup",
                "allow-vps-restart",
                "allow-vps-recheck",
                "allow-vps-export-certificate",
                "allow-vps-verify-backup",
                "allow-vps-download-backup",
                "allow-vps-upgrade",
                "allow-vps-unlock",
                "allow-vps-reopen",
                "allow-vps-return-local",
                "allow-vps-maintain"
            ])
        );
        let urls = capability["remote"]["urls"].as_array().unwrap();
        let patterns: Vec<RemoteUrlPattern> = urls
            .iter()
            .map(|url| RemoteUrlPattern::from_str(url.as_str().unwrap()).unwrap())
            .collect();
        let allowed = |url: &str| {
            let url = Url::parse(url).unwrap();
            patterns.iter().any(|pattern| pattern.test(&url))
        };
        assert!(allowed("http://127.0.0.1:50946/"));
        assert!(allowed("http://127.0.0.1:8080/setup?from=orders"));
        assert!(!allowed("http://localhost:50946/"));
        assert!(!allowed("http://127.0.0.2:50946/"));
        assert!(!allowed("https://127.0.0.1:50946/"));
        assert!(!allowed("http://192.168.10.2/capture"));
        assert!(!allowed("https://192.168.10.2:9443/pair"));
        assert!(!allowed("http://example.com/"));
    }
}
