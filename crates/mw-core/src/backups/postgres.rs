//! Снимок выделенного сервера. Вызывается только при остановленном сервере
//! под замком папки данных. Клиенту HTTP команды недоступны.

use std::fs;
use std::io::{self, Error};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sea_orm::{ConnectionTrait, DatabaseBackend, DatabaseTransaction, Statement};
use tokio_util::sync::CancellationToken;

use super::copy::{Checksums, PARTIAL_SOURCE, remove_partials, write_synced};
use crate::attachments::{
    transfer::{copy_attachments, missing_files},
    tree::{Scope, copy_package},
};
use crate::core::begin_write_on;

#[cfg(test)]
mod tests;

const DUMP: &str = "mywork.dump";
const MANIFEST: &str = "mywork-postgres.json";
pub const MISSING_LIST: &str = "missing-attachments.txt";

#[derive(serde::Serialize, serde::Deserialize)]
struct Manifest {
    #[serde(flatten)]
    checksums: Checksums,
    #[serde(default)]
    missing_attachments: u64,
}

pub struct BackupResult {
    pub path: PathBuf,
    pub missing: Vec<i64>,
}

/// При смене пароля старая незаконченная копия остаётся копией этой же мастерской.
fn backup_source(data: &Path, address: &str) -> io::Result<String> {
    let invalid = || Error::other("Неверный адрес PostgreSQL");
    let mut url = url::Url::parse(address).map_err(|_| invalid())?;
    url.set_password(None).map_err(|_| invalid())?;
    url.set_query(None);
    url.set_fragment(None);
    let path = data.canonicalize()?;
    let path = path
        .to_str()
        .ok_or_else(|| Error::other("Путь к папке данных должен быть в UTF-8"))?;
    Ok(format!("{path}\n{url}"))
}

fn partial_dir(root: &Path, source: &str) -> io::Result<tempfile::TempDir> {
    remove_partials(root, source);
    let partial = super::private_tempdir(root, super::PARTIAL_PREFIX)?;
    write_synced(&partial.path().join(PARTIAL_SOURCE), source.as_bytes())?;
    Ok(partial)
}

/// Для libpq передаём ровно тот же адрес, который проверим через mw-db.
/// В списке аргументов процесса не должно быть пароля и параметров с секретами.
fn tool(name: &str, address: &str) -> io::Result<Command> {
    let bad_url = || Error::other("укажите адрес PostgreSQL с пользователем, узлом и именем базы");
    let mut url = url::Url::parse(address).map_err(|_| bad_url())?;
    if !matches!(url.scheme(), "postgres" | "postgresql")
        || !url.has_host()
        || url.username().is_empty()
        || url.path().trim_start_matches('/').is_empty()
        || url.fragment().is_some()
        || url.query_pairs().any(|(key, _)| {
            !matches!(
                key.as_ref(),
                "sslmode" | "sslrootcert" | "sslcert" | "sslkey"
            )
        })
    {
        return Err(bad_url());
    }
    let mut cmd = Command::new(name);
    // В отличие от SQLx, libpq может взять отдельный адрес из окружения.
    // Инструмент должен подключиться к уже проверенной базе.
    cmd.env_remove("MW_DATABASE_URL")
        .env_remove("PGHOSTADDR")
        .env_remove("PGSERVICE");
    if let Some(password) = url.password() {
        let decoded = percent_encoding::percent_decode_str(password)
            .decode_utf8()
            .map_err(|_| bad_url())?;
        cmd.env("PGPASSWORD", decoded.as_ref());
        url.set_password(None).map_err(|_| bad_url())?;
    }
    cmd.arg("--no-password").arg("--dbname").arg(url.as_str());
    // Ошибки утилит могут включать данные строк и команды из дампа.
    cmd.stdin(Stdio::null()).stderr(Stdio::null());
    Ok(cmd)
}

async fn check_database(db: &impl ConnectionTrait, restore: bool) -> io::Result<()> {
    if db.get_database_backend() != DatabaseBackend::Postgres {
        return Err(Error::other("эта команда доступна только для PostgreSQL"));
    }
    let (query, message) = if restore {
        (
            "SELECT NOT EXISTS (SELECT FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
             WHERE n.nspname !~ '^pg_' AND n.nspname <> 'information_schema')
             AND NOT EXISTS (SELECT FROM pg_namespace WHERE nspname !~ '^pg_'
             AND nspname NOT IN ('information_schema', 'public'))",
            "для восстановления укажите новую пустую базу PostgreSQL",
        )
    } else {
        (
            "SELECT to_regclass('seaql_migrations') IS NOT NULL AND to_regclass('orders') IS NOT NULL
             AND to_regclass('sessions') IS NOT NULL",
            "в базе PostgreSQL не найдены таблицы MyWork",
        )
    };
    let allowed = db
        .query_one_raw(Statement::from_string(DatabaseBackend::Postgres, query))
        .await
        .ok()
        .flatten()
        .and_then(|row| row.try_get_by_index::<bool>(0).ok())
        .ok_or_else(|| Error::other("не удалось проверить базу PostgreSQL"))?;
    if !allowed {
        return Err(Error::other(message));
    }
    Ok(())
}

async fn preflight(address: &str, restore: bool) -> io::Result<DatabaseTransaction> {
    // Здесь нельзя запускать миграции: они заполнят даже совершенно пустую цель.
    let db = mw_db::connect(address)
        .await
        .map_err(|_| Error::other("не удалось подключиться к PostgreSQL"))?;
    // Замок писателя MyWork удерживаем вместе с замком папки до конца работы утилиты.
    let tx = begin_write_on(&db)
        .await
        .map_err(|_| Error::other("не удалось занять базу PostgreSQL"))?;
    check_database(&tx, restore).await?;
    Ok(tx)
}

fn check_files(copy: &Path) -> io::Result<()> {
    if !fs::symlink_metadata(copy.join(DUMP))?.is_file()
        || !fs::symlink_metadata(copy.join("attachments"))?.is_dir()
    {
        return Err(Error::other(
            "вместо дампа или папки вложений обнаружена ссылка",
        ));
    }
    Ok(())
}

fn checksums(copy: &Path) -> io::Result<Checksums> {
    check_files(copy)?;
    Checksums::read(
        &copy.join(DUMP),
        &copy.join("attachments"),
        &CancellationToken::new(),
    )
}

fn verify_copy(copy: &Path) -> io::Result<(Manifest, Scope)> {
    let manifest = copy.join(MANIFEST);
    let meta = fs::symlink_metadata(&manifest)?;
    if !meta.is_file() || meta.len() > 4096 {
        return Err(Error::other("неверное описание копии PostgreSQL"));
    }
    let expected: Manifest = serde_json::from_slice(&fs::read(manifest)?)
        .map_err(|_| Error::other("не удалось прочитать описание копии PostgreSQL"))?;
    check_files(copy)?;
    let scope = expected
        .checksums
        .matching_scope(
            &copy.join(DUMP),
            &copy.join("attachments"),
            Scope::ALL,
            None,
        )?
        .ok_or_else(|| Error::other("повреждена копия PostgreSQL или её вложения"))?;
    Ok((expected, scope))
}

/// Создаёт новую папку в существующем хранилище вне папки данных.
pub async fn backup(
    address: &str,
    data: &Path,
    root: &Path,
    include_workfiles: bool,
) -> io::Result<BackupResult> {
    let mut cmd = tool("pg_dump", address)?;
    let root = root.canonicalize()?;
    if root.starts_with(data.canonicalize()?) {
        return Err(Error::other("выберите хранилище копий вне папки данных"));
    }
    let tx = preflight(address, false).await?;
    let partial = partial_dir(&root, &backup_source(data, address)?)?;
    let dir = partial.path();
    let success = cmd
        .args([
            "--format=custom",
            "--exclude-table-data=*.sessions",
            "--exclude-table-data=*.label_bindings",
            "--file",
        ])
        .arg(dir.join(DUMP))
        .status()
        .map_err(|e| Error::other(format!("не удалось запустить pg_dump: {e}")))?
        .success();
    if !success {
        return Err(Error::other("pg_dump не смог сохранить базу PostgreSQL"));
    }
    fs::create_dir(dir.join("attachments"))?;
    copy_attachments(&tx, data, dir, CancellationToken::new(), include_workfiles)
        .await
        .map_err(Error::other)?;
    let missing = missing_files(&tx, dir).await.map_err(Error::other)?;
    if !missing.is_empty() {
        use std::io::Write;
        let mut list = std::io::BufWriter::new(fs::File::create_new(dir.join(MISSING_LIST))?);
        for id in &missing {
            writeln!(list, "{id}")?;
        }
        list.flush()?;
        list.get_ref().sync_all()?;
    }
    let manifest = Manifest {
        checksums: checksums(dir)?,
        missing_attachments: missing.len() as u64,
    };
    let bytes = serde_json::to_vec_pretty(&manifest).map_err(Error::other)?;
    write_synced(&dir.join(MANIFEST), &bytes)?;
    let ready = root.join(format!("pg-{}", uuid::Uuid::new_v4()));
    fs::remove_file(dir.join(PARTIAL_SOURCE))?;
    fs::rename(dir, &ready)?;
    Ok(BackupResult {
        path: ready,
        missing,
    })
}

fn check_destination(data: &Path) -> io::Result<()> {
    for entry in fs::read_dir(data)? {
        let entry = entry?;
        if entry.file_name() != "mywork.lock" || !entry.file_type()?.is_file() {
            return Err(Error::other(
                "для восстановления нужна новая пустая папка данных",
            ));
        }
    }
    Ok(())
}

/// Восстановление только в новую базу и новую папку. Ни очистки таблиц, ни
/// перезаписи прежних вложений. При обрыве не запускайте сервер на этой паре.
pub async fn restore(address: &str, data: &Path, copy: &Path) -> io::Result<u64> {
    let mut cmd = tool("pg_restore", address)?;
    check_destination(data)?;
    let copy = copy.canonicalize()?;
    let (expected, scope) = verify_copy(&copy)?;
    let tx = preflight(address, true).await?;
    let stage = super::private_tempdir(data, ".pg-restore-")?;
    let staged_files = stage.path().join("attachments");
    copy_package(&copy.join("attachments"), &staged_files)?;
    if Checksums::read_scope(
        &copy.join(DUMP),
        &staged_files,
        scope,
        &CancellationToken::new(),
    )? != expected.checksums
    {
        return Err(Error::other(
            "копия PostgreSQL изменилась во время восстановления",
        ));
    }
    // Отказ при COMMIT может означать и обрыв связи после фиксации.
    // Поэтому файлы уже должны лежать на месте и сохраняются при ошибке.
    fs::rename(staged_files, data.join("attachments"))?;
    let success = cmd
        .args([
            "--format=custom",
            "--single-transaction",
            "--exit-on-error",
            "--no-owner",
            "--no-acl",
        ])
        .arg(copy.join(DUMP))
        .status()
        .map_err(|e| Error::other(format!("не удалось запустить pg_restore: {e}")))?
        .success();
    if !success {
        return Err(Error::other(
            "pg_restore не смог восстановить базу. Проверьте копию и повторите в новой пустой папке",
        ));
    }
    reset_restored_queue(tx).await?;
    Ok(expected.missing_attachments)
}

async fn reset_restored_queue(tx: DatabaseTransaction) -> io::Result<()> {
    // В копии от предыдущей версии таблиц печати ещё нет. Миграции выполнит сервер.
    let failure = |_| Error::other("Не удалось остановить восстановленную очередь этикеток");
    let present = tx
        .query_one_raw(Statement::from_string(
            DatabaseBackend::Postgres,
            "SELECT to_regclass('label_jobs') IS NOT NULL",
        ))
        .await
        .map_err(failure)?
        .and_then(|row| row.try_get_by_index::<bool>(0).ok())
        .ok_or_else(|| Error::other("Не удалось проверить очередь этикеток"))?;
    if present {
        mw_db::transfer::reset_label_queue(&tx)
            .await
            .map_err(failure)?;
    }
    tx.commit().await.map_err(failure)
}
