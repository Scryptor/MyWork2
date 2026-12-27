//! Видимость в карточке. Полный журнал и действующие даты читаются независимо.
use chrono::NaiveDateTime;
use mw_db::entity::{audit_log as audit, order, order_hidden_status as hidden, status};
use mw_domain::{status::StatusKind, validation::FieldError};
use sea_orm::sea_query::Expr;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect, Set,
};
use serde::Deserialize;
use serde_json::json;

use super::{Order, StatusVisibilityPatch, update};
use crate::{Actor, CoreError, NewAuditEntry, error::check_version, write_audit};

pub(super) async fn hidden_ids(
    db: &impl ConnectionTrait,
    order_id: i64,
) -> Result<Vec<i64>, CoreError> {
    Ok(hidden::Entity::find()
        .select_only()
        .column(hidden::Column::AuditId)
        .filter(hidden::Column::OrderId.eq(order_id))
        .order_by_asc(hidden::Column::AuditId)
        .into_tuple::<i64>()
        .all(db)
        .await?)
}

// Сопутствующие сведения об оплате, выдаче, отмене или новом виде операции
// делают переход непригодным для скрытия. Старые записи без вида статуса тоже.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OrdinaryTransition {
    from: i64,
    to: i64,
    from_kind: StatusKind,
    to_kind: StatusKind,
    from_issued: bool,
    to_issued: bool,
    intent: String,
}

fn invalid() -> CoreError {
    CoreError::Validation(vec![FieldError::with_message(
        "status_visibility",
        "invalid",
        "Можно скрыть только промежуточную смену статуса без выдачи и расчёта",
    )])
}

async fn validate(
    tx: &DatabaseTransaction,
    order_id: i64,
    audit_id: i64,
    hiding: bool,
) -> Result<OrdinaryTransition, CoreError> {
    let changes = audit::Entity::find()
        .filter(audit::Column::OrderId.eq(order_id))
        .filter(audit::Column::Action.eq("order.status_changed"));
    let event = changes
        .clone()
        .filter(audit::Column::Id.eq(audit_id))
        .one(tx)
        .await?
        .and_then(|row| row.details)
        .and_then(|details| serde_json::from_str::<OrdinaryTransition>(&details).ok())
        .ok_or_else(invalid)?;
    if event.intent != "edit"
        || event.from <= 0
        || event.to <= 0
        || event.from == event.to
        || event.from_issued
        || event.to_issued
        || event.from_kind == StatusKind::Issued
        || event.to_kind == StatusKind::Issued
    {
        return Err(invalid());
    }
    // У гарантийного приёма в справочнике обычный вид open, но отдельное назначение.
    // Если его назначили позже, это не должно мешать восстановлению строки.
    if hiding
        && status::Entity::find()
            .filter(status::Column::Id.is_in([event.from, event.to]))
            .filter(status::Column::WarrantyIntake.eq(true))
            .one(tx)
            .await?
            .is_some()
    {
        return Err(invalid());
    }
    // Перевод часов и исправление дат не меняют порядок событий.
    if changes
        .select_only()
        .column(audit::Column::Id)
        .filter(audit::Column::Id.gt(audit_id))
        .into_tuple::<i64>()
        .one(tx)
        .await?
        .is_none()
    {
        return Err(invalid());
    }
    Ok(event)
}

pub(super) async fn change(
    tx: &DatabaseTransaction,
    actor: &Actor,
    current: order::Model,
    expected_version: i64,
    command: StatusVisibilityPatch,
    now: NaiveDateTime,
) -> Result<(Order, bool), CoreError> {
    let id = current.id;
    let audit_id = command.audit_id;
    let was_hidden = hidden::Entity::find_by_id(audit_id)
        .filter(hidden::Column::OrderId.eq(id))
        .one(tx)
        .await?
        .is_some();
    let event = validate(tx, id, audit_id, command.hidden && !was_hidden).await?;
    if command.hidden == was_hidden {
        return Ok((current.into(), false));
    }
    check_version(update::ENTITY, id, current.version, expected_version)?;
    let res = order::Entity::update_many()
        .col_expr(order::Column::Version, Expr::value(current.version + 1))
        .col_expr(order::Column::UpdatedAt, Expr::value(now))
        .filter(order::Column::Id.eq(id))
        .filter(order::Column::Version.eq(expected_version))
        .filter(order::Column::DeletedAt.is_null())
        .exec(tx)
        .await?;
    update::check_affected(tx, res.rows_affected, id).await?;
    let summary = if command.hidden {
        hidden::Entity::insert(hidden::ActiveModel {
            audit_id: Set(audit_id),
            order_id: Set(id),
        })
        .exec(tx)
        .await?;
        format!("Скрыта смена статуса №{audit_id}")
    } else {
        hidden::Entity::delete_by_id(audit_id).exec(tx).await?;
        format!("Восстановлена смена статуса №{audit_id}")
    };
    write_audit(
        tx,
        now,
        actor,
        NewAuditEntry {
            action: "order.status_visibility",
            order_id: Some(id),
            client_id: Some(current.client_id),
            stock_item_id: None,
            summary,
            details: Some(json!({
                "audit_id":audit_id, "hidden":command.hidden, "from":event.from, "to":event.to
            })),
        },
    )
    .await?;
    Ok((update::load(tx, id).await?.into(), true))
}
