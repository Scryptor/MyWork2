//! Возврат по гарантии. Расход и уменьшение выручки относятся к первому ремонту.
//! По каждой оплате остаётся обычная связь с возвратом и его отменой.
use super::{WarrantyPayment, WarrantyRefund, add, invalid, neg, read, refunds, write};
use crate::{Actor, Core, CoreError, NewAuditEntry, OrderSettlement, orders, write_audit};
use mw_db::entity::{cash_entry as entry, order, order_device, status};
use mw_domain::{
    cash::CashKind, money::Money, permission::Permission, settlement::SettlementKind,
    status::StatusKind, warranty::WarrantyState,
};
use sea_orm::sea_query::{Expr, NullOrdering, Order};
use sea_orm::{ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter, QueryOrder};
use serde_json::json;

pub(super) fn authorize(actor: &Actor) -> Result<(), CoreError> {
    actor.require(Permission::CashView)?;
    actor.require(Permission::CashManage)?;
    actor.require(Permission::Cash)?;
    actor.require(Permission::OrdersEdit)
}

async fn settled(tx: &DatabaseTransaction, id: i64) -> Result<(order::Model, Money), CoreError> {
    let source = orders::live_order(tx, id).await?;
    let before = OrderSettlement::read(&source);
    let paid = orders::order_paid(tx, id).await?;
    if !matches!(
        before.kind,
        SettlementKind::Settled | SettlementKind::Waived | SettlementKind::Collectible
    ) || before.can_verify
        || before.for_order(&source, paid)?.balance != Some(Money::ZERO)
        || status::Entity::find_by_id(source.status_id)
            .one(tx)
            .await?
            .is_none_or(|s| s.kind != StatusKind::Issued.as_str())
    {
        return Err(invalid(
            "order_id",
            "Сначала сверьте выдачу, цену и оплату предыдущего ремонта в разделе «Деньги»",
        ));
    }
    Ok((source, paid))
}

async fn preview(
    tx: &DatabaseTransaction,
    id: i64,
) -> Result<(WarrantyRefund, order::Model), CoreError> {
    let case = orders::live_order(tx, id).await?;
    let device = order_device::Entity::find_by_id(id)
        .one(tx)
        .await?
        .filter(|d| {
            d.warranty_state
                .parse::<WarrantyState>()
                .is_ok_and(|s| s != WarrantyState::Pending)
        })
        .ok_or_else(|| invalid("warranty_id", "Сначала укажите решение по гарантии"))?;
    let parent = device
        .related_order_id
        .filter(|p| *p != id)
        .ok_or_else(|| invalid("warranty_id", "Нет связи с предыдущим ремонтом"))?;
    let (source, paid) = settled(tx, parent).await?;
    if source.client_id != case.client_id
        || order_device::Entity::find_by_id(parent)
            .one(tx)
            .await?
            .is_none_or(|d| d.device_id != device.device_id)
    {
        return Err(invalid(
            "warranty_id",
            "Проверьте клиента и устройство в обоих заказах",
        ));
    }
    if paid <= Money::ZERO {
        return Err(invalid(
            "paid",
            "По предыдущему ремонту нет денег к возврату. Проверьте уже проведённые возвраты в кассе.",
        ));
    }
    let entries = entry::Entity::find()
        .filter(entry::Column::OrderId.eq(parent))
        .filter(entry::Column::Kind.eq(CashKind::Payment.as_str()))
        .order_by_desc(entry::Column::Day)
        .order_by_with_nulls(entry::Column::PaymentTime, Order::Desc, NullOrdering::Last)
        .order_by_desc(entry::Column::PaymentId)
        .all(tx)
        .await?;
    let mut payments = Vec::new();
    let mut total = Money::ZERO;
    for chunk in entries.chunks(crate::sql::ID_CHUNK) {
        let ids: Vec<_> = chunk.iter().map(|row| row.id).collect();
        let amounts = refunds::available(tx, &ids).await?;
        for row in chunk {
            let Some(&available) = amounts.get(&row.id).filter(|a| **a > Money::ZERO) else {
                continue;
            };
            let Some(method) = read::method(row)? else {
                continue;
            };
            total = add(total, available)?;
            payments.push(WarrantyPayment {
                entry_id: row.id,
                day: row.day,
                point_id: row.point_id,
                method,
                available,
            });
        }
    }
    if total != paid {
        return Err(invalid(
            "paid",
            "Не все оплаты доступны для возврата. Проверьте исходные платежи и способы оплаты в кассе.",
        ));
    }
    Ok((
        WarrantyRefund {
            warranty_id: id,
            warranty_version: case.version,
            order_id: parent,
            order_version: source.version,
            paid,
            payments,
        },
        source,
    ))
}

impl Core {
    pub async fn warranty_refund(
        &self,
        actor: &Actor,
        id: i64,
    ) -> Result<WarrantyRefund, CoreError> {
        authorize(actor)?;
        let tx = crate::core::read_snapshot(&self.db).await?;
        let (summary, _) = preview(&tx, id).await?;
        tx.rollback().await?;
        Ok(summary)
    }
}

pub(super) async fn post(
    tx: &DatabaseTransaction,
    actor: &Actor,
    expected: WarrantyRefund,
    amount: Money,
    mut row: entry::Model,
) -> Result<Vec<entry::Model>, CoreError> {
    let (current, source) = preview(tx, expected.warranty_id).await?;
    if current != expected {
        return Err(invalid(
            "expected",
            "Заказ или платежи изменились. Откройте возврат заново и проверьте суммы.",
        ));
    }
    if amount > current.paid {
        return Err(invalid(
            "amount",
            "Сумма превышает оплату предыдущего ремонта",
        ));
    }
    row.warranty_order_id = Some(current.warranty_id);
    row.amount = neg(amount)?.kopecks();
    let mut rest = amount;
    let mut rows = Vec::new();
    for payment in current.payments {
        let part = payment.available.min(rest);
        let original = write::original(tx, payment.entry_id).await?;
        let mut line = row.clone();
        line.amount = neg(part)?.kopecks();
        refunds::post(tx, actor, &original, &mut line, Some(payment.available)).await?;
        rows.push(line);
        rest = add(rest, neg(part)?)?;
        if rest == Money::ZERO {
            break;
        }
    }
    if rest != Money::ZERO {
        return Err(invalid("amount", "Недостаточно доступных платежей"));
    }
    adjust(tx, actor, &source, &row, current.warranty_id).await?;
    Ok(rows)
}

pub(super) async fn undo(
    tx: &DatabaseTransaction,
    actor: &Actor,
    warranty_id: i64,
    refund: &entry::Model,
    row: &mut entry::Model,
) -> Result<(), CoreError> {
    authorize(actor)?;
    let id = refund
        .order_id
        .ok_or_else(|| invalid("entry_id", "Не найден исходный заказ"))?;
    let (source, _) = settled(tx, id).await?;
    row.warranty_order_id = Some(warranty_id);
    adjust(tx, actor, &source, row, warranty_id).await
}

/// Исходный расчёт сбалансирован. При выплате увеличиваем уступку, при отмене
/// уменьшаем только на сумму отменяемой строки. Остальные оплаты сохраняются.
async fn adjust(
    tx: &DatabaseTransaction,
    actor: &Actor,
    source: &order::Model,
    row: &entry::Model,
    warranty_id: i64,
) -> Result<(), CoreError> {
    let before = OrderSettlement::read(source);
    let amount = Money::from_kopecks(row.amount);
    let waiver = add(before.waiver, neg(amount)?)?;
    if waiver < Money::ZERO {
        return Err(invalid(
            "entry_id",
            "Уступка изменилась. Сначала сверьте предыдущий заказ.",
        ));
    }
    let action = if amount > Money::ZERO {
        "Отмена возврата"
    } else {
        "Возврат"
    };
    let reason = format!("{action} по гарантии № {warranty_id} — {}", row.note);
    let mut next = OrderSettlement {
        kind: if waiver == Money::ZERO {
            SettlementKind::Settled
        } else {
            SettlementKind::Waived
        },
        waiver,
        reason: reason.clone(),
        ..Default::default()
    };
    let id = source.id;
    let now = row.created_at;
    let decision = crate::audit::write_audit_id(
        tx,
        now,
        actor,
        NewAuditEntry {
            action: "order.settlement_changed",
            order_id: Some(id),
            client_id: Some(source.client_id),
            stock_item_id: None,
            summary: reason.clone(),
            details: Some(json!({
                "before": before,
                "after": next,
                "reason": reason,
                "warranty_order_id": warranty_id,
                "amount": amount
            })),
        },
    )
    .await?;
    next.decision_id = Some(decision);
    next.save(tx, id, 0, None).await?;
    order::Entity::update_many()
        .col_expr(order::Column::Version, Expr::value(source.version + 1))
        .col_expr(order::Column::UpdatedAt, Expr::value(now))
        .filter(order::Column::Id.eq(id))
        .exec(tx)
        .await?;
    write_audit(
        tx,
        now,
        actor,
        NewAuditEntry {
            action: "order.warranty_refund",
            order_id: Some(warranty_id),
            client_id: Some(source.client_id),
            stock_item_id: None,
            summary: format!("{action} денег по заказу № {id} — {}", row.note),
            details: Some(json!({"source_order_id":id,"amount":amount,"decision_id":decision})),
        },
    )
    .await?;
    Ok(())
}
