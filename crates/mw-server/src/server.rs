use crate::config::{Config, ServerError, validate_timezone, validate_ui_dir};
use axum::Router;
use mw_api::ApiConfig;
use mw_core::documents::code_render_pool;
use mw_core::{BackupRestoreResult, Core, CoreError, SystemClock};
use sea_orm::DatabaseConnection;
use std::future::{Future, IntoFuture};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::TcpListener;

/// Запущенный, но ещё не обслуживающий запросы сервер: база подключена и мигрирована, порт занят.
pub struct Server {
    core: Core,
    health: crate::health::Run,
    db: DatabaseConnection,
    listener: TcpListener,
    router: Router,
    /// Сколько после сигнала остановки ждать запросы, которые ещё идут.
    grace: std::time::Duration,
}

/// Подключает базу и применяет миграции. Сообщение драйвера сохраняем целиком.
///
/// Для базы папки данных проверяет отметку и остаток прерванного восстановления:
/// подключение могло бы создать пустую базу вместо перенесённой в страховочную копию.
pub(crate) async fn connect_and_migrate(
    config: &Config,
    first_run: bool,
) -> Result<DatabaseConnection, ServerError> {
    let db = connect(config, first_run).await?;
    migrate(&db).await?;
    Ok(db)
}

pub(crate) async fn connect(
    config: &Config,
    first_run: bool,
) -> Result<DatabaseConnection, ServerError> {
    if config.database_url.is_none() {
        mw_core::backups::check_restore_before_open(&config.data_dir)
            .map_err(|e| ServerError::Config(core_message(&e)))?;
    }
    crate::health::require_existing_base(config, first_run)?;
    std::fs::create_dir_all(&config.data_dir).map_err(|source| ServerError::Io {
        context: format!(
            "не удалось создать папку данных {}",
            config.data_dir.display()
        ),
        source,
    })?;
    let url = config.database_url();
    // Строка настройки может идти из окружения. Записываем параметры
    // подключения отдельно от исходного сообщения об ошибке драйвера.
    if config.database_url.is_none() {
        tracing::info!("база данных: {url}");
    } else if let Ok(endpoint) = url::Url::parse(&url) {
        tracing::info!(
            driver = endpoint.scheme(),
            host = endpoint.host_str(),
            port = endpoint.port(),
            user = endpoint.username(),
            path = endpoint.path(),
            "Подключение к базе данных"
        );
    }
    let db = mw_db::connect(&url).await.map_err(|e| {
        ServerError::Database(format!("не удалось подключиться к базе данных: {e}"))
    })?;
    Ok(db)
}

async fn migrate(db: &DatabaseConnection) -> Result<(), ServerError> {
    mw_db::migrate(db).await.map_err(|e| {
        ServerError::Database(format!(
            "не удалось применить миграции (возможно, база создана более новой версией программы): {e}"
        ))
    })
}

/// Пишет в лог часовой пояс предприятия и предупреждает, если заданный явно пояс не применён.
pub(crate) fn log_timezone(core: &Core, requested: Option<&str>) {
    let effective = core.settings().timezone;
    tracing::info!("часовой пояс предприятия: {effective}");
    if let Some(requested) = requested
        && requested != effective
    {
        tracing::warn!(
            "часовой пояс «{requested}» не применён: в базе уже сохранён пояс «{effective}», он меняется в настройках программы"
        );
    }
}

pub(crate) fn system_timezone(config: &Config) -> String {
    config
        .timezone
        .clone()
        .or_else(|| iana_time_zone::get_timezone().ok())
        .unwrap_or_else(|| "UTC".to_string())
}

async fn listen(config: &Config) -> Result<TcpListener, ServerError> {
    if let Some(dir) = &config.ui_dir {
        validate_ui_dir(dir)?;
    }
    if let Some(name) = &config.timezone {
        validate_timezone(name)?;
    }
    // Занятый порт не должен прервать проверку базы или поглотить результат восстановления.
    TcpListener::bind(config.listen)
        .await
        .map_err(|source| ServerError::Listen {
            address: config.listen,
            source,
        })
}

impl Server {
    /// Занимает порт, создаёт папку данных, подключает базу и применяет миграции.
    pub async fn start(config: &Config) -> Result<Server, ServerError> {
        Self::start_with_proxies(config, vec![]).await
    }

    /// Список доверенных прокси применяется и при привязке к локальному адресу.
    pub async fn start_with_proxies(
        config: &Config,
        proxies: Vec<std::net::IpAddr>,
    ) -> Result<Server, ServerError> {
        let listener = listen(config).await?;
        // Ждущее восстановление идёт до подключения базы: подключение создало бы пустую базу.
        let restored = apply_restore_on_start(config).await?;
        let health = crate::health::Run::begin(config, false).await?;
        let db = match connect(config, true).await {
            Ok(db) => db,
            Err(error) => {
                health.record("Unavailable", false)?;
                return Err(error);
            }
        };
        // Запасные шрифты нужны только настоящему серверу и программе (оба стартуют здесь); тесты на
        // `start_with_db` остаются на встроенных шрифтах.
        mw_docs::configure_fonts(mw_docs::FontSources {
            dirs: vec![config.data_dir.join("fonts")],
            system: true,
        });
        let server =
            Server::start_with_restore(config, listener, db, restored, proxies, health).await?;
        // Книга шрифтов собирается в фоне, чтобы первый документ не ждал её.
        tokio::task::spawn_blocking(mw_docs::warm_fonts);
        Ok(server)
    }

    /// То же на уже подключённой базе (тесты).
    pub async fn start_with_db(
        config: &Config,
        db: DatabaseConnection,
    ) -> Result<Server, ServerError> {
        let listener = listen(config).await?;
        let health = crate::health::Run::begin(config, true).await?;
        Server::start_with_restore(config, listener, db, None, vec![], health).await
    }

    async fn start_with_restore(
        config: &Config,
        listener: TcpListener,
        db: DatabaseConnection,
        restored: Option<BackupRestoreResult>,
        proxies: Vec<std::net::IpAddr>,
        health: crate::health::Run,
    ) -> Result<Server, ServerError> {
        health.schema(&db, false).await?;
        migrate(&db).await?;
        health.schema(&db, true).await?;
        let mut core = Core::open(db.clone(), Arc::new(SystemClock), &system_timezone(config))
            .await?
            .with_attachments_dir(config.data_dir.clone())
            .with_restart_check()
            .await?;
        // Файлы уже записанного импорта могут ещё лежать во временной папке.
        let interrupted = finish_interrupted_imports(&core, config).await;
        health.verify(&db).await?;
        if let Err(error) = core.cleanup_order_uploads() {
            tracing::warn!(%error, "не удалось удалить остатки прерванных загрузок");
        }
        if config.database_url.is_none() {
            core = core.with_backups();
            if core.database_kind() == mw_core::DatabaseKind::Sqlite {
                core.clear_restored_sessions().await?;
            }
        }
        if let Some(result) = &restored {
            record_restore(&core, result).await;
        }
        core.recover_label_queue().await?;
        // Шаблоны со своим Typst-кодом строятся процессами-рендерерами; их запасные шрифты — те же,
        // что у сервера.
        let render_pool = config.render_worker.clone().map(|program| {
            code_render_pool(
                program,
                mw_docs::FontSources {
                    dirs: vec![config.data_dir.join("fonts")],
                    system: true,
                },
            )
        });
        if let Some(pool) = &render_pool {
            core = core.with_render_pool(pool.clone());
        }
        log_timezone(&core, config.timezone.as_deref());
        let local_addr = listener.local_addr().map_err(|source| ServerError::Io {
            context: "не удалось узнать адрес сервера".into(),
            source,
        })?;
        let mut api = ApiConfig::for_listen_addr(local_addr)
            .with_trusted_proxies(proxies)
            .with_ui_dir(config.ui_dir.clone());
        if config.database_url.is_some()
            && let Ok(id) = std::env::var("MW_VPS_ID")
        {
            if id.len() != 32 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err(ServerError::Config("Некорректный идентификатор VPS".into()));
            }
            api = api.with_vps_id(id);
        }
        if let Some((id, placed)) = interrupted {
            api = api.with_interrupted_import(id, placed);
        }
        let router = mw_api::router(core.clone(), api);
        tracing::info!("сервер слушает {local_addr}");
        if let Some(pool) = render_pool {
            // Один процесс-рендерер запускается заранее, в фоне: запуск сервера его не ждёт (книга
            // шрифтов системы собирается до минуты).
            tokio::task::spawn_blocking(move || pool.warm());
        }
        health.record("Ready", false)?;
        Ok(Server {
            core,
            health,
            db,
            listener,
            router,
            grace: mw_api::REQUEST_TIMEOUT,
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        // Адрес известен с момента привязки; запасной вариант нужен только для типов.
        self.listener
            .local_addr()
            .unwrap_or_else(|_| SocketAddr::from(([127, 0, 0, 1], 0)))
    }

    pub fn core(&self) -> &Core {
        &self.core
    }

    /// Сколько после сигнала остановки ждать запросы, которые ещё идут (по умолчанию —
    /// `mw_api::REQUEST_TIMEOUT`); короче — для тестов.
    pub fn with_shutdown_grace(mut self, grace: std::time::Duration) -> Server {
        self.grace = grace;
        self
    }

    /// Обслуживает запросы до сигнала `shutdown`, затем закрывает пул базы. После сигнала новые
    /// соединения не принимаются, а запросы, которые ещё идут, получают `with_shutdown_grace` (30 с):
    /// иначе остановка ждала бы без конца запрос без ограничения времени (проверку папки MyWork 2), и
    /// закрытая программа держала бы папку данных. Фоновые задачи (`Core::wait_background`) это не
    /// затрагивает.
    pub async fn serve(
        self,
        shutdown: impl Future<Output = ()> + Send + 'static,
    ) -> Result<(), ServerError> {
        let Server {
            core,
            health,
            db,
            listener,
            router,
            grace,
        } = self;
        let cleanup = spawn_draft_cleanup(core.clone());
        spawn_search_refresh(&core);
        let label_cleanup = spawn_label_cleanup(core.clone());
        let auto_backup = spawn_auto_backup(core.clone());
        let (signalled, on_signal) = tokio::sync::oneshot::channel::<()>();
        let serving = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            shutdown.await;
            let _ = signalled.send(());
        })
        .into_future();
        let deadline = async move {
            match on_signal.await {
                Ok(()) => tokio::time::sleep(grace).await,
                // Сервер завершился сам, без сигнала.
                Err(_) => std::future::pending().await,
            }
        };
        let result = tokio::select! {
            served = serving => served.map_err(|source| ServerError::Io {
                context: "ошибка сервера".into(),
                source,
            }),
            () = deadline => {
                tracing::warn!(
                    "запросы не закончились за {} с после сигнала остановки: сервер останавливается без них",
                    grace.as_secs()
                );
                Ok(())
            }
        };
        cleanup.abort();
        label_cleanup.abort();
        auto_backup.abort();
        // Перенос файлов черновиков, начатый до остановки, доходит до конца раньше закрытия БД.
        // Импорт до начала записи в базу отменяется; срок `BACKGROUND_WAIT` действует только на это.
        // Начатую запись импорта остановка дожидается и после срока: `db.close()` ждёт, пока
        // соединение её транзакции вернётся, то есть фиксации.
        let finished = core.wait_background(BACKGROUND_WAIT).await;
        drop(core);
        if let Err(e) = db.close().await {
            tracing::warn!("не удалось закрыть соединения с базой: {e}");
        } else if finished && result.is_ok() {
            health.record("Ready", true)?;
        }
        tracing::info!("сервер остановлен");
        result
    }
}

/// Текст ошибки ядра для человека: у ошибок проверки — сообщения полей, а не их коды.
pub(crate) fn core_message(error: &CoreError) -> String {
    match error {
        CoreError::Validation(fields) if !fields.is_empty() => fields
            .iter()
            .map(|f| f.message_ru())
            .collect::<Vec<_>>()
            .join("; "),
        other => other.to_string(),
    }
}

/// Выполняет ждущее восстановление (только для базы в папке данных). Ошибка шагов 2–3 — ошибка запуска:
/// отметка остаётся, а базу не подключаем, чтобы не создать пустую. В журнал работы — начало и итог, только
/// с именем копии.
async fn apply_restore_on_start(
    config: &Config,
) -> Result<Option<BackupRestoreResult>, ServerError> {
    if config.database_url.is_some() {
        return Ok(None);
    }
    let Some(pending) = mw_core::backups::pending_restore(&config.data_dir) else {
        return Ok(None);
    };
    let name = pending.copy.name;
    tracing::info!("восстанавливаю данные из копии {name}…");
    let result = mw_core::backups::apply_pending_restore(&config.data_dir)
        .await
        .map_err(|e| {
            tracing::error!(
                "восстановление из копии {name} не закончено, программа не запущена; следующий запуск продолжит"
            );
            ServerError::Config(core_message(&e))
        })?;
    match &result {
        Some(r) if r.ok => tracing::info!(
            "данные восстановлены из копии {name}; прежние данные сохранены в копии «{}»",
            r.safety.as_deref().unwrap_or("-")
        ),
        Some(r) => tracing::warn!(
            "восстановление из копии {name} не выполнено, данные прежние: {}",
            r.error.as_deref().unwrap_or("причина не указана")
        ),
        None => {}
    }
    Ok(result)
}

/// Пишет удавшееся восстановление в журнал действий.
async fn record_restore(core: &Core, result: &BackupRestoreResult) {
    if let Err(e) = core.record_restore(result).await {
        tracing::warn!("восстановление не записано в журнал действий: {e}");
    }
}

/// Разбирает промежуточные папки оборванного импорта (закрыли программу, упал сервер): файлы импорта,
/// уже записанного в базу, ставятся на место, остальные папки удаляются.
async fn finish_interrupted_imports(core: &Core, config: &Config) -> Option<(i64, bool)> {
    let attachments = config.data_dir.join("attachments");
    let cleanup = match mw_legacy::finish_interrupted_imports(core, &attachments).await {
        Ok(cleanup) => cleanup,
        Err(e) => {
            tracing::warn!("промежуточные папки импорта не разобраны: {e}");
            return None;
        }
    };
    for dir in &cleanup.placed {
        tracing::info!(
            "файлы прерванного импорта поставлены на место: {}",
            dir.display()
        );
    }
    for dir in &cleanup.removed {
        tracing::info!(
            "удалена промежуточная папка прерванного импорта: {}",
            dir.display()
        );
    }
    for dir in &cleanup.kept {
        tracing::warn!(
            "промежуточная папка импорта оставлена (файлы не поставлены на место): {}",
            dir.display()
        );
    }
    cleanup
        .interrupted_id
        .map(|id| (id, !cleanup.placed.is_empty()))
}

/// Сколько ждать фоновые задачи при остановке, прежде чем закрыть базу.
/// Сроки остановки в deploy/ должны превышать сумму REQUEST_TIMEOUT и BACKGROUND_WAIT.
const BACKGROUND_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// Периодический обход живёт столько же, сколько HTTP-сервер. Пауза между
/// проходами не должна занимать очередь фоновых записей перед обновлением.
fn spawn_label_cleanup(core: Core) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            if let Err(error) = core.sweep_label_queue().await {
                tracing::warn!(
                    "не удалось проверить очередь этикеток: {}",
                    core_message(&error)
                );
            }
        }
    })
}

/// Перед повторной попыткой освобождаем сервер от нагрузки. Остановка прерывает
/// и паузу после ошибки, и сам проход на границе порций.
fn spawn_search_refresh(core: &Core) {
    let worker = core.clone();
    core.spawn_background(async move {
        let shutdown = worker.shutdown_token();
        loop {
            tracing::debug!("проверка версии поискового индекса");
            match worker.refresh_search_index().await {
                Ok(None) => break,
                Ok(Some(stats)) => {
                    tracing::info!(
                        clients = stats.clients,
                        orders = stats.orders,
                        stock_items = stats.stock_items,
                        "поисковый индекс обновлён"
                    );
                    break;
                }
                Err(error) => tracing::warn!(
                    "не удалось обновить поисковый индекс, повтор через минуту: {}",
                    core_message(&error)
                ),
            }
            tokio::select! {
                () = shutdown.cancelled() => break,
                () = tokio::time::sleep(std::time::Duration::from_secs(60)) => {}
            }
        }
    });
}

/// Срок жизни черновика приёма с вложениями.
const DRAFT_TTL_HOURS: i64 = 24;
/// Как часто убирать просроченные черновики.
const DRAFT_CLEANUP_EVERY: std::time::Duration = std::time::Duration::from_secs(3600);

/// Уборка черновиков и непринятых осмотров при запуске и затем раз в час.
pub(crate) fn spawn_draft_cleanup(core: Core) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(DRAFT_CLEANUP_EVERY);
        loop {
            tick.tick().await;
            match core
                .cleanup_drafts(chrono::Duration::hours(DRAFT_TTL_HOURS))
                .await
            {
                Ok(0) => {}
                Ok(n) => tracing::info!("убраны просроченные вложения черновиков: {n}"),
                Err(e) => tracing::warn!("не удалось убрать просроченные черновики: {e}"),
            }
            match core.prune_diagnostics().await {
                Ok(0) => {}
                Ok(n) => tracing::info!("очищены просроченные отчёты диагностики: {n}"),
                Err(_) => tracing::warn!("не удалось очистить просроченные отчёты диагностики"),
            }
        }
    })
}

/// Первая проверка автокопии после запуска: даёт программе подняться и не мешает первым запросам.
const AUTO_BACKUP_FIRST: std::time::Duration = std::time::Duration::from_secs(120);
/// Как часто проверять, нужна ли автокопия (копия делается раз в день, но программу могут держать
/// запущенной сутками).
const AUTO_BACKUP_EVERY: std::time::Duration = std::time::Duration::from_secs(3600);

/// Фоновая автокопия: первая проверка через две минуты, затем раз в час; итог и ошибки идут в лог.
pub(crate) fn spawn_auto_backup(core: Core) -> tokio::task::JoinHandle<()> {
    spawn_auto_backup_every(core, AUTO_BACKUP_FIRST, AUTO_BACKUP_EVERY)
}

fn spawn_auto_backup_every(
    core: Core,
    first: std::time::Duration,
    every: std::time::Duration,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + first, every);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            // Сама копия идёт фоновой задачей ядра: остановка сервера её дождётся или прервёт, а
            // остановка этого цикла (`abort`) копию не обрывает посреди файла.
            let worker = core.clone();
            let job = core.spawn_background(async move { worker.run_auto_backup_if_due().await });
            match job.await {
                Ok(Ok(Some(copy))) => {
                    tracing::info!("автокопия сохранена: {} ({} файлов)", copy.name, copy.files)
                }
                Ok(Ok(None)) => {}
                Ok(Err(e)) => tracing::warn!("автокопия не сделана: {}", core_message(&e)),
                Err(e) => tracing::warn!("автокопия прервана: {e}"),
            }
        }
    })
}

/// Ждёт Ctrl+C или (на unix) SIGTERM.
pub async fn shutdown_signal() {
    let ctrl_c = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    tracing::info!("получен сигнал остановки");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn maintenance_expires_diagnostics_without_another_submission() {
        use chrono::TimeZone;
        use mw_core::{Actor, FixedClock};
        use mw_db::entity::diagnostic;
        use sea_orm::EntityTrait;
        for (_, db) in mw_db::testing::all_backends().await {
            let clock = Arc::new(FixedClock::new(
                chrono::Utc
                    .with_ymd_and_hms(2026, 12, 23, 10, 0, 0)
                    .unwrap(),
            ));
            let c = Core::open(db, clock.clone(), "UTC").await.unwrap();
            let bytes =
                include_bytes!("../../../apps/pc-diagnostics/tests/fixtures/v1/03-keyboard.mwdiag")
                    .to_vec();
            let id = c
                .import_diagnostic(&Actor::unrestricted("Мастер"), None, bytes)
                .await
                .unwrap()
                .id;
            clock.advance(chrono::Duration::days(14));
            let task = spawn_draft_cleanup(c.clone());
            let res = tokio::time::timeout(Duration::from_secs(3), async {
                loop {
                    if diagnostic::Entity::find_by_id(id)
                        .one(c.db())
                        .await
                        .unwrap()
                        .unwrap()
                        .state
                        == "rejected"
                    {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await;
            task.abort();
            assert!(res.is_ok());
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_auto_backup_loop_makes_a_copy_and_stops_on_abort() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            data_dir: dir.path().join("data"),
            database_url: None,
            timezone: Some("UTC".into()),
            ui_dir: None,
            render_worker: None,
        };
        let server = Server::start(&config).await.unwrap();
        let core = server.core().clone();
        let actor = mw_core::Actor::unrestricted("Тест");
        let task = spawn_auto_backup_every(
            core.clone(),
            Duration::from_millis(10),
            Duration::from_secs(3600),
        );
        let mut found = false;
        for _ in 0..200 {
            let copies = core.backup_overview(&actor).await.unwrap().copies;
            if copies.iter().any(|c| c.kind == mw_core::BackupKind::Auto) {
                found = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        task.abort();
        assert!(found, "автокопия не появилась");
        drop(core);
        server.serve(async {}).await.unwrap();
    }
}
