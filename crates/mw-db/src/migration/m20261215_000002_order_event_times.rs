//! Фактическое время статуса хранится независимо от времени записи в журнал.
use chrono::NaiveDateTime;
use sea_orm_migration::prelude::*;
use serde_json::Value as Json;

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
                .table(a("order_event_times"))
                .col(
                    ColumnDef::new(a("audit_id"))
                        .big_integer()
                        .not_null()
                        .primary_key(),
                )
                .col(ColumnDef::new(a("order_id")).big_integer().not_null())
                .col(ColumnDef::new(a("at")).timestamp().not_null())
                .col(ColumnDef::new(a("linked_issue")).boolean().not_null())
                .foreign_key(
                    ForeignKey::create()
                        .from(a("order_event_times"), a("audit_id"))
                        .to(a("audit_log"), a("id")),
                )
                .foreign_key(
                    ForeignKey::create()
                        .from(a("order_event_times"), a("order_id"))
                        .to(a("orders"), a("id")),
                )
                .to_owned(),
        )
        .await?;
        migrate_issues(m).await?;
        m.create_index(
            Index::create()
                .name("idx_order_event_times_order")
                .table(a("order_event_times"))
                .col(a("order_id"))
                .to_owned(),
        )
        .await
    }
}

// Старый журнал не всегда указывает, какой именно переход установил дату.
// Нужны единственная выдача, точное время и отсутствие ручной правки. Пропущенные
// или нечитаемые сведения оставляют дату карточки и переход независимыми.
async fn migrate_issues(m: &SchemaManager<'_>) -> Result<(), DbErr> {
    let a = Alias::new;
    let db = m.get_connection();
    let mut last = None::<i64>;
    loop {
        let mut orders = Query::select();
        orders
            .columns([a("id"), a("issued_at")])
            .from(a("orders"))
            .and_where(Expr::col(a("issued_at")).is_not_null())
            .order_by(a("id"), Order::Asc)
            .limit(128);
        if let Some(id) = last {
            orders.and_where(Expr::col(a("id")).gt(id));
        }
        let rows = db.query_all(&orders).await?;
        if rows.is_empty() {
            return Ok(());
        }
        let mut candidates = std::collections::BTreeMap::new();
        for row in rows {
            let id: i64 = row.try_get_by_index(0)?;
            let issued_at: NaiveDateTime = row.try_get_by_index(1)?;
            candidates.insert(id, (issued_at, None));
            last = Some(id);
        }
        let mut audit = Query::select();
        audit
            .columns([a("id"), a("order_id"), a("action"), a("at"), a("details")])
            .from(a("audit_log"))
            .and_where(Expr::col(a("order_id")).is_in(candidates.keys().copied()))
            .and_where(Expr::col(a("action")).is_in(["order.status_changed", "order.updated"]));
        for row in db.query_all(&audit).await? {
            let order_id: i64 = row.try_get_by_index(1)?;
            let Some((issued_at, event)) = candidates.get_mut(&order_id) else {
                continue;
            };
            let action: String = row.try_get_by_index(2)?;
            let details: Option<String> = row.try_get_by_index(4)?;
            let data = details
                .and_then(|s| serde_json::from_str::<Json>(&s).ok())
                .unwrap_or_default();
            if action == "order.updated" {
                if data["changes"]
                    .as_object()
                    .is_none_or(|fields| fields.contains_key("issued_at"))
                {
                    candidates.remove(&order_id);
                }
                continue;
            }
            if data["to_issued"] == false {
                continue;
            }
            let at: NaiveDateTime = row.try_get_by_index(3)?;
            if event.is_some()
                || at != *issued_at
                || data["to_issued"] != true
                || data["from_issued"] != false
                || data["intent"] == "undo_issue"
                || data["stamp_issued_at"] == false
                || data["without_repair"] == "buyout"
                || data["settlement"]["kind"] == "buyout"
            {
                candidates.remove(&order_id);
            } else {
                *event = Some(row.try_get_by_index::<i64>(0)?);
            }
        }
        let mut insert = Query::insert();
        insert.into_table(a("order_event_times")).columns([
            a("audit_id"),
            a("order_id"),
            a("at"),
            a("linked_issue"),
        ]);
        let mut any = false;
        for (order_id, (at, event)) in candidates {
            if let Some(audit_id) = event {
                insert
                    .values([audit_id.into(), order_id.into(), at.into(), true.into()])
                    .map_err(|e| DbErr::Migration(format!("перенос даты выдачи: {e}")))?;
                any = true;
            }
        }
        if any {
            db.execute(&insert).await?;
        }
    }
}
