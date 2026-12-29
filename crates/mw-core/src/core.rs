use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use chrono::{NaiveDateTime, SubsecRound, TimeZone};
use sea_orm::{
    AccessMode, ConnectionTrait, DatabaseBackend, DatabaseConnection, DatabaseTransaction,
    IsolationLevel, TransactionOptions, TransactionTrait,
};

use mw_docs::RenderPool;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::auth::MAX_CONCURRENT_PASSWORD_HASHES;
use crate::documents::MAX_CONCURRENT_RENDERS;
use crate::export::MAX_CONCURRENT_EXPORTS;
use crate::gate::BlockingGate;
use crate::settings::{self, AppSettings};
use crate::{Clock, CoreError};

/// Где строятся шаблоны со своим Typst-кодом (`Template::has_code`).
#[derive(Clone, Default)]
pub(crate) enum CodeRenderer {
    /// Нигде: такие документы не строятся (ядро без сервера).
    #[default]
    Missing,
    /// В процессах-рендерерах пула: бесконечный цикл автора обрывается убийством процесса.
    Pool {
        pool: RenderPool,
        workers: BlockingGate,
    },
    /// В процессе ядра — только в тестах.
    #[cfg(any(test, feature = "testing"))]
    InProcess,
}

/// Приложение: БД, часы и кэш настроек. Дёшево клонируется.
#[derive(Clone)]
pub struct Core {
    pub(crate) db: DatabaseConnection,
    pub(crate) restart_check: Option<Arc<crate::health::RestartCheck>>,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) settings: Arc<RwLock<settings::CachedSettings>>,
    /// Вычисления Argon2: каждое занимает ЦП и ~19 МиБ памяти.
    pub(crate) hash_gate: BlockingGate,
    /// Общая очередь загрузок и построения миниатюр.
    pub(crate) photo_gate: BlockingGate,
    /// Распаковка и сравнение отчётов с ограниченной параллельностью.
    pub(crate) diagnostic_gate: BlockingGate,
    pub(crate) diagnostic_reads: Arc<tokio::sync::Semaphore>,
    /// Рендер документов Typst: каждый занимает ЦП и десятки МиБ памяти.
    pub(crate) render_gate: BlockingGate,
    /// Построение файлов выгрузки (Excel): каждое держит в памяти всю книгу.
    pub(crate) export_gate: BlockingGate,
    /// Чтение прайса: одна распакованная книга на все клоны ядра.
    pub(crate) stock_source_gate: BlockingGate,
    /// Где строятся шаблоны со своим Typst-кодом.
    pub(crate) code_renderer: CodeRenderer,
    /// Последние отказы шаблонов этой базы за время работы сервера.
    pub(crate) print_warnings: Arc<crate::document_templates::PrintWarnings>,
    /// Корень папки данных: файлы вложений лежат в `<корень>/attachments`.
    pub(crate) data_dir: Option<PathBuf>,
    /// Где лежат папки ремонтов после смены или объединения клиентов.
    pub(crate) work_folders: Arc<std::sync::Mutex<crate::attachments::FolderIndex>>,
    /// Фоновые задачи, которые нельзя бросать при остановке (перенос файлов черновиков, импорт).
    pub(crate) background: TaskTracker,
    /// Остановка началась (`wait_background`): задачи, которые можно прервать без вреда, прерываются.
    pub(crate) shutdown: CancellationToken,
    /// Сигнал перечитать список после приёма устройства.
    pub(crate) order_creations: tokio::sync::watch::Sender<()>,
    pub(crate) order_updates: tokio::sync::watch::Sender<()>,
    pub(crate) stock_changes: tokio::sync::watch::Sender<()>,
    pub(crate) mobile: Arc<crate::mobile::MobileAccess>,
    pub(crate) labels: Arc<crate::labels::Runtime>,
    /// Общая для локального окна и сетевого хоста граница замены базы.
    replacement: Arc<tokio::sync::RwLock<()>>,
    /// Порядок обновления кэша настроек (см. `Core::commit_with_settings`).
    pub(crate) settings_gate: Arc<tokio::sync::Mutex<()>>,
    /// Резервные копии включены (`with_backups`).
    pub(crate) backups_on: bool,
    /// Общая очередь правок файла настроек, включая выбор настроек MyWork 2.
    pub(crate) backup_settings_gate: Arc<tokio::sync::Mutex<()>>,
    /// Одна копия за раз.
    pub(crate) backup_lock: Arc<tokio::sync::Mutex<()>>,
    /// Итог автокопирования, в том числе когда нет места записать его на диск.
    pub(crate) auto_status: Arc<std::sync::Mutex<Option<crate::backups::AutoStatus>>>,
    /// Ход последней копии с запуска.
    pub(crate) backup_job: Arc<std::sync::Mutex<Option<crate::backups::BackupJob>>>,
}

impl Core {
    /// Если настройки `timezone` ещё нет, сохраняет `system_timezone` (неверное имя → `"UTC"`).
    pub async fn open(
        db: DatabaseConnection,
        clock: Arc<dyn Clock>,
        system_timezone: &str,
    ) -> Result<Core, CoreError> {
        let loaded = settings::ensure_timezone(&db, system_timezone).await?;
        crate::search_index::ensure_index(&db).await?;
        Ok(Core {
            db,
            restart_check: None,
            clock,
            diagnostic_gate: BlockingGate::new(2, "сбой чтения отчёта диагностики"),
            diagnostic_reads: Arc::new(tokio::sync::Semaphore::new(2)),
            settings: Arc::new(RwLock::new(loaded)),
            photo_gate: BlockingGate::new(
                crate::attachments::MAX_CONCURRENT_PHOTOS,
                "сбой обработки фото",
            ),
            hash_gate: BlockingGate::new(
                MAX_CONCURRENT_PASSWORD_HASHES,
                "сбой вычисления хэша пароля",
            ),
            render_gate: BlockingGate::new(MAX_CONCURRENT_RENDERS, "сбой построения документа"),
            export_gate: BlockingGate::new(MAX_CONCURRENT_EXPORTS, "сбой построения файла"),
            stock_source_gate: BlockingGate::new(1, "сбой чтения прайса"),
            code_renderer: CodeRenderer::Missing,
            print_warnings: Arc::default(),
            data_dir: None,
            work_folders: Arc::default(),
            background: TaskTracker::new(),
            shutdown: CancellationToken::new(),
            order_creations: tokio::sync::watch::Sender::new(()),
            order_updates: tokio::sync::watch::Sender::new(()),
            stock_changes: tokio::sync::watch::Sender::new(()),
            mobile: Arc::default(),
            labels: Arc::default(),
            replacement: Arc::default(),
            settings_gate: Arc::new(tokio::sync::Mutex::new(())),
            backups_on: false,
            backup_settings_gate: Arc::default(),
            backup_lock: Arc::new(tokio::sync::Mutex::new(())),
            backup_job: Arc::new(std::sync::Mutex::new(None)),
            auto_status: Arc::new(std::sync::Mutex::new(None)),
        })
    }

    /// Вход при замене ждёт новой базы, чтобы не выдать токен из старой.
    pub async fn hold_api_access(&self) -> tokio::sync::OwnedRwLockReadGuard<()> {
        self.replacement.clone().read_owned().await
    }

    /// От определения сотрудника до конца запроса база должна оставаться одной и той же.
    pub fn try_hold_api_access(&self) -> Result<tokio::sync::OwnedRwLockReadGuard<()>, CoreError> {
        self.replacement.clone().try_read_owned().map_err(|_| {
            CoreError::Unavailable("Идёт замена базы. Дождитесь окончания импорта и войдите снова")
        })
    }

    /// Не начинаем замену поверх запроса со старыми полномочиями и версией заказа.
    pub fn reserve_replacement(&self) -> Result<tokio::sync::OwnedRwLockWriteGuard<()>, CoreError> {
        self.replacement.clone().try_write_owned().map_err(|_| {
            CoreError::Unavailable("База занята. Дождитесь завершения запросов и повторите импорт")
        })
    }

    /// Задаёт папку данных; без неё операции с файлами вложений недоступны.
    pub fn with_attachments_dir(mut self, data_dir: PathBuf) -> Core {
        self.data_dir = Some(data_dir);
        self.work_folders = Arc::default();
        self
    }

    /// Шаблоны со своим Typst-кодом строятся процессами-рендерерами `pool`
    /// ([`crate::documents::code_render_pool`]); без пула такие документы не строятся.
    pub fn with_render_pool(mut self, pool: RenderPool) -> Core {
        self.code_renderer = CodeRenderer::Pool {
            pool,
            workers: BlockingGate::new(MAX_CONCURRENT_RENDERS, "сбой запуска рендерера"),
        };
        self
    }

    /// Шаблоны со своим Typst-кодом строятся в процессе ядра, без процесса-рендерера. Только для
    /// тестов: бесконечный цикл автора здесь ничем не оборвать.
    #[cfg(any(test, feature = "testing"))]
    pub fn with_code_in_process(mut self) -> Core {
        self.code_renderer = CodeRenderer::InProcess;
        self
    }

    /// Папка данных, если сервер её задал.
    pub fn data_dir_path(&self) -> Option<&std::path::Path> {
        self.data_dir.as_deref()
    }

    /// Название СУБД для людей: «SQLite» или «PostgreSQL».
    pub fn database_label(&self) -> &'static str {
        match self.db.get_database_backend() {
            DatabaseBackend::Postgres => "PostgreSQL",
            _ => "SQLite",
        }
    }

    #[cfg(any(test, feature = "testing"))]
    pub fn db(&self) -> &DatabaseConnection {
        &self.db
    }

    /// Местное время предприятия, до секунд. Единственный источник «сейчас» в приложении.
    pub fn now(&self) -> NaiveDateTime {
        self.local_time(self.clock.now_utc())
    }

    /// Момент UTC по местным часам предприятия, до секунд: так же, как записывает `now()`.
    pub(crate) fn local_time(&self, at: chrono::DateTime<chrono::Utc>) -> NaiveDateTime {
        let cache = self.settings.read().unwrap_or_else(|e| e.into_inner());
        Self::in_timezone(at, &cache.base.timezone)
    }

    /// Время команды до открытия старой базы, в системном часовом поясе мастерской.
    pub fn in_timezone(at: chrono::DateTime<chrono::Utc>, timezone: &str) -> NaiveDateTime {
        let tz = settings::parse_timezone(timezone);
        tz.from_utc_datetime(&at.naive_utc())
            .naive_local()
            .trunc_subsecs(0)
    }

    /// Показания часов `Core` в UTC, без перевода в пояс предприятия (интервалы, ограничение попыток).
    pub fn now_utc(&self) -> chrono::DateTime<chrono::Utc> {
        self.clock.now_utc()
    }

    /// Запускает фоновую задачу, которую остановка сервера дождётся (`wait_background`).
    pub fn spawn_background<F>(&self, task: F) -> tokio::task::JoinHandle<F::Output>
    where
        F: std::future::Future + Send + 'static,
        F::Output: Send + 'static,
    {
        self.background.spawn(task)
    }

    /// Не прерываем согласование файла и строки в БД вместе с отменой запроса.
    /// До завершения операции нельзя менять базу или закрывать пул соединений.
    pub(crate) async fn run_detached<T: Send + 'static>(
        &self,
        task: impl std::future::Future<Output = Result<T, CoreError>> + Send + 'static,
    ) -> Result<T, CoreError> {
        let access = self.try_hold_api_access()?;
        self.spawn_background(async move {
            let _guard = access;
            task.await
        })
        .await
        .map_err(|_| CoreError::Internal("Фоновая запись прервана".into()))?
    }

    /// Знак остановки: отменяется в начале `wait_background` и больше не снимается.
    pub fn shutdown_token(&self) -> CancellationToken {
        self.shutdown.child_token()
    }

    /// Ждёт фоновые задачи (перенос файлов черновиков, импорт) не дольше `limit`: вызывается перед
    /// закрытием БД. Сначала отменяет `shutdown_token` — то, что можно прервать без вреда, прерывается.
    /// Зависшая задача не должна держать остановку — по истечении срока пишет предупреждение и
    /// возвращает `false`.
    pub async fn wait_background(&self, limit: std::time::Duration) -> bool {
        self.shutdown.cancel();
        self.background.close();
        let done = tokio::time::timeout(limit, self.background.wait())
            .await
            .is_ok();
        if !done {
            tracing::warn!(
                "фоновые задачи не завершились за {} с: база закрывается без них",
                limit.as_secs_f32()
            );
        }
        self.background.reopen();
        done
    }

    /// Копия настроек из кэша.
    pub fn settings(&self) -> AppSettings {
        let cache = self.settings.read().unwrap_or_else(|e| e.into_inner());
        let now = Self::in_timezone(self.now_utc(), &cache.base.timezone);
        cache.at(now)
    }

    /// Открывает транзакцию для изменения данных. ВСЕ записи в БД обязаны идти через неё
    /// (или через `begin_write_on`, когда `Core` ещё не создан).
    pub(crate) async fn begin_write(&self) -> Result<DatabaseTransaction, CoreError> {
        begin_write_checked(&self.db, self.restart_check.as_deref()).await
    }
}

/// Глобальная блокировка единственного писателя в PostgreSQL: снимается сама при commit/rollback,
/// повторяет поведение SQLite, где писатель всегда один.
const WRITE_LOCK_KEY: i64 = 0x6D77_0001;

/// Единственный способ открыть транзакцию записи.
///
/// В SQLite транзакция начинается в режиме IMMEDIATE: в WAL-режиме с пулом соединений
/// «прочитать, затем записать» в обычной (отложенной) транзакции даёт `SQLITE_BUSY`,
/// который `busy_timeout` не гасит. В PostgreSQL сразу после BEGIN берётся advisory-блокировка
/// `WRITE_LOCK_KEY`, поэтому писатели идут строго по одному, как в SQLite.
pub(crate) async fn begin_write_on(
    db: &DatabaseConnection,
) -> Result<DatabaseTransaction, CoreError> {
    begin_write_checked(db, None).await
}

/// Согласованный снимок для чтения связанных данных несколькими запросами.
pub(crate) async fn read_snapshot(
    db: &DatabaseConnection,
) -> Result<DatabaseTransaction, CoreError> {
    let tx = if db.get_database_backend() == DatabaseBackend::Postgres {
        db.begin_with_config(
            Some(IsolationLevel::RepeatableRead),
            Some(AccessMode::ReadOnly),
        )
        .await?
    } else {
        db.begin().await?
    };
    Ok(tx)
}

pub(crate) async fn begin_write_checked(
    db: &DatabaseConnection,
    restart_check: Option<&crate::health::RestartCheck>,
) -> Result<DatabaseTransaction, CoreError> {
    let tx = match db.get_database_backend() {
        DatabaseBackend::Sqlite => {
            db.begin_with_options(TransactionOptions {
                sqlite_transaction_mode: Some(sea_orm::SqliteTransactionMode::Immediate),
                ..Default::default()
            })
            .await?
        }
        DatabaseBackend::Postgres => {
            // READ COMMITTED явно: при REPEATABLE READ снимок берётся самим запросом блокировки
            // ДО её получения, и писатель не увидит коммит предыдущего владельца блокировки.
            let tx = db
                .begin_with_config(Some(IsolationLevel::ReadCommitted), None)
                .await?;
            if let Some(check) = restart_check {
                check.lock(&tx, WRITE_LOCK_KEY).await?;
            } else {
                tx.execute_unprepared(&format!("SELECT pg_advisory_xact_lock({WRITE_LOCK_KEY})"))
                    .await?;
            }
            tx
        }
        _ => db.begin().await?,
    };
    Ok(tx)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::timeout;

    use super::*;

    /// Остановка отменяет знак и ждёт задачу, запущенную через `spawn_background`.
    #[tokio::test]
    async fn waiting_for_background_cancels_the_token_and_waits_for_tracked_tasks() {
        for (label, db) in mw_db::testing::all_backends().await {
            let core = Core::open(db, Arc::new(crate::SystemClock), "UTC")
                .await
                .unwrap();
            let token = core.shutdown_token();
            let (tx, rx) = tokio::sync::oneshot::channel::<()>();
            let task = core.spawn_background(async move {
                token.cancelled().await;
                rx.await.ok();
            });
            let waiter = {
                let core = core.clone();
                tokio::spawn(async move { core.wait_background(Duration::from_secs(10)).await })
            };
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert!(
                !waiter.is_finished(),
                "{label}: ожидание не дождалось задачи"
            );
            tx.send(()).unwrap();
            assert!(
                timeout(Duration::from_secs(5), waiter)
                    .await
                    .unwrap()
                    .unwrap(),
                "{label}"
            );
            task.await.unwrap();
            assert!(core.shutdown_token().is_cancelled(), "{label}");
        }
    }

    #[tokio::test]
    async fn second_writer_waits_for_first_to_finish() {
        for (label, db) in mw_db::testing::all_backends().await {
            let first = begin_write_on(&db).await.unwrap();
            let db2 = db.clone();
            let mut second = tokio::spawn(async move {
                let tx = begin_write_on(&db2).await.unwrap();
                tx.commit().await.unwrap();
            });
            assert!(
                timeout(Duration::from_millis(300), &mut second)
                    .await
                    .is_err(),
                "{label}: второй писатель не должен начать, пока открыта первая транзакция"
            );
            first.commit().await.unwrap();
            timeout(Duration::from_secs(10), second)
                .await
                .unwrap_or_else(|_| panic!("{label}: второй писатель завис"))
                .unwrap();
        }
    }

    #[tokio::test]
    async fn postgres_write_transaction_is_read_committed_even_if_server_default_differs() {
        use sea_orm::{ConnectOptions, Database, DbBackend, Statement};
        let Ok(url) = std::env::var("MW_TEST_PG_URL") else {
            return;
        };
        let mut options = ConnectOptions::new(url);
        options.max_connections(1).sqlx_logging(false);
        options.map_sqlx_postgres_opts(|o| {
            o.options([("default_transaction_isolation", "repeatable read")])
        });
        let db = Database::connect(options).await.unwrap();
        let tx = begin_write_on(&db).await.unwrap();
        let row = tx
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                "SHOW transaction_isolation",
            ))
            .await
            .unwrap()
            .unwrap();
        let level: String = row.try_get_by_index(0).unwrap();
        assert_eq!(level, "read committed");
        tx.commit().await.unwrap();
    }
}
