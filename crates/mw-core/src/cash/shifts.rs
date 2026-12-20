//! Необязательная сверка физических наличных. Границы смены — номера записей,
//! поэтому платёж за вчера, внесённый сейчас, входит в текущую смену.
use super::{CashShift, add, invalid, neg, write};
use crate::{Actor, CoreError};
use chrono::NaiveDateTime;
use mw_db::entity::cash_entry as entry;
use mw_domain::{
    cash::CashKind,
    money::Money,
    payment::{MAX_PAYMENT, PaymentMethod},
};
use sea_orm::{
    ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
};

pub(super) async fn current(
    tx: &DatabaseTransaction,
    point: i64,
) -> Result<Option<CashShift>, CoreError> {
    use entry::Column as C;
    let last = entry::Entity::find()
        .filter(C::PointId.eq(point))
        .filter(C::Kind.is_in([CashKind::ShiftOpen.as_str(), CashKind::ShiftClose.as_str()]))
        .order_by_desc(C::Id)
        .one(tx)
        .await?;
    let Some(open) = last.filter(|row| row.kind == CashKind::ShiftOpen.as_str()) else {
        return Ok(None);
    };
    let opening = Money::from_kopecks(
        open.counted
            .ok_or(CoreError::Unavailable("Не найдена сумма открытия смены"))?,
    );
    let mut expected = opening;
    let mut after = open.id;
    loop {
        let rows = entry::Entity::find()
            .select_only()
            .columns([C::Id, C::Amount, C::TargetPointId])
            .filter(super::read::point_scope(point))
            .filter(C::Method.eq(PaymentMethod::Cash.as_str()))
            .filter(C::Kind.ne(CashKind::Opening.as_str()))
            .filter(C::Id.gt(after))
            .order_by_asc(C::Id)
            .limit(512)
            .into_tuple::<(i64, i64, Option<i64>)>()
            .all(tx)
            .await?;
        for &(id, value, target) in &rows {
            let amount = Money::from_kopecks(value);
            expected = add(
                expected,
                if target == Some(point) {
                    neg(amount)?
                } else {
                    amount
                },
            )?;
            after = id;
        }
        if rows.len() < 512 {
            break;
        }
    }
    Ok(Some(CashShift {
        entry_id: open.id,
        opened_at: open.created_at,
        employee: open.employee,
        opening,
        expected,
    }))
}

fn counted_value(counted: Money) -> Result<i64, CoreError> {
    if counted < Money::ZERO || counted > MAX_PAYMENT {
        return Err(invalid(
            "counted",
            "Укажите наличные от нуля до 999 999 999,99",
        ));
    }
    Ok(counted.kopecks())
}

pub(super) async fn open(
    tx: &DatabaseTransaction,
    actor: &Actor,
    now: NaiveDateTime,
    point: i64,
    counted: Money,
    note: &str,
) -> Result<entry::Model, CoreError> {
    write::point(tx, point, "point_id").await?;
    if current(tx, point).await?.is_some() {
        return Err(invalid("point_id", "На этой точке уже открыта смена"));
    }
    let mut row = write::blank(actor, now, CashKind::ShiftOpen, point);
    row.note = write::text(note, "note", false)?;
    row.counted = Some(counted_value(counted)?);
    row.method = Some(PaymentMethod::Cash.as_str().into());
    Ok(row)
}

pub(super) async fn close(
    tx: &DatabaseTransaction,
    actor: &Actor,
    now: NaiveDateTime,
    id: i64,
    expected: Money,
    counted: Money,
    note: &str,
) -> Result<entry::Model, CoreError> {
    let source = write::original(tx, id).await?;
    let Some(shift) = current(tx, source.point_id)
        .await?
        .filter(|s| s.entry_id == id)
    else {
        return Err(invalid("entry_id", "Смена уже закрыта. Обновите кассу"));
    };
    if shift.expected != expected {
        return Err(invalid(
            "expected",
            "Сумма в кассе изменилась. Обновите кассу и пересчитайте наличные",
        ));
    }
    let mut row = write::blank(actor, now, CashKind::ShiftClose, source.point_id);
    row.note = write::text(note, "note", false)?;
    row.expected = Some(shift.expected.kopecks());
    row.counted = Some(counted_value(counted)?);
    row.method = Some(PaymentMethod::Cash.as_str().into());
    row.related_id = Some(id);
    Ok(row)
}
