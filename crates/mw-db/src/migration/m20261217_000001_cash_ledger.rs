//! Касса. У ранее полученных платежей точку удаётся определить только по заказу.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

// Полный набор до этой миграции не зависит от будущих изменений ролей.
const ADMIN: &[&str] = &[
    "orders_create",
    "orders_edit",
    "orders_delete",
    "order_dates_edit",
    "order_master_assign",
    "reports_view",
    "data_export",
    "stock_view",
    "stock_create",
    "stock_edit",
    "stock_delete",
    "clients_view",
    "clients_create",
    "clients_edit",
    "clients_delete",
    "clients_merge",
    "settings_manage",
    "users_manage",
    "audit_view",
    "assignments_use",
    "cash",
];

fn a(name: &str) -> Alias {
    Alias::new(name)
}

fn text(name: &str) -> ColumnDef {
    ColumnDef::new(a(name)).text().not_null().default("").take()
}

fn optional_id(name: &str) -> ColumnDef {
    ColumnDef::new(a(name)).big_integer().null().take()
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.alter_table(
            Table::alter()
                .table(a("order_payments"))
                .add_column(optional_id("reversal_of"))
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table(a("cash_entries"))
                .col(
                    ColumnDef::new(a("id"))
                        .big_integer()
                        .not_null()
                        .auto_increment()
                        .primary_key(),
                )
                .col(ColumnDef::new(a("kind")).text().not_null())
                .col(ColumnDef::new(a("day")).date().not_null())
                .col(ColumnDef::new(a("payment_time")).time().null())
                .col(ColumnDef::new(a("point_id")).big_integer().not_null())
                .col(optional_id("target_point_id"))
                .col(ColumnDef::new(a("method")).text().null())
                .col(ColumnDef::new(a("amount")).big_integer().not_null())
                .col(text("category"))
                .col(text("contact"))
                .col(text("note"))
                .col(text("employee"))
                .col(optional_id("user_id"))
                .col(text("received_by"))
                .col(ColumnDef::new(a("created_at")).timestamp().not_null())
                .col(optional_id("order_id"))
                .col(
                    ColumnDef::new(a("payment_id"))
                        .big_integer()
                        .null()
                        .unique_key(),
                )
                .col(optional_id("related_id"))
                .col(
                    ColumnDef::new(a("estimated"))
                        .boolean()
                        .not_null()
                        .default(false),
                )
                .col(optional_id("expected"))
                .col(optional_id("counted"))
                .col(ColumnDef::new(a("request_key")).text().null().unique_key())
                .col(ColumnDef::new(a("request_data")).text().null())
                .foreign_key(
                    ForeignKey::create()
                        .from(a("cash_entries"), a("payment_id"))
                        .to(a("order_payments"), a("id"))
                        .on_delete(ForeignKeyAction::SetNull),
                )
                .foreign_key(
                    ForeignKey::create()
                        .from(a("cash_entries"), a("order_id"))
                        .to(a("orders"), a("id")),
                )
                .to_owned(),
        )
        .await?;
        for (table, name, columns) in [
            (
                "order_payments",
                "idx_payment_reversal",
                &["reversal_of"][..],
            ),
            ("cash_entries", "idx_cash_day", &["day", "id"][..]),
            ("cash_entries", "idx_cash_source", &["point_id", "day"][..]),
            (
                "cash_entries",
                "idx_cash_target",
                &["target_point_id", "day"][..],
            ),
            ("cash_entries", "idx_cash_related", &["related_id"][..]),
            (
                "cash_entries",
                "idx_cash_shift",
                &["kind", "point_id", "id"][..],
            ),
        ] {
            let mut index = Index::create();
            index.name(name).table(a(table));
            for name in columns {
                index.col(a(name));
            }
            m.create_index(index.to_owned()).await?;
        }
        let db = m.get_connection();
        for (kind, items) in [
            (
                "cash_income",
                &["Прочие поступления", "Продажа", "Внесение средств"][..],
            ),
            (
                "cash_expense",
                &[
                    "Закупка запчастей",
                    "Аренда",
                    "Зарплата",
                    "Доставка",
                    "Расходники",
                    "Реклама",
                    "Прочие расходы",
                ][..],
            ),
        ] {
            for (position, value) in (0_i32..).zip(items) {
                let mut insert = Query::insert();
                insert
                    .into_table(a("dictionary_items"))
                    .columns([a("kind"), a("value"), a("sort_order")])
                    .values([kind.into(), (*value).into(), position.into()])
                    .map_err(|e| DbErr::Migration(e.to_string()))?;
                m.exec_stmt(insert).await?;
            }
        }
        let mut query = Query::select();
        query.columns([a("id"), a("permissions")]).from(a("roles"));
        for row in db.query_all(&query).await? {
            let id: i64 = row.try_get_by_index(0)?;
            let raw: String = row.try_get_by_index(1)?;
            let Ok(mut list) = serde_json::from_str::<Vec<String>>(&raw) else {
                continue;
            };
            if !ADMIN.iter().all(|p| list.iter().any(|v| v == p)) {
                continue;
            }
            let len = list.len();
            for permission in ["cash_view", "cash_manage"] {
                if !list.iter().any(|item| item == permission) {
                    list.push(permission.to_owned());
                }
            }
            if list.len() == len {
                continue;
            }
            let json = serde_json::to_string(&list).map_err(|e| DbErr::Migration(e.to_string()))?;
            let mut update = Query::update();
            update
                .table(a("roles"))
                .value(a("permissions"), json)
                .value(a("version"), Expr::col(a("version")).add(1))
                .and_where(Expr::col(a("id")).eq(id));
            db.execute(&update).await?;
        }
        crate::backfill::cash_entries(db).await?;
        Ok(())
    }
}
