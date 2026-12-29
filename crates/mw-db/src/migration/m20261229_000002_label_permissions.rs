//! Только роли со всеми правами непосредственно до появления этикеток.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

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
    "cash_view",
    "cash_manage",
];

fn a(name: &str) -> Alias {
    Alias::new(name)
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let db = m.get_connection();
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
            for permission in ["labels_print", "labels_manage"] {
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

        Ok(())
    }
}
