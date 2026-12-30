use crate::admin::{create_admin, read_password};
use crate::config::{Config, DEFAULT_LISTEN, ServerError, validate_timezone};
use crate::import::run_import_with_cash_choice;
use crate::lock::{DataDirLock, LockError};
use crate::paths::{os_data_dir, resolve_data_dir};
use crate::server::{
    Server, connect, connect_and_migrate, core_message, log_timezone, shutdown_signal,
    system_timezone,
};
use clap::{Parser, Subcommand};
use mw_core::{Actor, Core, SystemClock};
use mw_db::health::DatabaseProbe;
use std::io::IsTerminal;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

/// Сервер MyWork.
#[derive(Parser)]
#[command(name = "mw-server", version = mw_domain::product_version(), about = "Сервер MyWork")]
pub struct Cli {
    /// Адрес и порт, на которых слушает сервер.
    #[arg(long, env = "MW_LISTEN", default_value = DEFAULT_LISTEN)]
    pub listen: SocketAddr,
    /// Доверять X-Forwarded-For от прокси с этим IP. Можно повторять. Вход обязателен и на 127.0.0.1.
    #[arg(long, value_name = "IP")]
    pub trusted_proxy: Vec<std::net::IpAddr>,
    /// Папка данных (по умолчанию — `MyWork3` в папке данных ОС, у отладочной сборки — `MyWork3-dev`;
    /// `data` рядом с программой при `portable.txt`).
    #[arg(long, env = "MW_DATA_DIR")]
    pub data_dir: Option<PathBuf>,
    /// Адрес базы данных (по умолчанию — SQLite-файл в папке данных).
    #[arg(long, env = "MW_DATABASE_URL", hide_env_values = true)]
    pub database_url: Option<String>,
    /// Часовой пояс предприятия при первом запуске (по умолчанию — пояс системы).
    #[arg(long, env = "MW_TIMEZONE")]
    pub timezone: Option<String>,
    /// Папка собранного интерфейса: сервер отдаёт его с того же адреса, что и API.
    #[arg(long, env = "MW_UI_DIR")]
    pub ui_dir: Option<PathBuf>,
    /// Папка журнала (по умолчанию — `logs` в папке данных); `none` — писать только в вывод.
    #[arg(long, global = true, value_name = "ПАПКА|none")]
    pub log_dir: Option<String>,
    /// Завершаться, когда закрыт стандартный ввод (родитель умер); для тестов и десктопа.
    /// Если ввод уже закрыт или это /dev/null, сервер завершится сразу после запуска.
    #[arg(long, global = true, hide = true)]
    pub exit_on_stdin_close: bool,
    /// Только для тестов: при запуске отметить программу настроенной, если отметки ещё нет.
    #[arg(long, global = true, hide = true)]
    pub assume_setup: bool,
    #[command(subcommand)]
    pub command: Option<Command>,
}

impl std::fmt::Debug for Cli {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cli")
            .field("listen", &self.listen)
            .field("trusted_proxy", &self.trusted_proxy)
            .field("data_dir", &self.data_dir)
            .field("database_url_set", &self.database_url.is_some())
            .field("timezone", &self.timezone)
            .field("ui_dir", &self.ui_dir)
            .field("log_dir", &self.log_dir)
            .field("exit_on_stdin_close", &self.exit_on_stdin_close)
            .field("assume_setup", &self.assume_setup)
            .field("command", &self.command)
            .finish()
    }
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Запустить сервер (по умолчанию).
    Serve,
    /// Создать администратора; пароль запрашивается в терминале или читается из стандартного ввода.
    CreateAdmin {
        #[arg(long)]
        login: String,
        #[arg(long, default_value = "")]
        name: String,
    },
    /// Перенести данные MyWork 2 в пустую базу. С --replace сначала сохраняется копия SQLite или PostgreSQL.
    ImportLegacy {
        /// Папка MyWork 2, файл baza.sqlite, архив ZIP или - для чтения ZIP из стандартного ввода.
        source: PathBuf,
        #[arg(long)]
        replace: bool,
        /// Учесть предоплаты в кассе (true) или исключить их (false). Без выбора предложить сверку после переноса.
        #[arg(long, action = clap::ArgAction::Set)]
        include_prepayments_in_cash: Option<bool>,
    },
    /// Перенести подготовленную копию в новую базу PostgreSQL с проверкой файлов.
    TransferFromSqlite {
        source: PathBuf,
        /// Напечатать только один объект JSON для сверки при переносе.
        #[arg(long)]
        json: bool,
    },
    /// Выгрузить мастерскую в новую папку с mywork.db и вложениями. Остановите сервер.
    ExportSqlite {
        folder: PathBuf,
        /// Напечатать только один объект JSON для сверки при переносе.
        #[arg(long)]
        json: bool,
    },
    /// Сохранить резервную копию данных; программа при этом может работать.
    Backup {
        /// Включить папки клиентов и заказов в эту копию.
        #[arg(long)]
        include_workfiles: bool,
    },
    /// Сохранить PostgreSQL и вложения в новую подпапку хранилища. Остановите сервер.
    PgBackup {
        /// Папка для копий вне папки данных.
        folder: PathBuf,
        /// Включить папки клиентов и заказов в эту копию.
        #[arg(long)]
        include_workfiles: bool,
    },
    /// Восстановить PostgreSQL и вложения в пустые базу и папку данных.
    PgRestore {
        /// Папка с файлом mywork-postgres.json.
        copy: PathBuf,
    },
    /// Восстановить данные из копии (папка с файлом mywork-backup.json). Прежние данные сохраняются
    /// в папке копий. Программу перед этим нужно закрыть.
    Restore {
        /// Папка копии.
        copy: PathBuf,
    },
}

impl Cli {
    /// Запускается ли сервер (подкоманда `serve` или без подкоманды).
    pub fn is_serve(&self) -> bool {
        matches!(self.command, None | Some(Command::Serve))
    }

    /// Папка журнала: `--log-dir`, по умолчанию `logs` в папке данных; `none` — без файла.
    pub fn resolve_log_dir(&self, data_dir: &std::path::Path) -> Option<PathBuf> {
        match self.log_dir.as_deref() {
            Some(value) if value.eq_ignore_ascii_case("none") => None,
            Some(value) => Some(PathBuf::from(value)),
            None => Some(data_dir.join("logs")),
        }
    }

    pub fn config(&self) -> Result<Config, ServerError> {
        if let Some(name) = &self.timezone {
            validate_timezone(name)?;
        }
        if self
            .database_url
            .as_deref()
            .is_some_and(|u| u.trim().is_empty())
        {
            return Err(ServerError::Config(
                "адрес базы данных пуст: укажите его или не задавайте --database-url / MW_DATABASE_URL".into(),
            ));
        }
        let exe = std::env::current_exe().ok();
        let exe_dir = exe.as_deref().and_then(|path| path.parent());
        Ok(Config {
            listen: self.listen,
            data_dir: resolve_data_dir(
                self.data_dir.clone(),
                exe_dir,
                os_data_dir(),
                cfg!(debug_assertions),
            )?,
            database_url: self.database_url.clone(),
            timezone: self.timezone.clone(),
            ui_dir: self.ui_dir.clone(),
            // Процесс-рендерер — эта же программа с аргументом `RENDER_WORKER_ARG`.
            render_worker: exe,
        })
    }
}

/// Ждёт закрытия стандартного ввода: так сервер узнаёт, что родительский процесс умер.
/// Читает обычный поток, а не задачу рантайма: зависшее чтение не задерживает выход процесса.
async fn stdin_closed() {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        use std::io::Read;
        let mut sink = [0u8; 256];
        let mut stdin = std::io::stdin().lock();
        while matches!(stdin.read(&mut sink), Ok(n) if n > 0) {}
        let _ = tx.send(());
    });
    if rx.await.is_err() {
        std::future::pending::<()>().await;
    }
    tracing::info!("стандартный ввод закрыт: родительский процесс завершился");
}

/// Замок папки данных на всё время команды: второй сервер или импорт на той же папке отказывают сразу,
/// до базы (`lock`).
pub(crate) fn lock_data_dir(config: &Config) -> Result<DataDirLock, ServerError> {
    crate::lock::acquire(&config.data_dir).map_err(|error| match error {
        LockError::Busy { .. } => ServerError::Config(format!(
            "{error}: закройте её (программу MyWork или сервер mw-server) и повторите"
        )),
        LockError::Io { .. } => ServerError::Config(error.to_string()),
    })
}

pub async fn run(cli: Cli) -> Result<(), ServerError> {
    let config = cli.config()?;
    if config.database_url.is_none() {
        crate::moved::refuse_moved_base(
            &config.data_dir,
            cli.data_dir.is_some(),
            cli.command.as_ref(),
        )?;
    }
    match cli.command {
        None | Some(Command::Serve) => {
            let _lock = lock_data_dir(&config)?;
            let server = Server::start_with_proxies(&config, cli.trusted_proxy).await?;
            if cli.assume_setup {
                server.core().assume_setup_done().await?;
            }
            if cli.exit_on_stdin_close {
                let stop = async {
                    tokio::select! {
                        () = shutdown_signal() => {},
                        () = stdin_closed() => {},
                    }
                };
                server.serve(stop).await
            } else {
                server.serve(shutdown_signal()).await
            }
        }
        Some(Command::CreateAdmin { login, name }) => {
            let password = ask_password()?;
            let db = connect_and_migrate(&config, true).await?;
            let core =
                Core::open(db.clone(), Arc::new(SystemClock), &system_timezone(&config)).await?;
            log_timezone(&core, config.timezone.as_deref());
            let result = create_admin(&core, &login, &name, &password).await;
            drop(core);
            let _ = db.close().await;
            let user = result?;
            println!("Администратор создан: {}", user.login);
            Ok(())
        }
        Some(Command::ImportLegacy {
            source,
            replace,
            include_prepayments_in_cash,
        }) => {
            // Сначала проверка старой папки: замок создаёт папку данных, а в старую папку ничего не пишется.
            crate::import::refuse_inside_source(&config, &source)?;
            let _lock = lock_data_dir(&config)?;
            let db = connect_and_migrate(&config, true).await?;
            let result = run_import_with_cash_choice(
                &config,
                db.clone(),
                &source,
                replace,
                include_prepayments_in_cash,
            )
            .await;
            let _ = db.close().await;
            let outcome = match result {
                Ok(outcome) => outcome,
                Err(
                    ServerError::ImportReportNotWritten { ref report, .. }
                    | ServerError::ImportFilesNotPlaced { ref report, .. },
                ) => {
                    // База уже импортирована: покажем сводку, чтобы было видно, что данные внутри.
                    println!("{}", report.summary_text());
                    return result.map(|_| ());
                }
                Err(error) => return Err(error),
            };
            println!("{}", outcome.report.summary_text());
            println!(
                "Полный отчёт (содержит данные клиентов): {}",
                outcome.text_report.display()
            );
            println!(
                "Отчёт в формате JSON (содержит данные клиентов): {}",
                outcome.json_report.display()
            );
            if outcome.open_mode {
                println!(
                    "Пользователей нет: на этом компьютере вход без пароля, как в MyWork 2. Для работы по сети создайте администратора: mw-server create-admin"
                );
            }
            if let Some(hint) = restart_hint(&config) {
                println!("{hint}");
            }
            Ok(())
        }
        Some(Command::TransferFromSqlite { source, json }) => {
            let report = crate::transfer::from_sqlite(&config, &source).await?;
            crate::transfer::print_report(&report, json)
        }
        Some(Command::ExportSqlite { folder, json }) => {
            let report = crate::transfer::export(&config, &folder).await?;
            crate::transfer::print_report(&report, json)
        }
        Some(Command::Backup { include_workfiles }) => run_backup(&config, include_workfiles).await,
        Some(Command::PgBackup {
            folder,
            include_workfiles,
        }) => {
            let _lock = lock_data_dir(&config)?;
            let result = mw_core::backups::postgres::backup(
                &config.database_url(),
                &config.data_dir,
                &folder,
                include_workfiles,
            )
            .await
            .map_err(|source| ServerError::Io {
                context: "не удалось создать копию PostgreSQL".into(),
                source,
            })?;
            println!("Копия сохранена: {}", result.path.display());
            if !result.missing.is_empty() {
                let ids = result
                    .missing
                    .iter()
                    .take(20)
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(ServerError::Config(format!(
                    "В копии не хватает файлов вложений: {}. Номера вложений: {ids}. Весь список в файле {}",
                    result.missing.len(),
                    mw_core::backups::postgres::MISSING_LIST,
                )));
            }
            Ok(())
        }
        Some(Command::PgRestore { copy }) => {
            crate::paths::require_separate_destination(&copy, &config.data_dir)?;
            let _lock = lock_data_dir(&config)?;
            let missing = mw_core::backups::postgres::restore(
                &config.database_url(),
                &config.data_dir,
                &copy,
            )
            .await
            .map_err(|source| ServerError::Io {
                context: "не удалось восстановить PostgreSQL".into(),
                source,
            })?;
            if missing > 0 {
                eprintln!(
                    "Предупреждение: в восстановленной копии не хватает файлов вложений: {missing}"
                );
            }
            println!("База PostgreSQL и вложения восстановлены");
            Ok(())
        }
        Some(Command::Restore { copy }) => run_restore(&config, copy).await,
    }
}

/// Кто записан в журнале и в копиях, сделанных командой.
const CLI_WHO: &str = "Командная строка";

/// Только для базы в папке данных; для остальных копии не делаются и не восстанавливаются.
fn require_data_dir_base(config: &Config) -> Result<(), ServerError> {
    if config.database_url.is_some() {
        return Err(ServerError::Config(
            "Резервные копии делаются только для базы в папке данных".into(),
        ));
    }
    Ok(())
}

async fn open_core(config: &Config) -> Result<(Core, sea_orm::DatabaseConnection), ServerError> {
    let db = connect_and_migrate(config, false).await?;
    match Core::open(db.clone(), Arc::new(SystemClock), &system_timezone(config)).await {
        Ok(core) => Ok((
            core.with_attachments_dir(config.data_dir.clone())
                .with_backups(),
            db,
        )),
        Err(e) => {
            let _ = db.close().await;
            Err(e.into())
        }
    }
}

/// Открытие Core записывает настройки и поисковый индекс, что недопустимо до миграций.
async fn current_core(
    config: &Config,
    db: &sea_orm::DatabaseConnection,
) -> Result<Option<Core>, ServerError> {
    let probe = mw_db::health::probe(db).await.map_err(|error| {
        ServerError::Database(format!("Не удалось проверить базу данных: {error}"))
    })?;
    match probe {
        DatabaseProbe::Ready => {
            let core =
                Core::open(db.clone(), Arc::new(SystemClock), &system_timezone(config)).await?;
            Ok(Some(
                core.with_attachments_dir(config.data_dir.clone()).with_backups(),
            ))
        }
        DatabaseProbe::Upgrade => Ok(None),
        _ => Err(ServerError::Database(
            "База не подходит для этой версии MyWork. Возможно, она создана более новой версией программы".to_owned(),
        )),
    }
}

fn system_time(config: &Config) -> chrono::NaiveDateTime {
    Core::in_timezone(chrono::Utc::now(), &system_timezone(config))
}

/// `mw-server backup` берёт только замок копий, поэтому работает и при запущенной программе.
async fn run_backup(config: &Config, include_workfiles: bool) -> Result<(), ServerError> {
    require_data_dir_base(config)?;
    let db = connect(config, false).await?;
    let result = async {
        if let Some(core) = current_core(config, &db).await? {
            let actor = Actor::unrestricted(CLI_WHO);
            let copy = core
                .create_manual_backup(&actor, include_workfiles)
                .await
                .map_err(|e| ServerError::Config(core_message(&e)))?;
            Ok::<_, ServerError>(core.backup_folder(&actor)?.join(copy.name))
        } else {
            let path = mw_core::backups::backup_outdated(
                &db,
                &config.data_dir,
                system_time(config),
                include_workfiles,
            )
            .await
            .map_err(|e| ServerError::Config(core_message(&e)))?;
            println!("База создана прежней версией и не обновлялась. Запись в журнал действий не добавлена");
            Ok(path)
        }
    }
    .await;
    let _ = db.close().await;
    let path = result?;
    println!("Копия сохранена: {}", path.display());
    Ok(())
}

/// `mw-server restore <папка>`: под замком папки данных. Запрос и выполнение — сразу, без перезапуска.
/// Оборванное прежнее восстановление сначала доводится до конца: новый запрос стёр бы его подготовку, и
/// прежние данные разошлись бы по двум страховочным копиям. Не доводится — ошибка, новое не начинается.
async fn run_restore(config: &Config, copy: PathBuf) -> Result<(), ServerError> {
    require_data_dir_base(config)?;
    if !config.data_dir.exists() && copy.is_dir() {
        crate::paths::require_separate_destination(&copy, &config.data_dir)?;
    }
    // Потерянная отметка важнее ошибки в новом пути: не открываем пустую базу.
    if mw_core::backups::pending_restore(&config.data_dir).is_none() {
        mw_core::backups::check_restore_before_open(&config.data_dir)
            .map_err(|e| ServerError::Config(core_message(&e)))?;
    }
    // Путь с опечаткой или повреждённая копия не должны продолжать прежнюю замену.
    let source = mw_core::backups::RestoreSource::inspect(&config.data_dir, &copy)
        .await
        .map_err(|e| ServerError::Config(core_message(&e)))?;
    let _lock = lock_data_dir(config)?;
    let previous = mw_core::backups::apply_pending_restore(&config.data_dir)
        .await
        .map_err(|e| {
            ServerError::Config(format!(
                "Прежнее восстановление не закончено, новое не начато: {}",
                core_message(&e)
            ))
        })?;
    if let Some(previous) = previous {
        if previous.ok {
            record_in_audit(config, &previous).await;
            println!(
                "Прежнее восстановление закончено. {}",
                restored_line(config, &previous)
            );
        } else {
            println!(
                "Прежнее восстановление не выполнено, данные прежние: {}",
                previous.error.as_deref().unwrap_or("причина не указана")
            );
        }
    }
    let requested_at = request_time(config).await;
    source
        .schedule(requested_at, CLI_WHO)
        .map_err(|e| ServerError::Config(core_message(&e)))?;
    let result = mw_core::backups::apply_pending_restore(&config.data_dir)
        .await
        .map_err(|e| ServerError::Config(core_message(&e)))?
        .ok_or_else(|| ServerError::Config("восстановление не началось".into()))?;
    if !result.ok {
        return Err(ServerError::Config(
            result
                .error
                .unwrap_or_else(|| "копия не подошла, данные прежние".into()),
        ));
    }
    record_in_audit(config, &result).await;
    println!("{}", restored_line(config, &result));
    Ok(())
}

/// Запись удавшегося восстановления в журнал действий: сервер при запуске её уже не сделает, отметка снята.
async fn record_in_audit(config: &Config, result: &mw_core::BackupRestoreResult) {
    match open_core(config).await {
        Ok((core, db)) => {
            if let Err(e) = core.record_restore(result).await {
                tracing::warn!("восстановление не записано в журнал действий: {e}");
            }
            drop(core);
            let _ = db.close().await;
        }
        Err(e) => tracing::warn!("восстановление не записано в журнал действий: {e}"),
    }
}

/// «Данные восстановлены из копии от …. Прежние данные: <папка>».
fn restored_line(config: &Config, result: &mw_core::BackupRestoreResult) -> String {
    let mut line = format!(
        "Данные восстановлены из копии от {}.",
        result.copy.created_at.format("%d.%m.%Y %H:%M")
    );
    if let Some(safety) = &result.safety {
        let path = config
            .data_dir
            .join(mw_core::backups::DEFAULT_DIR)
            .join(safety);
        line.push_str(&format!(" Прежние данные: {}", path.display()));
    }
    line
}

/// Время запроса: часы текущей базы (местное время предприятия). Команда нужна и тогда, когда база не
/// открывается, — тогда UTC системы.
async fn request_time(config: &Config) -> chrono::NaiveDateTime {
    if config.data_dir.join("mywork.db").is_file() {
        let result = async {
            let db = connect(config, false).await?;
            let now = current_core(config, &db).await.map(|core| match core {
                Some(core) => core.now(),
                None => system_time(config),
            });
            let _ = db.close().await;
            now
        }
        .await;
        match result {
            Ok(now) => return now,
            Err(e) => tracing::warn!("база не открылась, время запроса — по UTC системы: {e}"),
        }
    } else {
        tracing::warn!("базы нет, время запроса — по UTC системы");
    }
    chrono::Utc::now().naive_utc()
}

/// Подсказка после импорта командой: сервер на SQLite этой папки данных во время импорта не запущен
/// (импорт держит замок папки), а с базой, заданной адресом, может работать сервер с другой
/// папкой данных — у него старый кэш настроек.
fn restart_hint(config: &Config) -> Option<&'static str> {
    config.database_url.is_some().then_some(
        "Если с базой, заданной адресом, уже работает сервер с другой папкой данных, перезапустите его",
    )
}

/// В терминале дважды спрашивает пароль без эха, из канала читает одну строку.
/// Общий ввод для команд `create-admin` сервера и настольной программы.
pub fn ask_password() -> Result<String, ServerError> {
    let io_error = |source| ServerError::Io {
        context: "не удалось прочитать пароль".into(),
        source,
    };
    if std::io::stdin().is_terminal() {
        let first = rpassword::prompt_password("Пароль: ").map_err(io_error)?;
        let second = rpassword::prompt_password("Повторите пароль: ").map_err(io_error)?;
        if first != second {
            return Err(ServerError::Config("пароли не совпадают".into()));
        }
        if first.is_empty() {
            return Err(ServerError::Config("пароль не может быть пустым".into()));
        }
        Ok(first)
    } else {
        read_password(&mut std::io::stdin().lock())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_reports_an_explicit_database() {
        let cli = Cli::try_parse_from(["mw-server", "--database-url", "postgres://mw:secret@h/db"])
            .unwrap();
        let debug = format!("{cli:?}");
        assert!(debug.contains("database_url_set: true"));
        assert!(!debug.contains("secret") && !debug.contains("***"));
    }

    #[test]
    fn timezone_must_be_an_iana_name() {
        let cli = Cli::try_parse_from(["mw-server", "--timezone", "Moscow"]).unwrap();
        let err = cli.config().unwrap_err().to_string();
        assert!(err.contains("«Moscow»"), "{err}");
        let cli = Cli::try_parse_from(["mw-server", "--timezone", "Europe/Moscow"]).unwrap();
        assert!(cli.config().is_ok());
    }

    #[test]
    fn empty_database_url_is_rejected() {
        let cli = Cli::try_parse_from(["mw-server", "--database-url", ""]).unwrap();
        let err = cli.config().unwrap_err().to_string();
        assert!(err.contains("адрес базы данных пуст"), "{err}");
    }

    #[test]
    fn parses_defaults_and_create_admin() {
        let cli = Cli::try_parse_from(["mw-server"]).unwrap();
        assert!(cli.command.is_none());
        assert_eq!(cli.listen, "127.0.0.1:8080".parse::<SocketAddr>().unwrap());
        let cli = Cli::try_parse_from([
            "mw-server",
            "--listen",
            "0.0.0.0:9000",
            "create-admin",
            "--login",
            "boss",
        ])
        .unwrap();
        assert!(
            matches!(cli.command, Some(Command::CreateAdmin { ref login, .. }) if login == "boss")
        );
    }

    #[test]
    fn parses_log_dir_and_exit_on_stdin_close() {
        let cli = Cli::try_parse_from(["mw-server"]).unwrap();
        assert!(!cli.exit_on_stdin_close);
        assert_eq!(
            cli.resolve_log_dir(std::path::Path::new("/d")),
            Some(PathBuf::from("/d/logs"))
        );
        let cli = Cli::try_parse_from([
            "mw-server",
            "serve",
            "--log-dir",
            "none",
            "--exit-on-stdin-close",
        ])
        .unwrap();
        assert!(cli.exit_on_stdin_close);
        assert_eq!(cli.resolve_log_dir(std::path::Path::new("/d")), None);
        let cli = Cli::try_parse_from(["mw-server", "--log-dir", "/x"]).unwrap();
        assert_eq!(
            cli.resolve_log_dir(std::path::Path::new("/d")),
            Some(PathBuf::from("/x"))
        );
    }

    #[test]
    fn parses_ui_dir() {
        let cli = Cli::try_parse_from(["mw-server", "--ui-dir", "/ui"]).unwrap();
        assert_eq!(cli.config().unwrap().ui_dir, Some(PathBuf::from("/ui")));
    }

    #[test]
    fn the_restart_hint_is_only_for_a_base_another_data_folder_may_share() {
        let cli = Cli::try_parse_from(["mw-server", "--data-dir", "/d"]).unwrap();
        // SQLite этой папки: сервер на ней не запущен — импорт держит замок папки.
        assert_eq!(restart_hint(&cli.config().unwrap()), None);
        let cli = Cli::try_parse_from([
            "mw-server",
            "--data-dir",
            "/d",
            "--database-url",
            "postgres://db/mw",
        ])
        .unwrap();
        let hint = restart_hint(&cli.config().unwrap()).unwrap();
        assert!(hint.contains("с базой, заданной адресом"), "{hint}");
        assert!(!hint.contains("PostgreSQL"), "{hint}");
    }

    #[test]
    fn parses_import_legacy() {
        let cli = Cli::try_parse_from(["mw-server", "import-legacy", "/old", "--replace"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::ImportLegacy { ref source, replace: true, .. }) if source == std::path::Path::new("/old")
        ));
        let cli = Cli::try_parse_from(["mw-server", "import-legacy", "/old"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::ImportLegacy {
                replace: false,
                include_prepayments_in_cash: None,
                ..
            })
        ));
        for (value, expected) in [("true", true), ("false", false)] {
            let cli = Cli::try_parse_from([
                "mw-server",
                "import-legacy",
                "/old",
                "--include-prepayments-in-cash",
                value,
            ])
            .unwrap();
            assert!(matches!(
                cli.command,
                Some(Command::ImportLegacy { include_prepayments_in_cash: Some(include), .. })
                    if include == expected
            ));
        }
    }
}

#[cfg(test)]
mod proxy_tests {
    use super::*;

    #[test]
    fn trusts_only_explicit_proxy_addresses() {
        assert!(
            Cli::try_parse_from(["mw-server"])
                .unwrap()
                .trusted_proxy
                .is_empty()
        );
        let cli = Cli::try_parse_from([
            "mw-server",
            "--trusted-proxy",
            "127.0.0.1",
            "--trusted-proxy",
            "::1",
        ])
        .unwrap();
        assert_eq!(cli.trusted_proxy.len(), 2);
        assert!(Cli::try_parse_from(["mw-server", "--trusted-proxy", "*"]).is_err());
    }
}
