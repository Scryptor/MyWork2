//! Право на поручения получают полные администраторы и неизменённые штатные роли мастерской.
use std::collections::BTreeSet;

use mw_domain::search::normalize_search;
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

// Наборы прав зафиксированы на момент выпуска миграции.
const ADMIN: &[&str] = &[
    "orders_create",
    "orders_edit",
    "orders_delete",
    "order_dates_edit",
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
];
const MASTER: &[&str] = &["orders_edit", "stock_view", "clients_view"];
const CLERK: &[&str] = &[
    "orders_create",
    "orders_edit",
    "stock_view",
    "clients_view",
    "clients_create",
    "clients_edit",
];
const USE: &str = "assignments_use";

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
        query
            .columns([a("id"), a("name"), a("permissions")])
            .from(a("roles"));
        for row in db.query_all(&query).await? {
            let id: i64 = row.try_get_by_index(0)?;
            let name: String = row.try_get_by_index(1)?;
            let raw: String = row.try_get_by_index(2)?;
            let Ok(mut list) = serde_json::from_str::<Vec<String>>(&raw) else {
                continue;
            };
            let set: BTreeSet<_> = list.iter().map(String::as_str).collect();
            let builtin = match normalize_search(&name).as_str() {
                "мастер" => Some(MASTER),
                "приемщик" => Some(CLERK),
                _ => None,
            };
            let full_admin = ADMIN.iter().all(|p| set.contains(p));
            let original_role =
                builtin.is_some_and(|permissions| set == permissions.iter().copied().collect());
            if set.contains(USE) || !(full_admin || original_role) {
                continue;
            }
            list.push(USE.to_owned());
            let json = serde_json::to_string(&list)
                .map_err(|e| DbErr::Migration(format!("права роли: {e}")))?;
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
