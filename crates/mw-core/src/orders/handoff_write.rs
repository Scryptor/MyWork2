//! Запись операций и проверка отмены в транзакции заказа.
use chrono::NaiveDateTime;
use mw_db::entity::{audit_log, order, order_handoff};
use mw_domain::permission::Permission;
use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter, QueryOrder, Set};

use crate::{Actor, AuditEntry, CoreError, HandoffKind};

pub(super) async fn record(
    tx: &DatabaseTransaction,
    audit_id: i64,
    order: &order::Model,
    kind: HandoffKind,
    at: NaiveDateTime,
) -> Result<(), CoreError> {
    let issue = kind == HandoffKind::Issue;
    let point_id = if issue {
        order.pickup_point_id.or(order.service_point_id)
    } else {
        order.service_point_id
    };
    order_handoff::Entity::insert(order_handoff::ActiveModel {
        audit_id: Set(audit_id),
        order_id: Set(order.id),
        kind: Set(kind.as_str().to_owned()),
        at: Set(at),
        point_id: Set(point_id),
        issue_version: Set(issue.then_some(order.version)),
        cancelled_by_audit_id: Set(None),
    })
    .exec(tx)
    .await?;
    Ok(())
}

/// Обычные правки могут изменить версию карточки после выдачи. Переход должен
/// остаться последним, а версия самой выдачи — совпасть с полученной при выдаче.
pub(super) async fn issue_to_undo(
    tx: &DatabaseTransaction,
    actor: &Actor,
    current: &order::Model,
    target: i64,
    issue_version: i64,
) -> Result<i64, CoreError> {
    let conflict = || CoreError::Conflict {
        entity: "заказ",
        id: current.id,
        current_version: current.version,
    };
    let last = audit_log::Entity::find()
        .filter(audit_log::Column::OrderId.eq(current.id))
        .filter(audit_log::Column::Action.eq("order.status_changed"))
        .order_by_desc(audit_log::Column::Id)
        .one(tx)
        .await?
        .map(AuditEntry::from)
        .ok_or_else(conflict)?;
    let details = last.details.ok_or_else(conflict)?;
    // Повтор после потери ответа допустим только для этой же отмены. Простой
    // возврат в работу тоже ведёт к прежнему статусу, но не отменяет выдачу.
    let replay = current.status_id == target;
    let id = if replay {
        details["undo_issue_audit_id"]
            .as_i64()
            .ok_or_else(conflict)?
    } else {
        if details["from"] != target || details["to"] != current.status_id {
            return Err(conflict());
        }
        last.id
    };
    let issue = order_handoff::Entity::find_by_id(id)
        .one(tx)
        .await?
        .ok_or_else(conflict)?;
    if issue.order_id != current.id
        || issue.kind != HandoffKind::Issue.as_str()
        || issue.issue_version != Some(issue_version)
        || issue.cancelled_by_audit_id != replay.then_some(last.id)
        || (replay && details["to"] != target)
    {
        return Err(conflict());
    }
    if last.user_id != actor.user_id() {
        return Err(CoreError::Forbidden(Permission::OrdersEdit));
    }
    Ok(id)
}

pub(super) async fn cancel(
    tx: &DatabaseTransaction,
    issue_id: i64,
    audit_id: i64,
) -> Result<(), CoreError> {
    let updated = order_handoff::Entity::update_many()
        .col_expr(
            order_handoff::Column::CancelledByAuditId,
            Expr::value(audit_id),
        )
        .filter(order_handoff::Column::AuditId.eq(issue_id))
        .filter(order_handoff::Column::CancelledByAuditId.is_null())
        .exec(tx)
        .await?;
    if updated.rows_affected != 1 {
        return Err(CoreError::Internal(
            "Не удалось отметить отмену выдачи".into(),
        ));
    }
    Ok(())
}
