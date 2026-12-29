//! Перенос между СУБД. Имена таблиц и столбцов берём из моделей, значения передаём
//! типизированными параметрами. Работаем только с новой схемой внутри транзакции ядра.
use std::collections::BTreeSet;

use chrono::SubsecRound;
use sea_orm::sea_query::{Alias, Expr, Query};
use sea_orm::{
    ConnectionTrait, DatabaseTransaction, DbBackend, DbErr, EntityTrait, FromQueryResult,
    IdenStatic, Iterable, ModelTrait, PrimaryKeyTrait, QueryResult, Statement, Value,
};
use sea_orm_migration::MigratorTrait;

use crate::ids::{next_id_of, set_next_id_of};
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
        table(label_template::Entity),
        table(label_profile::Entity),
        table(label_printer::Entity),
        table(label_job::Entity),
        table(label_image::Entity),
        table(label_image_use::Entity),
        table(diagnostic::Entity),
        table(diagnostic_chunk::Entity),
        table(document_template::Entity),
        table(assignment::Entity),
        table(assignment_assignee::Entity),
        table(assignment_notice::Entity),
        table(legacy_import::Entity),
        table(legacy_row::Entity),
        table(audit_log::Entity),
        table(order_event_time::Entity),
        table(order_hidden_status::Entity),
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
        .chain(["sessions", "label_bindings", "seaql_migrations"])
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
    reset_label_queue(to).await?;
    Ok(totals)
}

impl Table {
    /// Условие продолжения и сортировка должны сравнивать строки одинаково в обеих СУБД.
    fn key_expr(&self, backend: DbBackend, key: &'static str) -> Expr {
        if backend == DbBackend::Postgres
            && matches!(
                (self.name, key),
                (_, "key" | "kind" | "request_key")
                    | ("device_serials", "serial_key")
                    | ("devices", "id")
            )
        {
            Expr::cust(format!("\"{key}\" COLLATE \"C\""))
        } else {
            Expr::col(Alias::new(key))
        }
    }

    fn key_values(&self, row: &[Value]) -> Result<Vec<Value>, DbErr> {
        self.keys
            .iter()
            .map(|key| {
                self.columns
                    .iter()
                    .position(|col| col == key)
                    .and_then(|i| row.get(i))
                    .cloned()
                    .ok_or_else(|| {
                        DbErr::Custom(format!("В таблице {} нет ключа {key}", self.name))
                    })
            })
            .collect()
    }

    async fn batch(
        &self,
        db: &impl ConnectionTrait,
        after: Option<&[Value]>,
    ) -> Result<Vec<Vec<Value>>, DbErr> {
        let mut query = Query::select();
        query
            .columns(self.columns.iter().copied().map(Alias::new))
            .from(Alias::new(self.name))
            // Двоичные части могут занимать по 256 КиБ. В памяти одновременно
            // находятся исходная порция, параметры записи и результат сверки.
            .limit(if self.name == "diagnostic_chunks" {
                8
            } else {
                128
            });
        if self.name == "attachments" {
            query.and_where(Expr::cust("(draft_key IS NULL OR order_id IS NOT NULL)"));
        }
        let keys = self
            .keys
            .iter()
            .map(|key| self.key_expr(db.get_database_backend(), key));
        if let Some(after) = after {
            use sea_orm::ExprTrait;
            let condition = match after {
                [value] => self
                    .key_expr(db.get_database_backend(), self.keys[0])
                    .gt(value.clone()),
                values => {
                    Expr::tuple(keys.clone()).gt(Expr::tuple(values.iter().cloned().map(Expr::val)))
                }
            };
            query.and_where(condition);
        }
        for expr in keys {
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
        let mut source_key: Option<Vec<Value>> = None;
        let mut target_key: Option<Vec<Value>> = None;
        loop {
            let mut rows = self.batch(from, source_key.as_deref()).await?;
            let Some(last) = rows.last() else {
                break;
            };
            // При очистке текстового ключа исходный курсор должен остаться неизменным.
            source_key = Some(self.key_values(last)?);
            // Старые базы SQLite могут содержать NUL. Приёмник сверяем с теми же
            // очищенными строками, которые отправляем в PostgreSQL.
            if to.get_database_backend() == DbBackend::Postgres {
                for row in &mut rows {
                    for (&column, value) in self.columns.iter().zip(row) {
                        match value {
                            Value::String(Some(text)) => text.retain(|c| c != '\0'),
                            // В старых квитанциях SQLite системные часы могли
                            // записать наносекунды. PostgreSQL хранит микросекунды.
                            Value::ChronoDateTime(Some(at))
                                if self.name == "diagnostics"
                                    && matches!(column, "received_utc" | "decided_utc") =>
                            {
                                *at = at.trunc_subsecs(6);
                            }
                            _ => {}
                        }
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
            if self.batch(to, target_key.as_deref()).await? != rows {
                return Err(DbErr::Custom(format!(
                    "Не совпадают записи таблицы {}",
                    self.name
                )));
            }
            count += rows.len() as u64;
            target_key = rows.last().map(|row| self.key_values(row)).transpose()?;
        }
        // После удаления последней строки счётчик может быть больше любого из ключей.
        if self.automatic {
            let maximum = match source_key.as_deref() {
                Some([Value::BigInt(Some(id))]) => *id,
                None => 0,
                _ => return Err(DbErr::Custom("Не удалось прочитать номер записи".into())),
            };
            let last = (next_id_of(from, self.name).await? - 1).max(maximum);
            let next = last
                .checked_add(1)
                .ok_or_else(|| DbErr::Custom(format!("Исчерпаны номера таблицы {}", self.name)))?;
            set_next_id_of(to, self.name, next).await?;
        }
        Ok(count)
    }
}

/// Полная замена базы после создания резервной копии. Профиль рулона остаётся на месте.
pub async fn reset_replaced_labels(tx: &DatabaseTransaction) -> Result<(), DbErr> {
    reset_label_queue(tx).await?;
    clear_replaced_label_content(tx).await
}

/// В режиме «Без входа» номер владельца всегда 0. Общие макеты тоже принадлежат прежней
/// мастерской, а их изображения удаляются вместе с вложениями при замене базы.
pub(crate) async fn clear_replaced_label_content(tx: &impl ConnectionTrait) -> Result<(), DbErr> {
    label_template::Entity::delete_many().exec(tx).await?;
    label_job::Entity::delete_many().exec(tx).await?;
    Ok(())
}

/// Данные мастерской перенесены, но подключение к устройству и право отправки не переносятся.
pub async fn reset_label_queue(tx: &DatabaseTransaction) -> Result<(), DbErr> {
    reset_label_queue_in(tx).await
}

/// Миграции получают транзакцию через SchemaManager.
pub(crate) async fn reset_label_queue_in(tx: &impl ConnectionTrait) -> Result<(), DbErr> {
    use label_job::Column as J;
    use label_printer::Column as P;
    use sea_orm::{ColumnTrait, ExprTrait, QueryFilter, QuerySelect, QueryTrait};
    label_binding::Entity::delete_many().exec(tx).await?;
    // Новую привязку, доступ и установленный физический рулон подтверждают на месте.
    // Если копия сделана во время передачи, сначала требуется проверить ленту.
    let sending = label_job::Entity::find()
        .select_only()
        .column(J::PrinterId)
        .filter(J::Status.eq("sending"))
        .into_query();
    label_printer::Entity::update_many()
        .col_expr(P::Paused, Expr::value(true))
        .filter(P::Id.in_subquery(sending))
        .exec(tx)
        .await?;
    label_printer::Entity::update_many()
        .col_expr(P::Shared, Expr::value(false))
        .col_expr(P::Version, Expr::col(P::Version).add(1))
        .filter(P::Retired.eq(false))
        .exec(tx)
        .await?;
    label_printer::Entity::update_many()
        .col_expr(P::Pending, Expr::col(P::Profile))
        .filter(P::Retired.eq(false))
        .filter(P::Emulator.eq(false))
        .exec(tx)
        .await?;
    for (states, status, reason) in [
        (
            &["queued", "reserved", "blocked"][..],
            "cancelled",
            "Не отправлено. База восстановлена или перенесена",
        ),
        (
            &["sending"],
            "unknown",
            "Результат неизвестен. Проверьте ленту",
        ),
    ] {
        label_job::Entity::update_many()
            .col_expr(J::Status, Expr::value(status))
            .col_expr(J::Reason, Expr::value(reason))
            .filter(J::Status.is_in(states.iter().copied()))
            .exec(tx)
            .await?;
    }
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
