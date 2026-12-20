//! Остатки по выданным заказам на текущий момент. Переплата по одному заказу
//! не погашает долг по другому, даже у того же клиента.

use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDateTime;
use mw_db::entity::{client, order, order_payment};
use mw_domain::money::Money;
use mw_domain::permission::Permission;
use sea_orm::sea_query::{Alias, Expr, ExprTrait, JoinType, Order, Query};
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QuerySelect, StatementBuilder,
};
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
        // Платежи и имена клиентов должны относиться к одному состоянию базы.
        let tx = crate::core::read_snapshot(&self.db).await?;
        let payments = Query::select()
            .column(order_payment::Column::OrderId)
            .expr_as(
                Expr::cust("CAST(SUM(amount) AS BIGINT)"),
                Alias::new("paid"),
            )
            .from(order_payment::Entity)
            .group_by_col(order_payment::Column::OrderId)
            .to_owned();
        let o = |c: order::Column| (order::Entity, c);
        let mut q = Query::select();
        q.columns([
            o(order::Column::Id),
            o(order::Column::ClientId),
            o(order::Column::IssuedAt),
            o(order::Column::FinalPrice),
            o(order::Column::Discount),
        ])
        .column((Alias::new("payments"), Alias::new("paid")))
        .column(o(order::Column::UrgencyFee))
        .columns([
            o(order::Column::SettlementKind),
            o(order::Column::SettlementWaiver),
            o(order::Column::SettlementDebt),
            o(order::Column::SettlementPaid),
        ])
        .from(order::Entity);
        order_status_join(&mut q)
            .join_subquery(
                JoinType::LeftJoin,
                payments,
                Alias::new("payments"),
                Expr::col(o(order::Column::Id))
                    .equals((Alias::new("payments"), order_payment::Column::OrderId)),
            )
            .cond_where(base_condition(&Default::default()))
            .and_where(Expr::col(o(order::Column::SettlementKind)).is_not_in([
                "historical",
                "buyout",
                "open",
            ]))
            .order_by(o(order::Column::Id), Order::Asc);
        let rows = tx
            .query_all_raw(StatementBuilder::build(&q, &tx.get_database_backend()))
            .await?;
        let mut review = Vec::new();
        let mut clients = BTreeMap::new();
        let mut total = Money::ZERO;
        for row in rows {
            let id: i64 = row.try_get_by_index(0)?;
            let client_id: i64 = row.try_get_by_index(1)?;
            let issued_at = row.try_get_by_index(2)?;
            let input = SettlementInput {
                price: row
                    .try_get_by_index::<Option<i64>>(3)?
                    .map(Money::from_kopecks),
                discount: Money::from_kopecks(row.try_get_by_index(4)?),
                paid: Money::from_kopecks(
                    row.try_get_by_index::<Option<i64>>(5)?.unwrap_or_default(),
                ),
                urgency_fee: Money::from_kopecks(row.try_get_by_index(6)?),
                kind: row
                    .try_get_by_index::<String>(7)?
                    .parse()
                    .unwrap_or(SettlementKind::Review),
                waiver: Money::from_kopecks(row.try_get_by_index(8)?),
                verified_debt: Money::from_kopecks(row.try_get_by_index(9)?),
                verified_paid: Money::from_kopecks(row.try_get_by_index(10)?),
                ..Default::default()
            };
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
                    client_name: String::new(),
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
                client_name: String::new(),
                total: Money::ZERO,
                orders: Vec::new(),
            });
            client.total = add(client.total, order.remaining)?;
            total = add(total, order.remaining)?;
            client.orders.push(order);
        }
        let ids = clients
            .keys()
            .copied()
            .chain(review.iter().map(|r| r.client_id))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let mut names = BTreeMap::new();
        for chunk in ids.chunks(crate::sql::ID_CHUNK) {
            names.extend(
                client::Entity::find()
                    .select_only()
                    .columns([client::Column::Id, client::Column::FullName])
                    .filter(client::Column::Id.is_in(chunk.iter().copied()))
                    .into_tuple::<(i64, String)>()
                    .all(&tx)
                    .await?,
            );
        }
        tx.commit().await?;
        let name = |id| {
            names
                .get(&id)
                .cloned()
                .ok_or_else(|| CoreError::Internal(format!("Не найден клиент № {id}")))
        };
        for row in &mut review {
            row.client_name = name(row.client_id)?;
        }
        let mut clients: Vec<_> = clients.into_values().collect();
        for client in &mut clients {
            client.client_name = name(client.client_id)?;
        }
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
