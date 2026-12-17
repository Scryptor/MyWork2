//! Поступления за период. День платежа не зависит от даты выдачи и времени внесения записи.
use std::collections::BTreeMap;

use chrono::NaiveDate;
use mw_db::entity::{order, order_payment};
use mw_domain::money::Money;
use mw_domain::payment::PaymentMethod;
use mw_domain::permission::Permission;
use sea_orm::sea_query::{Expr, ExprTrait, Query};
use sea_orm::{ConnectionTrait, StatementBuilder};
use serde::{Deserialize, Serialize};

use super::{check_period, orders::add};
use crate::{Actor, Core, CoreError};

/// Общая сумма поступлений и суммы по способам оплаты.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
pub struct ReceiptTotals {
    pub cash: Money,
    pub card: Money,
    pub transfer: Money,
    /// Платежи без сведений о способе оплаты.
    pub unknown: Money,
    pub total: Money,
}

impl ReceiptTotals {
    fn record(&mut self, method: Option<PaymentMethod>, amount: Money) -> Result<(), CoreError> {
        let subtotal = match method {
            Some(PaymentMethod::Cash) => &mut self.cash,
            Some(PaymentMethod::Card) => &mut self.card,
            Some(PaymentMethod::Transfer) => &mut self.transfer,
            None => &mut self.unknown,
        };
        *subtotal = add(*subtotal, amount)?;
        self.total = add(self.total, amount)?;
        Ok(())
    }
}

/// Поступления за один день.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct ReceiptDay {
    pub day: NaiveDate,
    pub totals: ReceiptTotals,
}

/// Дни с платежами в календарном порядке и итог за весь период.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct ReceiptsReport {
    pub days: Vec<ReceiptDay>,
    pub totals: ReceiptTotals,
}

impl Core {
    pub async fn receipts_report(
        &self,
        actor: &Actor,
        from: Option<NaiveDate>,
        to: Option<NaiveDate>,
        service_point_id: Option<i64>,
    ) -> Result<ReceiptsReport, CoreError> {
        actor.require(Permission::ReportsView)?;
        check_period(from, to)?;
        let p = |col| (order_payment::Entity, col);
        let day = p(order_payment::Column::Day);
        let mut query = Query::select();
        query
            .columns([
                day,
                p(order_payment::Column::PaymentMethod),
                p(order_payment::Column::Amount),
            ])
            .from(order_payment::Entity)
            .inner_join(
                order::Entity,
                Expr::col(p(order_payment::Column::OrderId))
                    .equals((order::Entity, order::Column::Id)),
            )
            // Валовые поступления не включают выплаты и восстановление отменённой выплаты.
            .and_where(Expr::col(p(order_payment::Column::ReversalOf)).is_null())
            .and_where(Expr::col((order::Entity, order::Column::DeletedAt)).is_null());
        if let Some(from) = from {
            query.and_where(Expr::col(day).gte(from));
        }
        if let Some(to) = to {
            query.and_where(Expr::col(day).lte(to));
        }
        if let Some(point) = service_point_id {
            query.and_where(Expr::col((order::Entity, order::Column::ServicePointId)).eq(point));
        }
        let rows = self
            .db
            .query_all_raw(StatementBuilder::build(
                &query,
                &self.db.get_database_backend(),
            ))
            .await?;
        let mut days = BTreeMap::<NaiveDate, ReceiptTotals>::new();
        let mut totals = ReceiptTotals::default();
        for row in rows {
            let method = row
                .try_get_by_index::<Option<String>>(1)?
                .and_then(|code| code.parse().ok());
            let amount = Money::from_kopecks(row.try_get_by_index(2)?);
            days.entry(row.try_get_by_index(0)?)
                .or_default()
                .record(method, amount)?;
            totals.record(method, amount)?;
        }
        Ok(ReceiptsReport {
            days: days
                .into_iter()
                .map(|(day, totals)| ReceiptDay { day, totals })
                .collect(),
            totals,
        })
    }
}
