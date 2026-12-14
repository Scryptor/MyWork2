//! Остатки по выданным заказам на текущий момент. Переплата по одному заказу
//! не погашает долг по другому, даже у того же клиента.

use std::collections::BTreeMap;

use chrono::NaiveDateTime;
use mw_db::entity::{client, order, order_payment};
use mw_domain::money::Money;
use mw_domain::permission::Permission;
use sea_orm::sea_query::{Expr, ExprTrait, Query};
use sea_orm::{ConnectionTrait, StatementBuilder};
use serde::{Deserialize, Serialize};

use super::orders::{add, base_condition, order_status_join};
use crate::{Actor, Core, CoreError};
use mw_domain::settlement::{SettlementInput, SettlementKind, calculate_settlement};

/// Выданный заказ с положительным остатком после скидки и всех платежей.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct DebtOrder {
    pub id: i64,
    #[schema(required = true)]
    pub issued_at: Option<NaiveDateTime>,
    pub remaining: Money,
}

/// Сумма задолженности клиента и её состав по заказам.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct ClientDebt {
    pub client_id: i64,
    pub client_name: String,
    pub total: Money,
    pub orders: Vec<DebtOrder>,
}

/// Расчёт требует решения. Эти строки не входят в сумму долгов.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct ReviewOrder {
    pub id: i64,
    pub client_id: i64,
    pub client_name: String,
    #[schema(required = true)]
    pub issued_at: Option<NaiveDateTime>,
    #[schema(required = true)]
    pub remaining: Option<Money>,
    pub reason: String,
}

/// Текущие долги по всем точкам, сначала наибольшие.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
pub struct DebtReport {
    pub review: Vec<ReviewOrder>,
    pub total: Money,
    pub clients: Vec<ClientDebt>,
}

impl Core {
    pub async fn debt_report(&self, actor: &Actor) -> Result<DebtReport, CoreError> {
        actor.require(Permission::ReportsView)?;
        // Одна выборка, чтобы одновременно видеть цену, статус и все платежи
        // даже при приёме денег на другом рабочем месте.
        let o = |c: order::Column| (order::Entity, c);
        let mut q = Query::select();
        q.columns([
            o(order::Column::Id),
            o(order::Column::ClientId),
            o(order::Column::IssuedAt),
            o(order::Column::FinalPrice),
            o(order::Column::Discount),
        ])
        .column((client::Entity, client::Column::FullName))
        .column((order_payment::Entity, order_payment::Column::Amount))
        .column(o(order::Column::UrgencyFee))
        .columns([
            o(order::Column::SettlementKind),
            o(order::Column::SettlementWaiver),
            o(order::Column::SettlementDebt),
            o(order::Column::SettlementPaid),
        ])
        .from(order::Entity);
        order_status_join(&mut q)
            .inner_join(
                client::Entity,
                Expr::col(o(order::Column::ClientId)).equals((client::Entity, client::Column::Id)),
            )
            .left_join(
                order_payment::Entity,
                Expr::col(o(order::Column::Id))
                    .equals((order_payment::Entity, order_payment::Column::OrderId)),
            )
            .cond_where(base_condition(&Default::default()))
            .and_where(Expr::col(o(order::Column::SettlementKind)).is_not_in([
                "historical",
                "buyout",
                "open",
            ]));
        let rows = self
            .db
            .query_all_raw(StatementBuilder::build(&q, &self.db.get_database_backend()))
            .await?;
        let mut orders = BTreeMap::new();
        for row in rows {
            let id: i64 = row.try_get_by_index(0)?;
            let (_, _, _, input) = match orders.entry(id) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    let input = SettlementInput {
                        price: row
                            .try_get_by_index::<Option<i64>>(3)?
                            .map(Money::from_kopecks),
                        discount: Money::from_kopecks(row.try_get_by_index(4)?),
                        urgency_fee: Money::from_kopecks(row.try_get_by_index(7)?),
                        kind: row
                            .try_get_by_index::<String>(8)?
                            .parse()
                            .unwrap_or(SettlementKind::Review),
                        waiver: Money::from_kopecks(row.try_get_by_index(9)?),
                        verified_debt: Money::from_kopecks(row.try_get_by_index(10)?),
                        verified_paid: Money::from_kopecks(row.try_get_by_index(11)?),
                        ..Default::default()
                    };
                    e.insert((
                        row.try_get_by_index::<i64>(1)?,
                        row.try_get_by_index::<String>(5)?,
                        row.try_get_by_index::<Option<NaiveDateTime>>(2)?,
                        input,
                    ))
                }
            };
            if let Some(amount) = row.try_get_by_index::<Option<i64>>(6)? {
                input.paid = add(input.paid, Money::from_kopecks(amount))?;
            }
        }
        let mut review = Vec::new();
        let mut clients = BTreeMap::new();
        let mut total = Money::ZERO;
        for (id, (client_id, client_name, issued_at, input)) in orders {
            let totals =
                calculate_settlement(input).map_err(|e| CoreError::Internal(e.to_string()))?;
            if totals.needs_review {
                let reason = match (input.price, input.kind) {
                    (None, _) => "Стоимость не указана",
                    (_, SettlementKind::Settled | SettlementKind::Waived) => "Изменились платежи",
                    _ => "Изменились условия расчёта",
                }
                .to_owned();
                review.push(ReviewOrder {
                    id,
                    client_id,
                    client_name,
                    issued_at,
                    remaining: totals.balance,
                    reason,
                });
                continue;
            }
            let order = DebtOrder {
                id,
                issued_at,
                remaining: totals.debt,
            };
            if order.remaining <= Money::ZERO {
                continue;
            }
            let client = clients.entry(client_id).or_insert_with(|| ClientDebt {
                client_id,
                client_name,
                total: Money::ZERO,
                orders: Vec::new(),
            });
            client.total = add(client.total, order.remaining)?;
            total = add(total, order.remaining)?;
            client.orders.push(order);
        }
        let mut clients: Vec<_> = clients.into_values().collect();
        clients.sort_by(|a, b| {
            b.total
                .cmp(&a.total)
                .then_with(|| a.client_name.cmp(&b.client_name))
        });
        Ok(DebtReport {
            total,
            clients,
            review,
        })
    }
}
