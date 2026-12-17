//! Чтение существующей базы до миграций. Ошибка соединения не доказывает повреждение.

use std::{collections::BTreeSet, path::Path};

use sea_orm::{ConnectionTrait, DbBackend, DbErr, Statement};
use sea_orm_migration::MigratorTrait;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DatabaseProbe {
    Empty,
    Upgrade,
    Ready,
    ReadOnly,
    Incompatible,
}

/// Вызывающий код ограничивает время ожидания. Проверка не создаёт таблицу миграций.
pub async fn probe(db: &impl ConnectionTrait) -> Result<DatabaseProbe, DbErr> {
    let backend = db.get_database_backend();
    let tables = match backend {
        DbBackend::Sqlite => {
            "SELECT name FROM sqlite_schema WHERE type='table' AND name NOT GLOB 'sqlite_*'"
        }
        DbBackend::Postgres => {
            let read_only: bool = db
                .query_one_raw(Statement::from_string(
                    backend,
                    "SELECT pg_is_in_recovery() OR current_setting('transaction_read_only') = 'on'",
                ))
                .await?
                .ok_or_else(|| DbErr::Custom("Нет ответа PostgreSQL".into()))?
                .try_get_by_index(0)?;
            if read_only {
                return Ok(DatabaseProbe::ReadOnly);
            }
            "SELECT tablename FROM pg_catalog.pg_tables WHERE schemaname = current_schema()"
        }
        _ => return Err(DbErr::Custom("СУБД не поддерживается".into())),
    };
    let names = db
        .query_all_raw(Statement::from_string(backend, tables))
        .await?
        .into_iter()
        .map(|r| r.try_get_by_index::<String>(0))
        .collect::<Result<BTreeSet<_>, _>>()?;
    if names.is_empty() {
        return Ok(DatabaseProbe::Empty);
    }
    if !names.contains("seaql_migrations") {
        return Ok(DatabaseProbe::Incompatible);
    }
    let installed = db
        .query_all_raw(Statement::from_string(
            backend,
            "SELECT version FROM seaql_migrations",
        ))
        .await?
        .into_iter()
        .map(|r| r.try_get_by_index::<String>(0))
        .collect::<Result<BTreeSet<_>, _>>()?;
    if installed.is_empty() && names.len() == 1 {
        return Ok(DatabaseProbe::Empty);
    }
    let known = crate::migration::Migrator::migrations();
    if installed.is_empty()
        || installed.len() > known.len()
        || !known
            .iter()
            .take(installed.len())
            .all(|m| installed.contains(m.name()))
    {
        return Ok(DatabaseProbe::Incompatible);
    }
    if installed.len() < known.len() {
        return Ok(DatabaseProbe::Upgrade);
    }
    crate::transfer::check_schema(db).await?;
    for query in [
        "SELECT id FROM orders LIMIT 1",
        "SELECT id FROM clients LIMIT 1",
        "SELECT order_id, reversal_of FROM order_payments LIMIT 1",
        "SELECT id, kind, day, amount, payment_id, point_id, related_id FROM cash_entries LIMIT 1",
        "SELECT order_id, request_key, added_by_id, payment_id FROM payment_requests LIMIT 1",
    ] {
        db.query_one_raw(Statement::from_string(backend, query))
            .await?;
    }
    Ok(DatabaseProbe::Ready)
}

/// Только существующий файл. Не переключаем режим журнала и не отбрасываем WAL.
pub async fn check_sqlite(path: &Path) -> Result<(), DbErr> {
    use sea_orm::sqlx::{self, ConnectOptions, Connection, sqlite::SqliteConnectOptions};
    let failed = || DbErr::Custom("Не удалось подтвердить целостность SQLite".into());
    let mut conn = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(false)
        .read_only(true)
        .connect()
        .await
        .map_err(|_| failed())?;
    let result = async {
        let quick: String = sqlx::query_scalar("PRAGMA quick_check")
            .fetch_one(&mut conn)
            .await
            .map_err(|_| failed())?;
        if quick != "ok" {
            // Полная проверка не заменяет и не исправляет исходную базу.
            sqlx::query("PRAGMA integrity_check")
                .fetch_one(&mut conn)
                .await
                .map_err(|_| failed())?;
            return Err(failed());
        }
        if sqlx::query("PRAGMA foreign_key_check")
            .fetch_optional(&mut conn)
            .await
            .map_err(|_| failed())?
            .is_some()
        {
            return Err(failed());
        }
        Ok(())
    }
    .await;
    conn.close().await.map_err(|_| failed())?;
    result
}
