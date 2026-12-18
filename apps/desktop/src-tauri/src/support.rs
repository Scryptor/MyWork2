//! Локальный журнал рабочего места.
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
            *current = Some(next);
            Ok(())
        })
        .unwrap_or(Ok(()))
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

static JOURNAL: OnceLock<Log> = OnceLock::new();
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
}

#[derive(Serialize, Deserialize)]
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
    run: String,
    profile: Mutex<String>,
    warning: Mutex<Option<String>>,
}

// В архиве одна строка JSON должна помещаться в сегмент 1 МиБ даже при
// экранировании управляющих символов. Итог команды часто в последних строках.
fn limited(raw: &str) -> String {
    const HALF: usize = 64 * 1024;
    if raw.len() <= 2 * HALF {
        return raw.to_owned();
    }
    let start = raw.floor_char_boundary(HALF);
    let end = raw.ceil_char_boundary(raw.len() - HALF);
    format!(
        "{}\n[Пропущено {} байт по размеру записи]\n{}",
        &raw[..start],
        end - start,
        &raw[end..]
    )
}

impl Log {
    fn new(dir: &Path) -> Self {
        Self {
            archive: Archive::new(dir.join("support-desktop")),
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
    fn record_native(
        &self,
        section: &str,
        operation: &str,
        failed: bool,
        message: &str,
        https_context: Option<HttpsContext>,
    ) {
        let at = now();
        let event = Stored {
            profile: if section == "vps" {
                maintenance_profile().unwrap_or_else(|| locked(&self.profile).clone())
            } else {
                locked(&self.profile).clone()
            },
            native: true,
            setup: SETUP.try_with(Clone::clone).ok(),
            entry: Entry {
                id: random_id(),
                at,
                section: section.to_owned(),
                failed,
                message: limited(message),
                operation: operation.to_owned(),
                request_id: None,
                run: Some(self.run.clone()),
                https_result: https_context.is_some(),
                https_context,
            },
        };
        let saved = serde_json::to_value(event)
            .map_err(io::Error::from)
            .and_then(|row| self.archive.append(&[row], at));
        if saved.is_err() {
            *locked(&self.warning) = Some(UNAVAILABLE.into());
        }
    }
    fn append(&self, entries: Vec<Entry>, profile: &str) -> io::Result<()> {
        let at = now();
        let mut rows = Vec::new();
        for mut e in entries {
            if !matches!(
                e.section.as_str(),
                "network" | "api" | "phone" | "app" | "vps"
            ) || e.https_result
                || e.https_context.is_some()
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
            e.message = limited(&e.message);
            rows.push(serde_json::to_value(Stored {
                profile: profile.to_owned(),
                native: false,
                setup: None,
                entry: e,
            })?);
        }
        self.archive.append(&rows, at)
    }
    fn load(&self) -> io::Result<Vec<Stored>> {
        Ok(self
            .archive
            .read(now())?
            .into_iter()
            .filter_map(|row| serde_json::from_value(row).ok())
            .collect())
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
    let _ = JOURNAL.set(Log::new(dir));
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
    if let Some(log) = JOURNAL.get() {
        log.record("vps", operation, failed, &message.into());
    }
}

pub(crate) fn https_result(operation: &str, failed: bool, message: &str, context: HttpsContext) {
    if let Some(log) = JOURNAL.get() {
        log.record_native("vps", operation, failed, message, Some(context));
    }
}

pub(crate) fn network(failed: bool, message: impl Into<String>) {
    let message = message.into();
    if failed || cfg!(test) {
        let _ = TRACE.try_with(|events| events.borrow_mut().push(limited(&message)));
    }
    if let Some(id) = operation() {
        vps(&id, failed, message);
    } else if failed && let Some(log) = JOURNAL.get() {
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

#[tauri::command]
pub(crate) async fn support_read(
    net: State<'_, Arc<Network>>,
    token: Option<String>,
) -> Result<Report, String> {
    let log = JOURNAL.get().ok_or(UNAVAILABLE)?;
    let records = tokio::task::spawn_blocking(move || log.load())
        .await
        .map_err(|_| UNAVAILABLE)?
        .map_err(|_| UNAVAILABLE)?;
    let authorized = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        connection(None, net.support_authorized_profile(token.as_deref())),
    )
    .await
    .ok()
    .flatten();
    let admin = authorized.is_some();
    let profile = authorized.unwrap_or_default();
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
    let entries = select(&records, &profile, admin, setup.as_deref());
    let notice = locked(&log.warning)
        .clone()
        .or_else(|| {
            log.archive.incomplete().then(|| {
                "Часть событий пропущена при чтении или вытеснена по размеру журнала.".into()
            })
        })
        .or_else(|| {
            (!admin).then(|| {
                "История других сеансов недоступна без подтверждения прав администратора.".into()
            })
        });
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
        let rows = Log::new(home.path()).load().unwrap();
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
        let rows = Log::new(home.path()).load().unwrap();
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
        assert_eq!(log.load().unwrap().len(), 2);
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
        let entries = archive.load().unwrap();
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
            "Строка\n".repeat(6000)
        );
        log.record("vps", &"ab".repeat(16), true, &text);
        let rows = Log::new(home.path()).load().unwrap();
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
        let saved = log.load().unwrap();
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
        let entries = Log::new(home.path()).load().unwrap();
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
        let rows = log.load().unwrap();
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
        let rows = Log::new(home.path()).load().unwrap();
        for (profile, op) in [(&old, "11".repeat(16)), (&current, "22".repeat(16))] {
            let shown = select(&rows, profile, true, None);
            assert_eq!(shown.len(), 1);
            assert_eq!(shown[0].operation, op);
        }
        assert!(select(&rows, &other, true, None).is_empty());
        assert!(select(&rows, "", false, Some(&id)).is_empty());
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
