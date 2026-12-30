//! Связь с заказом фиксируется до подтверждения транзакции.
use super::{invalid, write};
use crate::{Actor, CoreError};
use chrono::NaiveDateTime;
use mw_db::entity::{cash_entry as entry, client, order, order_payment};
use mw_domain::{cash::CashKind, payment::PaymentStage};
use sea_orm::{ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter, QuerySelect};

async fn by_payment(tx: &DatabaseTransaction, id: i64) -> Result<Option<entry::Model>, CoreError> {
    Ok(entry::Entity::find()
        .filter(entry::Column::PaymentId.eq(id))
        .one(tx)
        .await?)
}

pub(crate) async fn check_replayed_point(
    tx: &DatabaseTransaction,
    id: i64,
    point: Option<i64>,
) -> Result<(), CoreError> {
    if let Some(point) = point
        && by_payment(tx, id)
            .await?
            .is_none_or(|row| row.point_id != point)
    {
        return Err(CoreError::Validation(vec![
            mw_domain::validation::FieldError::new("request_key", "duplicate"),
        ]));
    }
    Ok(())
}

pub(crate) async fn record_payment(
    tx: &DatabaseTransaction,
    actor: &Actor,
    p: &order_payment::Model,
    chosen: Option<i64>,
) -> Result<(), CoreError> {
    let o = order::Entity::find_by_id(p.order_id)
        .one(tx)
        .await?
        .ok_or(CoreError::Unavailable("Не найден заказ платежа"))?;
    let default_point = if p.stage == PaymentStage::AtIssue.as_str() {
        o.pickup_point_id.or(o.service_point_id)
    } else {
        o.service_point_id
    };
    let point = chosen.or(default_point).unwrap_or_default();
    write::point(tx, point, "point_id")
        .await
        .map_err(|e| match e {
            CoreError::Validation(_) => invalid(
                "payment_point_id",
                "Точка оплаты недоступна. Выберите действующую точку или «Без точки»",
            ),
            other => other,
        })?;
    let mut row = write::blank(actor, p.added_at, CashKind::Payment, point);
    row.contact = client::Entity::find_by_id(o.client_id)
        .select_only()
        .column(client::Column::FullName)
        .into_tuple::<String>()
        .one(tx)
        .await?
        .ok_or(CoreError::Unavailable("Не найден клиент заказа"))?;
    row.order_id = Some(p.order_id);
    row.payment_id = Some(p.id);
    row.day = p.day;
    row.payment_time = p.payment_time;
    row.method.clone_from(&p.payment_method);
    row.amount = p.amount;
    row.received_by.clone_from(&p.received_by);
    write::insert(tx, row).await?;
    Ok(())
}

pub(crate) async fn cancel_payment(
    tx: &DatabaseTransaction,
    actor: &Actor,
    now: NaiveDateTime,
    p: &order_payment::Model,
) -> Result<(), CoreError> {
    let source = by_payment(tx, p.id).await?.ok_or(CoreError::Unavailable(
        "Не найдена операция кассы по платежу",
    ))?;
    if p.legacy {
        super::legacy::cancel_excluded(tx, actor, now, &source).await?;
    }
    let row = write::counter_entry(actor, now, &source, CashKind::PaymentCancel)?;
    write::insert(tx, row).await?;
    Ok(())
}
