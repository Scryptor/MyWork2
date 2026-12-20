//! Исправление привязки не меняет ни описания, ни расчёты прошлых приёмов.
use super::{DEVICE_ENTITY, get, invalid, members, new_device, save};
use crate::error::check_version;
use crate::orders::{handoffs::with_handoffs, update};
use crate::{Actor, Core, CoreError, NewAuditEntry, Order};
use mw_db::entity::{device, order, order_device as link};
use mw_domain::permission::Permission;
use sea_orm::sea_query::{Expr, ExprTrait, Query};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, QueryFilter, QuerySelect,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DeviceChange {
    pub device_id: String,
    pub device_version: i64,
    pub action: DeviceAction,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum DeviceAction {
    Note {
        text: String,
    },
    Detach,
    Move {
        target_id: String,
        target_version: i64,
    },
    Merge {
        target_id: String,
        target_version: i64,
    },
}

pub(in crate::orders) async fn touch(tx: &DatabaseTransaction, id: i64) -> Result<(), CoreError> {
    touch_where(tx, link::Column::OrderId.eq(id)).await
}

/// Одна порция правок описаний меняет версии всех затронутых устройств.
pub(in crate::orders) async fn touch_many(
    tx: &DatabaseTransaction,
    ids: &[i64],
) -> Result<(), CoreError> {
    touch_where(tx, link::Column::OrderId.is_in(ids.iter().copied())).await
}

/// Смена вида статуса изменяет список открытых заказов сразу у нескольких устройств.
pub(in crate::orders) async fn touch_status(
    tx: &DatabaseTransaction,
    id: i64,
) -> Result<(), CoreError> {
    touch_where(
        tx,
        link::Column::OrderId.in_subquery(
            Query::select()
                .column(order::Column::Id)
                .from(order::Entity)
                .and_where(order::Column::DeletedAt.is_null())
                .and_where(order::Column::StatusId.eq(id))
                .to_owned(),
        ),
    )
    .await
}

/// Перенос заказов при объединении клиентов меняет владельца в истории устройства.
/// Подзапрос нужен до переноса, пока у заказов ещё стоят номера клиентов-источников.
pub(crate) async fn touch_clients(
    tx: &DatabaseTransaction,
    client_ids: &[i64],
) -> Result<(), CoreError> {
    touch_where(
        tx,
        link::Column::OrderId.in_subquery(
            Query::select()
                .column(order::Column::Id)
                .from(order::Entity)
                .and_where(order::Column::ClientId.is_in(client_ids.iter().copied()))
                .to_owned(),
        ),
    )
    .await
}

async fn touch_where(tx: &DatabaseTransaction, selected: Expr) -> Result<(), CoreError> {
    device::Entity::update_many()
        .col_expr(
            device::Column::Version,
            Expr::col(device::Column::Version).add(1),
        )
        .filter(
            device::Column::Id.in_subquery(
                Query::select()
                    .column(link::Column::DeviceId)
                    .from(link::Entity)
                    .and_where(selected)
                    .to_owned(),
            ),
        )
        .exec(tx)
        .await?;
    Ok(())
}

async fn checked_target(
    tx: &impl ConnectionTrait,
    source: &str,
    id: &str,
    version: i64,
    order: i64,
) -> Result<device::Model, CoreError> {
    if id == source {
        return Err(invalid("Выберите другое устройство"));
    }
    let target = get(tx, id).await?;
    check_version(DEVICE_ENTITY, order, target.version, version)?;
    if members(id).one(tx).await?.is_none() {
        return Err(invalid("У выбранного устройства нет доступных заказов"));
    }
    Ok(target)
}

async fn ensure_independent(tx: &DatabaseTransaction, row: &link::Model) -> Result<(), CoreError> {
    // Учитываем также удалённые заказы, чтобы при восстановлении не разорвать связь.
    if row.related_order_id.is_some()
        || link::Entity::find()
            .filter(link::Column::RelatedOrderId.eq(row.order_id))
            .one(tx)
            .await?
            .is_some()
    {
        return Err(invalid(
            "У заказа есть связанное обращение. Перенести их можно вместе через объединение устройств",
        ));
    }
    Ok(())
}

async fn move_one(
    tx: &DatabaseTransaction,
    row: &link::Model,
    source: device::Model,
    target: &str,
) -> Result<(), CoreError> {
    link::Entity::update_many()
        .col_expr(link::Column::DeviceId, Expr::value(target))
        .filter(link::Column::OrderId.eq(row.order_id))
        .exec(tx)
        .await?;
    if link::Entity::find()
        .filter(link::Column::DeviceId.eq(&source.id))
        .one(tx)
        .await?
        .is_some()
    {
        save(tx, source).await?;
    } else {
        if !source.note.is_empty() {
            return Err(invalid(
                "Объедините устройства, чтобы сохранить заметку этой карточки",
            ));
        }
        device::Entity::delete_by_id(source.id).exec(tx).await?;
    }
    Ok(())
}

impl Core {
    pub async fn change_device(
        &self,
        actor: &Actor,
        id: i64,
        version: i64,
        change: DeviceChange,
    ) -> Result<Order, CoreError> {
        actor.require(Permission::OrdersEdit)?;
        if matches!(&change.action, DeviceAction::Merge { .. }) {
            actor.require(Permission::ClientsMerge)?
        }
        let tx = self.begin_write().await?;
        let order = update::load(&tx, id).await?;
        if order.deleted_at.is_some() {
            return Err(update::deleted_error());
        }
        let row = link::Entity::find_by_id(id)
            .one(&tx)
            .await?
            .ok_or_else(|| invalid("Устройство заказа не найдено"))?;
        let mut source = get(&tx, &row.device_id).await?;
        if row.device_id == change.device_id
            && let DeviceAction::Note { text } = &change.action
            && text.trim() == source.note
        {
            let result = with_handoffs(&tx, order.into()).await?;
            tx.rollback().await?;
            return Ok(result);
        }
        if order.version != version || row.device_id != change.device_id {
            return Err(CoreError::Conflict {
                entity: "заказ",
                id,
                current_version: order.version,
            });
        }
        check_version(DEVICE_ENTITY, id, source.version, change.device_version)?;
        let mut affected = vec![(id, order.client_id)];
        let (action, summary, destination) = match change.action {
            DeviceAction::Note { text } => {
                let text = text.trim();
                if text.chars().count() > 4000 {
                    return Err(invalid("В заметке можно оставить до 4 000 знаков"));
                }
                source.note = text.to_owned();
                save(&tx, source).await?;
                (
                    "order.device_note",
                    "Изменена заметка об устройстве",
                    row.device_id.clone(),
                )
            }
            DeviceAction::Detach => {
                ensure_independent(&tx, &row).await?;
                if members(&source.id)
                    .filter(order::Column::Id.ne(id))
                    .one(&tx)
                    .await?
                    .is_none()
                {
                    return Err(invalid("Заказ уже находится на отдельной карточке"));
                }
                let new_id = new_device(&tx).await?;
                move_one(&tx, &row, source, &new_id).await?;
                (
                    "order.device_detached",
                    "Заказ выделен в отдельную карточку устройства",
                    new_id,
                )
            }
            DeviceAction::Move {
                target_id,
                target_version,
            } => {
                ensure_independent(&tx, &row).await?;
                let target =
                    checked_target(&tx, &source.id, &target_id, target_version, id).await?;
                move_one(&tx, &row, source, &target_id).await?;
                save(&tx, target).await?;
                (
                    "order.device_moved",
                    "Исправлена привязка заказа к устройству",
                    target_id,
                )
            }
            DeviceAction::Merge {
                target_id,
                target_version,
            } => {
                let mut target =
                    checked_target(&tx, &source.id, &target_id, target_version, id).await?;
                if !source.note.is_empty() && source.note != target.note {
                    if !target.note.is_empty() {
                        target.note.push_str("\n\n")
                    }
                    target.note.push_str(&source.note);
                }
                save(&tx, target).await?;
                link::Entity::update_many()
                    .col_expr(link::Column::DeviceId, Expr::value(&target_id))
                    .filter(link::Column::DeviceId.eq(&source.id))
                    .exec(&tx)
                    .await?;
                device::Entity::delete_by_id(source.id).exec(&tx).await?;
                affected = members(&target_id)
                    .select_only()
                    .columns([order::Column::Id, order::Column::ClientId])
                    .into_tuple::<(i64, i64)>()
                    .all(&tx)
                    .await?;
                (
                    "order.device_merged",
                    "Объединены карточки одного устройства",
                    target_id,
                )
            }
        };
        let now = self.now();
        for group in affected.chunks(64) {
            crate::audit::write_audit_batch(
                &tx,
                now,
                actor,
                group.iter().map(|&(order_id, client_id)| NewAuditEntry {
                    action,
                    order_id: Some(order_id),
                    client_id: Some(client_id),
                    stock_item_id: None,
                    summary: summary.into(),
                    details: Some(json!({"from":row.device_id,"to":destination,"order_id":id})),
                }),
            )
            .await?;
        }
        let result = with_handoffs(&tx, order.into()).await?;
        tx.commit().await?;
        self.order_updates.send_replace(());
        Ok(result)
    }
}
