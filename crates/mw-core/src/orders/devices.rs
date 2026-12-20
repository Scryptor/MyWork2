//! Связь заказа с физическим аппаратом. Описание и имущество каждого приёма остаются в заказе.
pub(in crate::orders) mod warranty;
pub use warranty::WarrantyDecision;
mod change;
mod read;
pub(crate) use change::touch_clients;
pub use change::{DeviceAction, DeviceChange};
pub(super) use change::{touch, touch_many, touch_status};
pub use read::{
    DeviceFilter, DeviceHistory, DeviceSummary, DeviceVisit, DeviceVisitDetails, DeviceWarranty,
};

use crate::CoreError;
use mw_db::entity::{device, device_serial, order, order_device as link, status};
use mw_domain::{status::StatusKind, validation::FieldError, warranty::WarrantyState};
use sea_orm::sea_query::{OnConflict, Query};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, QueryFilter, QuerySelect, Set,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DeviceSelection {
    pub device_id: String,
    pub device_version: i64,
    /// Сотрудник видел открытый заказ и всё равно хочет ещё один.
    pub confirm_open: bool,
    #[serde(deserialize_with = "crate::patch::required_nullable")]
    #[schema(required = true)]
    pub related_order_id: Option<i64>,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub related_version: Option<i64>,
    pub warranty: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct DeviceReference {
    pub device_id: String,
    pub device_version: i64,
    #[schema(required = true)]
    pub related_order_id: Option<i64>,
    #[schema(required = true)]
    pub warranty_state: Option<WarrantyState>,
    pub conclusion: String,
}

fn invalid(message: impl Into<String>) -> CoreError {
    CoreError::Validation(vec![FieldError::with_message(
        "device",
        "invalid",
        message.into(),
    )])
}

pub(crate) fn state(value: &str) -> Result<Option<WarrantyState>, CoreError> {
    if value.is_empty() {
        return Ok(None);
    }
    value
        .parse()
        .map(Some)
        .map_err(|_| CoreError::Internal("Неизвестный результат проверки гарантии".into()))
}

async fn get(db: &impl ConnectionTrait, id: &str) -> Result<device::Model, CoreError> {
    device::Entity::find_by_id(id)
        .one(db)
        .await?
        .ok_or_else(|| invalid("Карточка устройства недоступна. Выберите устройство ещё раз"))
}

fn check_version(device: &device::Model, expected: i64, order_id: i64) -> Result<(), CoreError> {
    if device.version != expected {
        return Err(CoreError::Conflict {
            entity: "устройство заказа",
            id: order_id,
            current_version: device.version,
        });
    }
    Ok(())
}

pub(crate) async fn reference(
    db: &impl ConnectionTrait,
    order_id: i64,
) -> Result<Option<DeviceReference>, CoreError> {
    let Some(row) = link::Entity::find_by_id(order_id).one(db).await? else {
        return Ok(None);
    };
    let device = get(db, &row.device_id).await?;
    Ok(Some(reference_from(row, device.version)?))
}

fn reference_from(row: link::Model, device_version: i64) -> Result<DeviceReference, CoreError> {
    Ok(DeviceReference {
        device_id: row.device_id,
        device_version,
        related_order_id: row.related_order_id,
        warranty_state: state(&row.warranty_state)?,
        conclusion: row.conclusion,
    })
}

/// Для пачки печати (до 100 заказов). Несколько обращений могут относиться к одному аппарату.
pub(crate) async fn references(
    db: &impl ConnectionTrait,
    ids: &[i64],
) -> Result<HashMap<i64, DeviceReference>, CoreError> {
    let links = link::Entity::find()
        .filter(link::Column::OrderId.is_in(ids.iter().copied()))
        .all(db)
        .await?;
    if links.is_empty() {
        return Ok(HashMap::new());
    }
    let versions: HashMap<_, _> = device::Entity::find()
        .select_only()
        .columns([device::Column::Id, device::Column::Version])
        .filter(device::Column::Id.is_in(links.iter().map(|l| l.device_id.as_str())))
        .into_tuple::<(String, i64)>()
        .all(db)
        .await?
        .into_iter()
        .collect();
    links
        .into_iter()
        .map(|row| {
            let version = versions.get(&row.device_id).ok_or_else(|| {
                invalid("Карточка устройства недоступна. Выберите устройство ещё раз")
            })?;
            Ok((row.order_id, reference_from(row, *version)?))
        })
        .collect()
}

async fn new_device(tx: &DatabaseTransaction) -> Result<String, CoreError> {
    let id = mw_db::backfill::device_id()?;
    device::Entity::insert(device::ActiveModel {
        id: Set(id.clone()),
        version: Set(1),
        note: Set(String::new()),
    })
    .exec(tx)
    .await?;
    Ok(id)
}

async fn save(tx: &DatabaseTransaction, row: device::Model) -> Result<(), CoreError> {
    device::Entity::update(device::ActiveModel {
        id: Set(row.id),
        note: Set(row.note),
        version: Set(row.version + 1),
    })
    .exec(tx)
    .await?;
    Ok(())
}

fn members(id: &str) -> sea_orm::Select<order::Entity> {
    order::Entity::find()
        .filter(order::Column::DeletedAt.is_null())
        .filter(
            order::Column::Id.in_subquery(
                Query::select()
                    .column(link::Column::OrderId)
                    .from(link::Entity)
                    .and_where(link::Column::DeviceId.eq(id))
                    .to_owned(),
            ),
        )
}

pub(super) async fn attach(
    tx: &DatabaseTransaction,
    model: &order::Model,
    selection: Option<&DeviceSelection>,
) -> Result<(), CoreError> {
    let id = if let Some(s) = selection {
        let device = get(tx, &s.device_id).await?;
        check_version(&device, s.device_version, model.id)?;
        if members(&s.device_id).one(tx).await?.is_none() {
            return Err(invalid("У выбранного устройства нет доступных заказов"));
        }
        if let Some(related) = s.related_order_id
            && members(&s.device_id)
                .filter(order::Column::Id.eq(related))
                .one(tx)
                .await?
                .is_none()
        {
            return Err(invalid("Выберите прошлый заказ этого устройства"));
        }

        if !s.confirm_open
            && let Some(open) = members(&s.device_id)
                .filter(
                    order::Column::StatusId.not_in_subquery(
                        Query::select()
                            .column(status::Column::Id)
                            .from(status::Entity)
                            .and_where(status::Column::Kind.eq(StatusKind::Issued.as_str()))
                            .to_owned(),
                    ),
                )
                .one(tx)
                .await?
        {
            return Err(invalid(format!(
                "По устройству открыт заказ № {}. Подтвердите новый приём",
                open.id
            )));
        }
        save(tx, device).await?;
        s.device_id.clone()
    } else {
        new_device(tx).await?
    };
    link::Entity::insert(link::ActiveModel {
        order_id: Set(model.id),
        device_id: Set(id),
        related_order_id: Set(selection.and_then(|s| s.related_order_id)),
        warranty_state: Set(if selection.is_some_and(|s| s.warranty) {
            WarrantyState::Pending.as_str().into()
        } else {
            String::new()
        }),
        conclusion: Set(String::new()),
    })
    .exec(tx)
    .await?;
    remember_serial(tx, model.id, &model.serial).await
}

/// Номер хранится у приёма. При разделении карточек прежние номера следуют за заказом.
pub(super) async fn remember_serial(
    tx: &DatabaseTransaction,
    id: i64,
    serial: &str,
) -> Result<(), CoreError> {
    let key = mw_db::backfill::device_serial_key(serial);
    if !key.is_empty() {
        device_serial::Entity::insert(device_serial::ActiveModel {
            order_id: Set(id),
            serial_key: Set(key),
            serial: Set(serial.trim().to_owned()),
        })
        .on_conflict(
            OnConflict::columns([
                device_serial::Column::OrderId,
                device_serial::Column::SerialKey,
            ])
            .do_nothing()
            .to_owned(),
        )
        .exec_without_returning(tx)
        .await?;
    }
    Ok(())
}
