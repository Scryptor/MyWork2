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

use super::orders::{add, base_condition, order_status_join, sub};
use crate::{Actor, Core, CoreError};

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

/// Текущие долги по всем точкам, сначала наибольшие.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
pub struct DebtReport {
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
            .and_where(Expr::col(o(order::Column::FinalPrice)).is_not_null());
        let rows = self
            .db
            .query_all_raw(StatementBuilder::build(&q, &self.db.get_database_backend()))
            .await?;
        let mut orders = BTreeMap::new();
        for row in rows {
            let id: i64 = row.try_get_by_index(0)?;
            let entry = orders.entry(id);
            let (_, _, order) = match entry {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    let price = Money::from_kopecks(row.try_get_by_index(3)?);
                    let discount = Money::from_kopecks(row.try_get_by_index(4)?);
                    e.insert((
                        row.try_get_by_index::<i64>(1)?,
                        row.try_get_by_index::<String>(5)?,
                        DebtOrder {
                            id,
                            issued_at: row.try_get_by_index(2)?,
                            remaining: sub(
                                add(price, Money::from_kopecks(row.try_get_by_index(7)?))?,
                                discount,
                            )?,
                        },
                    ))
                }
            };
            if let Some(amount) = row.try_get_by_index::<Option<i64>>(6)? {
                order.remaining = sub(order.remaining, Money::from_kopecks(amount))?;
            }
        }
        let mut clients = BTreeMap::new();
        let mut total = Money::ZERO;
        for (client_id, client_name, order) in orders.into_values() {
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
        Ok(DebtReport { total, clients })
    }
}
