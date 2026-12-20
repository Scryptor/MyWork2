//! Перенос между СУБД. Имена таблиц и столбцов берём из моделей, значения передаём
//! типизированными параметрами. Работаем только с новой схемой внутри транзакции ядра.
use std::collections::BTreeSet;

use sea_orm::sea_query::{Alias, Expr, Query};
use sea_orm::{
    ConnectionTrait, DatabaseTransaction, DbBackend, DbErr, EntityTrait, FromQueryResult,
    IdenStatic, Iterable, ModelTrait, PrimaryKeyTrait, QueryResult, Statement, Value,
};
use sea_orm_migration::MigratorTrait;

use crate::{entity::*, migration::Migrator};

struct Table {
    name: &'static str,
    columns: Vec<&'static str>,
    keys: Vec<&'static str>,
    automatic: bool,
    decode: fn(&QueryResult) -> Result<Vec<Value>, DbErr>,
}

fn table<E: EntityTrait>(entity: E) -> Table {
    Table {
        name: entity.as_str(),
        columns: E::Column::iter().map(|c| c.as_str()).collect(),
        keys: E::PrimaryKey::iter().map(|k| k.as_str()).collect(),
        automatic: E::PrimaryKey::auto_increment(),
        decode: |row| {
            let item = E::Model::from_query_result(row, "")?;
            Ok(E::Column::iter().map(|c| item.get(c)).collect())
        },
    }
}

// Родители раньше зависимых строк. Сеансы не переносятся.
fn tables() -> Vec<Table> {
    vec![
        table(setting::Entity),
        table(role::Entity),
        table(user::Entity),
        table(status::Entity),
        table(service_point::Entity),
        table(dictionary_item::Entity),
        table(client::Entity),
        table(client_phone::Entity),
        table(stock_category::Entity),
        table(stock_item::Entity),
        table(stock_offer::Entity),
        table(stock_entry_request::Entity),
        table(stock_compatibility::Entity),
        table(stock_rack::Entity),
        table(stock_place::Entity),
        table(stock_balance::Entity),
        table(order::Entity),
        table(order_rate_source::Entity),
        table(device::Entity),
        table(order_device::Entity),
        table(device_serial::Entity),
        table(order_comment::Entity),
        table(order_payment::Entity),
        table(payment_request::Entity),
        table(cash_entry::Entity),
        table(stock_operation::Entity),
        table(order_part::Entity),
        table(returned_part_request::Entity),
        table(order_tracking::Entity),
        table(attachment::Entity),
        table(document_template::Entity),
        table(assignment::Entity),
        table(assignment_assignee::Entity),
        table(assignment_notice::Entity),
        table(legacy_import::Entity),
        table(legacy_row::Entity),
        table(audit_log::Entity),
        table(order_event_time::Entity),
        table(order_handoff::Entity),
    ]
}

async fn names(db: &impl ConnectionTrait) -> Result<BTreeSet<String>, DbErr> {
    let backend = db.get_database_backend();
    let sql = match backend {
        DbBackend::Sqlite => {
            "SELECT name FROM sqlite_schema WHERE type='table' AND name NOT GLOB 'sqlite_*'"
        }
        DbBackend::Postgres => {
            "SELECT tablename FROM pg_catalog.pg_tables WHERE schemaname = current_schema()"
        }
        _ => return Err(DbErr::Custom("СУБД не поддерживается".into())),
    };
    db.query_all_raw(Statement::from_string(backend, sql))
        .await?
        .into_iter()
        .map(|r| r.try_get_by_index(0))
        .collect()
}

pub async fn check_schema(db: &impl ConnectionTrait) -> Result<(), DbErr> {
    let expected = tables()
        .into_iter()
        .map(|t| t.name)
        .chain(["sessions", "seaql_migrations"])
        .map(str::to_owned)
        .collect();
    if names(db).await? != expected {
        return Err(DbErr::Custom(
            "Состав таблиц отличается от схемы MyWork. Перенос остановлен".into(),
        ));
    }
    let versions: BTreeSet<String> = db
        .query_all_raw(Statement::from_string(
            db.get_database_backend(),
            "SELECT version FROM seaql_migrations",
        ))
        .await?
        .into_iter()
        .map(|r| r.try_get_by_index(0))
        .collect::<Result<_, _>>()?;
    if versions
        != Migrator::migrations()
            .iter()
            .map(|m| m.name().to_owned())
            .collect()
    {
        return Err(DbErr::Custom(
            "Версия базы не совпадает с версией программы".into(),
        ));
    }
    Ok(())
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct TransferCounts {
    pub orders: u64,
    pub clients: u64,
    pub attachments: u64,
    pub rows: u64,
}

pub async fn copy_records(
    from: &impl ConnectionTrait,
    to: &DatabaseTransaction,
) -> Result<TransferCounts, DbErr> {
    check_schema(from).await?;
    let existing = names(to).await?;
    // После инициализации с нулём миграций может быть только пустой журнал миграций.
    if !existing.is_empty()
        && (existing.len() != 1
            || !existing.contains("seaql_migrations")
            || to
                .query_one_raw(Statement::from_string(
                    to.get_database_backend(),
                    "SELECT 1 FROM seaql_migrations LIMIT 1",
                ))
                .await?
                .is_some())
    {
        return Err(DbErr::Custom(
            "Для переноса нужна пустая база без таблиц".into(),
        ));
    }
    Migrator::up(to, None).await?;
    check_schema(to).await?;
    let tables = tables();
    // Стартовые данные появились только что в этой же транзакции.
    for table in tables.iter().rev() {
        to.execute(
            &Query::delete()
                .from_table(Alias::new(table.name))
                .to_owned(),
        )
        .await?;
    }
    let mut totals = TransferCounts::default();
    for t in tables {
        let n = t.copy(from, to).await?;
        match t.name {
            "orders" => totals.orders = n,
            "clients" => totals.clients = n,
            "attachments" => totals.attachments = n,
            _ => {}
        }
        totals.rows += n;
    }
    Ok(totals)
}

impl Table {
    /// Текстовые ключи настроек, шаблонов и повторов должны сортироваться как в SQLite.
    async fn batch(
        &self,
        db: &impl ConnectionTrait,
        after: Option<i64>,
        offset: u64,
    ) -> Result<Vec<Vec<Value>>, DbErr> {
        let mut query = Query::select();
        query
            .columns(self.columns.iter().copied().map(Alias::new))
            .from(Alias::new(self.name))
            .limit(128);
        if self.name == "attachments" {
            query.and_where(Expr::cust("draft_key IS NULL OR order_id IS NOT NULL"));
        }
        if self.automatic {
            if let Some(id) = after {
                query.and_where(sea_orm::ExprTrait::gt(Expr::col(Alias::new("id")), id));
            }
        } else {
            query.offset(offset);
        }
        for key in &self.keys {
            let expr = if db.get_database_backend() == DbBackend::Postgres
                && matches!(
                    (self.name, *key),
                    (_, "key" | "kind" | "request_key")
                        | ("device_serials", "serial_key")
                        | ("devices", "id")
                ) {
                Expr::cust(format!("\"{key}\" COLLATE \"C\""))
            } else {
                Expr::col(Alias::new(*key))
            };
            query.order_by_expr(expr, sea_orm::Order::Asc);
        }
        db.query_all(&query)
            .await?
            .iter()
            .map(self.decode)
            .collect()
    }

    async fn copy(
        &self,
        from: &impl ConnectionTrait,
        to: &DatabaseTransaction,
    ) -> Result<u64, DbErr> {
        let mut count = 0;
        let mut after = None;
        loop {
            let mut rows = self.batch(from, after, count).await?;
            if rows.is_empty() {
                break;
            }
            // Старые базы SQLite могут содержать NUL. Приёмник сверяем с теми же
            // очищенными строками, которые отправляем в PostgreSQL.
            if to.get_database_backend() == DbBackend::Postgres {
                for value in rows.iter_mut().flatten() {
                    if let Value::String(Some(text)) = value {
                        text.retain(|c| c != '\0');
                    }
                }
            }
            let mut query = Query::insert();
            query
                .into_table(Alias::new(self.name))
                .columns(self.columns.iter().copied().map(Alias::new));
            for row in &rows {
                query
                    .values(row.iter().cloned().map(Expr::val))
                    .map_err(|e| DbErr::Custom(e.to_string()))?;
            }
            to.execute(&query).await?;
            if self.batch(to, after, count).await? != rows {
                return Err(DbErr::Custom(format!(
                    "Не совпадают записи таблицы {}",
                    self.name
                )));
            }
            count += rows.len() as u64;
            if self.automatic {
                let Some(Value::BigInt(Some(id))) = rows.last().and_then(|r| r.first()) else {
                    return Err(DbErr::Custom("Не удалось прочитать номер записи".into()));
                };
                after = Some(*id);
            }
        }
        if self.automatic {
            let last = last_id(from, self.name).await?.max(after.unwrap_or(0));
            set_last_id(to, self.name, last).await?;
        }
        Ok(count)
    }
}

/// Сохраняем пропуски, в том числе после удаления последней записи или импорта MyWork 2.
async fn last_id(db: &impl ConnectionTrait, table: &str) -> Result<i64, DbErr> {
    let backend = db.get_database_backend();
    let sql = match backend {
        DbBackend::Sqlite => {
            format!("SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name='{table}'),0)")
        }
        DbBackend::Postgres => format!(
            "SELECT CASE WHEN is_called THEN last_value ELSE last_value - 1 END FROM {table}_id_seq"
        ),
        _ => return Err(DbErr::Custom("СУБД не поддерживается".into())),
    };
    db.query_one_raw(Statement::from_string(backend, sql))
        .await?
        .ok_or_else(|| DbErr::RecordNotFound(table.into()))?
        .try_get_by_index(0)
}

async fn set_last_id(db: &DatabaseTransaction, table: &str, last: i64) -> Result<(), DbErr> {
    // Здесь и выше имена — исключительно из списка сущностей. Все последовательности созданы
    // миграциями в этой же транзакции, откат не меняет счётчики существующей мастерской.
    let sql = match db.get_database_backend() {
        DbBackend::Sqlite => format!(
            "DELETE FROM sqlite_sequence WHERE name='{table}'; INSERT INTO sqlite_sequence(name,seq) VALUES ('{table}',{last})"
        ),
        DbBackend::Postgres => format!(
            "SELECT setval(pg_get_serial_sequence('{table}', 'id'), {}, {})",
            last.max(1),
            last > 0
        ),
        _ => return Err(DbErr::Custom("СУБД не поддерживается".into())),
    };
    db.execute_unprepared(&sql).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::all_backends;

    async fn column_differences(db: &impl ConnectionTrait) -> Result<Vec<String>, DbErr> {
        let backend = db.get_database_backend();
        let mut differences = Vec::new();
        for table in tables() {
            let sql = match backend {
                DbBackend::Sqlite => "SELECT name FROM pragma_table_info(?)",
                DbBackend::Postgres => {
                    "SELECT column_name FROM information_schema.columns WHERE table_schema = current_schema() AND table_name = $1"
                }
                _ => return Err(DbErr::Custom("СУБД не поддерживается".into())),
            };
            let actual = db
                .query_all_raw(Statement::from_sql_and_values(
                    backend,
                    sql,
                    [table.name.into()],
                ))
                .await?
                .into_iter()
                .map(|r| r.try_get_by_index::<String>(0))
                .collect::<Result<BTreeSet<_>, _>>()?;
            let model = table.columns.into_iter().map(str::to_owned).collect();
            for name in actual.symmetric_difference(&model) {
                differences.push(format!("{}.{name}", table.name));
            }
        }
        Ok(differences)
    }

    #[tokio::test]
    async fn every_column_of_the_schema_is_in_the_models() -> Result<(), DbErr> {
        for (label, db) in all_backends().await {
            assert_eq!(
                column_differences(&db).await?,
                Vec::<String>::new(),
                "{label}"
            );
            db.execute_unprepared("ALTER TABLE orders ADD COLUMN extra_data TEXT")
                .await?;
            assert_eq!(
                column_differences(&db).await?,
                ["orders.extra_data"],
                "{label}"
            );
        }
        Ok(())
    }
}
