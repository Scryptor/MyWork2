use mw_core::CoreError;
use std::net::SocketAddr;
use std::path::PathBuf;

pub const DATA_DIR_NAME: &str = "MyWork3";
pub const DB_FILE_NAME: &str = "mywork.db";
pub const DEFAULT_LISTEN: &str = "127.0.0.1:8080";

/// Настройки запуска сервера.
#[derive(Clone)]
pub struct Config {
    pub listen: SocketAddr,
    pub data_dir: PathBuf,
    pub database_url: Option<String>,
    pub timezone: Option<String>,
    /// Папка собранного интерфейса; пусто — сервер отдаёт только API.
    pub ui_dir: Option<PathBuf>,
    /// Программа процесса-рендерера для шаблонов со своим Typst-кодом (сама программа сервера или
    /// программа для компьютера: аргумент `RENDER_WORKER_ARG`); пусто — такие документы не строятся.
    pub render_worker: Option<PathBuf>,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("listen", &self.listen)
            .field("data_dir", &self.data_dir)
            .field("database_url_set", &self.database_url.is_some())
            .field("timezone", &self.timezone)
            .field("ui_dir", &self.ui_dir)
            .field("render_worker", &self.render_worker)
            .finish()
    }
}

impl Config {
    /// Явный адрес базы или SQLite-файл в папке данных.
    pub fn database_url(&self) -> String {
        match &self.database_url {
            Some(url) => url.clone(),
            None => mw_db::sqlite_url(&self.data_dir.join(DB_FILE_NAME)),
        }
    }
}

/// Проверяет имя часового пояса (IANA); общая для командной строки и сервера.
pub fn validate_timezone(name: &str) -> Result<(), ServerError> {
    if name.parse::<chrono_tz::Tz>().is_err() {
        return Err(ServerError::Config(format!(
            "неизвестный часовой пояс «{name}»: укажите имя IANA, например Europe/Moscow"
        )));
    }
    Ok(())
}

/// Папка интерфейса, если она задана, должна существовать и содержать `index.html`.
pub fn validate_ui_dir(dir: &std::path::Path) -> Result<(), ServerError> {
    if dir.join("index.html").is_file() {
        Ok(())
    } else {
        Err(ServerError::Config(format!(
            "папка интерфейса не найдена: {}",
            dir.display()
        )))
    }
}

/// Ошибки запуска и служебных команд сервера.
#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    #[error("{0}")]
    Config(String),
    #[error("не удалось занять адрес {address}: {source}")]
    Listen {
        address: SocketAddr,
        #[source]
        source: std::io::Error,
    },
    #[error("{context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },
    #[error("{0}")]
    Database(String),
    #[error(transparent)]
    Core(#[from] CoreError),
    #[error("{}", crate::import::import_error_message(.0))]
    Import(mw_legacy::LegacyError),
    #[error(
        "База импортирована, но отчёт не записан: {reason}{}",
        .staging.as_ref().map(|p| format!(". Файлы не поставлены на место, они лежат в папке {}", p.display())).unwrap_or_default()
    )]
    ImportReportNotWritten {
        report: Box<mw_legacy::ImportReport>,
        reason: String,
        staging: Option<PathBuf>,
    },
    #[error(
        "База импортирована, но файлы не поставлены на место: они лежат в папке {}. Отчёт: {}",
        .staging.display(), .text_report.display()
    )]
    ImportFilesNotPlaced {
        staging: PathBuf,
        text_report: PathBuf,
        json_report: PathBuf,
        report: Box<mw_legacy::ImportReport>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn database_url_defaults_to_sqlite() {
        assert_eq!(
            Config {
                listen: DEFAULT_LISTEN.parse().unwrap(),
                data_dir: "/d".into(),
                database_url: None,
                timezone: None,
                ui_dir: None,
                render_worker: None,
            }
            .database_url(),
            mw_db::sqlite_url(&Path::new("/d").join("mywork.db"))
        );
    }

    #[test]
    fn debug_reports_the_source_without_recording_connection_settings() {
        let config = Config {
            listen: DEFAULT_LISTEN.parse().unwrap(),
            data_dir: "/d".into(),
            database_url: Some("postgres://mw:s3cr3t@db/mw".into()),
            timezone: None,
            ui_dir: None,
            render_worker: Some("/opt/mw/mw-server".into()),
        };
        let debug = format!("{config:?}");
        assert!(debug.contains("database_url_set: true"), "{debug}");
        assert!(
            !debug.contains("s3cr3t") && !debug.contains("***"),
            "{debug}"
        );
        assert!(debug.contains("/opt/mw/mw-server"), "{debug}");
    }
}
