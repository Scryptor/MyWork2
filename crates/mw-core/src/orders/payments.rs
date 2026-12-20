//! Платежи по заказу: список, приём и удаление.
//!
//! Платёж и пересчёт `orders.prepayment` идут одной транзакцией `begin_write()`. Версия заказа и
//! `updated_at` не меняются (как у запчастей). `orders.prepayment` — сумма платежей этапа
//! «до выдачи»; `paid` — сумма всех платежей.

use std::collections::HashMap;

use chrono::{NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use mw_db::entity::{order, order_payment, payment_request, status};
use mw_domain::money::Money;
use mw_domain::payment::{MAX_RECEIVED_BY_CHARS, PaymentMethod, PaymentStage, amount_in_range};
use mw_domain::permission::Permission;
use mw_domain::status::StatusKind;
use mw_domain::validation::FieldError;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, NotSet,
    QueryFilter, QueryOrder, QuerySelect, QueryTrait, Set,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::update::{deleted_error, load};
use crate::attachments::valid_key;
use crate::export::dmy;
use crate::money_text::MoneyText;
use crate::sql::ID_CHUNK;
use crate::{Actor, Core, CoreError, NewAuditEntry, write_audit};

/// Название платежа в ошибке «не найдено».
pub(crate) const PAYMENT_ENTITY: &str = "платёж заказа";

/// Платёж по заказу.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct OrderPayment {
    /// Ссылка на платёж для возврата, на возврат для его отмены.
    #[serde(default)]
    #[schema(required = true)]
    pub reversal_of: Option<i64>,
    /// Номер платежа.
    pub id: i64,
    /// День оплаты.
    pub day: NaiveDate,
    /// Способ оплаты, если известен.
    #[schema(required = true)]
    pub payment_method: Option<PaymentMethod>,
    /// Фактическое время оплаты, если известно. Не зависит от времени внесения записи.
    #[schema(required = true)]
    pub payment_time: Option<NaiveTime>,
    /// Сумма, в копейках.
    pub amount: Money,
    /// Кто принял (текст; может быть пустым).
    pub received_by: String,
    /// Этап относительно выдачи.
    pub stage: PaymentStage,
    /// Кто внёс запись (имя на момент внесения).
    pub added_by_name: String,
    /// Когда внесена (местное время предприятия).
    pub added_at: NaiveDateTime,
    /// Перенесён из предоплаты заказа или из MyWork 2.
    pub legacy: bool,
}

/// Платежи заказа по дню и номеру и суммы.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct OrderPayments {
    #[schema(required = true)]
    pub order_version: i64,
    #[schema(required = true)]
    pub settlement: Option<super::OrderSettlement>,
    /// Платежи по дню, затем по номеру.
    pub payments: Vec<OrderPayment>,
    /// Все платежи, в копейках.
    pub paid: Money,
    /// Платежи до выдачи (равна предоплате заказа), в копейках.
    pub prepayment: Money,
}

/// Приём платежа.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewOrderPayment {
    /// Точка оплаты, 0 — без точки. По умолчанию берётся из заказа.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub payment_point_id: Option<i64>,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub expected_version: Option<i64>,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub expected_paid: Option<Money>,
    #[serde(
        default,
        deserialize_with = "crate::patch::nullable",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(required=false,nullable=true,value_type=Option<i64>)]
    pub expected_decision: Option<Option<i64>>,
    /// День оплаты: не раньше дня приёма заказа и не позже сегодняшнего.
    pub day: NaiveDate,
    /// Способ оплаты.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub payment_method: Option<PaymentMethod>,
    /// Фактическое время платежа по местным часам предприятия, ЧЧ:ММ:00.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub payment_time: Option<NaiveTime>,
    /// Сумма, в копейках: от 1 копейки до 999 999 999,99.
    pub amount: Money,
    /// Кто принял; до 100 знаков, может быть пустым.
    pub received_by: String,
    /// Ключ повтора запроса: от 1 до 64 латинских букв, цифр и дефисов. Повтор с тем же ключом и
    /// тем же содержимым возвращает платежи без нового платежа.
    pub request_key: String,
}

/// Сверка после потери ответа. Ключ передаётся только в теле запроса.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PaymentStatusRequest {
    pub request_key: String,
}

/// Результат попытки приёма платежа текущим сотрудником.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum PaymentStatus {
    Recorded,
    Removed,
    Unknown,
}

/// Строка платежа для вставки.
pub(crate) struct PaymentRow {
    pub payment_point_id: Option<i64>,
    pub day: NaiveDate,
    pub payment_method: Option<PaymentMethod>,
    pub payment_time: Option<NaiveTime>,
    pub amount: Money,
    pub received_by: String,
    pub stage: PaymentStage,
    pub legacy: bool,
    pub request_key: Option<String>,
}

fn validation(field: &str, code: &str) -> CoreError {
    CoreError::Validation(vec![FieldError::new(field, code)])
}

fn add_kopecks(total: Money, amount: i64) -> Result<Money, CoreError> {
    total
        .kopecks()
        .checked_add(amount)
        .map(Money::from_kopecks)
        .ok_or_else(|| CoreError::Internal("сумма платежей заказа не помещается в число".into()))
}

pub(crate) fn sum_kopecks(amounts: impl IntoIterator<Item = i64>) -> Result<Money, CoreError> {
    amounts.into_iter().try_fold(Money::ZERO, add_kopecks)
}

#[derive(Default)]
pub(crate) struct PaymentSums {
    pub(crate) paid: Money,
    pub(crate) prepayment: Money,
    pub(super) prepaid_on: Option<NaiveDate>,
    pub(super) latest: Option<(NaiveDate, Option<NaiveTime>, i64)>,
    pub(super) method: Option<PaymentMethod>,
}

/// Предоплата и оплаченная сумма из одной выборки платежей каждого заказа.
pub(crate) async fn payment_sums_by_order(
    conn: &impl ConnectionTrait,
    ids: &[i64],
) -> Result<HashMap<i64, PaymentSums>, CoreError> {
    let mut by_order: HashMap<i64, PaymentSums> = HashMap::new();
    for chunk in ids.chunks(ID_CHUNK) {
        let rows = order_payment::Entity::find()
            .select_only()
            .columns([
                order_payment::Column::OrderId,
                order_payment::Column::Amount,
                order_payment::Column::Stage,
                order_payment::Column::Day,
                order_payment::Column::PaymentTime,
                order_payment::Column::Id,
                order_payment::Column::PaymentMethod,
                order_payment::Column::ReversalOf,
            ])
            .filter(order_payment::Column::OrderId.is_in(chunk.iter().copied()))
            .into_tuple::<(
                i64,
                i64,
                String,
                NaiveDate,
                Option<NaiveTime>,
                i64,
                Option<String>,
                Option<i64>,
            )>()
            .all(conn)
            .await?;
        for (order_id, amount, stage, day, time, id, method, linked) in rows {
            let sums = by_order.entry(order_id).or_default();
            let key = (day, time, id);
            if linked.is_none() && sums.latest.is_none_or(|last| key > last) {
                sums.latest = Some(key);
                sums.method = method
                    .as_deref()
                    .map(str::parse)
                    .transpose()
                    .map_err(|_| CoreError::Internal("неизвестный способ оплаты".into()))?;
            }
            sums.paid = add_kopecks(sums.paid, amount)?;
            if stage == PaymentStage::BeforeIssue.as_str() {
                sums.prepayment = add_kopecks(sums.prepayment, amount)?;
                if linked.is_none() {
                    sums.prepaid_on = sums.prepaid_on.max(Some(day));
                }
            }
        }
    }
    Ok(by_order)
}

/// Кто принял по умолчанию: имя пользователя; без входа (открытый режим) — пусто.
pub(crate) fn received_by_of(actor: &Actor) -> String {
    match actor.user_id() {
        Some(_) => actor.name().to_owned(),
        None => String::new(),
    }
}

pub(crate) async fn insert_payment(
    tx: &DatabaseTransaction,
    now: NaiveDateTime,
    actor: &Actor,
    order_id: i64,
    row: PaymentRow,
) -> Result<order_payment::Model, CoreError> {
    if row.payment_time.is_some_and(|time| {
        time.second() != 0 || time.nanosecond() != 0 || row.day.and_time(time) > now
    }) {
        return Err(validation("payment_time", "payment_time"));
    }
    let payment = order_payment::ActiveModel {
        id: NotSet,
        order_id: Set(order_id),
        day: Set(row.day),
        payment_time: Set(row.payment_time),
        payment_method: Set(row.payment_method.map(|method| method.as_str().to_owned())),
        amount: Set(row.amount.kopecks()),
        received_by: Set(row.received_by),
        stage: Set(row.stage.as_str().to_owned()),
        added_by_id: Set(actor.user_id()),
        added_by_name: Set(actor.name().to_owned()),
        added_at: Set(now),
        legacy: Set(row.legacy),
        request_key: Set(row.request_key),
        reversal_of: Set(None),
    }
    .insert(tx)
    .await?;
    crate::cash::record_payment(tx, actor, &payment, row.payment_point_id).await?;
    Ok(payment)
}

/// Пересчитывает `orders.prepayment` как сумму платежей до выдачи; версию не трогает.
pub(crate) async fn recount_prepayment(
    tx: &DatabaseTransaction,
    order_id: i64,
) -> Result<Money, CoreError> {
    let sum = sum_kopecks(
        order_payment::Entity::find()
            .filter(order_payment::Column::OrderId.eq(order_id))
            .filter(order_payment::Column::Stage.eq(PaymentStage::BeforeIssue.as_str()))
            .all(tx)
            .await?
            .into_iter()
            .map(|p| p.amount),
    )?;
    order::Entity::update_many()
        .col_expr(order::Column::Prepayment, Expr::value(sum.kopecks()))
        .filter(order::Column::Id.eq(order_id))
        .exec(tx)
        .await?;
    Ok(sum)
}

/// Возвращает все платежи заказа на этап «до выдачи» и пересчитывает предоплату: заказ вышел из
/// вида «выдан» или вернулся в него. Версию не трогает.
pub(crate) async fn restage_payments(
    tx: &DatabaseTransaction,
    order_id: i64,
) -> Result<(), CoreError> {
    order_payment::Entity::update_many()
        .col_expr(
            order_payment::Column::Stage,
            Expr::value(PaymentStage::BeforeIssue.as_str()),
        )
        .filter(order_payment::Column::OrderId.eq(order_id))
        .filter(order_payment::Column::Stage.ne(PaymentStage::BeforeIssue.as_str()))
        .exec(tx)
        .await?;
    recount_prepayment(tx, order_id).await?;
    Ok(())
}

/// При смене вида статуса переводит платежи всех его заказов, в том числе удалённых.
pub(crate) async fn restage_payments_for_status(
    tx: &DatabaseTransaction,
    status_id: i64,
) -> Result<(), CoreError> {
    use order::Column as O;
    use order_payment::Column as P;
    use sea_orm::sea_query::{ExprTrait, Func, Query};

    let before = PaymentStage::BeforeIssue.as_str();
    let changed = order_payment::Entity::find()
        .select_only()
        .column(P::OrderId)
        .filter(P::Stage.ne(before))
        .into_query();
    // После перевода в предоплату войдут все платежи. Сумму обновляем первой,
    // пока ещё можно отличить заказы, у которых сменится этап платежа.
    let amount = Query::select()
        .expr(Func::cast_as(
            Func::coalesce([Expr::col(P::Amount).sum(), Expr::val(0_i64)]),
            "BIGINT",
        ))
        .from(order_payment::Entity)
        .and_where(Expr::col(P::OrderId).equals((order::Entity, O::Id)))
        .take();
    order::Entity::update_many()
        .col_expr(O::Prepayment, amount.into())
        .filter(O::StatusId.eq(status_id))
        .filter(O::Id.in_subquery(changed))
        .exec(tx)
        .await?;

    let orders = order::Entity::find()
        .select_only()
        .column(O::Id)
        .filter(O::StatusId.eq(status_id))
        .into_query();
    order_payment::Entity::update_many()
        .col_expr(P::Stage, Expr::value(before))
        .filter(P::OrderId.in_subquery(orders))
        .filter(P::Stage.ne(before))
        .exec(tx)
        .await?;
    Ok(())
}

/// Подробности записи журнала о платеже.
pub(crate) fn payment_details(m: &order_payment::Model) -> serde_json::Value {
    json!({
        "payment_id": m.id,
        "day": m.day.to_string(),
        "payment_method": m.payment_method,
        "payment_time": m.payment_time,
        "amount": m.amount,
        "received_by": m.received_by,
        "stage": m.stage,
        "legacy": m.legacy,
    })
}

/// Платежи заказа по дню и номеру, с суммами.
pub(crate) async fn order_payments(
    conn: &impl ConnectionTrait,
    order_id: i64,
) -> Result<OrderPayments, CoreError> {
    let rows = order_payment::Entity::find()
        .filter(order_payment::Column::OrderId.eq(order_id))
        .order_by_asc(order_payment::Column::Day)
        .order_by_asc(order_payment::Column::Id)
        .all(conn)
        .await?;
    let paid = sum_kopecks(rows.iter().map(|r| r.amount))?;
    let prepayment = sum_kopecks(
        rows.iter()
            .filter(|r| r.stage == PaymentStage::BeforeIssue.as_str())
            .map(|r| r.amount),
    )?;
    let payments = rows
        .into_iter()
        .map(|r| {
            let stage = r.stage.parse::<PaymentStage>().map_err(|_| {
                CoreError::Internal(format!("неизвестный этап платежа «{}»", r.stage))
            })?;
            Ok(OrderPayment {
                reversal_of: r.reversal_of,
                id: r.id,
                day: r.day,
                payment_method: r
                    .payment_method
                    .as_deref()
                    .map(str::parse)
                    .transpose()
                    .map_err(|_| CoreError::Internal("неизвестный способ оплаты".into()))?,
                payment_time: r.payment_time,
                amount: Money::from_kopecks(r.amount),
                received_by: r.received_by,
                stage,
                added_by_name: r.added_by_name,
                added_at: r.added_at,
                legacy: r.legacy,
            })
        })
        .collect::<Result<Vec<_>, CoreError>>()?;
    let m = load(conn, order_id).await?;
    Ok(OrderPayments {
        order_version: m.version,
        settlement: (m.settlement_kind != "open").then(|| super::OrderSettlement::read(&m)),
        payments,
        paid,
        prepayment,
    })
}

async fn live_order(tx: &DatabaseTransaction, id: i64) -> Result<order::Model, CoreError> {
    let order = load(tx, id).await?;
    if order.deleted_at.is_some() {
        return Err(deleted_error());
    }
    Ok(order)
}

impl Core {
    /// Другой сотрудник не отличит незнакомый ключ от чужого.
    pub async fn order_payment_status(
        &self,
        actor: &Actor,
        order_id: i64,
        request: PaymentStatusRequest,
    ) -> Result<PaymentStatus, CoreError> {
        actor.require(Permission::Cash)?;
        if !valid_key(&request.request_key) {
            return Err(validation("request_key", "invalid"));
        }
        load(&self.db, order_id).await?;
        let attempt = payment_request::Entity::find_by_id((order_id, request.request_key))
            .one(&self.db)
            .await?;
        Ok(
            match attempt.filter(|row| row.added_by_id == actor.user_id()) {
                Some(row) if row.payment_id.is_some() => PaymentStatus::Recorded,
                Some(_) => PaymentStatus::Removed,
                None => PaymentStatus::Unknown,
            },
        )
    }

    /// Платежи заказа. Права — как у самого заказа (достаточно войти); удалённый заказ читается.
    pub async fn list_order_payments(
        &self,
        _actor: &Actor,
        order_id: i64,
    ) -> Result<OrderPayments, CoreError> {
        order_payments(&self.db, order_id).await
    }

    /// Приём платежа (право `cash`). День — от дня приёма заказа до сегодняшнего; этап —
    /// «после выдачи» у выданного заказа, иначе «до выдачи». Версия заказа не меняется.
    pub async fn add_order_payment(
        &self,
        actor: &Actor,
        order_id: i64,
        new: NewOrderPayment,
    ) -> Result<OrderPayments, CoreError> {
        actor.require(Permission::Cash)?;
        let received_by = new.received_by.trim().to_owned();
        let mut errors = Vec::new();
        if !amount_in_range(new.amount) {
            errors.push(FieldError::new("amount", "out_of_range"));
        }
        if received_by.chars().count() > MAX_RECEIVED_BY_CHARS {
            errors.push(FieldError::new("received_by", "too_long"));
        }
        if !valid_key(&new.request_key) {
            errors.push(FieldError::new("request_key", "invalid"));
        }
        if !errors.is_empty() {
            return Err(CoreError::Validation(errors));
        }

        let tx = self.begin_write().await?;
        let order = live_order(&tx, order_id).await?;
        if let Some(attempt) =
            payment_request::Entity::find_by_id((order_id, new.request_key.clone()))
                .one(&tx)
                .await?
        {
            // Удалённый платёж нельзя создать заново даже после переноса или восстановления.
            let Some(payment_id) = attempt.payment_id else {
                return Err(validation("request_key", "duplicate"));
            };
            let row = order_payment::Entity::find_by_id(payment_id)
                .one(&tx)
                .await?
                .ok_or(CoreError::Unavailable(
                    "Не найден платёж с указанным ключом",
                ))?;
            if attempt.added_by_id != actor.user_id()
                || row.order_id != order_id
                || row.request_key.as_deref() != Some(&new.request_key)
                || row.day != new.day
                || row.payment_method.as_deref() != new.payment_method.map(PaymentMethod::as_str)
                || row.payment_time != new.payment_time
                || row.amount != new.amount.kopecks()
                || row.received_by != received_by
                || row.added_by_id != actor.user_id()
            {
                return Err(validation("request_key", "duplicate"));
            }
            crate::cash::check_replayed_point(&tx, row.id, new.payment_point_id).await?;
            let payments = order_payments(&tx, order_id).await?;
            tx.commit().await?;
            return Ok(payments);
        }

        if new.expected_version.is_some_and(|v| v != order.version) {
            return Err(CoreError::Conflict {
                entity: "заказ",
                id: order_id,
                current_version: order.version,
            });
        }
        super::settlement::guard_buyout(&order)?;
        super::devices::warranty::guard_payment(&tx, order_id).await?;
        let verified = order.settlement_kind == "verified_history";
        if new
            .expected_decision
            .is_some_and(|decision| decision != order.settlement_decision_id)
            || (verified && (new.expected_paid.is_none() || new.expected_decision.is_none()))
            || (new.expected_paid.is_some()
                && new.expected_paid != Some(super::settlement::paid(&tx, order_id).await?))
        {
            return Err(validation("payment", "paid_changed"));
        }
        let now = self.now();
        if new.day < order.received_at.date() || new.day > now.date() {
            return Err(validation("day", "payment_day"));
        }
        let issued = status::Entity::find_by_id(order.status_id)
            .one(&tx)
            .await?
            .is_some_and(|s| s.kind == StatusKind::Issued.as_str());
        let stage = if issued {
            PaymentStage::AfterIssue
        } else {
            PaymentStage::BeforeIssue
        };
        let row = insert_payment(
            &tx,
            now,
            actor,
            order_id,
            PaymentRow {
                payment_point_id: new.payment_point_id,
                day: new.day,
                payment_method: new.payment_method,
                payment_time: new.payment_time,
                amount: new.amount,
                received_by,
                stage,
                legacy: false,
                request_key: Some(new.request_key.clone()),
            },
        )
        .await?;
        payment_request::Entity::insert(payment_request::ActiveModel {
            order_id: Set(order_id),
            request_key: Set(new.request_key),
            added_by_id: Set(actor.user_id()),
            payment_id: Set(Some(row.id)),
        })
        .exec(&tx)
        .await?;
        recount_prepayment(&tx, order_id).await?;
        write_audit(
            &tx,
            now,
            actor,
            NewAuditEntry {
                action: "order.payment_added",
                order_id: Some(order_id),
                client_id: Some(order.client_id),
                stock_item_id: None,
                summary: self.payment_summary("Принята оплата", &row),
                details: Some(payment_details(&row)),
            },
        )
        .await?;
        let payments = order_payments(&tx, order_id).await?;
        tx.commit().await?;
        self.order_updates.send_replace(());
        Ok(payments)
    }

    /// Удаление платежа (право `cash`). Платёж другого заказа или уже удалённый — «не
    /// найден». Версия заказа не меняется.
    pub async fn remove_order_payment(
        &self,
        actor: &Actor,
        order_id: i64,
        payment_id: i64,
    ) -> Result<OrderPayments, CoreError> {
        actor.require(Permission::Cash)?;
        let tx = self.begin_write().await?;
        let order = live_order(&tx, order_id).await?;
        super::settlement::guard_buyout(&order)?;
        let row = order_payment::Entity::find_by_id(payment_id)
            .filter(order_payment::Column::OrderId.eq(order_id))
            .one(&tx)
            .await?
            .ok_or(CoreError::NotFound {
                entity: PAYMENT_ENTITY,
                id: payment_id,
            })?;
        if row.reversal_of.is_some()
            || order_payment::Entity::find()
                .filter(order_payment::Column::ReversalOf.eq(row.id))
                .one(&tx)
                .await?
                .is_some()
        {
            return Err(CoreError::Validation(vec![FieldError::with_message(
                "payment",
                "linked_refund",
                "Платежи с возвратами защищены от удаления. Отменить возврат можно в кассе",
            )]));
        }
        if order.settlement_kind == "verified_history" && row.id <= order.settlement_payment_id {
            order::Entity::update_many()
                .col_expr(order::Column::SettlementKind, Expr::value("review"))
                .filter(order::Column::Id.eq(order_id))
                .exec(&tx)
                .await?;
        }
        crate::cash::cancel_payment(&tx, actor, self.now(), &row).await?;
        order_payment::Entity::delete_by_id(row.id)
            .exec(&tx)
            .await?;
        recount_prepayment(&tx, order_id).await?;
        write_audit(
            &tx,
            self.now(),
            actor,
            NewAuditEntry {
                action: "order.payment_removed",
                order_id: Some(order_id),
                client_id: Some(order.client_id),
                stock_item_id: None,
                summary: self.payment_summary("Удалён платёж", &row),
                details: Some(payment_details(&row)),
            },
        )
        .await?;
        let payments = order_payments(&tx, order_id).await?;
        tx.commit().await?;
        self.order_updates.send_replace(());
        Ok(payments)
    }

    /// «Принята оплата 1 500 ₽ (11.11.2026) · Иванов».
    fn payment_summary(&self, lead: &str, row: &order_payment::Model) -> String {
        let mut s = format!(
            "{lead} {} ({})",
            self.money_text(Money::from_kopecks(row.amount), MoneyText::Short),
            dmy(row.day)
        );
        if !row.received_by.is_empty() {
            s.push_str(" · ");
            s.push_str(&row.received_by);
        }
        s
    }
}
