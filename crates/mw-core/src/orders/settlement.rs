//! Условия расчёта хранятся отдельно от цены и реальных платежей.
use std::collections::{HashMap, HashSet};

use super::payments::payment_sums_by_order;
use super::update::{deleted_error, load};
use crate::{Actor, Core, CoreError, NewAuditEntry, Order};
use mw_db::entity::{order, order_payment, order_rate_source, status};
use mw_domain::money::Money;
use mw_domain::permission::Permission;
use mw_domain::settlement::{
    SettlementInput, SettlementKind, SettlementTotals, calculate_settlement,
};
use mw_domain::status::StatusKind;
use mw_domain::validation::FieldError;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter, QueryOrder, QuerySelect, Set,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum IssueDecision {
    Collectible,
    Waived,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct IssueSettlement {
    pub kind: IssueDecision,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BuyoutRequest {
    pub amount: Money,
    pub diagnostic_price: Money,
    pub reason: String,
    #[serde(deserialize_with = "crate::patch::required_nullable")]
    #[schema(required = true)]
    pub master_user_id: Option<i64>,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum SettlementAction {
    VerifyHistory,
    Collectible,
    Waived,
    CancelBuyout,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SettlementRequest {
    pub kind: SettlementAction,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub amount: Option<Money>,
    pub reason: String,
    pub expected_paid: Money,
    #[serde(deserialize_with = "crate::patch::required_nullable")]
    #[schema(required = true)]
    pub expected_decision: Option<i64>,
}

#[derive(
    Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
pub struct OrderSettlement {
    pub kind: SettlementKind,
    pub waiver: Money,
    pub buyout: Money,
    pub reason: String,
    #[schema(required = true)]
    pub decision_id: Option<i64>,
    pub verified_debt: Money,
    pub verified_paid: Money,
    pub can_verify: bool,
}

impl OrderSettlement {
    pub(super) fn read(m: &order::Model) -> Self {
        Self {
            kind: m.settlement_kind.parse().unwrap_or(SettlementKind::Review),
            waiver: Money::from_kopecks(m.settlement_waiver),
            buyout: Money::from_kopecks(m.settlement_buyout),
            reason: m.settlement_reason.clone(),
            decision_id: m.settlement_decision_id,
            verified_debt: Money::from_kopecks(m.settlement_debt),
            verified_paid: Money::from_kopecks(m.settlement_paid),
            can_verify: m.settlement_history,
        }
    }

    pub fn totals(
        &self,
        price: Option<Money>,
        urgency_fee: Money,
        discount: Money,
        paid: Money,
    ) -> Result<SettlementTotals, CoreError> {
        calculate_settlement(SettlementInput {
            kind: self.kind,
            price,
            urgency_fee,
            discount,
            paid,
            payment: Money::ZERO,
            waiver: self.waiver,
            verified_debt: self.verified_debt,
            verified_paid: self.verified_paid,
        })
        .map_err(|e| CoreError::Internal(e.to_string()))
    }

    pub(super) fn for_order(
        &self,
        m: &order::Model,
        paid: Money,
    ) -> Result<SettlementTotals, CoreError> {
        self.totals(
            m.final_price.map(Money::from_kopecks),
            Money::from_kopecks(m.urgency_fee),
            Money::from_kopecks(m.discount),
            paid,
        )
    }

    pub(super) async fn save(
        &self,
        tx: &DatabaseTransaction,
        id: i64,
        payment_id: i64,
        snapshot: Option<String>,
    ) -> Result<(), CoreError> {
        use order::Column as C;
        order::Entity::update_many()
            .col_expr(C::SettlementKind, Expr::value(self.kind.as_str()))
            .col_expr(C::SettlementWaiver, Expr::value(self.waiver.kopecks()))
            .col_expr(C::SettlementBuyout, Expr::value(self.buyout.kopecks()))
            .col_expr(C::SettlementDebt, Expr::value(self.verified_debt.kopecks()))
            .col_expr(C::SettlementPaid, Expr::value(self.verified_paid.kopecks()))
            .col_expr(C::SettlementPaymentId, Expr::value(payment_id))
            .col_expr(C::SettlementReason, Expr::value(self.reason.clone()))
            .col_expr(C::SettlementHistory, Expr::value(self.can_verify))
            .col_expr(C::SettlementDecisionId, Expr::value(self.decision_id))
            .col_expr(C::SettlementSnapshot, Expr::value(snapshot))
            .col_expr(C::LegacyIssue, Expr::value(false))
            .filter(C::Id.eq(id))
            .exec(tx)
            .await?;
        Ok(())
    }
}

pub(super) fn invalid(message: &'static str) -> CoreError {
    CoreError::Validation(vec![FieldError::with_message(
        "settlement",
        "invalid",
        message,
    )])
}
fn check_reason(reason: &str) -> Result<String, CoreError> {
    let reason = reason.trim();
    if reason.is_empty() || reason.chars().count() > 1000 {
        return Err(invalid("Укажите основание расчёта длиной до 1 000 знаков"));
    }
    Ok(reason.to_owned())
}
pub(super) async fn paid(tx: &DatabaseTransaction, id: i64) -> Result<Money, CoreError> {
    Ok(payment_sums_by_order(tx, &[id])
        .await?
        .remove(&id)
        .unwrap_or_default()
        .paid)
}
pub(super) fn guard_buyout(m: &order::Model) -> Result<(), CoreError> {
    if m.settlement_kind == SettlementKind::Buyout.as_str() {
        return Err(invalid("Сначала отмените выкуп в карточке заказа"));
    }
    Ok(())
}

/// Храним только те поля заказа, которые меняет оформление выкупа.
#[derive(Serialize, Deserialize)]
struct BeforeBuyout {
    status_id: i64,
    issued_at: Option<chrono::NaiveDateTime>,
    price: Option<i64>,
    discount: i64,
    discount_bps: Option<i32>,
    urgency: i64,
    urgency_bps: Option<i32>,
    master_user_id: Option<i64>,
    master: String,
    /// У снимков до появления истории ставок не было ссылки на архив.
    #[serde(default)]
    rate_key: Option<String>,
}

/// После объединения сотрудников отмена выкупа должна восстановить существующего мастера.
pub(crate) async fn merge_buyout_masters(
    tx: &DatabaseTransaction,
    archives: &HashMap<i64, String>,
    target: i64,
    name: &str,
) -> Result<HashSet<i64>, CoreError> {
    let mut archived = HashSet::new();
    use order::Column as C;
    let snapshots = order::Entity::find()
        .select_only()
        .columns([C::Id, C::SettlementSnapshot])
        .filter(C::SettlementKind.eq(SettlementKind::Buyout.as_str()))
        .filter(C::SettlementSnapshot.is_not_null())
        .into_tuple::<(i64, String)>()
        .all(tx)
        .await?;
    for (id, raw) in snapshots {
        let mut previous: BeforeBuyout =
            serde_json::from_str(&raw).map_err(|e| CoreError::Internal(e.to_string()))?;
        if let Some(user) = previous.master_user_id
            && let Some(key) = archives.get(&user)
        {
            if previous.issued_at.is_some() && previous.rate_key.is_none() {
                previous.rate_key = Some(key.clone());
                archived.insert(user);
            }
            previous.master_user_id = Some(target);
            name.clone_into(&mut previous.master);
            let updated =
                serde_json::to_string(&previous).map_err(|e| CoreError::Internal(e.to_string()))?;
            order::Entity::update_many()
                .col_expr(C::SettlementSnapshot, Expr::value(updated))
                .filter(C::Id.eq(id))
                .exec(tx)
                .await?;
        }
    }
    Ok(archived)
}

pub(super) async fn buyout_snapshot(
    tx: &DatabaseTransaction,
    m: &order::Model,
) -> Result<String, CoreError> {
    let rate_key = order_rate_source::Entity::find_by_id(m.id)
        .one(tx)
        .await?
        .map(|s| s.rate_key);
    serde_json::to_string(&BeforeBuyout {
        status_id: m.status_id,
        issued_at: m.issued_at,
        price: m.final_price,
        discount: m.discount,
        discount_bps: m.discount_bps,
        urgency: m.urgency_fee,
        urgency_bps: m.urgency_bps,
        master_user_id: m.master_user_id,
        master: m.master.clone(),
        rate_key,
    })
    .map_err(|e| CoreError::Internal(e.to_string()))
}

async fn cancel_buyout(
    tx: &DatabaseTransaction,
    m: &order::Model,
    now: chrono::NaiveDateTime,
) -> Result<(), CoreError> {
    use order::Column as C;
    let previous: BeforeBuyout = m
        .settlement_snapshot
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .ok_or_else(|| invalid("Не найдены исходные данные для отмены выкупа"))?;
    let target = status::Entity::find_by_id(previous.status_id)
        .one(tx)
        .await?;
    let target = match target.filter(|s| !s.archived && s.kind != StatusKind::Issued.as_str()) {
        Some(s) => s,
        None => status::Entity::find()
            .filter(status::Column::Kind.ne(StatusKind::Issued.as_str()))
            .filter(status::Column::Archived.eq(false))
            .order_by_asc(status::Column::SortOrder)
            .order_by_asc(status::Column::Id)
            .one(tx)
            .await?
            .ok_or_else(|| invalid("Нет активного статуса для возврата в работу"))?,
    };
    let mut original = m.clone();
    original.master = previous.master;
    original.master_user_id = previous.master_user_id;
    crate::search_index::set_order_keys(&mut original);
    let search = crate::search_index::order_search_text(&original);
    // Убираем дату, которую поставил выкуп. Правки более ранней выдачи сохраняем.
    let issued_at = if previous.issued_at.is_none()
        && m.issued_at.is_some()
        && super::dates::issue_set_by_buyout(tx, m).await?
    {
        super::dates::unlink_issue(tx, m.id).await?;
        None
    } else {
        m.issued_at
    };
    // После объединения номера мастеров могут совпадать, а источники ставок — нет.
    crate::master_rates::clear_source(tx, m.id).await?;
    if issued_at.is_some()
        && previous.issued_at.is_some()
        && let Some(key) = previous.rate_key
    {
        order_rate_source::Entity::insert(order_rate_source::ActiveModel {
            order_id: Set(m.id),
            rate_key: Set(key),
        })
        .exec_without_returning(tx)
        .await?;
    }
    order::Entity::update_many()
        .col_expr(C::StatusId, Expr::value(target.id))
        .col_expr(C::StatusChangedAt, Expr::value(now))
        .col_expr(C::IssuedAt, Expr::value(issued_at))
        .col_expr(C::FinalPrice, Expr::value(previous.price))
        .col_expr(C::Discount, Expr::value(previous.discount))
        .col_expr(C::DiscountBps, Expr::value(previous.discount_bps))
        .col_expr(C::UrgencyFee, Expr::value(previous.urgency))
        .col_expr(C::UrgencyBps, Expr::value(previous.urgency_bps))
        .col_expr(C::Master, Expr::value(original.master))
        .col_expr(C::MasterUserId, Expr::value(original.master_user_id))
        .col_expr(C::MasterKey, Expr::value(original.master_key))
        .col_expr(C::SearchText, Expr::value(search))
        .filter(C::Id.eq(m.id))
        .exec(tx)
        .await?;
    super::devices::touch(tx, m.id).await?;
    super::payments::restage_payments(tx, m.id).await
}

impl Core {
    pub async fn resolve_order_settlement(
        &self,
        actor: &Actor,
        id: i64,
        version: i64,
        request: SettlementRequest,
    ) -> Result<Order, CoreError> {
        use SettlementAction::*;
        use SettlementKind as K;
        actor.require(Permission::Cash)?;
        if request.kind != VerifyHistory {
            actor.require(Permission::OrdersEdit)?;
        }
        let reason = check_reason(&request.reason)?;
        let tx = self.begin_write().await?;
        let m = load(&tx, id).await?;
        if m.deleted_at.is_some() {
            return Err(deleted_error());
        }
        let before = OrderSettlement::read(&m);
        let paid = paid(&tx, id).await?;
        let conflict = || CoreError::Conflict {
            entity: "заказ",
            id,
            current_version: m.version,
        };
        if paid != request.expected_paid {
            return Err(conflict());
        }
        if request.kind != VerifyHistory && request.amount.is_some() {
            return Err(invalid("Сумму указывают только при сверке старого заказа"));
        }
        if request.kind == VerifyHistory
            && (before.kind == K::Previous
                || (before.kind == K::Review && before.decision_id.is_none()))
        {
            actor.require(Permission::OrdersEdit)?;
        }
        let unchanged = before.reason == reason
            && match request.kind {
                VerifyHistory => {
                    before.kind == K::VerifiedHistory
                        && before.verified_paid == paid
                        && request.amount == Some(before.verified_debt)
                }
                Collectible => before.kind == K::Collectible,
                Waived => {
                    before.kind == K::Waived
                        && before.for_order(&m, paid)?.balance == Some(Money::ZERO)
                }
                CancelBuyout => false,
            };
        if unchanged {
            let result = super::handoffs::with_handoffs(&tx, m.into()).await?;
            tx.commit().await?;
            return Ok(result);
        }
        if version != m.version || before.decision_id != request.expected_decision {
            return Err(conflict());
        }
        if before.kind == K::Open || (before.kind == K::Buyout) != (request.kind == CancelBuyout) {
            return Err(invalid("Проверьте текущий результат выдачи"));
        }
        let now = self.now();
        let mut next = OrderSettlement {
            reason: reason.clone(),
            ..Default::default()
        };
        let mut payment_id = 0;
        if request.kind == CancelBuyout {
            cancel_buyout(&tx, &m, now).await?;
        } else {
            if before.can_verify != (request.kind == VerifyHistory) {
                return Err(invalid(
                    "Для этого заказа недоступен выбранный способ сверки",
                ));
            }
            let balance = OrderSettlement::default()
                .for_order(&m, paid)?
                .balance
                .ok_or_else(|| invalid("Сначала укажите итоговую цену"))?;
            match request.kind {
                VerifyHistory => {
                    let debt = request
                        .amount
                        .filter(|v| *v >= Money::ZERO && *v <= balance.max(Money::ZERO))
                        .ok_or_else(|| {
                            invalid("Укажите фактический долг от нуля до расчётного остатка")
                        })?;
                    next.kind = K::VerifiedHistory;
                    next.can_verify = true;
                    next.verified_debt = debt;
                    next.verified_paid = paid;
                    payment_id = order_payment::Entity::find()
                        .select_only()
                        .column(order_payment::Column::Id)
                        .filter(order_payment::Column::OrderId.eq(id))
                        .order_by_desc(order_payment::Column::Id)
                        .into_tuple::<i64>()
                        .one(&tx)
                        .await?
                        .unwrap_or_default();
                }
                Collectible if balance > Money::ZERO => next.kind = K::Collectible,
                Waived if balance > Money::ZERO => {
                    next.kind = K::Waived;
                    next.waiver = balance;
                }
                Waived if before.kind == K::Review => next.kind = K::Settled,
                _ => return Err(invalid("Положительного остатка нет")),
            }
        }
        let summary = match next.kind {
            K::VerifiedHistory => format!(
                "Сверен долг по старому заказу — {}",
                self.money_text(next.verified_debt, crate::money_text::MoneyText::Short)
            ),
            K::Open => "Отменён выкуп сервисом".into(),
            K::Collectible => "Подтверждён долг клиента".into(),
            _ => "Расчёт закрыт без доплаты".into(),
        };
        let audit_id = crate::audit::write_audit_id(
            &tx,
            now,
            actor,
            NewAuditEntry {
                action: "order.settlement_changed",
                order_id: Some(id),
                client_id: Some(m.client_id),
                stock_item_id: None,
                summary,
                details: Some(json!({"before":before,"after":next,"paid":paid,"reason":reason})),
            },
        )
        .await?;
        next.decision_id = Some(audit_id);
        next.save(&tx, id, payment_id, None).await?;
        order::Entity::update_many()
            .col_expr(order::Column::Version, Expr::value(version + 1))
            .col_expr(order::Column::UpdatedAt, Expr::value(now))
            .filter(order::Column::Id.eq(id))
            .exec(&tx)
            .await?;
        let result = super::handoffs::with_handoffs(&tx, load(&tx, id).await?.into()).await?;
        tx.commit().await?;
        if request.kind == CancelBuyout && m.storage_rack_id.is_some() {
            self.stock_changes.send_replace(());
        }
        self.order_updates.send_replace(());
        Ok(result)
    }
}

pub(super) fn issue_decision(
    m: &order::Model,
    paid: Money,
    request: &super::IssueRequest,
) -> Result<OrderSettlement, CoreError> {
    use SettlementKind as K;
    let mut next = OrderSettlement::default();
    let totals = calculate_settlement(SettlementInput {
        price: m.final_price.map(Money::from_kopecks),
        urgency_fee: Money::from_kopecks(m.urgency_fee),
        discount: Money::from_kopecks(m.discount),
        paid,
        payment: request.payment.unwrap_or_default(),
        ..Default::default()
    })
    .map_err(|e| CoreError::Internal(e.to_string()))?;
    if let Some(buyout) = &request.buyout {
        if request.settlement.is_some()
            || request.without_repair.is_some()
            || !mw_domain::payment::amount_in_range(buyout.amount)
        {
            return Err(invalid("Проверьте сумму и условия выкупа"));
        }
        if totals.balance != Some(Money::ZERO) || request.expected_paid.is_none() {
            return Err(invalid(
                "Перед выкупом полностью закройте расчёт за диагностику и проверьте предоплату",
            ));
        }
        next.kind = K::Buyout;
        next.buyout = buyout.amount;
        next.reason = check_reason(&buyout.reason)?;
    } else if let Some(balance) = totals.balance.filter(|v| *v > Money::ZERO) {
        let choice = request
            .settlement
            .as_ref()
            .filter(|_| request.expected_paid.is_some())
            .ok_or_else(|| {
                invalid("Выберите, оставить ли остаток в долг. Если выбора нет, обновите программу")
            })?;
        match choice.kind {
            IssueDecision::Collectible => {
                next.kind = K::Collectible;
                if let Some(reason) = &choice.reason {
                    next.reason = check_reason(reason)?;
                }
            }
            IssueDecision::Waived => {
                next.kind = K::Waived;
                next.waiver = balance;
                next.reason = check_reason(choice.reason.as_deref().unwrap_or_default())?;
            }
        }
    } else {
        if request.settlement.is_some() {
            return Err(invalid("Остаток изменился. Проверьте сумму перед выдачей"));
        }
        next.kind = if totals.balance.is_some() {
            K::Settled
        } else {
            K::Review
        };
    }
    Ok(next)
}

/// Отмена возврата в работу разрешена только непосредственно после самого возврата.
/// Изменение даже одного платежа оставляет решение для ручной сверки.
pub(super) async fn undo_return(
    tx: &DatabaseTransaction,
    m: &order::Model,
    target: i64,
) -> Result<Option<(OrderSettlement, i64)>, CoreError> {
    use mw_db::entity::audit_log;
    let Some(event) = audit_log::Entity::find()
        .filter(audit_log::Column::OrderId.eq(m.id))
        .order_by_desc(audit_log::Column::Id)
        .one(tx)
        .await?
        .map(crate::AuditEntry::from)
    else {
        return Ok(None);
    };
    let Some(data) = event.details else {
        return Ok(None);
    };
    if event.action != "order.status_changed"
        || data["from"] != target
        || data["to"] != m.status_id
        || data["returned_version"] != m.version
        || data["intent"] != "edit"
        || data["from_issued"] != true
        || data["to_issued"] != false
    {
        return Ok(None);
    }
    let previous: OrderSettlement = serde_json::from_value(data["prior_settlement"].clone())
        .map_err(|_| invalid("Не удалось восстановить условия расчёта"))?;
    Ok(Some((
        previous,
        data["prior_payment_id"].as_i64().unwrap_or_default(),
    )))
}

/// Смена вида общего статуса не подтверждает наличие долга.
pub(crate) async fn reclassify(
    tx: &DatabaseTransaction,
    status_id: i64,
    issued: bool,
) -> Result<(), CoreError> {
    use order::Column as C;
    super::devices::warranty::guard_reclassify(tx, status_id).await?;
    if order::Entity::find()
        .filter(C::StatusId.eq(status_id))
        .filter(C::SettlementKind.eq(SettlementKind::Buyout.as_str()))
        .one(tx)
        .await?
        .is_some()
    {
        return Err(invalid("В этом статусе есть выкупленные устройства"));
    }
    super::devices::touch_status(tx, status_id).await?;
    order::Entity::update_many()
        .col_expr(C::LegacyIssue, Expr::value(false))
        .col_expr(
            C::SettlementKind,
            Expr::value(
                if issued {
                    SettlementKind::Settled
                } else {
                    SettlementKind::Open
                }
                .as_str(),
            ),
        )
        .col_expr(C::SettlementWaiver, Expr::value(0_i64))
        .col_expr(C::SettlementBuyout, Expr::value(0_i64))
        .col_expr(C::SettlementPaid, Expr::value(0_i64))
        .col_expr(C::SettlementDebt, Expr::value(0_i64))
        .col_expr(C::SettlementPaymentId, Expr::value(0_i64))
        .col_expr(C::SettlementHistory, Expr::value(false))
        .col_expr(C::SettlementReason, Expr::value(""))
        .col_expr(C::SettlementDecisionId, Expr::value(None::<i64>))
        .col_expr(C::SettlementSnapshot, Expr::value(None::<String>))
        .filter(C::StatusId.eq(status_id))
        .exec(tx)
        .await?;
    Ok(())
}
