//! Складские операции вне заказов. Запас, касса и обе записи аудита фиксируются вместе.
mod returns;
mod types;
pub(super) use returns::check_no_open_returns;
pub(crate) use returns::{open_returns, reversible};
pub use types::*;

use super::{
    StockEntryPurchase, StockItem, balances, display_name, live_item,
    places::{invalid, item_with_places, reduced_json, reduced_tail},
};
use crate::error::check_version;
use crate::{Actor, Core, CoreError, NewAuditEntry, cash, write_audit};
use mw_db::entity::{stock_item, stock_operation as op};
use mw_domain::{
    money::Money,
    payment::PaymentMethod,
    permission::Permission,
    stock::{MAX_STOCK_PRICE, MAX_STOCK_QUANTITY, StockOperationKind as Kind, part_sum},
};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseTransaction, EntityTrait, NotSet, QueryFilter, Set,
};
use serde_json::json;
use sha2::{Digest, Sha256};

fn issue(field: &str, message: &'static str) -> CoreError {
    CoreError::Validation(vec![mw_domain::validation::FieldError::with_message(
        field, "invalid", message,
    )])
}

struct Change {
    kind: Kind,
    lot: StockLot,
    delta: i64,
    cash: Money,
    loss: Money,
    method: Option<PaymentMethod>,
    settles_id: Option<i64>,
    reverses_id: Option<i64>,
    reverse_cash: Option<i64>,
}

impl StockOperation {
    fn authorize(&self, actor: &Actor) -> Result<(), CoreError> {
        actor.require(Permission::StockView)?;
        actor.require(Permission::StockEdit)?;
        match self {
            Self::Purchase { .. } => {
                actor.require(Permission::CashView)?;
                actor.require(Permission::CashManage)
            }
            Self::Reverse { .. } => actor.require(Permission::ReportsView),
            Self::SupplierRefund { .. } | Self::Refund { .. } => {
                actor.require(Permission::CashView)?;
                actor.require(Permission::Cash)
            }
            _ => Ok(()),
        }
    }

    async fn prepare(
        self,
        tx: &DatabaseTransaction,
        actor: &Actor,
        item: i64,
    ) -> Result<Change, CoreError> {
        let mut settles_id = None;
        let (kind, lot, payment) = match self {
            Self::Damage { lot } => (Kind::Damage, lot, None),
            Self::Loss { lot } => (Kind::Loss, lot, None),
            Self::Purchase { lot, payment } => (Kind::Purchase, lot, Some(payment)),
            Self::SupplierRefund { lot, payment } => (Kind::SupplierRefund, lot, Some(payment)),
            Self::SupplierReturn { lot } => (Kind::SupplierReturn, lot, None),
            Self::Reverse { operation_id } => {
                return returns::reverse(tx, actor, item, operation_id).await;
            }
            Self::Refund { return_id, payment } => {
                settles_id = Some(return_id);
                (
                    Kind::Refund,
                    returns::original_lot(tx, item, return_id).await?,
                    Some(payment),
                )
            }
            Self::Replacement { return_id } | Self::Refusal { return_id } => {
                settles_id = Some(return_id);
                let kind = if matches!(self, Self::Replacement { .. }) {
                    Kind::Replacement
                } else {
                    Kind::Refusal
                };
                (
                    kind,
                    returns::original_lot(tx, item, return_id).await?,
                    None,
                )
            }
        };
        if !(1..=MAX_STOCK_QUANTITY).contains(&lot.quantity) {
            return Err(invalid("quantity", "out_of_range"));
        }
        if !(Money::ZERO..=MAX_STOCK_PRICE).contains(&lot.unit_price) {
            return Err(invalid("unit_price", "out_of_range"));
        }
        let cost = part_sum(lot.unit_price, lot.quantity)
            .ok_or_else(|| invalid("unit_price", "out_of_range"))?;
        if let Some(paid) = payment {
            cash::check_amount(paid.amount)?;
        }
        let amount = payment.map_or(Money::ZERO, |p| p.amount);
        let purchase = kind == Kind::Purchase;
        let loss = match kind {
            Kind::Damage | Kind::Loss | Kind::Refusal => cost,
            Kind::SupplierRefund | Kind::Refund => {
                Money::from_kopecks((cost.kopecks() - amount.kopecks()).max(0))
            }
            Kind::Purchase | Kind::SupplierReturn | Kind::Replacement => Money::ZERO,
        };
        Ok(Change {
            kind,
            lot,
            delta: match kind {
                Kind::Purchase | Kind::Replacement => lot.quantity,
                Kind::Damage | Kind::Loss | Kind::SupplierRefund | Kind::SupplierReturn => {
                    -lot.quantity
                }
                Kind::Refund | Kind::Refusal => 0,
            },
            settles_id,
            reverses_id: None,
            reverse_cash: None,
            cash: if purchase {
                Money::from_kopecks(-amount.kopecks())
            } else {
                amount
            },
            loss,
            method: payment.map(|p| p.method),
        })
    }
}

impl Change {
    async fn apply_stock(
        &self,
        tx: &DatabaseTransaction,
        item: &stock_item::Model,
    ) -> Result<Vec<(String, i64)>, CoreError> {
        let p = balances::point(self.lot.point_id)?;
        balances::check_target(tx, p).await?;
        if self.delta == 0 {
            return Ok(Vec::new());
        }
        if self.reverses_id.is_some() && self.delta < 0 {
            let current = balances::read(tx, item).await?;
            let free = current
                .balances
                .iter()
                .find(|r| r.service_point_id == p)
                .map_or(0, |r| r.unplaced);
            if free < -self.delta {
                return Err(issue(
                    "quantity",
                    "Для отмены нужно вернуть детали на исходную точку и освободить их из ячеек",
                ));
            }
        }
        let total = item.quantity + self.delta;
        if total > MAX_STOCK_QUANTITY {
            return Err(invalid("quantity", "out_of_range"));
        }
        let taken = if self.delta < 0 {
            balances::consume(tx, item, p, -self.delta).await?
        } else {
            balances::credit(tx, item.id, p, self.delta).await?;
            Vec::new()
        };
        stock_item::ActiveModel {
            id: Set(item.id),
            quantity: Set(total),
            ..Default::default()
        }
        .update(tx)
        .await?;
        Ok(taken)
    }
}

struct OperationRecord {
    id: i64,
    item_name: String,
    now: chrono::NaiveDateTime,
    note: String,
    request_key: String,
    fingerprint: String,
}

impl Core {
    pub async fn post_stock_operation(
        &self,
        actor: &Actor,
        id: i64,
        cmd: StockOperationCommand,
    ) -> Result<StockItem, CoreError> {
        cmd.operation.authorize(actor)?;
        if !crate::attachments::valid_key(&cmd.request_key) {
            return Err(invalid("request_key", "invalid"));
        }
        let note = cash::checked_text(
            &cmd.note,
            "note",
            matches!(cmd.operation, StockOperation::Reverse { .. }),
        )?;
        let fingerprint = hex::encode(Sha256::digest(
            serde_json::to_vec(&(id, &cmd)).map_err(|e| CoreError::Internal(e.to_string()))?,
        ));
        let (tx, current_actor) = self.begin_write_as(actor).await?;
        let actor = &current_actor;
        cmd.operation.authorize(actor)?;
        if let Some(old) = op::Entity::find()
            .filter(op::Column::RequestKey.eq(&cmd.request_key))
            .one(&tx)
            .await?
        {
            if old.user_id != actor.user_id() || old.request_data != fingerprint {
                return Err(invalid("request_key", "duplicate"));
            }
            if old.reverses_id.is_some() && old.cash_entry_id.is_some() {
                returns::authorize_cash_reversal(actor)?;
            }
            let latest = item_with_places(&tx, id).await?;
            tx.commit().await?;
            return Ok(latest);
        }
        let item = live_item(&tx, id).await?;
        check_version(super::ENTITY, item.id, item.version, cmd.version)?;
        let change = cmd.operation.prepare(&tx, actor, id).await?;
        let taken = change.apply_stock(&tx, &item).await?;
        let record = OperationRecord {
            id,
            item_name: display_name(&item),
            now: self.touch_item(&tx, id).await?,
            note,
            request_key: cmd.request_key,
            fingerprint,
        };
        self.record_stock_change(&tx, actor, &change, record, &taken)
            .await?;
        let after = item_with_places(&tx, id).await?;
        tx.commit().await?;
        self.stock_changes.send_replace(());
        if change.cash != Money::ZERO {
            self.order_updates.send_replace(());
        }
        Ok(after)
    }

    /// insert_item уже разложил всю партию на одной точке, в том числе в ячейке.
    /// Повторно зачислять её и увеличивать версию новой карточки не нужно.
    pub(super) async fn record_entry_purchase(
        &self,
        tx: &DatabaseTransaction,
        actor: &Actor,
        item: &StockItem,
        purchase: &StockEntryPurchase,
        fingerprint: &str,
    ) -> Result<(), CoreError> {
        let [balance] = item.balances.as_slice() else {
            return Err(issue(
                "quantity",
                "Укажите количество закупленных запчастей",
            ));
        };
        let change = StockOperation::Purchase {
            lot: StockLot {
                point_id: balance.service_point_id.unwrap_or(0),
                quantity: item.quantity,
                unit_price: item.price,
            },
            payment: purchase.payment,
        }
        .prepare(tx, actor, item.id)
        .await?;
        let record = OperationRecord {
            id: item.id,
            item_name: item.display_name.clone(),
            now: item.created_at,
            note: cash::checked_text(&purchase.note, "purchase.note", false)?,
            // Двоеточие недоступно во внешних ключах складских операций.
            request_key: format!("entry:{}", item.id),
            fingerprint: fingerprint.to_owned(),
        };
        self.record_stock_change(tx, actor, &change, record, &[])
            .await
    }

    async fn record_stock_change(
        &self,
        tx: &DatabaseTransaction,
        actor: &Actor,
        change: &Change,
        record: OperationRecord,
        taken: &[(String, i64)],
    ) -> Result<(), CoreError> {
        let OperationRecord {
            id,
            item_name,
            now,
            note,
            request_key,
            fingerprint,
        } = record;
        let lot = change.lot;
        let label = balances::point_label(tx, balances::point(lot.point_id)?).await?;
        let mut event = op::Model {
            id: 0,
            stock_item_id: id,
            item_name,
            created_at: now,
            point_id: lot.point_id,
            point: label.clone(),
            kind: change.kind.as_str().into(),
            quantity: lot.quantity,
            unit_price: lot.unit_price.kopecks(),
            delta: change.delta,
            cash: change.cash.kopecks(),
            loss: change.loss.kopecks(),
            cash_entry_id: None,
            settles_id: change.settles_id,
            reverses_id: change.reverses_id,
            user_id: actor.user_id(),
            employee: actor.name().into(),
            note,
            request_key,
            request_data: fingerprint,
        };
        if let Some(method) = change.method {
            event.cash_entry_id = Some(self.record_stock_cash(tx, actor, &event, method).await?);
        }
        if let Some(cash_id) = change.reverse_cash {
            event.cash_entry_id = Some(self.reverse_stock_cash(tx, actor, &event, cash_id).await?);
        }
        let mut row = op::ActiveModel::from(event).reset_all();
        row.id = NotSet;
        let operation_id = op::Entity::insert(row).exec(tx).await?.last_insert_id;
        let mut summary = format!(
            "{} · «{label}» · {} шт.",
            change.kind.label_ru(),
            lot.quantity
        );
        if let Some(id) = change.reverses_id {
            summary = format!("Отмена №{id} · {summary}");
        }
        if !taken.is_empty() {
            summary.push_str(&reduced_tail(taken));
        }
        let details = json!({
            "operation_id":operation_id,
            "point_id":lot.point_id,
            "quantity":lot.quantity,
            "delta":change.delta,
            "places_reduced":reduced_json(taken)
        });
        write_audit(
            tx,
            now,
            actor,
            NewAuditEntry {
                action: "stock.operation",
                order_id: None,
                client_id: None,
                stock_item_id: Some(id),
                summary,
                details: Some(details),
            },
        )
        .await
    }
}
