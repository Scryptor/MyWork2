//! Один и тот же расчёт для кнопок журнала и повторной проверки при записи.
//! Начисление за ремонт сохраняется. Меняются только оплата и остаток долга.
use super::{CashLine, add, invalid, neg};
use crate::{Actor, CoreError};
use mw_db::entity::{cash_entry as entry, order, order_device, order_payment as payment};
use mw_domain::{
    cash::CashKind, money::Money, settlement::SettlementKind as K, warranty::WarrantyState,
};
use sea_orm::sea_query::{Cond, Expr, ExprTrait, Query};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, NotSet,
    QueryFilter, QuerySelect, QueryTrait, Set, StatementBuilder,
};
use std::collections::HashMap;

/// Строки в пределах страницы. Исключаем удалённые заказы, выкуп, неподтверждённую
/// историю и платежи, уже включённые в ручную сверку прежнего долга.
pub(super) async fn available(
    tx: &DatabaseTransaction,
    ids: &[i64],
) -> Result<HashMap<i64, Money>, CoreError> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    use entry::Column as C;
    use order::Column as O;
    use payment::Column as P;
    let e = |col| (entry::Entity, col);
    let p = |col| (payment::Entity, col);
    let o = |col| (order::Entity, col);
    let mut query = Query::select();
    query
        .column(e(C::Id))
        .column(e(C::Amount))
        .from(entry::Entity)
        .inner_join(payment::Entity, Expr::col(e(C::PaymentId)).equals(p(P::Id)))
        .inner_join(order::Entity, Expr::col(e(C::OrderId)).equals(o(O::Id)))
        .and_where(Expr::col(e(C::Id)).is_in(ids.iter().copied()))
        .and_where(Expr::col(p(P::OrderId)).equals(o(O::Id)))
        .and_where(Expr::col(p(P::Legacy)).eq(false))
        .and_where(Expr::col(p(P::PaymentMethod)).is_not_null())
        .and_where(Expr::col(o(O::DeletedAt)).is_null())
        .and_where(
            Expr::col(o(O::Id)).not_in_subquery(
                Query::select()
                    .column(order_device::Column::OrderId)
                    .from(order_device::Entity)
                    .and_where(Expr::col(order_device::Column::WarrantyState).is_in([
                        WarrantyState::Pending.as_str(),
                        WarrantyState::Covered.as_str(),
                    ]))
                    .to_owned(),
            ),
        )
        .cond_where(
            Cond::any()
                .add(Expr::col(o(O::SettlementKind)).is_in([
                    K::Open.as_str(),
                    K::Settled.as_str(),
                    K::Waived.as_str(),
                    K::Collectible.as_str(),
                ]))
                .add(
                    Cond::all()
                        .add(Expr::col(o(O::SettlementKind)).eq(K::VerifiedHistory.as_str()))
                        .add(Expr::col(p(P::Id)).gt(Expr::col(o(O::SettlementPaymentId)))),
                ),
        );
    let mut result = HashMap::new();
    for row in tx
        .query_all_raw(StatementBuilder::build(&query, &tx.get_database_backend()))
        .await?
    {
        result.insert(
            row.try_get_by_index(0)?,
            Money::from_kopecks(row.try_get_by_index(1)?),
        );
    }
    let undone = entry::Entity::find()
        .select_only()
        .column(C::RelatedId)
        .filter(C::Kind.eq(CashKind::Reverse.as_str()))
        .filter(C::RelatedId.is_not_null())
        .into_query();
    let refunds = entry::Entity::find()
        .select_only()
        .columns([C::RelatedId, C::Amount])
        .filter(C::Kind.eq(CashKind::Refund.as_str()))
        .filter(C::RelatedId.is_in(ids.iter().copied()))
        .filter(C::Id.not_in_subquery(undone))
        .into_tuple::<(i64, i64)>()
        .all(tx)
        .await?;
    for (id, amount) in refunds {
        if let Some(balance) = result.get_mut(&id) {
            *balance = add(*balance, Money::from_kopecks(amount))?;
        }
    }
    Ok(result)
}

pub(super) async fn mark(
    tx: &DatabaseTransaction,
    lines: &mut [CashLine],
) -> Result<(), CoreError> {
    let ids: Vec<_> = lines
        .iter()
        .filter(|l| matches!(l.kind, CashKind::Payment | CashKind::Refund))
        .map(|l| l.id)
        .collect();
    let amounts = available(tx, &ids).await?;
    for line in lines {
        if line.kind == CashKind::Payment {
            line.refundable = amounts.get(&line.id).copied().unwrap_or_default();
        } else if line.kind == CashKind::Refund {
            line.can_reverse &= amounts.contains_key(&line.id);
        }
    }
    Ok(())
}

/// Отрицательный платёж при возврате, положительный при отмене возврата.
/// Этап берём на момент записи, в том числе после возврата заказа в работу.
pub(super) async fn post(
    tx: &DatabaseTransaction,
    actor: &Actor,
    source: &entry::Model,
    row: &mut entry::Model,
    expected: Option<Money>,
) -> Result<(), CoreError> {
    let balance = available(tx, &[source.id])
        .await?
        .remove(&source.id)
        .ok_or_else(|| {
            invalid(
                "entry_id",
                "Сначала проверьте состояние заказа и исходного платежа",
            )
        })?;
    if let Some(expected) = expected {
        if expected != balance {
            return Err(invalid(
                "expected",
                "Доступная сумма изменилась. Обновите кассу",
            ));
        }
        if neg(Money::from_kopecks(row.amount))? > balance {
            return Err(invalid("amount", "Сумма превышает остаток платежа"));
        }
    }
    let id = source
        .payment_id
        .ok_or_else(|| invalid("entry_id", "Нет исходного платежа"))?;
    let original = payment::Entity::find_by_id(id)
        .one(tx)
        .await?
        .ok_or_else(|| invalid("entry_id", "Платёж удалён"))?;
    let payment = payment::ActiveModel {
        id: NotSet,
        order_id: Set(original.order_id),
        day: Set(row.day),
        payment_time: Set(row.payment_time),
        payment_method: Set(row.method.clone()),
        amount: Set(row.amount),
        received_by: Set(String::new()),
        stage: Set(original.stage),
        added_by_id: Set(actor.user_id()),
        added_by_name: Set(actor.name().to_owned()),
        added_at: Set(row.created_at),
        legacy: Set(false),
        request_key: Set(None),
        reversal_of: Set(Some(id)),
    }
    .insert(tx)
    .await?;
    row.payment_id = Some(payment.id);
    row.order_id = Some(original.order_id);
    row.related_id = Some(source.id);
    row.contact.clone_from(&source.contact);
    crate::orders::recount_prepayment(tx, original.order_id).await?;
    Ok(())
}
