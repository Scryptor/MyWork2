//! Денежная часть складской операции. Запись происходит в той же транзакции, что и изменение запаса.
use super::write;
use crate::{Actor, Core, CoreError};
use mw_db::entity::stock_operation;
use mw_domain::{cash::CashKind, payment::PaymentMethod};
use sea_orm::DatabaseTransaction;

impl Core {
    pub(crate) async fn reverse_stock_cash(
        &self,
        tx: &DatabaseTransaction,
        actor: &Actor,
        op: &stock_operation::Model,
        source_id: i64,
    ) -> Result<i64, CoreError> {
        let original = write::original(tx, source_id).await?;
        if original.point_id != op.point_id
            || original.amount.checked_neg() != Some(op.cash)
            || write::reversed(tx, source_id).await?
        {
            return Err(super::invalid(
                "operation_id",
                "Не удалось сверить операцию с кассой",
            ));
        }
        let mut row = write::counter_entry(actor, op.created_at, &original, CashKind::Reverse)?;
        row.note = format!("Склад · Арт. {} · {}", op.stock_item_id, op.note);
        self.record_cash(tx, actor, row).await
    }

    pub(crate) async fn record_stock_cash(
        &self,
        tx: &DatabaseTransaction,
        actor: &Actor,
        op: &stock_operation::Model,
        method: PaymentMethod,
    ) -> Result<i64, CoreError> {
        let (kind, category) = if op.cash < 0 {
            (CashKind::Expense, "Закупка запчастей")
        } else {
            (CashKind::Income, "Возврат от поставщика")
        };
        let mut row = write::blank(actor, op.created_at, kind, op.point_id);
        row.category = category.into();
        row.amount = op.cash;
        row.method = Some(method.as_str().into());
        row.note = format!(
            "Склад · Арт. {} · {} шт. · {}",
            op.stock_item_id,
            op.quantity,
            op.item_name.chars().take(200).collect::<String>()
        );
        if !op.note.is_empty() {
            row.note.push_str(" · ");
            row.note.push_str(&op.note);
        }
        self.record_cash(tx, actor, row).await
    }
}
