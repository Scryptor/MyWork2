//! Итоги, расшифровка и переход к заказам используют один отбор по операциям.
use chrono::{NaiveDate, NaiveDateTime};
use mw_db::entity::{audit_log as audit, order, order_handoff as handoff};
use mw_domain::{permission::Permission, search::normalize_search};
use sea_orm::sea_query::{Asterisk, Expr, ExprTrait, Func, Order, Query, SelectStatement};
use sea_orm::{ConnectionTrait, StatementBuilder};
use serde::{Deserialize, Serialize};

use super::{check_period, period_bounds};
use crate::orders::{
    device_line,
    handoffs::{active_handoffs, live_handoffs},
};
use crate::page::validate_page;
use crate::{Actor, Core, CoreError, HandoffActor, HandoffKind, HandoffPerson, Page, PageRequest};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HandoffFilter {
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub point_id: Option<i64>,
    pub device_type: Option<String>,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum HandoffSide {
    Intake,
    Issue,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoffSelection {
    pub filter: HandoffFilter,
    pub actor: HandoffActor,
    pub side: Option<HandoffSide>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct HandoffSummary {
    pub person: HandoffPerson,
    pub received: u64,
    pub issued: u64,
}

#[derive(
    Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
pub struct HandoffReport {
    pub rows: Vec<HandoffSummary>,
    pub received: u64,
    pub issued: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct HandoffRow {
    /// Номер действия. Один заказ может встречаться несколько раз.
    pub id: i64,
    pub order_id: i64,
    pub kind: HandoffKind,
    pub at: NaiveDateTime,
    pub device: String,
}

fn h(col: handoff::Column) -> Expr {
    Expr::col((handoff::Entity, col))
}
fn o(col: order::Column) -> Expr {
    Expr::col((order::Entity, col))
}

impl HandoffFilter {
    fn apply(&self, q: &mut SelectStatement) -> Result<(), CoreError> {
        check_period(self.from, self.to)?;
        let (start, end) = period_bounds(self.from, self.to);
        if let Some(start) = start {
            q.and_where(h(handoff::Column::At).gte(start));
        }
        if let Some(end) = end {
            q.and_where(h(handoff::Column::At).lt(end));
        }
        if let Some(point) = self.point_id {
            q.and_where(h(handoff::Column::PointId).eq(point));
        }
        if let Some(ty) = self
            .device_type
            .as_deref()
            .filter(|ty| !ty.trim().is_empty())
        {
            q.and_where(o(order::Column::DeviceTypeKey).eq(normalize_search(ty)));
        }
        Ok(())
    }
}

impl HandoffSelection {
    fn apply(&self, q: &mut SelectStatement) -> Result<(), CoreError> {
        self.filter.apply(q)?;
        q.and_where(self.actor.matches());
        let kind = h(handoff::Column::Kind);
        match self.side {
            Some(HandoffSide::Intake) => {
                q.and_where(kind.ne(HandoffKind::Issue.as_str()));
            }
            Some(HandoffSide::Issue) => {
                q.and_where(kind.eq(HandoffKind::Issue.as_str()));
            }
            None => {}
        }
        Ok(())
    }

    /// В списке orders уже есть во внешнем запросе. EXISTS сохраняет один экземпляр заказа.
    pub(crate) fn order_condition(&self, actor: &Actor) -> Result<Expr, CoreError> {
        actor.require(Permission::ReportsView)?;
        let mut q = active_handoffs();
        q.expr(Expr::val(1))
            .and_where(h(handoff::Column::OrderId).equals((order::Entity, order::Column::Id)))
            .and_where(o(order::Column::DeletedAt).is_null());
        self.apply(&mut q)?;
        Ok(Expr::exists(q))
    }
}

impl Core {
    pub async fn handoff_report(
        &self,
        actor: &Actor,
        filter: &HandoffFilter,
    ) -> Result<HandoffReport, CoreError> {
        actor.require(Permission::ReportsView)?;
        let mut totals = live_handoffs();
        filter.apply(&mut totals)?;
        let issued = h(handoff::Column::Kind).eq(HandoffKind::Issue.as_str());
        totals
            .expr_as(h(handoff::Column::AuditId).max(), "last_id")
            .expr_as(Func::count(Expr::col(Asterisk)), "actions")
            .expr_as(
                Func::count(Expr::case(issued, 1).finally(Expr::cust("NULL"))),
                "issued",
            )
            .group_by_col((audit::Entity, audit::Column::UserId));
        // Одно имя на сотрудника, даже если его успели переименовать за период.
        let mut q = Query::select();
        q.columns([audit::Column::UserId, audit::Column::UserName])
            .columns(["actions", "issued"])
            .from_subquery(totals, "totals")
            .inner_join(
                audit::Entity,
                Expr::col("last_id").equals((audit::Entity, audit::Column::Id)),
            )
            .order_by("last_id", Order::Asc);
        let mut result = HandoffReport::default();
        for row in self
            .db
            .query_all_raw(StatementBuilder::build(&q, &self.db.get_database_backend()))
            .await?
        {
            let total = row.try_get_by_index::<i64>(2)?.unsigned_abs();
            let issued = row.try_get_by_index::<i64>(3)?.unsigned_abs();
            let received = total - issued;
            result.received += received;
            result.issued += issued;
            result.rows.push(HandoffSummary {
                person: HandoffPerson::new(row.try_get_by_index(0)?, row.try_get_by_index(1)?),
                received,
                issued,
            });
        }
        Ok(result)
    }

    pub async fn handoff_details(
        &self,
        actor: &Actor,
        selection: &HandoffSelection,
        page: PageRequest,
    ) -> Result<Page<HandoffRow>, CoreError> {
        actor.require(Permission::ReportsView)?;
        validate_page(page.limit, page.offset)?;
        let backend = self.db.get_database_backend();
        let mut q = live_handoffs();
        selection.apply(&mut q)?;
        let mut count = q.clone();
        count.expr(Func::count(Expr::col(Asterisk)));
        let total = self
            .db
            .query_one_raw(StatementBuilder::build(&count, &backend))
            .await?
            .ok_or_else(|| CoreError::Internal("Пустой результат подсчёта операций".into()))?
            .try_get_by_index::<i64>(0)?
            .unsigned_abs();
        q.columns(
            [
                handoff::Column::AuditId,
                handoff::Column::OrderId,
                handoff::Column::Kind,
                handoff::Column::At,
            ]
            .map(|c| (handoff::Entity, c)),
        )
        .columns(
            [
                order::Column::DeviceType,
                order::Column::Brand,
                order::Column::Model,
            ]
            .map(|c| (order::Entity, c)),
        )
        .order_by((handoff::Entity, handoff::Column::At), Order::Desc)
        .order_by(handoff::Column::AuditId, Order::Desc)
        .limit(page.limit)
        .offset(page.offset);
        let mut items = Vec::new();
        for row in self
            .db
            .query_all_raw(StatementBuilder::build(&q, &backend))
            .await?
        {
            items.push(HandoffRow {
                id: row.try_get_by_index(0)?,
                order_id: row.try_get_by_index(1)?,
                kind: HandoffKind::parse(&row.try_get_by_index::<String>(2)?)?,
                at: row.try_get_by_index(3)?,
                device: device_line(
                    &row.try_get_by_index::<String>(4)?,
                    &row.try_get_by_index::<String>(5)?,
                    &row.try_get_by_index::<String>(6)?,
                ),
            });
        }
        Ok(Page { items, total })
    }
}
