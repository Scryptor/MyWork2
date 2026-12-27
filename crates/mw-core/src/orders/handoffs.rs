//! Кто принял и выдал устройство. Журнал хранит имя сотрудника на момент действия.

use std::collections::HashMap;

use crate::sql::ID_CHUNK;
use crate::{Actor, Core, CoreError, Order};
use chrono::NaiveDateTime;
use mw_db::entity::{audit_log as audit, order, order_handoff as handoff};
use sea_orm::sea_query::{Expr, ExprTrait, Order as Sort, Query, SelectStatement};
use sea_orm::{ConnectionTrait, FromQueryResult, StatementBuilder};
use serde::{Deserialize, Serialize};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum HandoffKind {
    Intake,
    Warranty,
    Issue,
}

impl HandoffKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Intake => "intake",
            Self::Warranty => "warranty",
            Self::Issue => "issue",
        }
    }
    pub(crate) fn parse(value: &str) -> Result<Self, CoreError> {
        match value {
            "intake" => Ok(Self::Intake),
            "warranty" => Ok(Self::Warranty),
            "issue" => Ok(Self::Issue),
            _ => Err(CoreError::Internal(
                "Неизвестный вид операции с заказом".to_owned(),
            )),
        }
    }
}

/// Сотрудник либо работа в открытом режиме. Отсутствие фильтра задаётся отдельно.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandoffActor {
    User(i64),
    Open,
}

impl HandoffActor {
    pub(crate) fn matches(self) -> Expr {
        let user = Expr::col((audit::Entity, audit::Column::UserId));
        match self {
            Self::User(id) => user.eq(id),
            Self::Open => user.is_null(),
        }
    }
}

/// Автор отдельного действия. Пустой номер означает работу без входа.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct HandoffStamp {
    #[schema(required = true)]
    pub user_id: Option<i64>,
    pub name: String,
    pub at: NaiveDateTime,
}

/// В списках сотрудников показываем последнее известное имя.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct HandoffPerson {
    #[schema(required = true)]
    pub user_id: Option<i64>,
    pub name: String,
}

impl HandoffPerson {
    pub(crate) fn new(user_id: Option<i64>, name: String) -> Self {
        Self {
            user_id,
            name: if user_id.is_some() {
                name
            } else {
                "Без входа".to_owned()
            },
        }
    }
}

#[derive(Default)]
pub(super) struct OrderHandoffs {
    pub received_by: Option<HandoffStamp>,
    pub issued_by: Option<HandoffStamp>,
}

pub(crate) fn active_handoffs() -> SelectStatement {
    let mut q = Query::select();
    q.from(handoff::Entity)
        .inner_join(
            audit::Entity,
            Expr::col((handoff::Entity, handoff::Column::AuditId))
                .equals((audit::Entity, audit::Column::Id)),
        )
        .and_where(Expr::col(handoff::Column::CancelledByAuditId).is_null());
    q
}

pub(crate) fn live_handoffs() -> SelectStatement {
    let mut q = active_handoffs();
    q.inner_join(
        order::Entity,
        Expr::col((handoff::Entity, handoff::Column::OrderId))
            .equals((order::Entity, order::Column::Id)),
    )
    .and_where(Expr::col((order::Entity, order::Column::DeletedAt)).is_null());
    q
}

// Сначала выбираем последнее действие заказа, только потом проверяем автора.
// После гарантийного приёма последняя операция уже не выдача.
pub(super) fn latest_matches(person: HandoffActor, issue: bool) -> Expr {
    let mut last = Query::select();
    last.column(handoff::Column::AuditId)
        .from(handoff::Entity)
        .and_where(Expr::col(handoff::Column::OrderId).equals((order::Entity, order::Column::Id)))
        .and_where(Expr::col(handoff::Column::CancelledByAuditId).is_null())
        .order_by(handoff::Column::AuditId, Sort::Desc)
        .limit(1);
    if !issue {
        last.and_where(Expr::col(handoff::Column::Kind).ne(HandoffKind::Issue.as_str()));
    }
    let mut q = active_handoffs();
    q.expr(Expr::val(1))
        // Без этой связи СУБД может перебирать все действия сотрудника для каждого заказа.
        .and_where(
            Expr::col((handoff::Entity, handoff::Column::OrderId))
                .equals((order::Entity, order::Column::Id)),
        )
        .and_where(Expr::col(handoff::Column::AuditId).in_subquery(last))
        .and_where(person.matches());
    if issue {
        q.and_where(Expr::col(handoff::Column::Kind).eq(HandoffKind::Issue.as_str()));
    }
    Expr::exists(q)
}

#[derive(FromQueryResult)]
struct StampRow {
    order_id: i64,
    kind: String,
    at: NaiveDateTime,
    user_id: Option<i64>,
    user_name: String,
}

pub(super) async fn handoffs_by_order(
    db: &impl ConnectionTrait,
    ids: &[i64],
) -> Result<HashMap<i64, OrderHandoffs>, CoreError> {
    let mut by_order = HashMap::<i64, OrderHandoffs>::new();
    for chunk in ids.chunks(ID_CHUNK) {
        let mut q = active_handoffs();
        q.columns(
            [
                handoff::Column::OrderId,
                handoff::Column::Kind,
                handoff::Column::At,
            ]
            .map(|c| (handoff::Entity, c)),
        )
        .columns([audit::Column::UserId, audit::Column::UserName].map(|c| (audit::Entity, c)))
        .and_where(
            Expr::col((handoff::Entity, handoff::Column::OrderId)).is_in(chunk.iter().copied()),
        )
        .order_by(handoff::Column::AuditId, Sort::Asc);
        let stmt = StatementBuilder::build(&q, &db.get_database_backend());
        for row in StampRow::find_by_statement(stmt).all(db).await? {
            let pair = by_order.entry(row.order_id).or_default();
            let stamp = HandoffStamp {
                user_id: row.user_id,
                name: HandoffPerson::new(row.user_id, row.user_name).name,
                at: row.at,
            };
            match HandoffKind::parse(&row.kind)? {
                HandoffKind::Intake | HandoffKind::Warranty => {
                    pair.received_by = Some(stamp);
                    pair.issued_by = None;
                }
                HandoffKind::Issue => pair.issued_by = Some(stamp),
            }
        }
    }
    Ok(by_order)
}

pub(super) async fn with_handoffs(
    db: &impl ConnectionTrait,
    mut order: Order,
) -> Result<Order, CoreError> {
    let pair = handoffs_by_order(db, &[order.id])
        .await?
        .remove(&order.id)
        .unwrap_or_default();
    order.paid = super::payment_sums_by_order(db, &[order.id])
        .await?
        .remove(&order.id)
        .unwrap_or_default()
        .paid;
    order.device = super::devices::reference(db, order.id).await?;
    order.received_by = pair.received_by;
    order.issued_by = pair.issued_by;
    order.hidden_status_ids = super::visibility::hidden_ids(db, order.id).await?;
    order.status_dates = super::dates::times(db, order.id)
        .await?
        .into_iter()
        .map(|t| super::StatusDatePatch {
            audit_id: t.audit_id,
            at: t.at,
        })
        .collect();
    Ok(order)
}

impl Core {
    /// Только авторы действий в доступных заказах. Сведения об учётных записях не нужны.
    pub async fn handoff_people(&self, _actor: &Actor) -> Result<Vec<HandoffPerson>, CoreError> {
        let mut latest = live_handoffs();
        latest
            .expr(Expr::col(handoff::Column::AuditId).max())
            .group_by_col((audit::Entity, audit::Column::UserId));
        let mut q = Query::select();
        q.columns([audit::Column::UserId, audit::Column::UserName])
            .from(audit::Entity)
            .and_where(Expr::col(audit::Column::Id).in_subquery(latest))
            .order_by(audit::Column::UserName, Sort::Asc)
            .order_by(audit::Column::Id, Sort::Asc);
        let rows = self
            .db
            .query_all_raw(StatementBuilder::build(&q, &self.db.get_database_backend()))
            .await?;
        rows.into_iter()
            .map(|r| {
                Ok(HandoffPerson::new(
                    r.try_get_by_index(0)?,
                    r.try_get_by_index(1)?,
                ))
            })
            .collect()
    }
}
