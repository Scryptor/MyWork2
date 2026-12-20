//! Один признак запуска под замком папки. Никаких путей, логинов и данных заказов в отчёте.

use std::{fs, io::Write, path::PathBuf, time::Duration};

use mw_db::health::{DatabaseProbe, probe};
use sea_orm::DatabaseConnection;
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::{Config, DB_FILE_NAME, ServerError};

const REPORT: &str = "mywork-health.json";
const CHECK_LIMIT: Duration = Duration::from_secs(30 * 60);

fn io(source: std::io::Error) -> ServerError {
    ServerError::Io {
        context: "Не удалось проверить отметку запуска MyWork".into(),
        source,
    }
}

const MISSING_BASE: &str =
    "Рабочая база MyWork не найдена. Проверьте папку данных и доступность диска";

fn previous_report(dir: &std::path::Path) -> Result<Option<Value>, ServerError> {
    let marker = dir.join(REPORT);
    match fs::read(&marker) {
        Ok(raw) => serde_json::from_slice(&raw).map(Some).map_err(|_| {
            ServerError::Config(
                "Не удалось определить итог прошлого запуска. Данные не изменены".into(),
            )
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io(error)),
    }
}

/// Команды, в отличие от запуска сервера, только читают отметку и не создают новую.
pub(crate) fn require_existing_base(config: &Config, first_run: bool) -> Result<(), ServerError> {
    if config.database_url.is_some() || config.data_dir.join(DB_FILE_NAME).is_file() {
        return Ok(());
    }
    let previous = previous_report(&config.data_dir)?;
    if first_run && previous.as_ref().is_none_or(|p| p["expected"] == false) {
        return Ok(());
    }
    Err(ServerError::Database(MISSING_BASE.into()))
}

pub(crate) struct Run {
    dir: PathBuf,
    id: String,
    reason: &'static str,
    expected: bool,
    full: bool,
}

impl Run {
    pub(crate) async fn begin(config: &Config, supplied: bool) -> Result<Self, ServerError> {
        let dir = config.data_dir.clone();
        fs::create_dir_all(&dir).map_err(io)?;
        let previous = previous_report(&dir)?;
        let local = !supplied && config.database_url.is_none();
        let file = dir.join(DB_FILE_NAME);
        let existing = local && file.try_exists().map_err(io)?;
        let dirty = previous.as_ref().is_some_and(|p| p["clean"] != true);
        let managed = config.database_url.is_some() && std::env::var_os("MW_VPS_ID").is_some();
        let expected =
            existing || managed || previous.as_ref().is_some_and(|p| p["expected"] != false);
        let run = Self {
            dir,
            id: mw_core::health::run_id(),
            expected,
            full: dirty || managed && previous.is_none(),
            reason: if dirty {
                "unclean"
            } else if previous.is_none() {
                "first"
            } else {
                "startup"
            },
        };
        run.record("Checking", false)?;
        if local && expected && !existing {
            return run.fail("Unavailable", MISSING_BASE);
        }
        if existing && run.full {
            match timeout(CHECK_LIMIT, mw_db::health::check_sqlite(&file)).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) => {
                    return run.fail(
                        "Unsafe",
                        "Не удалось подтвердить целостность SQLite. Данные не изменены",
                    );
                }
                Err(_) => return run.fail("Unavailable", "Проверка SQLite не завершилась в срок"),
            }
        }
        Ok(run)
    }

    pub(crate) fn record(&self, state: &str, clean: bool) -> Result<(), ServerError> {
        let mut tmp = tempfile::NamedTempFile::new_in(&self.dir).map_err(io)?;
        let report = json!({
            "run_id": self.id, "reason": self.reason, "state": state,
            "clean": clean, "expected": self.expected || state == "Ready", "full": self.full,
        });
        tmp.write_all(report.to_string().as_bytes()).map_err(io)?;
        tmp.as_file().sync_all().map_err(io)?;
        tmp.persist(self.dir.join(REPORT))
            .map_err(|error| io(error.error))?;
        Ok(())
    }

    fn fail<T>(&self, state: &str, message: &'static str) -> Result<T, ServerError> {
        self.record(state, false)?;
        Err(ServerError::Database(message.into()))
    }

    pub(crate) async fn schema(
        &self,
        db: &DatabaseConnection,
        migrated: bool,
    ) -> Result<(), ServerError> {
        match timeout(Duration::from_secs(30), probe(db)).await {
            Ok(Ok(DatabaseProbe::Ready)) => Ok(()),
            Ok(Ok(DatabaseProbe::Empty)) if !migrated && !self.expected => Ok(()),
            Ok(Ok(DatabaseProbe::Upgrade)) if !migrated => Ok(()),
            Ok(Ok(DatabaseProbe::ReadOnly)) => {
                self.fail("Unavailable", "База данных доступна только для чтения")
            }
            Ok(Ok(DatabaseProbe::Empty)) => self.fail(
                "Unavailable",
                "Вместо рабочей базы обнаружена пустая. Запуск остановлен",
            ),
            Ok(Ok(_)) => self.fail(
                "Unavailable",
                "Схема или миграции базы не соответствуют этой версии MyWork",
            ),
            _ => self.fail(
                "Unavailable",
                "Не удалось проверить доступность рабочей базы MyWork",
            ),
        }
    }

    pub(crate) async fn verify(&self, db: &DatabaseConnection) -> Result<(), ServerError> {
        if self.full {
            match timeout(CHECK_LIMIT, mw_core::health::verify(db, &self.dir)).await {
                Ok(Ok(())) => {}
                Ok(Err(mw_core::CoreError::Db(_))) | Err(_) => {
                    return self.fail(
                        "Unavailable",
                        "Не удалось завершить проверку базы. Повторите запуск",
                    );
                }
                Ok(Err(_)) => return self.fail(
                    "Unsafe",
                    "Не удалось подтвердить целостность платежей или вложений. Запись остановлена",
                ),
            }
        }
        Ok(())
    }
}
