//! Место устройства, точка выдачи и переход к клиенту после объединения карточек.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let a = Alias::new;
        for (table, name) in [
            ("clients", "merged_into_id"),
            ("orders", "pickup_point_id"),
            ("orders", "storage_rack_id"),
            ("orders", "storage_shelf"),
            ("orders", "storage_cell"),
        ] {
            let mut col = ColumnDef::new(a(name));
            if matches!(name, "storage_shelf" | "storage_cell") {
                col.integer();
            } else {
                col.big_integer();
            }
            m.alter_table(
                Table::alter()
                    .table(a(table))
                    .add_column(col.null())
                    .to_owned(),
            )
            .await?;
        }
        m.create_index(
            Index::create()
                .name("idx_orders_storage_rack")
                .table(a("orders"))
                .col(a("storage_rack_id"))
                .to_owned(),
        )
        .await?;

        // Старые ссылки тоже должны работать. Не переносим содержимое карточек из журнала.
        let db = m.get_connection();
        let mut last = 0i64;
        loop {
            let mut query = Query::select();
            query
                .columns([a("id"), a("client_id"), a("details")])
                .from(a("audit_log"))
                .and_where(Expr::col(a("action")).eq("client.merged"))
                .and_where(Expr::col(a("id")).gt(last))
                .order_by(a("id"), Order::Asc)
                .limit(128);
            let rows = db.query_all(&query).await?;
            if rows.is_empty() {
                break;
            }
            for row in rows {
                last = row.try_get_by_index(0)?;
                let Some(target) = row.try_get_by_index::<Option<i64>>(1)? else {
                    continue;
                };
                let Some(text) = row.try_get_by_index::<Option<String>>(2)? else {
                    continue;
                };
                let Ok(details) = serde_json::from_str::<serde_json::Value>(&text) else {
                    continue;
                };
                let Some(sources) = details["sources"].as_array() else {
                    continue;
                };
                for id in sources
                    .iter()
                    .filter_map(|s| s["id"].as_i64())
                    .filter(|&id| id != target)
                {
                    let mut update = Query::update();
                    update
                        .table(a("clients"))
                        .value(a("merged_into_id"), target)
                        .and_where(Expr::col(a("id")).eq(id))
                        .and_where(Expr::col(a("deleted_at")).is_not_null());
                    db.execute(&update).await?;
                }
            }
        }
        Ok(())
    }
}
