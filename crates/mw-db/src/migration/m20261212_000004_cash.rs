//! Фактическое время и способ платежа. Право «Касса» сохраняет прежний доступ к платежам.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

fn a(name: &str) -> Alias {
    Alias::new(name)
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        for mut column in [
            ColumnDef::new(a("payment_time")).time().null().take(),
            ColumnDef::new(a("payment_method")).text().null().take(),
        ] {
            m.alter_table(
                Table::alter()
                    .table(a("order_payments"))
                    .add_column(&mut column)
                    .to_owned(),
            )
            .await?;
        }
        m.create_index(
            Index::create()
                .name("idx_order_payments_day")
                .table(a("order_payments"))
                .col(a("day"))
                .to_owned(),
        )
        .await?;

        let db = m.get_connection();
        let mut query = Query::select();
        query.columns([a("id"), a("permissions")]).from(a("roles"));
        for row in db.query_all(&query).await? {
            let id: i64 = row.try_get_by_index(0)?;
            let raw: String = row.try_get_by_index(1)?;
            let Ok(mut permissions) = serde_json::from_str::<Vec<String>>(&raw) else {
                continue;
            };
            // Роль только с созданием заказов не должна получить право удалять чужие платежи.
            if !permissions.iter().any(|p| p == "orders_edit")
                || permissions.iter().any(|p| p == "cash")
            {
                continue;
            }
            permissions.push("cash".to_owned());
            let json = serde_json::to_string(&permissions)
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
