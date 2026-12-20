//! Обновление установленного приложения. Окно не задаёт путь установки, адрес загрузки или ключ.
pub(crate) mod github;
mod history;
#[cfg(target_os = "macos")]
mod mac_relaunch;
mod receipt;
#[cfg(test)]
mod tests;

use crate::network::{Network, UpdateGuard, UpdateMode};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_updater::{Update, UpdaterBuilder, UpdaterExt};
use tokio::sync::{Mutex as Task, MutexGuard};

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Release {
    version: String,
    notes: String,
    url: String,
    size: Option<u64>,
}

#[derive(Serialize)]
pub(crate) struct Found {
    #[serde(flatten)]
    release: Release,
    ready: bool,
}

const STALE: &str = "Сведения об обновлении изменились. Проверьте обновления ещё раз.";
const VERIFY_ERROR: &str = "Не удалось подтвердить подпись и версию обновления. Установка отменена. Повторите загрузку или обратитесь к разработчику.";

struct Offer {
    package: github::Package,
    ready: Option<Vec<u8>>,
}

impl Offer {
    fn renew(old: Option<Offer>, package: github::Package) -> Self {
        let ready = old
            .filter(|offer| offer.package.manifest == package.manifest)
            .and_then(|offer| offer.ready);
        Self { package, ready }
    }
    fn matches(&self, version: &str) -> Result<(), String> {
        if self.package.release.version == version {
            Ok(())
        } else {
            Err(STALE.into())
        }
    }
    fn verified(&self) -> Result<&[u8], String> {
        self.ready
            .as_deref()
            .ok_or_else(|| "Сначала загрузите обновление.".into())
    }
}

/// Допускаем и личную папку Applications. Запуск из DMG и App Translocation
/// не должен пытаться подменить временную копию программы.
#[cfg(any(test, target_os = "macos"))]
fn mac_bundle(path: &Path) -> Option<&Path> {
    let bundle = path.ancestors().nth(3)?;
    (path.has_root()
        && path.parent() == Some(bundle.join("Contents/MacOS").as_path())
        && bundle.extension().is_some_and(|ext| ext == "app")
        && !path.starts_with("/Volumes")
        && path
            .ancestors()
            .all(|p| p.file_name().is_none_or(|n| n != "AppTranslocation"))
        && bundle
            .ancestors()
            .any(|p| p.file_name().is_some_and(|n| n == "Applications")))
    .then_some(bundle)
}

fn build_update(
    builder: UpdaterBuilder,
    package: &github::Package,
    target: &str,
) -> Result<Update, String> {
    // restore_update привязывает номер версии к доверенному комментарию подписи.
    // Явная цель исключает выбор альтернативной записи с непроверенным адресом.
    let url = package.release.url.parse().map_err(|_| STALE)?;
    builder
        .target(target)
        .endpoints(vec![url])
        .and_then(UpdaterBuilder::build)
        .and_then(|updater| updater.restore_update(package.manifest.clone()))
        .map_err(|_| {
            "Не удалось прочитать пакет для этой системы. Проверьте выпуск на GitHub.".to_owned()
        })?
        .ok_or_else(|| STALE.into())
}

pub(crate) const KEY: &str = match option_env!("MW_UPDATER_PUBLIC_KEY") {
    Some(key) => key,
    None => "",
};

#[derive(Default, Serialize, Clone, Copy)]
pub(crate) struct Progress {
    received: u64,
    total: Option<u64>,
}

#[derive(Default)]
pub(crate) struct Updates {
    previous: bool,
    offer: Task<Option<Offer>>,
    progress: Mutex<Progress>,
    installing: AtomicBool,
    // С момента готовности копии и до штатного завершения сервера запись закрыта.
    committed: Mutex<Option<UpdateGuard>>,
}

struct Installing<'a>(&'a AtomicBool);
impl Drop for Installing<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl Updates {
    pub(crate) fn new(previous: bool) -> Self {
        Self {
            previous,
            ..Default::default()
        }
    }
    fn task(&self) -> Result<MutexGuard<'_, Option<Offer>>, String> {
        self.offer
            .try_lock()
            .map_err(|_| "Дождитесь завершения текущего обновления.".into())
    }
    fn progress(&self, received: u64, total: Option<u64>) {
        *crate::locked(&self.progress) = Progress { received, total };
    }
    pub(crate) fn block_exit(&self) -> bool {
        self.installing.load(Ordering::Acquire)
    }
    fn read_receipt(
        &self,
        path: &Path,
        current: &str,
        notes: &str,
    ) -> (Option<Release>, Option<String>) {
        // Пока старая версия закрывается, квитанция уже принадлежит следующему запуску.
        if self.block_exit() || crate::locked(&self.committed).is_some() {
            (None, None)
        } else {
            receipt::status(path, self.previous, current, notes)
        }
    }
    fn installing(&self) -> Installing<'_> {
        self.installing.store(true, Ordering::Release);
        Installing(&self.installing)
    }
}

#[derive(Serialize)]
pub(crate) struct Status {
    current: &'static str,
    platform: &'static str,
    mode: UpdateMode,
    manual: Option<&'static str>,
    installed: Option<Release>,
    interrupted: Option<String>,
    history: Vec<Release>,
}

fn manual_reason(has_key: bool, portable: bool, installed: bool) -> Option<&'static str> {
    if portable {
        return Some(
            "Переносную версию обновите вручную. Сохраните папку data и файл portable.txt рядом с программой.",
        );
    }
    if !installed {
        return Some(match std::env::consts::OS {
            "macos" => {
                "Закройте MyWork, перенесите приложение из образа в «Программы» и откройте его оттуда."
            }
            "linux" => {
                "Пакет .deb обновляется через системную программу установки. Встроенная установка доступна для AppImage."
            }
            _ => "В этой папке обновление вручную. Запустите установщик для своего пользователя.",
        });
    }
    if !has_key {
        return Some(
            "Для этой сборки доступна ручная установка. Скачайте установщик со страницы выпуска.",
        );
    }
    None
}

fn manual(app: &AppHandle) -> Option<&'static str> {
    let Ok(exe) = std::env::current_exe() else {
        return Some("Не удалось определить путь к программе. Используйте ручную установку.");
    };
    let portable = exe
        .parent()
        .and_then(mw_server::portable_data_dir)
        .is_some();
    #[cfg(target_os = "macos")]
    let installed = mac_bundle(&exe).is_some();
    #[cfg(target_os = "windows")]
    let installed = matches!(
        tauri::utils::platform::bundle_type(),
        Some(tauri::utils::config::BundleType::Nsis)
    );
    #[cfg(target_os = "linux")]
    let installed = app.env().appimage.is_some()
        && matches!(
            tauri::utils::platform::bundle_type(),
            Some(tauri::utils::config::BundleType::AppImage)
        );
    #[cfg(not(target_os = "linux"))]
    let _ = app;
    manual_reason(!KEY.trim().is_empty(), portable, installed)
}

fn receipt_path(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_local_data_dir()
        .map(|dir| dir.join("update-attempt.json"))
        .map_err(|_| "Не удалось определить папку настроек программы.".into())
}

#[tauri::command]
pub(crate) async fn update_status(
    app: AppHandle,
    net: State<'_, Arc<Network>>,
    updates: State<'_, Updates>,
) -> Result<Status, String> {
    let current = mw_server::product_version();
    let notes = include_str!(concat!(env!("OUT_DIR"), "/release-notes.md"));
    let (installed, interrupted) = updates.read_receipt(&receipt_path(&app)?, current, notes);
    Ok(Status {
        current,
        platform: std::env::consts::OS,
        mode: net.update_mode().await,
        manual: manual(&app),
        installed,
        interrupted,
        history: history::releases(current, notes),
    })
}

fn target() -> Result<String, String> {
    tauri_plugin_updater::target().ok_or_else(|| "Для этой системы нет пакета обновления.".into())
}

#[tauri::command]
pub(crate) async fn check_update(
    preview: bool,
    updates: State<'_, Updates>,
) -> Result<Option<Found>, String> {
    let mut task = updates.task()?;
    // Если проверка не удалась, уже проверенный пакет остаётся доступен без сети.
    let package = github::check(env!("CARGO_PKG_VERSION"), preview, &target()?).await?;
    updates.progress(0, None);
    *task = package.map(|package| Offer::renew(task.take(), package));
    Ok(task.as_ref().map(|offer| Found {
        release: offer.package.release.clone(),
        ready: offer.ready.is_some(),
    }))
}

#[tauri::command]
pub(crate) fn update_progress(updates: State<'_, Updates>) -> Progress {
    *crate::locked(&updates.progress)
}

#[tauri::command]
pub(crate) async fn download_update(
    app: AppHandle,
    version: String,
    updates: State<'_, Updates>,
) -> Result<(), String> {
    let mut task = updates.task()?;
    if let Some(reason) = manual(&app) {
        return Err(reason.into());
    }
    let offer = task.as_mut().ok_or(STALE)?;
    offer.matches(&version)?;
    if offer.ready.is_some() {
        return Ok(());
    }
    let update = build_update(app.updater_builder(), &offer.package, &target()?)?;
    let size = offer.package.release.size;
    updates.progress(0, size);
    let bytes = offer
        .package
        .download(|n| updates.progress(n, size))
        .await?;
    let bytes = tokio::task::spawn_blocking(move || {
        update
            .verify(&bytes)
            .map(|()| bytes)
            .map_err(|_| VERIFY_ERROR)
    })
    .await
    .map_err(|_| VERIFY_ERROR)??;
    offer.ready = Some(bytes);
    Ok(())
}

#[tauri::command]
pub(crate) async fn prepare_manual_update(
    app: AppHandle,
    token: String,
    mode: UpdateMode,
    net: State<'_, Arc<Network>>,
    updates: State<'_, Updates>,
) -> Result<Option<String>, String> {
    let task = updates.task()?;
    let _busy = updates.installing();
    let guard = net.prepare_update(&token, mode).await?;
    if let Some(offer) = task.as_ref() {
        // Ручной путь только подготовлен. Если человек просто открыл старую
        // программу, это не означает сбоя установщика.
        receipt::save(&receipt_path(&app)?, "", &offer.package.release)
            .map_err(|_| "Не удалось сохранить заметки к выпуску. Проверьте свободное место.")?;
    }
    Ok(guard
        .backup
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned()))
}

#[cfg(windows)]
fn installer(app: &AppHandle) -> UpdaterBuilder {
    // NSIS завершает процесс прямо из плагина, без RunEvent::Exit. Освобождаем
    // каталог и закрываем сервер штатно перед передачей управления установщику.
    let handle = app.clone();
    app.updater_builder().on_before_exit(move || {
        let app = handle.clone();
        let _ = std::thread::spawn(move || {
            crate::shut_down(&app);
            app.cleanup_before_exit();
        })
        .join();
    })
}

#[cfg(not(windows))]
fn installer(app: &AppHandle) -> UpdaterBuilder {
    app.updater_builder()
}

fn install_message(error: &tauri_plugin_updater::Error) -> String {
    use tauri_plugin_updater::Error;
    match error {
        Error::PreviousAppNotRestored(folder) => format!(
            "Система не смогла вернуть прежнюю программу на место. Она сохранена здесь — {}. Оставьте эту копию и обратитесь к администратору.", folder.display()
        ),
        Error::Io(e) if e.kind()==std::io::ErrorKind::PermissionDenied =>
            "Система не разрешила замену программы. Проверьте права на установку или обратитесь к администратору.".into(),
        Error::Io(e) if e.kind()==std::io::ErrorKind::StorageFull =>
            "Для обновления не хватает места на диске. Освободите место и повторите установку.".into(),
        _ => "Система не установила обновление. Проверьте свободное место и права на установку или воспользуйтесь инструкцией по ручному обновлению.".into(),
    }
}

#[cfg(windows)]
fn restart_after_denial(app: &AppHandle) {
    use tauri_plugin_dialog::DialogExt;
    // Если запуск был запрещён уже после штатной остановки сервера,
    // возвращаемся в рабочую версию. Результат покажет update_status.
    if crate::locked(&app.state::<crate::Desktop>().running).is_none() {
        let handle = app.clone();
        app.dialog().message("Windows не запустила установщик. MyWork откроет прежнюю версию. Проверьте права на установку или обратитесь к администратору.")
                .title("Обновление MyWork").show(move |_|handle.request_restart());
    }
}

#[tauri::command]
pub(crate) async fn install_update(
    app: AppHandle,
    version: String,
    token: String,
    mode: UpdateMode,
    net: State<'_, Arc<Network>>,
    updates: State<'_, Updates>,
) -> Result<(), String> {
    let mut task = updates.task()?;
    if let Some(reason) = manual(&app) {
        return Err(reason.into());
    }
    let offer = task.as_mut().ok_or(STALE)?;
    offer.matches(&version)?;
    offer.verified()?;
    let update = build_update(installer(&app), &offer.package, &target()?)?;
    #[cfg(target_os = "macos")]
    let relaunch = mac_relaunch::prepare(&app)?;
    let _busy = updates.installing();
    net.check_update(&token, mode).await?;
    let path = receipt_path(&app)?;
    let guard = net.prepare_update(&token, mode).await?;
    receipt::save(&path, mw_server::product_version(), &offer.package.release)
        .map_err(|_| "Не удалось сохранить заметки к выпуску. Проверьте свободное место.")?;
    crate::geometry::flush(&app);
    // Вторая проверка подписи уже внутри install. Байты не проходят через
    // файловую систему или окно. Диалог доступа macOS требует свободного GUI.
    let bytes = offer.ready.take().ok_or(STALE)?;
    let result = tokio::task::spawn_blocking(move || {
        let result = update.install(&bytes);
        (bytes, result)
    })
    .await;
    match result {
        Ok((_, Ok(()))) => {
            *crate::locked(&updates.committed) = Some(guard);
            #[cfg(target_os = "macos")]
            mac_relaunch::restart(app, relaunch, _busy);
            #[cfg(not(target_os = "macos"))]
            app.request_restart();
            Ok(())
        }
        other => {
            let _ = std::fs::remove_file(path);
            #[cfg(windows)]
            restart_after_denial(&app);
            if let Ok((bytes, Err(error))) = other {
                offer.ready = Some(bytes);
                return Err(install_message(&error));
            }
            Err("Не удалось запустить обновление. Перезапустите MyWork и повторите попытку.".into())
        }
    }
}
