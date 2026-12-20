//! Обе команды работают на компьютере с данными, без выдачи доступа к СУБД клиенту.
use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use mw_core::{Actor, Core, SystemClock, TransferReport};
use sea_orm::DatabaseConnection;

use crate::cli::lock_data_dir;
use crate::server::system_timezone;
use crate::{Config, DB_FILE_NAME, ServerError};

fn postgres_url(config: &Config) -> Result<&str, ServerError> {
    config
        .database_url
        .as_deref()
        .filter(|url| url.starts_with("postgres://") || url.starts_with("postgresql://"))
        .ok_or_else(|| ServerError::Config("Укажите адрес PostgreSQL в MW_DATABASE_URL".into()))
}

async fn connect(address: &str) -> Result<DatabaseConnection, ServerError> {
    mw_db::connect(address).await.map_err(|_| {
        ServerError::Database(
            "Не удалось подключиться к базе. Проверьте адрес и права доступа".into(),
        )
    })
}

pub(crate) async fn from_sqlite(
    config: &Config,
    source: &Path,
) -> Result<TransferReport, ServerError> {
    let url = postgres_url(config)?;
    let file = source.join(DB_FILE_NAME);
    if !file.is_file() {
        return Err(ServerError::Config("В папке переноса нет mywork.db".into()));
    }
    let verified = Core::verify_transfer_package(source).await?;
    let io = |source| ServerError::Io {
        context: "Не удалось подготовить копию SQLite".into(),
        source,
    };
    crate::paths::require_separate_destination(source, &config.data_dir)?;
    let _lock = lock_data_dir(config)?;
    for entry in std::fs::read_dir(&config.data_dir).map_err(io)? {
        if entry.map_err(io)?.file_name() != crate::lock::LOCK_FILE {
            return Err(ServerError::Config(
                "Выберите пустую папку данных сервера".into(),
            ));
        }
    }
    // Миграции и переиндексация выполняются на временной копии. Исходная папка может быть доступна только для чтения.
    let temp = tempfile::tempdir_in(&config.data_dir).map_err(io)?;
    let db_path = temp.path().join(DB_FILE_NAME);
    std::io::copy(
        &mut File::open(file).map_err(io)?,
        &mut File::create_new(&db_path).map_err(io)?,
    )
    .map_err(io)?;
    verified.verify_database(&db_path).await?;
    let db = connect(&mw_db::sqlite_url(&db_path)).await?;
    let result = async {
        mw_db::migrate(&db)
            .await
            .map_err(|_| ServerError::Database("Не удалось обновить схему копии MyWork".into()))?;
        let source = Core::open(db.clone(), Arc::new(SystemClock), &system_timezone(config))
            .await?
            .with_attachments_dir(source.to_owned());
        // Пакет с прежним индексом может содержать слишком длинные ключи для PostgreSQL.
        source.refresh_search_index().await?;
        let target = connect(url).await?;
        let result = source
            .transfer_verified_workshop(
                &Actor::unrestricted("Перенос на сервер"),
                &target,
                &config.data_dir,
                verified,
            )
            .await;
        let _ = target.close().await;
        Ok(result?)
    }
    .await;
    let _ = db.close().await;
    result
}

pub(crate) async fn export(config: &Config, folder: &Path) -> Result<TransferReport, ServerError> {
    if config.database_url.is_some() {
        postgres_url(config)?;
    } else {
        mw_core::backups::check_restore_before_open(&config.data_dir)?;
        if !config.data_dir.join(DB_FILE_NAME).is_file() {
            return Err(ServerError::Config("В папке данных нет mywork.db".into()));
        }
    }
    let _lock = lock_data_dir(config)?;
    let db = connect(&config.database_url()).await?;
    let result = async {
        mw_db::transfer::check_schema(&db).await.map_err(|_| ServerError::Database(
            "Нужна актуальная база MyWork. Запустите программу для обновления базы, затем закройте её".into()
        ))?;
        let core = Core::open(db.clone(), Arc::new(SystemClock), &system_timezone(config)).await?
            .with_attachments_dir(config.data_dir.clone());
        Ok(core.export_workshop(&Actor::unrestricted("Перенос в SQLite"), folder).await?)
    }.await;
    let _ = db.close().await;
    result
}

pub(crate) fn print_report(report: &TransferReport, json: bool) -> Result<(), ServerError> {
    if json {
        let line = serde_json::to_string(report)
            .map_err(|_| ServerError::Config("Не удалось записать отчёт о переносе".into()))?;
        println!("{line}");
        return Ok(());
    }
    println!(
        "Перенос завершён. Проверено записей — {}, заказов — {}, клиентов — {}, вложений — {}, файлов — {} ({} байт).",
        report.rows, report.orders, report.clients, report.attachments, report.files, report.bytes
    );
    Ok(())
}
