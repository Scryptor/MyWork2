//! Подтверждённые операции приёма и выдачи привязаны к журналу заказа.
use chrono::NaiveDateTime;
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
        m.create_table(
            Table::create()
                .table(a("order_handoffs"))
                .col(
                    ColumnDef::new(a("audit_id"))
                        .big_integer()
                        .not_null()
                        .primary_key(),
                )
                .col(ColumnDef::new(a("order_id")).big_integer().not_null())
                .col(ColumnDef::new(a("kind")).text().not_null())
                .check(Expr::col(a("kind")).is_in(["intake", "warranty", "issue"]))
                .col(ColumnDef::new(a("at")).timestamp().not_null())
                .col(ColumnDef::new(a("point_id")).big_integer().null())
                .col(ColumnDef::new(a("issue_version")).big_integer().null())
                .col(
                    ColumnDef::new(a("cancelled_by_audit_id"))
                        .big_integer()
                        .null(),
                )
                .foreign_key(
                    ForeignKey::create()
                        .from(a("order_handoffs"), a("audit_id"))
                        .to(a("audit_log"), a("id")),
                )
                .foreign_key(
                    ForeignKey::create()
                        .from(a("order_handoffs"), a("order_id"))
                        .to(a("orders"), a("id")),
                )
                .foreign_key(
                    ForeignKey::create()
                        .from(a("order_handoffs"), a("cancelled_by_audit_id"))
                        .to(a("audit_log"), a("id")),
                )
                .to_owned(),
        )
        .await?;
        migrate_intakes(m).await?;
        m.create_index(
            Index::create()
                .name("idx_order_handoffs_order_kind_audit")
                .table(a("order_handoffs"))
                .col(a("order_id"))
                .col(a("kind"))
                .col(a("audit_id"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("idx_order_handoffs_at_audit")
                .table(a("order_handoffs"))
                .col(a("at"))
                .col(a("audit_id"))
                .to_owned(),
        )
        .await
    }
}

// Прежняя смена статуса не отличает выдачу от отмены возврата в работу.
// Точку в момент приёма нельзя надёжно восстановить из текущей карточки.
async fn migrate_intakes(m: &SchemaManager<'_>) -> Result<(), DbErr> {
    let a = Alias::new;
    let db = m.get_connection();
    let mut last = None::<i64>;
    loop {
        let mut query = Query::select();
        query
            .columns([a("id"), a("order_id"), a("action"), a("at"), a("details")])
            .from(a("audit_log"))
            .and_where(Expr::col(a("action")).is_in(["order.created", "order.warranty_case"]))
            .and_where(Expr::cust(
                "EXISTS (SELECT 1 FROM orders WHERE orders.id = audit_log.order_id)",
            ))
            .and_where(Expr::cust(
                "(action <> 'order.created' OR NOT EXISTS (
                    SELECT 1 FROM audit_log older WHERE older.order_id = audit_log.order_id
                    AND older.action = 'order.created' AND older.id < audit_log.id
                ))",
            ))
            .order_by(a("id"), Order::Asc)
            .limit(128);
        if let Some(id) = last {
            query.and_where(Expr::col(a("id")).gt(id));
        }
        let rows = db.query_all(&query).await?;
        if rows.is_empty() {
            return Ok(());
        }
        let mut insert = Query::insert();
        insert.into_table(a("order_handoffs")).columns([
            a("audit_id"),
            a("order_id"),
            a("kind"),
            a("at"),
        ]);
        for row in rows {
            let id: i64 = row.try_get_by_index(0)?;
            let order_id: i64 = row.try_get_by_index(1)?;
            let action: String = row.try_get_by_index(2)?;
            let at: NaiveDateTime = row.try_get_by_index(3)?;
            let (kind, at) = if action == "order.warranty_case" {
                let details: Option<String> = row.try_get_by_index(4)?;
                let date = details
                    .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                    .and_then(|v| v["at"].as_str()?.parse().ok());
                ("warranty", date.unwrap_or(at))
            } else {
                ("intake", at)
            };
            insert
                .values([id.into(), order_id.into(), kind.into(), at.into()])
                .map_err(|e| DbErr::Migration(format!("перенос приёма: {e}")))?;
            last = Some(id);
        }
        db.execute(&insert).await?;
    }
}
