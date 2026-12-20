//! Локальный журнал рабочего места.
pub(crate) mod save;
pub(crate) mod transcript;
use crate::{locked, network::Network};
use mw_api::support_store::Archive;
use mw_core::Clock;
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::Path,
    sync::{Arc, Mutex, OnceLock},
};
use tauri::State;

tokio::task_local! { static OPERATION: String; }
tokio::task_local! { static SETUP: (String,String); }
tokio::task_local! { static CONNECTION: String; }
tokio::task_local! { static MAINTENANCE: std::cell::RefCell<Option<String>>; }

/// До проверки прав в ответе сервера не привязываем технические события
/// к последней мастерской, которую открывал интерфейс.
pub(crate) async fn maintenance<F: Future>(work: F) -> F::Output {
    if MAINTENANCE.try_with(|_| ()).is_ok() {
        work.await
    } else {
        MAINTENANCE.scope(Default::default(), work).await
    }
}

pub(crate) fn maintenance_profile() -> Option<String> {
    MAINTENANCE
        .try_with(|cell| cell.borrow().clone().unwrap_or_default())
        .ok()
}

pub(crate) fn authorize_maintenance(profile: Option<String>) -> Result<(), String> {
    let next = profile.filter(|id| !id.is_empty()).ok_or("denied")?;
    MAINTENANCE
        .try_with(|cell| {
            let mut current = cell.borrow_mut();
            if current.as_ref().is_some_and(|id| *id != next) {
                return Err("denied".into());
            }
            if current.is_none() {
                // Только строки этой же задачи после положительного ответа
                // об управлении. Номер операции из интерфейса не даёт прав.
                let _ = EARLY.try_with(|pending| {
                    if let Some(log) = journal() {
                        for mut row in pending.take() {
                            if let Some(install) = maintenance_install(&next)
                                && row.profile.starts_with(&format!("pending-{install}-"))
                            {
                                row.profile.clone_from(&next);
                                log.save(row);
                            }
                        }
                    }
                });
            }
            *current = Some(next);
            Ok(())
        })
        .unwrap_or(Ok(()))
}

// Отказ в соединении может случиться до ответа /vps/access. Сохраняем
// его отдельно от разрешений. Само наличие этой метки не даёт доступа.
tokio::task_local! { static INITIATOR: String; }
tokio::task_local! { static EARLY: std::cell::RefCell<Vec<Stored>>; }

fn initiator(install: &str, token: Option<&str>) -> Option<String> {
    use sha2::{Digest, Sha256};
    let session = token.filter(|s| !s.is_empty())?;
    crate::vps::valid_id(install)
        .then(|| format!("pending-{install}-{}", hex::encode(Sha256::digest(session))))
}

pub(crate) fn maintenance_as<F: Future>(
    install: &str,
    token: Option<&str>,
    work: F,
) -> impl Future<Output = F::Output> + use<F> {
    // Вложенные контексты Tokio не должны хранить на стеке всю задачу
    // публикации, включая проверку соединения и повторное подключение.
    let work = Box::pin(work);
    let key = initiator(install, token);
    async move {
        if let Some(key) = key {
            INITIATOR
                .scope(key, EARLY.scope(Default::default(), maintenance(work)))
                .await
        } else {
            maintenance(work).await
        }
    }
}

fn maintenance_install(profile: &str) -> Option<&str> {
    profile
        .strip_prefix("vps-legacy-")
        .or_else(|| {
            profile
                .strip_prefix("vps-")?
                .split_once('-')
                .map(|(id, _)| id)
        })
        .filter(|id| crate::vps::valid_id(id))
}

fn bind_early(rows: &mut Vec<Stored>, profile: &str, token: Option<&str>) {
    let Some(key) = maintenance_install(profile).and_then(|id| initiator(id, token)) else {
        return;
    };
    let verified: std::collections::HashSet<_> = rows
        .iter()
        .filter(|row| row.native && row.profile == profile && row.entry.section == "vps")
        .map(|row| row.entry.id.clone())
        .collect();
    rows.retain_mut(|row| {
        if row.native && row.entry.section == "vps" && row.profile == key {
            if verified.contains(&row.entry.id) {
                return false;
            }
            row.profile = profile.to_owned();
        }
        true
    });
}

pub(crate) async fn setup_attempt<F: Future>(profile: &str, future: F) -> F::Output {
    SETUP.scope((profile.to_owned(), random_id()), future).await
}

pub(crate) async fn connection<F: Future>(id: Option<&str>, future: F) -> F::Output {
    let id = id.filter(|id| crate::vps::valid_id(id)).unwrap_or_default();
    CONNECTION.scope(id.to_owned(), future).await
}
pub(crate) async fn scope<F: Future>(id: &str, future: F) -> F::Output {
    OPERATION.scope(id.to_owned(), future).await
}
pub(crate) fn operation() -> Option<String> {
    OPERATION.try_with(Clone::clone).ok()
}

fn now() -> i64 {
    mw_core::SystemClock.now_utc().timestamp_millis()
}
fn random_id() -> String {
    let mut random = [0u8; 16];
    if getrandom::fill(&mut random).is_err() {
        return now().to_string();
    }
    hex::encode(random)
}

static JOURNAL: OnceLock<Arc<Log>> = OnceLock::new();
tokio::task_local! { static RECOVERY: Option<Arc<Log>>; }

fn journal() -> Option<Arc<Log>> {
    RECOVERY
        .try_with(Clone::clone)
        .unwrap_or_else(|_| JOURNAL.get().cloned())
}

// Возврат восстанавливается под замком прежней папки до выбора рабочей
// базы. Глобальный журнал должен остаться свободным для окончательной папки.
pub(crate) async fn during_return<F: Future>(data: &Path, profile: &str, work: F) -> F::Output {
    let log = Log::previous(data).ok().map(|log| {
        log.set_profile(profile);
        Arc::new(log)
    });
    RECOVERY.scope(log, Box::pin(work)).await
}

const PROFILE_UNAVAILABLE: &str = "profile_unavailable";
const UNAVAILABLE: &str = "Не удалось сохранить часть журнала компьютера. Проверьте свободное место и доступ к папке данных.";

// Связь попыток хранится вместе с итогом, независимо от текстов команд.
#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct HttpsContext {
    pub action: String,
    pub previous: Option<String>,
    pub cause: Option<Box<crate::vps::Issue>>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Entry {
    id: String,
    at: i64,
    section: String,
    message: String,
    failed: bool,
    operation: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    request_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    run: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    https_result: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    https_context: Option<HttpsContext>,
    #[serde(skip_serializing_if = "Option::is_none")]
    previous_operation: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recovered_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    command_result: Option<Box<transcript::CommandResult>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    succeeded: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct Stored {
    profile: String,
    native: bool,
    setup: Option<(String, String)>,
    #[serde(flatten)]
    entry: Entry,
}

#[derive(Serialize)]
pub(crate) struct Report {
    entries: Vec<Entry>,
    privileged: bool,
    notice: Option<String>,
    version: String,
    os: String,
    run: String,
}

struct Log {
    archive: Archive,
    files: std::path::PathBuf,
    last_cleanup: std::sync::atomic::AtomicI64,
    run: String,
    profile: Mutex<String>,
    warning: Mutex<Option<String>>,
}

impl Log {
    fn previous(data: &Path) -> io::Result<Self> {
        let dir = data.join("logs");
        for folder in [&dir, &dir.join("support-desktop")] {
            if folder.try_exists()? && !folder.symlink_metadata()?.is_dir() {
                return Err(io::Error::other("Неверная папка журнала до возврата"));
            }
        }
        Ok(Self::new(&dir))
    }

    fn new(dir: &Path) -> Self {
        Self {
            archive: Archive::new(dir.join("support-desktop")),
            files: dir.join("support-desktop").join("commands"),
            last_cleanup: Default::default(),
            run: random_id(),
            profile: Mutex::new(String::new()),
            warning: Mutex::new(None),
        }
    }
    fn set_profile(&self, profile: &str) {
        *locked(&self.profile) = profile.to_owned();
    }
    fn record(&self, section: &str, operation: &str, failed: bool, message: &str) {
        self.record_native(section, operation, failed, message, None);
    }
    fn native(&self, section: &str, operation: &str, failed: bool, message: &str) -> Stored {
        let profile = if section == "vps" {
            match maintenance_profile() {
                Some(id) if id.is_empty() => INITIATOR.try_with(Clone::clone).unwrap_or_default(),
                Some(id) => id,
                None => locked(&self.profile).clone(),
            }
        } else {
            locked(&self.profile).clone()
        };
        Stored {
            profile,
            native: true,
            setup: SETUP.try_with(Clone::clone).ok(),
            entry: Entry {
                id: random_id(),
                at: now(),
                section: section.to_owned(),
                failed,
                message: message.to_owned(),
                operation: operation.to_owned(),
                request_id: None,
                run: Some(self.run.clone()),
                https_result: false,
                https_context: None,
                previous_operation: None,
                recovered_by: None,
                command_result: None,
                succeeded: false,
            },
        }
    }
    fn record_native(
        &self,
        section: &str,
        operation: &str,
        failed: bool,
        message: &str,
        https_context: Option<HttpsContext>,
    ) {
        let mut event = self.native(section, operation, failed, message);
        event.entry.https_result = https_context.is_some();
        event.entry.https_context = https_context;
        self.save(event);
    }
    fn record_step(
        &self,
        operation: &str,
        message: &str,
        previous: Option<String>,
        succeeded: bool,
    ) {
        let mut event = self.native("vps", operation, false, message);
        event.entry.previous_operation = previous;
        event.entry.succeeded = succeeded;
        self.save(event);
    }
    fn save(&self, event: Stored) {
        if event.native && event.entry.section == "vps" && event.profile.starts_with("pending-") {
            let _ = EARLY.try_with(|pending| pending.borrow_mut().push(event.clone()));
        }
        if self.save_row(event, now()).is_err() {
            *locked(&self.warning) = Some(UNAVAILABLE.into());
        }
    }
    fn save_row(&self, event: Stored, at: i64) -> io::Result<()> {
        // Сегмент архива вмещает 1 МиБ с учётом JSON-экранирования.
        // Крупные сообщения пишем целиком тем же способом, что журнал запуска.
        if event.entry.message.len() > 128 * 1024 {
            return self.store_file(&format!("large-{}.json", random_id()), &event);
        }
        self.archive.append(&[serde_json::to_value(event)?], at)
    }
    fn append(&self, entries: Vec<Entry>, profile: &str) -> io::Result<()> {
        let at = now();
        let mut rows = Vec::new();
        for e in entries {
            if !matches!(
                e.section.as_str(),
                "network" | "api" | "phone" | "app" | "vps"
            ) || e.https_result
                || e.https_context.is_some()
                || e.succeeded
                || e.previous_operation.is_some()
                || e.recovered_by.is_some()
                || e.command_result.is_some()
                || !crate::vps::valid_id(&e.id)
                || e.run.as_ref().is_some_and(|id| !crate::vps::valid_id(id))
                || e.request_id
                    .as_ref()
                    .is_some_and(|id| !crate::vps::valid_id(id))
                || e.operation.len() > 128
                || !e
                    .operation
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
                || e.at > at + 60_000
                || e.at < at - 7 * 86_400_000
            {
                return Err(io::Error::other("Неверное событие журнала"));
            }
            rows.push(Stored {
                profile: profile.to_owned(),
                native: false,
                setup: None,
                entry: e,
            });
        }
        for row in rows {
            self.save_row(row, at)?;
        }
        Ok(())
    }
    // Владелец после переноса читает журнал одной и той же базы. Приглашение
    // на другой сервер с таким же номером базы само по себе этого права не даёт.
    fn history(
        &self,
        data: &Path,
        profile: &str,
        owner: bool,
    ) -> io::Result<(Vec<Stored>, Vec<String>)> {
        let (mut rows, mut warnings) = self.load()?;
        let database = if crate::vps::valid_id(profile) {
            profile
        } else if owner
            && let Some((install, db)) =
                profile.strip_prefix("vps-").and_then(|s| s.split_once('-'))
            && crate::vps::valid_id(db)
            && crate::vps::archived_installation(data)
                .ok()
                .flatten()
                .as_deref()
                == Some(install)
        {
            for row in &mut rows {
                if row.profile == db {
                    row.profile = profile.to_owned();
                }
            }
            db
        } else {
            return Ok((rows, warnings));
        };

        // Каждый возврат меняет папку данных. Идём только по подтверждённым
        // переходам. Сами файлы остаются у места записи, вместе с отметками ротации.
        let mut current = data;
        loop {
            let (previous, installation, transfer) = match crate::vps::journal_parent(current) {
                Ok(Some(link)) => link,
                Ok(None) => break,
                Err(_) => {
                    warnings
                        .push("Не удалось проверить связь с журналом до возврата с VPS.".into());
                    break;
                }
            };
            let older = Self::previous(previous)
                .and_then(|source| source.load().map(|rows| (source, rows)));
            let (source, (old, previous_warnings)) = match older {
                Ok(result) => result,
                Err(e) => {
                    warnings.push(format!("Недоступен журнал до возврата с VPS · {e}"));
                    break;
                }
            };
            if source.archive.incomplete()
                || locked(&source.warning).is_some()
                || !previous_warnings.is_empty()
            {
                warnings.push("Журнал до возврата с VPS прочитан частично.".into());
            }
            let remote = format!("vps-{installation}-{database}");
            let legacy = format!("vps-legacy-{installation}");
            // У новой пустой мастерской не было общей локальной базы.
            // После подтверждённого возврата берём только её шаги установщика.
            let verified = old
                .iter()
                .any(|row| row.native && row.entry.section == "vps" && row.profile == remote);
            for mut row in old {
                let setup = verified
                    && row
                        .setup
                        .as_ref()
                        .is_some_and(|(id, _)| id == &installation);
                let technical = row.native
                    && row.entry.section == "vps"
                    && (setup || row.profile == legacy && row.setup.is_none());
                if row.profile == remote || (transfer && row.profile == database) || technical {
                    row.profile = profile.to_owned();
                    row.setup = None;
                    rows.push(row);
                }
            }
            if !transfer {
                break;
            }
            current = previous;
        }
        rows.sort_by_key(|row| row.entry.at);
        Ok((rows, warnings))
    }
    fn load(&self) -> io::Result<(Vec<Stored>, Vec<String>)> {
        let mut warnings = Vec::new();
        let mut rows: Vec<Stored> = self
            .archive
            .read(now())?
            .into_iter()
            .filter_map(|row| serde_json::from_value(row).ok())
            .collect();
        if let Err(error) = self.load_files(&mut rows, &mut warnings) {
            warnings.push(format!("Часть файлов журнала недоступна · {error}"));
        }
        rows.sort_by_key(|row| row.entry.at);
        Ok((rows, warnings))
    }
}

fn select(entries: &[Stored], profile: &str, admin: bool, setup: Option<&str>) -> Vec<Entry> {
    if let Some(install) = profile.strip_prefix("vps-legacy-") {
        return entries
            .iter()
            .filter(|row| {
                admin
                    && crate::vps::valid_id(install)
                    && row.native
                    && row.profile == profile
                    && row.setup.is_none()
                    && row.entry.section == "vps"
            })
            .map(|row| row.entry.clone())
            .collect();
    }
    let mut output = Vec::new();
    let last_setup = entries
        .iter()
        .rev()
        .filter_map(|row| row.setup.as_ref())
        .find(|(id, _)| Some(id.as_str()) == setup);
    let last_startup = entries.iter().rev().find(|row| {
        row.native && row.profile.is_empty() && row.entry.section == "app" && row.entry.failed
    });
    for row in entries {
        let e = &row.entry;
        let same_profile = admin && !profile.is_empty() && row.profile == profile;
        let setup_event = row.native
            && e.section == "vps"
            && last_setup.is_some()
            && (row.setup.as_ref() == last_setup
                || admin
                    && row
                        .setup
                        .as_ref()
                        .is_some_and(|(id, _)| Some(id.as_str()) == setup));
        let startup = last_startup.is_some_and(|last| std::ptr::eq(row, last));
        if same_profile || setup_event || startup {
            output.push(e.clone());
        }
    }
    output
}

pub(crate) fn observe_remote(profile: &str) {
    if let Some(log) = JOURNAL.get() {
        log.set_profile(profile)
    }
}
pub(crate) fn known_remote(prefix: &str) -> Option<String> {
    let profile = locked(&JOURNAL.get()?.profile).clone();
    profile.starts_with(prefix).then_some(profile)
}

pub(crate) fn initialize(dir: &Path) {
    let log = Log::new(dir);
    log.expire_files();
    let _ = JOURNAL.set(Arc::new(log));
}

/// Файл crash.txt уже записан. Не ждём блокировку, если сама запись вызвала панику.
pub(crate) fn crash(entry: &str) {
    if let Some(log) = JOURNAL.get()
        && !log.archive.busy()
        && log.profile.try_lock().is_ok()
        && log.warning.try_lock().is_ok()
    {
        app(true, entry);
    }
}

pub(crate) fn app(failed: bool, message: impl AsRef<str>) {
    if let Some(log) = JOURNAL.get() {
        log.record("app", &log.run, failed, message.as_ref());
    }
}

pub(crate) fn vps(operation: &str, failed: bool, message: impl Into<String>) {
    if let Some(log) = journal() {
        log.record("vps", operation, failed, &message.into());
    }
}

pub(crate) fn https_result(operation: &str, failed: bool, message: &str, context: HttpsContext) {
    if let Some(log) = journal() {
        log.record_native("vps", operation, failed, message, Some(context));
    }
}

pub(crate) fn vps_step(message: &str, previous: Option<String>, succeeded: bool) {
    if let Some(id) = operation()
        && let Some(log) = journal()
    {
        log.record_step(&id, message, previous, succeeded);
    }
}

pub(crate) fn network_success(message: String) {
    if operation().is_some() {
        vps_step(&message, None, true);
    } else {
        network(false, message);
    }
}

pub(crate) fn network(failed: bool, message: impl Into<String>) {
    let message = message.into();
    if failed || cfg!(test) {
        let _ = TRACE.try_with(|events| events.borrow_mut().push(message.clone()));
    }
    if let Some(id) = operation() {
        vps(&id, failed, message);
    } else if failed && let Some(log) = journal() {
        let id = CONNECTION
            .try_with(Clone::clone)
            .unwrap_or_else(|_| random_id());
        if !id.is_empty() {
            log.record("network", &id, true, &message);
        }
    }
}

tokio::task_local! {static TRACE:std::cell::RefCell<Vec<String>>;}
pub(crate) async fn capture<F: Future>(future: F) -> (F::Output, String) {
    TRACE
        .scope(Default::default(), async {
            let out = future.await;
            (out, TRACE.with(|v| v.take().join("\n")))
        })
        .await
}

pub(crate) async fn started(net: &Network, url: &str) {
    if let Some(log) = JOURNAL.get()
        && let Some(profile) = net.support_profile().await
    {
        log.set_profile(&profile);
        app(
            false,
            format!("Запущен MyWork {} · {url}", mw_server::product_version()),
        );
    }
}

fn matches_database(profile: &str, database: Option<&str>) -> bool {
    database.is_none_or(|id| crate::vps::valid_id(id) && profile.rsplit('-').next() == Some(id))
}

#[tauri::command]
pub(crate) async fn support_append(
    net: State<'_, Arc<Network>>,
    entries: Vec<Entry>,
    database: Option<String>,
) -> Result<(), String> {
    if entries.len() > 100 {
        return Err("Слишком много событий".into());
    }
    let profile = net.support_profile().await.ok_or(PROFILE_UNAVAILABLE)?;
    if !matches_database(&profile, database.as_deref()) {
        return Err(PROFILE_UNAVAILABLE.into());
    }
    let log = JOURNAL.get().ok_or(UNAVAILABLE)?;
    if crate::vps::valid_id(&profile) {
        log.set_profile(&profile);
    }
    tokio::task::spawn_blocking(move || log.append(entries, &profile))
        .await
        .map_err(|_| UNAVAILABLE)?
        .map_err(|_| UNAVAILABLE.to_owned())
}

async fn authorized_profile(net: &Network, token: Option<&str>) -> Option<String> {
    tokio::time::timeout(
        std::time::Duration::from_secs(3),
        connection(None, net.support_authorized_profile(token)),
    )
    .await
    .ok()
    .flatten()
}

#[tauri::command]
pub(crate) async fn support_read(
    controller: State<'_, Arc<crate::vps::Controller>>,
    net: State<'_, Arc<Network>>,
    token: Option<String>,
) -> Result<Report, String> {
    let log = JOURNAL.get().ok_or(UNAVAILABLE)?;
    let mut profile = authorized_profile(&net, token.as_deref())
        .await
        .unwrap_or_default();
    let mut remote_notice = None;
    if profile.starts_with("vps-")
        || crate::vps::valid_id(&profile)
        || crate::vps::unfinished_setup(net.vps_dir()).is_some()
    {
        remote_notice = match tokio::time::timeout(std::time::Duration::from_secs(20),
            controller.sync_journals(&net, &profile)).await {
                Ok(Ok(())) => None,
                Ok(Err(error)) => Some(error),
                Err(_) => Some("Чтение журналов VPS прервано по времени. Загрузка продолжится при следующем открытии.".into())
            };
    }
    let data = net.vps_dir().to_owned();
    let scope = profile.clone();
    let peer = net.vps_peer().await;
    let (mut records, read_warnings) = tokio::task::spawn_blocking(move || {
        let owner = peer.as_ref().is_some_and(|p| crate::vps::owner(&data, p));
        log.history(&data, &scope, owner)
    })
    .await
    .map_err(|_| UNAVAILABLE)?
    .map_err(|_| UNAVAILABLE)?;
    // За время чтения больших файлов могли отозвать доступ или сменить базу.
    if !profile.is_empty()
        && authorized_profile(&net, token.as_deref()).await.as_ref() != Some(&profile)
    {
        profile.clear();
    }
    let admin = !profile.is_empty();
    let mut setup = crate::vps::unfinished_setup(net.vps_dir());
    if let Some(peer) = net.vps_peer().await
        && let Some(transport) = peer.vps
    {
        if profile.starts_with(&format!("vps-{}-", transport.id())) {
            setup = Some(transport.id().to_owned());
        } else if setup.is_none() {
            // До входа на действующем VPS доступны только технические шаги
            // последнего восстановления соединения.
            setup = Some(format!("unlock-{}", transport.id()));
        }
    }
    if admin {
        bind_early(&mut records, &profile, token.as_deref());
    }
    let entries = select(&records, &profile, admin, setup.as_deref());
    let notices = [
        locked(&log.warning).clone(),
        log.archive
            .incomplete()
            .then(|| "Часть событий пропущена при чтении или вытеснена по размеру журнала.".into()),
        (!admin).then(|| {
            "История других сеансов недоступна без подтверждения прав администратора.".into()
        }),
        remote_notice.filter(|_| admin),
    ]
    .into_iter()
    .flatten()
    .chain(read_warnings)
    .collect::<Vec<_>>();
    let notice = (!notices.is_empty()).then(|| notices.join("\n"));
    Ok(Report {
        entries,
        privileged: admin,
        notice,
        version: mw_server::product_version().to_owned(),
        os: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        run: log.run.clone(),
    })
}
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_read_warning_disappears_once_the_journal_is_readable() {
        let home = tempfile::tempdir().unwrap();
        let log = Log::new(home.path());
        let lost = "Не удалось записать событие";
        *locked(&log.warning) = Some(lost.into());
        std::fs::create_dir_all(&log.files).unwrap();
        let broken = log.files.join(format!("{}.json", "ab".repeat(16)));
        std::fs::write(&broken, b"{").unwrap();
        let read = || log.history(home.path(), "", false).unwrap();
        let (_, warnings) = read();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("Не удалось прочитать файл журнала"));
        log.pending("example", "", None).unwrap();
        assert_eq!(locked(&log.warning).as_deref(), Some(lost));
        std::fs::remove_file(broken).unwrap();
        assert!(read().1.is_empty());
        assert_eq!(locked(&log.warning).as_deref(), Some(lost));
    }

    #[tokio::test]
    async fn journal_switch_rejects_mismatched_and_locked_profiles_separately_from_io() {
        use tauri::Manager;
        for (_, db) in mw_db::testing::all_backends().await {
            let home = tempfile::tempdir().unwrap();
            let core = mw_core::Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
                .await
                .unwrap();
            let database = core.support_scope();
            let net = Network::start(
                home.path(),
                home.path(),
                Some(core),
                crate::network::Settings::default(),
            )
            .await;
            let app = tauri::test::mock_app();
            app.manage(net.clone());
            assert_eq!(net.support_profile().await, Some(database.clone()));
            let submit = |id| support_append(app.state(), vec![], Some(id));
            assert_eq!(
                submit("11".repeat(16)).await,
                Err("profile_unavailable".into())
            );
            let _hold = net.reserve_vps(None, false).await.unwrap();
            assert_eq!(submit(database).await, Err("profile_unavailable".into()));
            assert!(net.support_authorized_profile(None).await.is_none());
        }
    }

    #[test]
    fn https_context_survives_restart_and_is_not_accepted_from_ui() {
        let home = tempfile::tempdir().unwrap();
        let log = Log::new(home.path());
        let id = "ab".repeat(16);
        let old = "cd".repeat(16);
        let context = json!({"action":"publish","previous":old,
            "cause":{"source":"workstation","stage":"tcp","code":"timeout","resource":"192.0.2.16:8443","checked_at":12,"expected":null,"actual":null}});
        let value = json!({"profile":"A","native":true,"at":now(),"operation":id,"id":id,"section":"vps","failed":true,
            "message":"Публикация","httpsResult":true,"httpsContext":context});
        log.archive.append(&[value], now()).unwrap();
        let rows = Log::new(home.path()).load().unwrap().0;
        let mut shown = select(&rows, "A", true, None);
        assert_eq!(shown.len(), 1);
        assert_eq!(
            serde_json::to_value(&shown[0]).unwrap()["httpsContext"],
            context
        );
        shown[0].https_result = false;
        assert!(log.append(shown, "A").is_err());
    }

    #[tokio::test]
    async fn journal_switch_keeps_only_native_https_results_after_reopening() {
        let home = tempfile::tempdir().unwrap();
        let log = Log::new(home.path());
        let setup = "ac".repeat(16);
        let operation = "bc".repeat(16);
        setup_attempt(&setup, async {
            log.record("vps", &operation, false, "Начало");
            log.record_native(
                "vps",
                &operation,
                true,
                "HTTPS pending · tcp/timeout",
                Some(HttpsContext {
                    action: "publish".into(),
                    previous: Some("ee".repeat(16)),
                    cause: None,
                }),
            );
        })
        .await;
        let rows = Log::new(home.path()).load().unwrap().0;
        for admin in [false, true] {
            let selected = select(&rows, "workshop", admin, Some(&setup));
            let entries = serde_json::to_value(&selected).unwrap();
            assert!(entries[0].get("httpsResult").is_none());
            assert_eq!(entries[1]["operation"], operation);
            assert_eq!(entries[1]["httpsResult"], true);
            assert_eq!(entries[1]["httpsContext"]["previous"], "ee".repeat(16));
            assert_eq!(entries[1]["failed"], true);
            assert!(log.append(selected, "workshop").is_err());
        }
        assert_eq!(log.load().unwrap().0.len(), 2);
    }

    #[tokio::test]
    async fn support_after_restart_separates_profiles_and_preserves_a_failed_publication() {
        let home = tempfile::tempdir().unwrap();
        let log = Log::new(home.path());
        let id = "ab".repeat(16);
        log.set_profile("local-A");
        setup_attempt(&id, async {
            log.record("vps", &id, true, "Прошлая попытка")
        })
        .await;
        setup_attempt(&id, async {
            log.record(
                "vps",
                &id,
                true,
                "TLS 192.0.2.3:8443 · сертификат просрочен",
            );
        })
        .await;
        log.record("app", "saving", true, "Заказ 123");
        log.set_profile("local-B");
        log.record("app", "saving", true, "Заказ 456");
        let archive = Log::new(home.path());
        let entries = archive.load().unwrap().0;
        let read = |key: &str, admin: bool, setup: Option<&str>| {
            let selected = select(&entries, key, admin, setup);
            selected
                .into_iter()
                .map(|e| e.message)
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert_eq!(read("local-B", true, None), "Заказ 456");
        assert!(read("local-A", false, None).is_empty());
        let before = read("local-A", false, Some(&id));
        assert!(before.contains("сертификат просрочен"));
        assert!(!before.contains("Прошлая попытка"));
        assert!(!before.contains("Заказ"));
        let after = read("remote-C", true, Some(&id));
        assert!(after.contains("192.0.2.3:8443"));
        assert!(after.contains("Прошлая попытка"));
        assert!(!after.contains("Заказ"));
        assert!(read("local-A", true, None).contains("Заказ 123"));
    }

    #[test]
    fn long_diagnostic_output_survives_a_restart_with_its_last_line() {
        let home = tempfile::tempdir().unwrap();
        let log = Log::new(home.path());
        let text = format!(
            "{}\nПоследняя строка · nginx: проверка завершена",
            "Строка\n".repeat(150000)
        );
        log.record("vps", &"ab".repeat(16), true, &text);
        let rows = Log::new(home.path()).load().unwrap().0;
        assert_eq!(rows[0].entry.message.len(), text.len());
        assert_eq!(rows[0].entry.message, text);
    }

    #[test]
    fn support_ui_preserves_messages_but_cannot_forge_recovery_events() {
        let home = tempfile::tempdir().unwrap();
        let log = Log::new(home.path());
        log.set_profile("workshop");
        let id = "bc".repeat(16);
        let message = format!(
            "Ошибка 409\ntoken=лексема · путь /intake-drafts/abc-42 · {}",
            "ab".repeat(32)
        );
        let raw = json!({"at":now(),"operation":id,"id":id,"section":"vps","failed":true,"message":message});
        let entry: Entry = serde_json::from_value(raw).unwrap();
        log.append(vec![entry], "workshop").unwrap();
        let saved = log.load().unwrap().0;
        assert!(select(&saved, "workshop", false, Some(&id)).is_empty());
        let shown = select(&saved, "workshop", true, None);
        assert_eq!(shown[0].message, message);
    }

    #[test]
    fn late_database_events_are_rejected_after_switching_workshops() {
        let first = "ab".repeat(16);
        let other = "ef".repeat(16);
        let profile = format!("lan-same-{first}");
        assert!(matches_database(&profile, Some(&first)));
        assert!(!matches_database(&profile, Some(&other)));
        assert!(!matches_database(&first, Some(&other)));
    }

    #[tokio::test]
    async fn vps_maintenance_denies_missing_or_empty_scope() {
        for invalid in [None, Some(String::new())] {
            maintenance(async {
                assert_eq!(authorize_maintenance(invalid), Err("denied".into()));
            })
            .await;
        }
    }

    #[test]
    fn vps_legacy_scope_excludes_ui_other_operations_and_setup_before_login() {
        let home = tempfile::tempdir().unwrap();
        let log = Log::new(home.path());
        let id = "ab".repeat(16);
        let profile = format!("vps-legacy-{id}");
        let op = "11".repeat(16);
        log.set_profile(&profile);
        log.record("vps", &op, true, "Проверка HTTPS");
        log.record("network", &op, true, "Событие из сети");
        let ui=serde_json::from_value(json!({"at":now(),"operation":op,"id":op,"section":"vps","failed":true,"message":"Событие интерфейса"})).unwrap();
        log.append(vec![ui], &profile).unwrap();
        let entries = Log::new(home.path()).load().unwrap().0;
        assert!(select(&entries, &profile, false, Some(&id)).is_empty());
        assert!(select(&entries, &format!("vps-{id}-{op}"), true, None).is_empty());
        let shown = select(&entries, &profile, true, None);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].message, "Проверка HTTPS");
    }

    #[test]
    fn support_maintenance_is_never_an_unfinished_setup() {
        let dir = tempfile::tempdir().unwrap();
        let log = Log::new(dir.path());
        log.set_profile("local-A");
        let id = "aa".repeat(16);
        log.record("vps", &id, true, "Ошибка копии");
        let rows = log.load().unwrap().0;
        assert!(select(&rows, "local-A", false, Some(&id)).is_empty());
        assert!(select(&rows, "remote-B", true, Some(&id)).is_empty());
    }

    #[tokio::test]
    async fn vps_after_restart_maintenance_never_inherits_a_previous_database() {
        let home = tempfile::tempdir().unwrap();
        let log = Log::new(home.path());
        let id = "ab".repeat(16);
        let old = format!("vps-legacy-{id}");
        let current = format!("vps-{id}-{}", "ef".repeat(16));
        let other = format!("vps-{id}-{}", "dc".repeat(16));
        log.set_profile(&other);
        for (profile, op) in [(&old, "11".repeat(16)), (&current, "22".repeat(16))] {
            maintenance(async {
                log.record("vps", &op, false, "Проверка прав");
                authorize_maintenance(Some(profile.clone())).unwrap();
                log.record("vps", &op, true, "Сбой подключения по HTTPS");
                assert!(authorize_maintenance(Some(other.clone())).is_err());
            })
            .await;
        }
        let rows = Log::new(home.path()).load().unwrap().0;
        for (profile, op) in [(&old, "11".repeat(16)), (&current, "22".repeat(16))] {
            let shown = select(&rows, profile, true, None);
            assert_eq!(shown.len(), 1);
            assert_eq!(shown[0].operation, op);
        }
        assert!(select(&rows, &other, true, None).is_empty());
        assert!(select(&rows, "", false, Some(&id)).is_empty());
    }

    #[tokio::test]
    async fn journal_resumes_raw_file_without_replaying_before_confirmed_scope() {
        let dir = tempfile::tempdir().unwrap();
        let log = Log::new(dir.path());
        let profile = format!("vps-{}-{}", "ad".repeat(16), "01".repeat(16));
        let id = "bc".repeat(16);
        let trace = "cd".repeat(16);
        let capture = scope(
            &id,
            maintenance(async {
                authorize_maintenance(Some(profile.clone())).unwrap();
                log.begin_remote(&trace, "publish", "host-A").unwrap()
            }),
        )
        .await;
        let body = format!(
            "{}\n{}\n{}\n{}\n",
            json!({"message":"Начало","failed":false,"at_ms":11,"trace":trace,"action":"publish"}),
            json!({"message":"вывод - 1","stream":"stdout","failed":false,"at_ms":12}),
            json!({"message":"вывод - 2","stream":"stderr","failed":false,"at_ms":13}),
            json!({"message":"готово","failed":false,"at_ms":14,"done":true})
        );
        let cut = body.find("вывод - 2").unwrap() + 1;
        let mut out = capture.open_tail(&log.files).unwrap();
        std::io::Write::write_all(&mut out, &body.as_bytes()[..cut]).unwrap();
        drop(out);
        drop(log);
        let log = Log::new(dir.path());
        let rows = log.load().unwrap().0;
        assert!(select(&rows, "another", true, None).is_empty());
        assert!(select(&rows, &profile, false, None).is_empty());
        let shown = select(&rows, &profile, true, None);
        assert!(shown.iter().any(|s| s.message.contains("вывод - 1")));
        assert!(shown.iter().any(|s| s.message.contains("не подтверждено")));
        assert!(log.pending("host-B", &profile, None).unwrap().is_empty());
        assert!(log.pending("host-A", "another", None).unwrap().is_empty());
        let saved = log
            .pending("host-A", &profile, None)
            .unwrap()
            .pop()
            .unwrap();
        let mut out = saved.open_tail(&log.files).unwrap();
        assert_eq!(out.metadata().unwrap().len(), cut as u64);
        std::io::Write::write_all(&mut out, &body.as_bytes()[cut..]).unwrap();
        drop(out);
        let shown = select(&log.load().unwrap().0, &profile, true, None);
        assert!(shown.iter().all(|e| e.operation == id));
        for part in ["вывод - 1", "вывод - 2"] {
            assert_eq!(shown.iter().filter(|e| e.message.contains(part)).count(), 1);
        }
        assert!(!shown.iter().any(|s| s.message.contains("не подтверждено")));
        assert!(log.pending("host-A", &profile, None).unwrap().is_empty());
    }

    #[tokio::test]
    async fn unavailable_remote_file_ends_without_retries_and_keeps_live_output() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let log = Arc::new(Log::new(dir.path()));
        log.set_profile("example");
        let mut trace = log
            .begin_remote(&"ad".repeat(16), "install", "host")
            .unwrap();
        let mut out = trace.open_tail(&log.files).unwrap();
        writeln!(
            out,
            "{}",
            json!({"message":"первые байты","failed":false,"at_ms":100})
        )
        .unwrap();
        drop(out);
        log.relay("install", async {
            for item in [
                json!({"message":"дальше по SSH","failed":false,"at_ms":101,"stream":"stdout"}),
                json!({"message":"конец","failed":false,"at_ms":102,"done":true}),
            ] {
                assert!(transcript::inline(format!("{item}\n").as_bytes()));
            }
        })
        .await;
        trace.finish_locally(&log, "Файл VPS обрывается").unwrap();
        let log = Log::new(dir.path());
        assert!(log.pending("host", "example", None).unwrap().is_empty());
        let rows = select(&log.load().unwrap().0, "example", true, None);
        for message in ["первые байты", "дальше по SSH", "Файл VPS обрывается"]
        {
            assert_eq!(
                rows.iter().filter(|r| r.message.contains(message)).count(),
                1
            );
        }
        assert!(!rows.iter().any(|r| r.message.contains("не подтверждено")));
    }

    #[test]
    fn long_running_stream_uses_elapsed_server_time_and_preserves_late_output() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let log = Log::new(dir.path());
        let trace = "ba".repeat(16);
        let capture = log.begin_remote(&trace, "install", "host").unwrap();
        let mut out = capture.open_tail(&log.files).unwrap();
        for (stamp, message) in [
            (10, "сразу"),
            (1_200_010, "через 20 минут"),
            (1_199_010, "сдвиг часов"),
        ] {
            writeln!(
                out,
                "{}",
                json!({"message":message,"failed":false,"stream":"stdout","at_ms":stamp})
            )
            .unwrap();
        }
        drop(out);
        let rows = log.load().unwrap().0;
        let late = rows
            .iter()
            .find(|r| r.entry.message.contains("через 20 минут"))
            .unwrap();
        assert_eq!(late.entry.at - rows[0].entry.at, 1_200_000);
        assert!(rows.last().unwrap().entry.at >= late.entry.at);
        assert!(!late.entry.message.contains("сразу"));
    }

    #[tokio::test]
    async fn return_before_startup_uses_the_previous_folder_only_for_this_command() {
        let dir = tempfile::tempdir().unwrap();
        let install = "ad".repeat(16);
        let db = "04".repeat(16);
        let id = "de".repeat(16);
        let profile = format!("vps-{install}-{db}");
        let before = journal().map(|log| log.run.clone());
        during_return(dir.path(), &profile, scope(&id, async {
            vps(&id, false, "Продолжение возврата");
            transcript::inspect("status", async {
                let item = json!({"message":"архив подтверждён","at_ms":200,"failed":false,"done":true});
                assert!(transcript::inline(format!("{item}\n").as_bytes()));
            }).await;
        })).await;
        assert_eq!(journal().map(|log| log.run.clone()), before);
        let rows = Log::new(&dir.path().join("logs")).load().unwrap().0;
        let visible = select(&rows, &profile, true, None);
        assert!(
            visible
                .iter()
                .any(|e| e.message.contains("архив подтверждён"))
        );
        assert!(
            visible
                .iter()
                .any(|e| e.message.contains("Продолжение возврата"))
        );
        assert!(visible.iter().all(|e| e.operation == id));
        assert!(select(&rows, &db, true, None).is_empty());
    }

    #[tokio::test]
    async fn journal_read_only_inspection_keeps_the_stream_locally() {
        let dir = tempfile::tempdir().unwrap();
        let log = Log::new(dir.path());
        let id = "08".repeat(16);
        let profile = "09".repeat(16);
        log.set_profile(&profile);
        scope(
            &id,
            log.inspect("inspect", async {
                let row =
                    json!({"message":"вход проверен","failed":false,"at_ms":12,"stream":"stdout"});
                assert!(transcript::inline(format!("{row}\n").as_bytes()));
            }),
        )
        .await;
        let log = Log::new(dir.path());
        let records = log.load().unwrap().0;
        let entries = select(&records, &profile, true, None);
        assert!(
            entries
                .iter()
                .any(|row| row.message.contains("вход проверен"))
        );
        assert!(
            entries
                .iter()
                .any(|row| row.message.contains("Осмотр прерван"))
        );
        assert!(entries.iter().all(|row| row.operation == id));
        assert!(log.pending("host-A", &profile, None).unwrap().is_empty());
    }

    #[tokio::test]
    async fn journal_preserves_setup_when_reconnected_from_the_same_host() {
        let dir = tempfile::tempdir().unwrap();
        let log = Log::new(dir.path());
        let install = "04".repeat(16);
        let trace = "05".repeat(16);
        setup_attempt(&install, async {
            log.begin_remote(&trace, "install", "host-A").unwrap();
        })
        .await;
        let log = Log::new(dir.path());
        assert!(log.pending("host-A", "", None).unwrap().is_empty());
        assert!(
            log.pending("host-A", "", Some(&"06".repeat(16)))
                .unwrap()
                .is_empty()
        );
        assert!(
            log.pending("host-B", "", Some(&install))
                .unwrap()
                .is_empty()
        );
        let captures = log.pending("host-A", "", Some(&install)).unwrap();
        assert_eq!(captures.len(), 1);
        assert_eq!(captures[0].id(), trace);
        assert!(!select(&log.load().unwrap().0, "", false, Some(&install)).is_empty());
    }

    #[tokio::test]
    async fn confirmed_early_events_follow_only_the_authorized_command_across_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let install = "de".repeat(16);
        let profile = format!("vps-{install}-{}", "01".repeat(16));
        let id = "02".repeat(16);
        during_return(dir.path(), "unrelated", async {
            maintenance_as(&install, Some("example-session"), async {
                vps(&id, true, "Без подтверждения");
            })
            .await;
            maintenance_as(&install, Some("example-session"), async {
                vps(&id, false, "До проверки");
                authorize_maintenance(Some(profile.clone())).unwrap();
                vps(&id, false, "После проверки");
            })
            .await;
        })
        .await;
        let log = Log::new(&dir.path().join("logs"));
        let mut records = log.load().unwrap().0;
        let read = |rows: &[Stored]| {
            select(rows, &profile, true, None)
                .into_iter()
                .map(|e| e.message)
                .collect::<Vec<_>>()
        };
        assert_eq!(read(&records), ["До проверки", "После проверки"]);
        bind_early(&mut records, &profile, Some("example-session"));
        assert_eq!(
            read(&records),
            ["Без подтверждения", "До проверки", "После проверки"]
        );
        assert!(select(&records, "unrelated", true, None).is_empty());
    }

    #[tokio::test]
    async fn journal_before_access_requires_same_session_and_installation() {
        let dir = tempfile::tempdir().unwrap();
        let log = Log::new(dir.path());
        let install = "de".repeat(16);
        let profile = format!("vps-{install}-{}", "01".repeat(16));
        let operation = "af".repeat(16);
        log.set_profile("unrelated");
        maintenance_as(&install, Some("example-session"), async {
            assert_eq!(maintenance_profile(), Some(String::new()));
            log.record("vps", &operation, true, "SSH ошибка при открытии порта");
        })
        .await;
        let archive = Log::new(dir.path());
        let rows = archive.load().unwrap().0;
        assert!(select(&rows, "unrelated", true, None).is_empty());
        for (user, target, expected) in [
            ("example-session", &profile, 1),
            ("another-session", &profile, 0),
            (
                "example-session",
                &format!("vps-{}-{}", "df".repeat(16), "01".repeat(16)),
                0,
            ),
        ] {
            let mut rows = archive.load().unwrap().0;
            bind_early(&mut rows, target, Some(user));
            assert_eq!(select(&rows, target, true, None).len(), expected);
            assert!(select(&rows, target, false, None).is_empty());
        }
    }

    #[test]
    fn worker_result_is_structured_only_for_the_matching_trace_and_action() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let log = Log::new(dir.path());
        log.set_profile("workshop");
        let cause = json!({"source":"server","stage":"proxy","code":"failed","resource":"nginx","checked_at":25});
        let payload = format!(
            "Результат · {}",
            json!({"ok":false,"issue":cause,"error":"proxy"})
        );
        for (n, action, same, stream) in [
            (1, "publish", true, false),
            (2, "publish", false, false),
            (3, "diagnose", true, false),
            (4, "publish", true, true),
        ] {
            let trace = n.to_string().repeat(32);
            let capture = log.begin_remote(&trace, "publish", "host").unwrap();
            let mut out = capture.open_tail(&log.files).unwrap();
            let source = if same { trace.clone() } else { "fe".repeat(16) };
            for row in [
                json!({"message":"Начало","at_ms":1,"failed":false,"action":action,"trace":source}),
                json!({"message":payload,"at_ms":2,"failed":true,"stream":stream.then_some("stdout")}),
                json!({"message":"Запись завершена","at_ms":3,"failed":false,"done":true}),
            ] {
                writeln!(out, "{row}").unwrap();
            }
        }
        let events = select(&log.load().unwrap().0, "workshop", true, None);
        let json = serde_json::to_value(events).unwrap();
        let found = json
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e.get("commandResult").is_some())
            .collect::<Vec<_>>();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0]["commandResult"]["trace"], "1".repeat(32));
        assert_eq!(found[0]["commandResult"]["issue"]["code"], "failed");
        assert_eq!(found[0]["commandResult"]["ok"], false);
        let forged: Entry = serde_json::from_value(found[0].clone().to_owned()).unwrap();
        assert!(log.append(vec![forged], "workshop").is_err());
    }

    #[test]
    fn successful_retry_marks_only_failures_in_the_same_api_check() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let log = Log::new(dir.path());
        let trace = "ec".repeat(16);
        let capture = log.begin_remote(&trace, "activate", "host-A").unwrap();
        let mut out = capture.open_tail(&log.files).unwrap();
        let status = "HTTP 127.0.0.1:8080 · попытка 2 · /api/v1/about · HTTP 401, ожидался 401";
        for item in [
            json!({"message":"Ошибка файлов","failed":true}),
            json!({"message":"HTTP 127.0.0.1:8080 · попытка 1 · Connection reset by peer","failed":true}),
            json!({"message":status,"stream":"stdout","failed":false}),
            json!({"message":"HTTP 127.0.0.1:8080 · попытка 2 · /api/v1/server-info · HTTP 200","failed":false}),
            json!({"message":status,"failed":false}),
            json!({"message":"Потеря соединения","api_attempt":1,"failed":true}),
            json!({"message":"Проверки прошли","api_attempt":2,"failed":false,"success":true}),
            json!({"message":"Нет ответа","api_attempt":1,"failed":true}),
            json!({"message":"Другая проверка","api_attempt":1,"failed":false,"success":true}),
        ] {
            let mut row = item;
            row["at_ms"] = json!(now());
            writeln!(out, "{row}").unwrap();
        }
        drop(out);
        let rows = log.load().unwrap().0;
        let entries = serde_json::to_value(rows).unwrap();
        assert_eq!(entries[2]["recoveredBy"], entries[5]["id"]);
        assert_eq!(entries[6]["recoveredBy"], entries[7]["id"]);
        assert_eq!(entries[2]["failed"], true);
        assert!(entries[1].get("recoveredBy").is_none());
        assert!(entries[8].get("recoveredBy").is_none());
    }

    #[tokio::test]
    async fn history_follows_an_owned_transfer_and_its_confirmed_return_only() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let db = "05".repeat(16);
        let install = "ab".repeat(16);
        let attempt = "cd".repeat(16);
        let remote = format!("vps-{install}-{db}");
        let alt = format!("vps-{}-{db}", "bb".repeat(16));
        let profile = json!({
            "id":install, "phase":"Active", "attempt": attempt, "published":true,
            "proof":{"target":{"ip":"192.0.2.8","port":22,"login":"example"},"fingerprint":"sample"},
            "transfer":true,"publish":true,"remembered":false,"api_port":8080,"tls_port":8443
        });
        let save = |path: &str, value: &serde_json::Value| {
            std::fs::write(data.join(path), value.to_string()).unwrap();
        };
        save("vps.json", &profile);
        let log = Log::new(&data.join("logs"));
        log.set_profile(&db);
        setup_attempt(&attempt, async {
            log.record("vps", &attempt, true, "SSH до переноса");
        })
        .await;
        let ui = json!({"at":now(),"operation":attempt,"id":attempt,"section":"vps","failed":false,"message":"Выбрана сеть"});
        log.append(vec![serde_json::from_value(ui).unwrap()], &db)
            .unwrap();
        log.set_profile(&remote);
        log.record("vps", &install, false, "Возврат с VPS");
        log.set_profile(&alt);
        log.record("vps", &attempt, true, "Другой сервер");
        log.set_profile(&"06".repeat(16));
        log.record("app", &attempt, true, "Чужая база");
        let view = |dir: &Path, scope: &str, owner: bool| {
            let log = Log::new(&dir.join("logs"));
            let rows = log.history(dir, scope, owner).unwrap().0;
            assert!(select(&rows, "", false, None).is_empty());
            select(&rows, scope, true, None)
                .into_iter()
                .map(|e| e.message)
                .collect::<Vec<_>>()
        };
        let all = ["SSH до переноса", "Выбрана сеть", "Возврат с VPS"];
        assert_eq!(view(data, &remote, false), ["Возврат с VPS"]);
        assert_eq!(view(data, &alt, true), ["Другой сервер"]);
        assert_eq!(view(data, &remote, true), all);
        let returned = data.join(format!("vps-return-{attempt}"));
        std::fs::create_dir(&returned).unwrap();
        std::fs::write(returned.join("mywork.db"), []).unwrap();
        assert!(view(&returned, &db, false).is_empty());
        save("vps-local.json", &json!(attempt));
        assert_eq!(view(&returned, &db, false), all);
        assert!(view(&returned, "", false).is_empty());
        assert!(view(&returned, &"07".repeat(16), false).is_empty());
        assert!(view(&returned, &format!("lan-test-{db}"), false).is_empty());
        let mut fresh = profile.clone();
        fresh["transfer"] = json!(false);
        save("vps.json", &fresh);
        setup_attempt(&install, async {
            log.record("vps", &install, false, "Установка пустой мастерской");
            log.record("app", &install, true, "Чужая программа");
        })
        .await;
        assert_eq!(
            view(&returned, &db, false),
            ["Возврат с VPS", "Установка пустой мастерской"]
        );
        assert!(view(&returned, &"07".repeat(16), false).is_empty());
        save("vps-local.json", &json!("ab".repeat(16)));
        assert!(view(&returned, &db, false).is_empty());
    }

    #[tokio::test]
    async fn journal_stores_success_and_previous_attempt_as_data() {
        let home = tempfile::tempdir().unwrap();
        let log = Log::new(home.path());
        log.set_profile("current");
        let id = "aa".repeat(16);
        let prior = "bb".repeat(16);
        log.record_step(&id, "Строка", Some(prior.clone()), true);
        let rows = Log::new(home.path()).load().unwrap().0;
        let data = serde_json::to_value(select(&rows, "current", true, None)).unwrap();
        assert_eq!(data[0]["previousOperation"], prior);
        assert_eq!(data[0]["succeeded"], true);
        let forged: Entry = serde_json::from_value(data[0].clone()).unwrap();
        assert!(log.append(vec![forged], "current").is_err());
    }

    #[tokio::test]
    async fn support_concurrent_operations_are_independent() {
        let read = || async {
            tokio::task::yield_now().await;
            operation()
        };
        let (a, b) = tokio::join!(scope("first", read()), scope("second", read()));
        assert_eq!(a.as_deref(), Some("first"));
        assert_eq!(b.as_deref(), Some("second"));
        assert_eq!(operation(), None);
    }
}
