use chrono::NaiveDateTime;
#[cfg(feature = "testing")]
use chrono::SubsecRound;
use mw_db::entity::{audit_log, order, order_part, service_point, status};
use mw_domain::issue::{IssueRequirement, NoRepairOutcome};
use mw_domain::money::{AdjustmentKind, Money, PriceAdjustment};
use mw_domain::pattern::validate_pattern;
use mw_domain::payment::{PaymentStage, amount_in_range, money_in_range};
use mw_domain::permission::Permission;
use mw_domain::status::StatusKind;
use mw_domain::validation::FieldError;
use sea_orm::ExprTrait;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect,
};
use serde_json::{Map, Value, json};

use super::handoff_write::{cancel, issue_to_undo, record};
use super::handoffs::with_handoffs;
use super::master::{available_master, master_unavailable, require_master_assignment};
use super::payments::{
    PaymentRow, insert_payment, payment_details, received_by_of, restage_payments,
};
use super::types::{IssueRequest, OrderPatch, warranty_columns};
use super::{OrderSettlement, dates, settlement};
use crate::audit::write_audit_id;
use crate::clients::find_live;
use crate::money_text::MoneyText;
use crate::search_index::{order_search_text, set_order_keys};
use crate::{Actor, Core, CoreError, EditVia, HandoffKind, NewAuditEntry, Order, write_audit};
use mw_domain::settlement::SettlementKind;

const ENTITY: &str = "заказ";
const MASK: &str = "***";

#[derive(Clone, Copy)]
enum StatusIntent {
    Edit,
    #[cfg(feature = "testing")]
    Warranty,
    Issue,
    UndoIssue {
        issue_version: i64,
    },
}

pub(super) fn deleted_error() -> CoreError {
    CoreError::Validation(vec![FieldError::new("id", "deleted")])
}

/// Даты приёма, переходов и выдачи правит только тот, у кого есть `order_dates_edit`.
fn require_dates_permission(actor: &Actor, patch: &OrderPatch) -> Result<(), CoreError> {
    if patch.received_at.is_some() || patch.issued_at.is_some() || patch.status_date.is_some() {
        actor.require(Permission::OrderDatesEdit)?;
    }
    Ok(())
}

pub(super) async fn load(conn: &impl ConnectionTrait, id: i64) -> Result<order::Model, CoreError> {
    order::Entity::find_by_id(id)
        .one(conn)
        .await?
        .ok_or(CoreError::NotFound { entity: ENTITY, id })
}

/// Вложения и рабочая папка удалённого заказа доступны только для чтения.
pub(crate) async fn live_order(
    conn: &impl ConnectionTrait,
    id: i64,
) -> Result<order::Model, CoreError> {
    let order = load(conn, id).await?;
    if order.deleted_at.is_some() {
        return Err(deleted_error());
    }
    Ok(order)
}

/// Накопитель различий: поле, русское название, было, стало.
#[derive(Default)]
struct Diff {
    changes: Map<String, Value>,
    labels: Vec<&'static str>,
}

impl Diff {
    fn note(&mut self, field: &str, label: &'static str, old: Value, new: Value) {
        self.changes.insert(field.to_owned(), json!([old, new]));
        if !self.labels.contains(&label) {
            self.labels.push(label);
        }
    }
}

/// Применяет значение патча к полю и записывает различие.
macro_rules! apply {
    ($diff:ident, $m:ident, $field:ident, $label:expr, $new:expr) => {
        if let Some(new) = $new {
            if new != $m.$field {
                $diff.note(stringify!($field), $label, json!($m.$field), json!(new));
                $m.$field = new;
            }
        }
    };
}

fn apply_price_rules(
    m: &mut order::Model,
    d: &mut Diff,
    legacy: Option<Money>,
    discount: Option<PriceAdjustment>,
    urgency: Option<PriceAdjustment>,
) -> Result<(), CoreError> {
    if legacy.is_some() && discount.is_some() {
        return Err(CoreError::Validation(vec![FieldError::new(
            "discount_rule",
            "invalid",
        )]));
    }
    let price = m.final_price.map(Money::from_kopecks);
    let repriced = d.changes.contains_key("final_price");
    // Ошибку цены собираем вместе с ошибками остальных сумм в update_order_in.
    if repriced && price.is_some_and(|p| !money_in_range(p)) {
        return Ok(());
    }
    let resolve = |rule: PriceAdjustment, kind, field| {
        rule.resolve(price, kind)
            .ok_or_else(|| CoreError::Validation(vec![FieldError::new(field, "out_of_range")]))
    };
    let discount_field = if legacy.is_some() {
        "discount"
    } else {
        "discount_rule"
    };
    let discount = discount.or(legacy.map(PriceAdjustment::Amount));
    if let Some(rule) = discount.or_else(|| {
        m.discount_bps
            .filter(|_| repriced)
            .map(PriceAdjustment::PercentBps)
    }) {
        let (amount, bps) = resolve(rule, AdjustmentKind::Discount, discount_field)?;
        apply!(d, m, discount_bps, "скидка", Some(bps));
        apply!(d, m, discount, "скидка", Some(amount.kopecks()));
    }
    if let Some(rule) = urgency.or_else(|| {
        m.urgency_bps
            .filter(|_| repriced)
            .map(PriceAdjustment::PercentBps)
    }) {
        let (amount, bps) = resolve(rule, AdjustmentKind::Urgency, "urgency_rule")?;
        apply!(d, m, urgency_bps, "за срочность", Some(bps));
        apply!(d, m, urgency_fee, "за срочность", Some(amount.kopecks()));
    }
    if (repriced || urgency.is_some())
        && m.final_price
            .is_some_and(|p| p.checked_add(m.urgency_fee).is_none())
    {
        return Err(CoreError::Validation(vec![FieldError::new(
            "urgency_rule",
            "out_of_range",
        )]));
    }
    let changed_discount =
        d.changes.contains_key("discount") || d.changes.contains_key("discount_bps");
    if (repriced || changed_discount)
        && price.is_some_and(|p| Money::from_kopecks(m.discount) > p.max(Money::ZERO))
    {
        return Err(CoreError::Validation(vec![FieldError::with_message(
            if changed_discount {
                discount_field
            } else {
                "final_price"
            },
            "out_of_range",
            "Скидка больше базовой цены. Уменьшите скидку или измените цену",
        )]));
    }
    Ok(())
}

pub(super) fn estimate_range_error(m: &order::Model) -> Option<FieldError> {
    if let (Some(from), Some(to)) = (m.estimate_from, m.estimate_to)
        && from > to
    {
        Some(FieldError::new("estimate_to", "estimate_range"))
    } else {
        None
    }
}

fn trimmed(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_owned())
}

fn no_repair_patch(
    result: &super::WithoutRepair,
    previous_master: Option<i64>,
    paid: Money,
    payment: Option<Money>,
) -> Result<OrderPatch, CoreError> {
    let price = result.diagnostic_price;
    let mut errors = Vec::new();
    let reason = result.reason.trim();
    if reason.is_empty() {
        errors.push(FieldError::with_message(
            "reason",
            "required_for_issue",
            "Укажите причину или заключение для акта",
        ));
    }
    if result.outcome.needs_master(price) && result.master_user_id.is_none() {
        errors.push(FieldError::with_message(
            "master",
            "required_for_issue",
            "Выберите мастера",
        ));
    }
    if !money_in_range(price) {
        errors.push(FieldError::new("diagnostic_price", "out_of_range"));
    } else if payment.is_some_and(|p| p.kopecks() > price.kopecks().saturating_sub(paid.kopecks()))
    {
        errors.push(FieldError::with_message(
            "payment",
            "out_of_range",
            "Сумма превышает остаток за диагностику",
        ));
    }
    if !errors.is_empty() {
        return Err(CoreError::Validation(errors));
    }
    // Отдельная первая строка сохраняет единый признак для отчёта, включая старые заказы.
    Ok(OrderPatch {
        work_done: Some(format!("Без ремонта\n{}. {reason}", result.outcome.label())),
        // У старого заказа может быть имя без ссылки на пользователя. Не снимем его
        // неявно, если при бесплатном отказе мастер так и остался не выбран.
        master_user_id: (result.master_user_id != previous_master).then_some(result.master_user_id),
        final_price: Some(Some(price)),
        discount_rule: Some(PriceAdjustment::Amount(Money::ZERO)),
        urgency_rule: Some(PriceAdjustment::Amount(Money::ZERO)),
        warranty: Some("Без гарантии".into()),
        ..Default::default()
    })
}

/// При отмене «Вернуть в работу» восстанавливаем исключение для бесплатного отказа.
/// Доверяем только предыдущей выдаче из журнала, если единственная последующая
/// правка заказа — возврат в работу. Произвольный текст работ такого права не даёт.
async fn restores_decline(
    tx: &DatabaseTransaction,
    current: &order::Model,
    target: i64,
) -> Result<bool, CoreError> {
    let rows = audit_log::Entity::find()
        .filter(audit_log::Column::OrderId.eq(current.id))
        .filter(audit_log::Column::Action.eq("order.status_changed"))
        .order_by_desc(audit_log::Column::Id)
        .limit(2)
        .all(tx)
        .await?;
    let mut moves = rows
        .into_iter()
        .map(crate::AuditEntry::from)
        .map(|entry| entry.details);
    let (Some(Some(back)), Some(Some(issue))) = (moves.next(), moves.next()) else {
        return Ok(false);
    };
    Ok(back["from"] == target
        && back["to"] == current.status_id
        && issue["to"] == target
        && issue["without_repair"] == NoRepairOutcome::Declined.as_str()
        && issue["issued_version"]
            .as_i64()
            .and_then(|v| v.checked_add(1))
            == Some(current.version))
}

/// Точка в записи о перемещении: имя в кавычках (архивная — тоже), без точки — «без точки».
async fn point_label(tx: &DatabaseTransaction, id: Option<i64>) -> Result<String, CoreError> {
    let Some(id) = id else {
        return Ok("без точки".to_owned());
    };
    Ok(service_point::Entity::find_by_id(id)
        .one(tx)
        .await?
        .map_or_else(|| format!("№ {id}"), |p| format!("«{}»", p.name)))
}

impl Core {
    /// Сигнал после фиксации изменений полей списка, в том числе оплаты, списания,
    /// возврата детали или смены кода ячейки. Данные выдаёт обычный запрос списка.
    pub fn subscribe_order_updates(&self, _actor: &Actor) -> tokio::sync::watch::Receiver<()> {
        self.order_updates.subscribe()
    }

    /// Частичная правка заказа с оптимистической блокировкой и точным журналом различий.
    pub async fn update_order(
        &self,
        actor: &Actor,
        id: i64,
        expected_version: i64,
        patch: OrderPatch,
    ) -> Result<Order, CoreError> {
        actor.require(Permission::OrdersEdit)?;
        // Отказ без права на даты — до блокировки записи.
        require_dates_permission(actor, &patch)?;
        let tx = self.begin_write().await?;
        let storage_change = patch.storage_cell.is_some();
        let (updated, changed) = self
            .update_order_in(&tx, actor, id, expected_version, patch, None)
            .await?;
        let updated = with_handoffs(&tx, updated).await?;
        tx.commit().await?;
        if changed
            && storage_change
            && updated
                .settlement
                .as_ref()
                .is_some_and(|s| s.kind == SettlementKind::Buyout)
        {
            self.stock_changes.send_replace(());
        }
        if changed {
            self.order_updates.send_replace(());
        }
        Ok(updated)
    }

    /// Правка заказа внутри открытой транзакции записи: всё, что делает `update_order`, кроме
    /// проверки права `orders_edit` и фиксации (замена текста гарантии и запчасти клиента идёт через
    /// неё же, с пометкой `via`). Возвращает заказ и признак, что запись изменилась.
    pub(crate) async fn update_order_in(
        &self,
        tx: &DatabaseTransaction,
        actor: &Actor,
        id: i64,
        expected_version: i64,
        patch: OrderPatch,
        via: Option<EditVia>,
    ) -> Result<(Order, bool), CoreError> {
        require_dates_permission(actor, &patch)?;
        let current = load(tx, id).await?;
        if current.deleted_at.is_some() {
            return Err(deleted_error());
        }

        let mut m = current.clone();
        let mut d = Diff::default();
        apply!(d, m, client_id, "клиент", patch.client_id);
        // Точка: перемещение пишется своей записью `order.moved`, среди меток «Изменено» его нет.
        let moved = match patch.service_point_id {
            Some(new) if new != m.service_point_id => {
                Some((std::mem::replace(&mut m.service_point_id, new), new))
            }
            _ => None,
        };
        apply!(d, m, pickup_point_id, "точка выдачи", patch.pickup_point_id);
        if let Some(at) = patch.storage_cell {
            actor.require(Permission::StockView)?;
            let previous = super::types::storage_cell(&m);
            if previous != at {
                d.note(
                    "storage_cell",
                    "место устройства",
                    json!(previous),
                    json!(at),
                );
                m.storage_rack_id = at.map(|x| x.rack_id);
                m.storage_shelf = at.map(|x| x.shelf);
                m.storage_cell = at.map(|x| x.cell);
            }
        }
        let dates = dates::Dates::prepare(tx, &current, &patch).await?;
        apply!(
            d,
            m,
            partner_order_number,
            "номер заказа партнёра",
            patch.partner_order_number.map(super::partner_order_number)
        );
        apply!(d, m, received_at, "дата приёма", Some(dates.received_at));
        apply!(d, m, issued_at, "дата выдачи", Some(dates.issued_at));
        if let Some(t) = dates.correction() {
            d.note(
                "status_date",
                "дата смены статуса",
                json!(t.before),
                json!(t.at),
            );
        }
        apply!(
            d,
            m,
            device_type,
            "тип устройства",
            trimmed(patch.device_type)
        );
        apply!(d, m, brand, "бренд", trimmed(patch.brand));
        apply!(d, m, model, "модель", trimmed(patch.model));
        apply!(d, m, serial, "серийный номер", trimmed(patch.serial));
        apply!(d, m, color, "цвет", trimmed(patch.color));
        if patch.client_part_info.is_some() && patch.client_part.is_some() {
            return Err(CoreError::Validation(vec![FieldError::new(
                "client_part_info",
                "invalid",
            )]));
        }
        let part = patch
            .client_part_info
            .map(|info| {
                let pending = info.as_ref().is_some_and(|p| p.pending);
                (info.map(|p| p.name), pending)
            })
            .or_else(|| {
                patch.client_part.map(|name| {
                    // Справочник меняет лишь название. Прежняя форма отмечает получение.
                    let pending =
                        via == Some(EditVia::Dictionary) && name.is_some() && m.client_part_pending;
                    (name, pending)
                })
            });
        if let Some((name, pending)) = part {
            apply!(d, m, client_part, "запчасть клиента", Some(trimmed(name)));
            apply!(d, m, client_part_pending, "запчасть клиента", Some(pending));
        }
        // Пароль устройства: сравниваем настоящие значения, в журнал пишем маску.
        if let Some(new) = trimmed(patch.device_password)
            && new != m.device_password
        {
            d.note(
                "device_password",
                "пароль устройства",
                json!(MASK),
                json!(MASK),
            );
            m.device_password = new;
        }
        // Графический ключ — так же: в журнале маска.
        if let Some(new) = trimmed(patch.device_pattern)
            && new != m.device_pattern
        {
            d.note(
                "device_pattern",
                "графический ключ",
                json!(MASK),
                json!(MASK),
            );
            m.device_pattern = new;
        }
        apply!(
            d,
            m,
            completeness,
            "комплектность",
            trimmed(patch.completeness)
        );
        apply!(
            d,
            m,
            device_condition,
            "состояние",
            trimmed(patch.device_condition)
        );
        apply!(
            d,
            m,
            malfunction,
            "неисправность",
            trimmed(patch.malfunction)
        );
        apply!(
            d,
            m,
            work_done,
            "выполненные работы",
            trimmed(patch.work_done)
        );
        apply!(
            d,
            m,
            internal_comment,
            "комментарий",
            trimmed(patch.internal_comment)
        );
        // Мастер: номер пользователя и его имя (снимок) меняются вместе. Тот же номер — правки нет,
        // даже если пользователя с тех пор переименовали или отключили. Имя без номера (не
        // перенесённое старое) снимается и `null`.
        let mut master_invalid = false;
        if let Some(new_id) = patch.master_user_id
            && (new_id != m.master_user_id || (new_id.is_none() && !m.master.is_empty()))
        {
            let name = match new_id {
                Some(id) => match available_master(tx, id).await? {
                    Some(name) => name,
                    None => {
                        master_invalid = true;
                        String::new()
                    }
                },
                None => String::new(),
            };
            d.note("master", "мастер", json!(m.master), json!(name));
            if new_id != m.master_user_id {
                d.note(
                    "master_user_id",
                    "мастер",
                    json!(m.master_user_id),
                    json!(new_id),
                );
            }
            m.master = name;
            m.master_user_id = new_id;
        }
        apply!(
            d,
            m,
            estimate_from,
            "ориентировочная стоимость",
            patch.estimate_from.map(|v| v.map(|x| x.kopecks()))
        );
        apply!(
            d,
            m,
            estimate_to,
            "ориентировочная стоимость",
            patch.estimate_to.map(|v| v.map(|x| x.kopecks()))
        );
        apply!(
            d,
            m,
            final_price,
            "итоговая стоимость",
            patch.final_price.map(|v| v.map(|x| x.kopecks()))
        );
        apply!(
            d,
            m,
            extra_costs,
            "затраты",
            patch.extra_costs.map(|v| v.kopecks())
        );
        apply_price_rules(
            &mut m,
            &mut d,
            patch.discount,
            patch.discount_rule,
            patch.urgency_rule,
        )?;
        // Текст гарантии и срок, выведенный из него, меняются вместе; в журнале одно поле.
        if let Some(new) = trimmed(patch.warranty)
            && new != m.warranty_text
        {
            d.note("warranty", "гарантия", json!(m.warranty_text), json!(new));
            (m.warranty_text, m.warranty_days, m.warranty_months) = warranty_columns(&new);
        }
        apply!(d, m, need_call, "нужно позвонить", patch.need_call);
        apply!(d, m, need_parts, "требует заказа", patch.need_parts);

        let now = self.now();
        for (field, label, column, change) in [
            (
                "checklist",
                "чек-лист при приёме",
                &mut m.checklist,
                patch.checklist,
            ),
            (
                "outgoing_checklist",
                "чек-лист при выдаче",
                &mut m.outgoing_checklist,
                patch.outgoing_checklist,
            ),
        ] {
            let Some(new) = change else {
                continue;
            };
            let old = crate::checklists::previous(column.as_deref())?;
            match (&old, &new) {
                (None, None) => continue,
                (Some(before), Some(after)) if before.unchanged(after) => continue,
                _ => {}
            }
            if let Some(c) = &new {
                c.check(self, tx, field, crate::checklists::PhotoOwner::Order(id))
                    .await?;
            }
            d.note(field, label, json!(old), json!(new));
            *column = new.as_ref().map(|c| c.snapshot(actor, now)).transpose()?;
        }

        if d.changes.is_empty() && moved.is_none() {
            return Ok((current.into(), false));
        }
        if current.version != expected_version {
            return Err(CoreError::Conflict {
                entity: ENTITY,
                id,
                current_version: current.version,
            });
        }

        // Если заказ уже успел взять другой мастер, сначала сообщаем о конфликте версий.
        if m.master_user_id != current.master_user_id || m.master != current.master {
            require_master_assignment(actor, Some(&current), m.master_user_id)?;
        }
        let mut errors: Vec<FieldError> = Vec::new();
        if master_invalid {
            errors.push(master_unavailable("master_user_id"));
        }
        if m.client_id != current.client_id && find_live(tx, m.client_id).await?.is_none() {
            errors.push(FieldError::new("client_id", "invalid"));
        }
        for (field, old, new) in [
            (
                "service_point_id",
                current.service_point_id,
                m.service_point_id,
            ),
            (
                "pickup_point_id",
                current.pickup_point_id,
                m.pickup_point_id,
            ),
        ] {
            if old != new
                && let Some(sp) = new
                && service_point::Entity::find_by_id(sp)
                    .one(tx)
                    .await?
                    .is_none_or(|p| p.archived)
            {
                errors.push(FieldError::new(field, "invalid"));
            }
        }
        if d.changes.contains_key("storage_cell")
            && let Some(at) = super::types::storage_cell(&m)
        {
            if status::Entity::find_by_id(m.status_id)
                .one(tx)
                .await?
                .is_some_and(|s| s.kind == StatusKind::Issued.as_str())
            {
                errors.push(FieldError::with_message(
                    "storage_cell",
                    "issued",
                    "Устройство уже выдано",
                ));
            } else if crate::stock::resolve_cell(tx, at).await?.is_none() {
                errors.push(FieldError::with_message(
                    "storage_cell",
                    "no_such_place",
                    "Ячейка больше не существует",
                ));
            }
        }
        // Значения вне диапазона проверяем только у полей, которые правка действительно меняет:
        // уже сохранённые старые значения не мешают посторонним правкам.
        for (field, value) in [
            ("estimate_from", m.estimate_from),
            ("estimate_to", m.estimate_to),
            ("extra_costs", Some(m.extra_costs)),
            ("discount", Some(m.discount)),
            ("final_price", m.final_price),
        ] {
            if d.changes.contains_key(field)
                && value.is_some_and(|v| !money_in_range(Money::from_kopecks(v)))
            {
                errors.push(FieldError::new(field, "out_of_range"));
            }
        }
        if let Some(error) = estimate_range_error(&m) {
            errors.push(error);
        }
        if d.changes.contains_key("device_pattern")
            && let Err(message) = validate_pattern(&m.device_pattern)
        {
            errors.push(FieldError::with_message(
                "device_pattern",
                "invalid",
                message,
            ));
        }
        if !errors.is_empty() {
            return Err(CoreError::Validation(errors));
        }

        let recalculated = m.client_id != current.client_id
            || m.final_price != current.final_price
            || m.urgency_fee != current.urgency_fee
            || m.discount != current.discount;
        if recalculated || m.master_user_id != current.master_user_id {
            settlement::guard_buyout(&current)?;
        }
        if recalculated
            || m.discount_bps != current.discount_bps
            || m.urgency_bps != current.urgency_bps
        {
            super::devices::warranty::guard_price(tx, &m).await?;
        }
        if recalculated && current.settlement_kind != "open" {
            let calc = OrderSettlement::read(&m);
            if calc.waiver > Money::ZERO
                && calc
                    .for_order(&m, Money::ZERO)?
                    .service_revenue
                    .is_none_or(|v| v < Money::ZERO)
            {
                return Err(settlement::invalid(
                    "Сначала пересмотрите уступку в условиях расчёта",
                ));
            }
            m.settlement_kind = SettlementKind::Review.as_str().to_owned();
            d.note(
                "settlement_kind",
                "расчёт требует сверки",
                json!(current.settlement_kind),
                json!(m.settlement_kind),
            );
        }

        dates.validate_and_save(tx, &current, &mut m, now).await?;
        m.search_text = order_search_text(&m);
        set_order_keys(&mut m);

        let res = order::Entity::update_many()
            .col_expr(
                order::Column::SettlementKind,
                Expr::value(m.settlement_kind.clone()),
            )
            .col_expr(order::Column::ClientId, Expr::value(m.client_id))
            .col_expr(
                order::Column::PartnerOrderNumber,
                Expr::value(m.partner_order_number.clone()),
            )
            .col_expr(
                order::Column::PartnerOrderNumberKey,
                Expr::value(m.partner_order_number_key.clone()),
            )
            .col_expr(
                order::Column::ServicePointId,
                Expr::value(m.service_point_id),
            )
            .col_expr(order::Column::PickupPointId, Expr::value(m.pickup_point_id))
            .col_expr(order::Column::StorageRackId, Expr::value(m.storage_rack_id))
            .col_expr(order::Column::StorageShelf, Expr::value(m.storage_shelf))
            .col_expr(order::Column::StorageCell, Expr::value(m.storage_cell))
            .col_expr(order::Column::ReceivedAt, Expr::value(m.received_at))
            .col_expr(order::Column::IssuedAt, Expr::value(m.issued_at))
            .col_expr(
                order::Column::StatusChangedAt,
                Expr::value(m.status_changed_at),
            )
            .col_expr(
                order::Column::DeviceType,
                Expr::value(m.device_type.clone()),
            )
            .col_expr(order::Column::Brand, Expr::value(m.brand.clone()))
            .col_expr(order::Column::Model, Expr::value(m.model.clone()))
            .col_expr(order::Column::Serial, Expr::value(m.serial.clone()))
            .col_expr(order::Column::Color, Expr::value(m.color.clone()))
            .col_expr(
                order::Column::ClientPart,
                Expr::value(m.client_part.clone()),
            )
            .col_expr(
                order::Column::ClientPartPending,
                Expr::value(m.client_part_pending),
            )
            .col_expr(
                order::Column::DevicePassword,
                Expr::value(m.device_password.clone()),
            )
            .col_expr(
                order::Column::DevicePattern,
                Expr::value(m.device_pattern.clone()),
            )
            .col_expr(
                order::Column::Completeness,
                Expr::value(m.completeness.clone()),
            )
            .col_expr(
                order::Column::DeviceCondition,
                Expr::value(m.device_condition.clone()),
            )
            .col_expr(
                order::Column::Malfunction,
                Expr::value(m.malfunction.clone()),
            )
            .col_expr(order::Column::WorkDone, Expr::value(m.work_done.clone()))
            .col_expr(
                order::Column::InternalComment,
                Expr::value(m.internal_comment.clone()),
            )
            .col_expr(order::Column::Master, Expr::value(m.master.clone()))
            .col_expr(order::Column::MasterUserId, Expr::value(m.master_user_id))
            .col_expr(order::Column::EstimateFrom, Expr::value(m.estimate_from))
            .col_expr(order::Column::EstimateTo, Expr::value(m.estimate_to))
            .col_expr(order::Column::FinalPrice, Expr::value(m.final_price))
            .col_expr(order::Column::ExtraCosts, Expr::value(m.extra_costs))
            .col_expr(order::Column::Discount, Expr::value(m.discount))
            .col_expr(order::Column::DiscountBps, Expr::value(m.discount_bps))
            .col_expr(order::Column::UrgencyFee, Expr::value(m.urgency_fee))
            .col_expr(order::Column::UrgencyBps, Expr::value(m.urgency_bps))
            .col_expr(
                order::Column::WarrantyText,
                Expr::value(m.warranty_text.clone()),
            )
            .col_expr(order::Column::WarrantyDays, Expr::value(m.warranty_days))
            .col_expr(
                order::Column::WarrantyMonths,
                Expr::value(m.warranty_months),
            )
            .col_expr(order::Column::NeedCall, Expr::value(m.need_call))
            .col_expr(order::Column::NeedParts, Expr::value(m.need_parts))
            .col_expr(order::Column::Checklist, Expr::value(m.checklist))
            .col_expr(
                order::Column::OutgoingChecklist,
                Expr::value(m.outgoing_checklist),
            )
            .col_expr(
                order::Column::SearchText,
                Expr::value(m.search_text.clone()),
            )
            .col_expr(
                order::Column::DeviceTypeKey,
                Expr::value(m.device_type_key.clone()),
            )
            .col_expr(order::Column::BrandKey, Expr::value(m.brand_key.clone()))
            .col_expr(order::Column::ModelKey, Expr::value(m.model_key.clone()))
            .col_expr(order::Column::MasterKey, Expr::value(m.master_key.clone()))
            .col_expr(order::Column::UpdatedAt, Expr::value(now))
            .col_expr(
                order::Column::Version,
                Expr::col(order::Column::Version).add(1),
            )
            .filter(order::Column::Id.eq(id))
            .filter(order::Column::Version.eq(expected_version))
            .filter(order::Column::DeletedAt.is_null())
            .exec(tx)
            .await?;
        check_affected(tx, res.rows_affected, id).await?;

        if m.master_user_id != current.master_user_id {
            crate::master_rates::clear_source(tx, id).await?;
        }
        if current.serial != m.serial
            || current.received_at != m.received_at
            || current.client_id != m.client_id
            || current.device_type != m.device_type
            || current.brand != m.brand
            || current.model != m.model
            || current.color != m.color
        {
            super::devices::touch(tx, id).await?;
        }
        if current.serial != m.serial {
            super::devices::remember_serial(tx, id, &m.serial).await?;
        }
        if !d.changes.is_empty() {
            let mut summary = format!("Изменено: {}", d.labels.join(", "));
            let mut details = json!({ "changes": d.changes });
            if let Some(t) = dates.correction() {
                summary.push_str(&format!(" ({})", t.summary));
                details["status_audit_id"] = json!(t.audit_id);
            }
            // Пометка «из справочника» — только в тексте записи, не среди полей правки.
            if let Some(via) = via {
                summary.push_str(via.suffix_ru());
            }
            write_audit(
                tx,
                now,
                actor,
                NewAuditEntry {
                    action: "order.updated",
                    order_id: Some(id),
                    client_id: Some(m.client_id),
                    stock_item_id: None,
                    summary,
                    details: Some(details),
                },
            )
            .await?;
        }
        if let Some((from, to)) = moved {
            let summary = format!(
                "Перемещён: {} → {}",
                point_label(tx, from).await?,
                point_label(tx, to).await?
            );
            write_audit(
                tx,
                now,
                actor,
                NewAuditEntry {
                    action: "order.moved",
                    order_id: Some(id),
                    client_id: Some(m.client_id),
                    stock_item_id: None,
                    summary,
                    details: Some(json!({ "from": from, "to": to })),
                },
            )
            .await?;
        }
        Ok((load(tx, id).await?.into(), true))
    }

    /// Смена статуса заказа.
    pub async fn change_status(
        &self,
        actor: &Actor,
        id: i64,
        expected_version: i64,
        status_id: i64,
    ) -> Result<Order, CoreError> {
        self.change_status_with(actor, id, expected_version, status_id, true)
            .await
    }

    /// Смена статуса; `stamp_issued_at = false` не ставит дату выдачи при переходе в вид «выдан»
    /// (массовое действие «не ставить дату»). Уже стоящая дата не меняется.
    pub async fn change_status_with(
        &self,
        actor: &Actor,
        id: i64,
        expected_version: i64,
        status_id: i64,
        stamp_issued_at: bool,
    ) -> Result<Order, CoreError> {
        self.set_status(
            actor,
            id,
            expected_version,
            status_id,
            stamp_issued_at,
            StatusIntent::Edit,
        )
        .await
    }

    /// Отменяет только собственную подтверждённую выдачу. Оплата сохраняется.
    pub async fn undo_issue(
        &self,
        actor: &Actor,
        id: i64,
        expected_version: i64,
        status_id: i64,
        issue_version: i64,
    ) -> Result<Order, CoreError> {
        self.set_status(
            actor,
            id,
            expected_version,
            status_id,
            false,
            StatusIntent::UndoIssue { issue_version },
        )
        .await
    }

    async fn set_status(
        &self,
        actor: &Actor,
        id: i64,
        expected_version: i64,
        status_id: i64,
        stamp_issued_at: bool,
        intent: StatusIntent,
    ) -> Result<Order, CoreError> {
        actor.require(Permission::OrdersEdit)?;
        let tx = self.begin_write().await?;
        let (updated, changed) = self
            .change_status_in(
                &tx,
                actor,
                id,
                expected_version,
                IssueRequest {
                    status_id: Some(status_id),
                    stamp_issued_at: Some(stamp_issued_at),
                    ..Default::default()
                },
                intent,
            )
            .await?;
        let updated = with_handoffs(&tx, updated.into()).await?;
        tx.commit().await?;
        if changed {
            self.order_updates.send_replace(());
        }
        Ok(updated)
    }

    /// Приём выданного заказа по гарантии: статус «Принят по гарантии» (дата выдачи остаётся)
    /// и запись журнала `order.warranty_case` — в одной транзакции.
    #[cfg(feature = "testing")]
    pub async fn accept_legacy_warranty_case(
        &self,
        actor: &Actor,
        id: i64,
        expected_version: i64,
        case: super::LegacyWarrantyCase,
    ) -> Result<Order, CoreError> {
        actor.require(Permission::OrdersEdit)?;
        let complaint = case.complaint.trim().to_owned();
        if complaint.is_empty() {
            return Err(CoreError::Validation(vec![FieldError::required(
                "complaint",
            )]));
        }
        let tx = self.begin_write().await?;
        let current = load(&tx, id).await?;
        if current.deleted_at.is_some() {
            return Err(deleted_error());
        }
        let current_kind = status::Entity::find_by_id(current.status_id)
            .one(&tx)
            .await?;
        if current_kind.is_none_or(|s| s.kind != StatusKind::Issued.as_str()) {
            return Err(CoreError::Validation(vec![FieldError::with_message(
                "status",
                "invalid",
                "Принять по гарантии можно только выданный заказ",
            )]));
        }
        let now = self.now();
        let at = case.at.unwrap_or(now).trunc_subsecs(0);
        if at > now {
            return Err(CoreError::Validation(vec![FieldError::with_message(
                "at",
                "invalid",
                "Дата обращения ещё не наступила: укажите сегодняшний или прошедший день",
            )]));
        }
        // Обращение выбирают днём: годится любой момент дня выдачи.
        if current
            .issued_at
            .is_some_and(|issued| at.date() < issued.date())
        {
            return Err(CoreError::Validation(vec![FieldError::with_message(
                "at",
                "invalid",
                "Дата обращения раньше выдачи заказа: укажите день выдачи или позже",
            )]));
        }
        let warranty = status::Entity::find()
            .filter(status::Column::WarrantyIntake.eq(true))
            .filter(status::Column::Archived.eq(false))
            .filter(status::Column::Kind.ne(StatusKind::Issued.as_str()))
            .one(&tx)
            .await?
            .ok_or_else(|| {
                CoreError::Validation(vec![FieldError::with_message(
                    "status",
                    "invalid",
                    "Проверьте статус приёма по гарантии в настройках. Он должен быть активным и не относиться к выданным заказам",
                )])
            })?;
        let (updated, changed) = self
            .change_status_in(
                &tx,
                actor,
                id,
                expected_version,
                IssueRequest {
                    status_id: Some(warranty.id),
                    ..Default::default()
                },
                StatusIntent::Warranty,
            )
            .await?;
        let audit_id = write_audit_id(
            &tx,
            now,
            actor,
            NewAuditEntry {
                action: "order.warranty_case",
                order_id: Some(id),
                client_id: Some(current.client_id),
                stock_item_id: None,
                summary: format!("Принят по гарантии: {complaint}"),
                details: Some(json!({ "complaint": complaint, "at": at })),
            },
        )
        .await?;
        record(&tx, audit_id, &updated, HandoffKind::Warranty, at).await?;
        let updated = with_handoffs(&tx, updated.into()).await?;
        tx.commit().await?;
        if changed {
            self.order_updates.send_replace(());
        }
        Ok(updated)
    }

    /// Выдача клиенту: переход в первый неархивный статус вида «выдан», без оплаты.
    pub async fn issue_order(
        &self,
        actor: &Actor,
        id: i64,
        expected_version: i64,
    ) -> Result<Order, CoreError> {
        self.issue_order_with(actor, id, expected_version, IssueRequest::default())
            .await
    }

    /// Выдача клиенту с оплатой: статус вида «выдан» (по умолчанию первый неархивный) и платёж
    /// «при выдаче» в одной транзакции.
    pub async fn issue_order_with(
        &self,
        actor: &Actor,
        id: i64,
        expected_version: i64,
        req: IssueRequest,
    ) -> Result<Order, CoreError> {
        self.issue_order_marked(actor, id, expected_version, req)
            .await
            .map(|(order, _)| order)
    }

    /// Как `issue_order_with`. Второй элемент равен `true`, если заказ уже был в выбранном
    /// статусе выдачи. Такой запрос не меняет заказ и не проводит оплату.
    pub async fn issue_order_marked(
        &self,
        actor: &Actor,
        id: i64,
        expected_version: i64,
        req: IssueRequest,
    ) -> Result<(Order, bool), CoreError> {
        actor.require(Permission::OrdersEdit)?;
        if req.payment.is_some()
            || req.buyout.is_some()
            || req
                .settlement
                .as_ref()
                .is_some_and(|s| s.kind == super::IssueDecision::Waived)
        {
            actor.require(Permission::Cash)?;
        }
        if req.payment.is_some_and(|p| !amount_in_range(p)) {
            return Err(CoreError::Validation(vec![FieldError::new(
                "payment",
                "out_of_range",
            )]));
        }
        let tx = self.begin_write().await?;
        if let Some(sid) = req.status_id {
            let ok = status::Entity::find_by_id(sid)
                .one(&tx)
                .await?
                .is_some_and(|s| !s.archived && s.kind == StatusKind::Issued.as_str());
            if !ok {
                return Err(CoreError::Validation(vec![FieldError::new(
                    "status_id",
                    "invalid",
                )]));
            }
        }
        let buying = req.buyout.is_some();
        let (updated, changed) = self
            .change_status_in(&tx, actor, id, expected_version, req, StatusIntent::Issue)
            .await?;
        let updated = with_handoffs(&tx, updated.into()).await?;
        tx.commit().await?;
        if changed && buying && updated.storage_cell.is_some() {
            self.stock_changes.send_replace(());
        }
        if changed {
            self.order_updates.send_replace(());
        }
        Ok((updated, !changed))
    }

    /// Мягкое удаление заказа.
    pub async fn delete_order(
        &self,
        actor: &Actor,
        id: i64,
        expected_version: i64,
    ) -> Result<(), CoreError> {
        self.delete_order_checked(actor, id, expected_version, None)
            .await
    }

    /// Старая версия клиента присылает только версию. Новая подтверждает также сумму
    /// и строки списания. Их изменение не повышает версию, сверяем под блокировкой записи.
    pub async fn delete_order_checked(
        &self,
        actor: &Actor,
        id: i64,
        expected_version: i64,
        confirmed: Option<(Money, Vec<i64>)>,
    ) -> Result<(), CoreError> {
        actor.require(Permission::OrdersDelete)?;
        let tx = self.begin_write().await?;
        let current = load(&tx, id).await?;
        if current.deleted_at.is_some() {
            return Err(deleted_error());
        }
        settlement::guard_buyout(&current)?;
        let conflict = || CoreError::Conflict {
            entity: ENTITY,
            id,
            current_version: current.version,
        };
        if current.version != expected_version {
            return Err(conflict());
        }
        if let Some((paid, mut parts)) = confirmed {
            let actual = order_part::Entity::find()
                .select_only()
                .column(order_part::Column::Id)
                .filter(order_part::Column::OrderId.eq(id))
                .order_by_asc(order_part::Column::Id)
                .into_tuple::<i64>()
                .all(&tx)
                .await?;
            parts.sort_unstable();
            if actual != parts || settlement::paid(&tx, id).await? != paid {
                return Err(conflict());
            }
        }
        let now = self.now();
        let res = order::Entity::update_many()
            .col_expr(order::Column::DeletedAt, Expr::value(Some(now)))
            .col_expr(order::Column::UpdatedAt, Expr::value(now))
            .col_expr(
                order::Column::Version,
                Expr::col(order::Column::Version).add(1),
            )
            .filter(order::Column::Id.eq(id))
            .filter(order::Column::Version.eq(expected_version))
            .filter(order::Column::DeletedAt.is_null())
            .exec(&tx)
            .await?;
        check_affected(&tx, res.rows_affected, id).await?;
        super::devices::touch(&tx, id).await?;
        write_audit(
            &tx,
            now,
            actor,
            NewAuditEntry {
                action: "order.deleted",
                order_id: Some(id),
                client_id: Some(current.client_id),
                stock_item_id: None,
                summary: format!("Заказ № {id} удалён"),
                details: None,
            },
        )
        .await?;
        tx.commit().await?;
        self.order_updates.send_replace(());
        Ok(())
    }

    /// `status_id = None` — первый неархивный статус вида «выдан». `payment` принимается при переходе
    /// в вид «выдан» как платёж «при выдаче»; переход между видом «выдан» и другим переводит
    /// этапы платежей заказа.
    async fn change_status_in(
        &self,
        tx: &DatabaseTransaction,
        actor: &Actor,
        id: i64,
        expected_version: i64,
        request: IssueRequest,
        intent: StatusIntent,
    ) -> Result<(order::Model, bool), CoreError> {
        let current = load(tx, id).await?;
        if current.deleted_at.is_some() {
            return Err(deleted_error());
        }
        let invalid = || CoreError::Validation(vec![FieldError::new("status_id", "invalid")]);
        let undo_id = match intent {
            StatusIntent::UndoIssue { issue_version } => {
                let target = request.status_id.ok_or_else(invalid)?;
                Some(issue_to_undo(tx, actor, &current, target, issue_version).await?)
            }
            _ => None,
        };
        let new_status = match request.status_id {
            Some(sid) => status::Entity::find_by_id(sid).one(tx).await?,
            None => {
                status::Entity::find()
                    .filter(status::Column::Kind.eq(StatusKind::Issued.as_str()))
                    .filter(status::Column::Archived.eq(false))
                    .order_by_asc(status::Column::SortOrder)
                    .order_by_asc(status::Column::Id)
                    .one(tx)
                    .await?
            }
        };
        let new_status = new_status.filter(|s| !s.archived).ok_or_else(invalid)?;
        if new_status.id == current.status_id {
            let changed_choice = request.settlement.as_ref().is_some_and(|s| {
                let decision = match s.kind {
                    super::IssueDecision::Waived => "waived",
                    super::IssueDecision::Collectible => "collectible",
                };
                decision != current.settlement_kind
                    || s.reason.as_deref().unwrap_or_default().trim() != current.settlement_reason
            });
            if changed_choice
                || request.buyout.as_ref().is_some_and(|b| {
                    current.settlement_buyout != b.amount.kopecks()
                        || current.settlement_reason != b.reason.trim()
                        || current.final_price != Some(b.diagnostic_price.kopecks())
                        || current.master_user_id != b.master_user_id
                })
            {
                return Err(settlement::invalid(
                    "Заказ уже закрыт с другими условиями. Откройте карточку и сверьте расчёт",
                ));
            }
            return Ok((current, false));
        }
        if current.version != expected_version {
            return Err(CoreError::Conflict {
                entity: ENTITY,
                id,
                current_version: current.version,
            });
        }
        settlement::guard_buyout(&current)?;
        let to_issued = new_status.kind == StatusKind::Issued.as_str();
        let old_status = status::Entity::find_by_id(current.status_id)
            .one(tx)
            .await?;
        let from_issued = old_status
            .as_ref()
            .is_some_and(|s| s.kind == StatusKind::Issued.as_str());
        // Отмена возврата восстанавливает ровно прежнюю выдачу. Проверяем журнал и версию до
        // проверки нового решения, чтобы не требовать повторной диагностики и оплаты.
        let restored = if to_issued
            && !from_issued
            && matches!(intent, StatusIntent::Edit)
            && request.stamp_issued_at == Some(false)
        {
            settlement::undo_return(tx, &current, new_status.id).await?
        } else {
            None
        };
        if to_issued && !from_issued {
            super::devices::warranty::guard_issue(tx, &current, &request, restored.is_some())
                .await?;
        }
        if new_status.warranty_intake
            && matches!(intent, StatusIntent::Edit)
            && (from_issued || !super::devices::warranty::has_case(tx, &current).await?)
        {
            return Err(CoreError::Validation(vec![FieldError::with_message(
                "status_id",
                "invalid",
                "Создайте отдельное обращение через «Принять по гарантии»",
            )]));
        }
        if from_issued
            && (request.payment.is_some()
                || request.without_repair.is_some()
                || request.buyout.is_some()
                || request.settlement.is_some())
        {
            return Err(CoreError::Validation(vec![FieldError::with_message(
                "status_id",
                "issued",
                "Чтобы изменить результат выдачи, сначала верните заказ в работу",
            )]));
        }
        let paid = settlement::paid(tx, id).await?;
        if request
            .expected_paid
            .is_some_and(|expected| paid != expected)
        {
            return Err(CoreError::Validation(vec![FieldError::new(
                "payment",
                "paid_changed",
            )]));
        }
        let mut transition_version = expected_version;
        let buyout = request.buyout.is_some();
        let patch = if let Some(b) = &request.buyout {
            if !to_issued || request.without_repair.is_some() || request.settlement.is_some() {
                return Err(settlement::invalid("Выберите только один результат выдачи"));
            }
            if !money_in_range(b.diagnostic_price)
                || (b.diagnostic_price > Money::ZERO && b.master_user_id.is_none())
            {
                return Err(settlement::invalid(
                    "Проверьте цену диагностики и выберите мастера для платной услуги",
                ));
            }
            Some(OrderPatch {
                final_price: Some(Some(b.diagnostic_price)),
                discount_rule: Some(PriceAdjustment::Amount(Money::ZERO)),
                urgency_rule: Some(PriceAdjustment::Amount(Money::ZERO)),
                master_user_id: (b.master_user_id != current.master_user_id)
                    .then_some(b.master_user_id),
                ..Default::default()
            })
        } else if let Some(result) = &request.without_repair {
            if !to_issued {
                return Err(invalid());
            }
            Some(no_repair_patch(
                result,
                current.master_user_id,
                paid,
                request.payment,
            )?)
        } else {
            None
        };
        // Смена мастера в update_order_in сбросит архивную ставку прежней выдачи.
        let snapshot = if buyout {
            Some(settlement::buyout_snapshot(tx, &current).await?)
        } else {
            None
        };
        if let Some(patch) = patch {
            let (saved, _) = self
                .update_order_in(tx, actor, id, expected_version, patch, None)
                .await?;
            transition_version = saved.version;
        }
        let restore_decline = to_issued
            && !from_issued
            && request.without_repair.is_none()
            && request.stamp_issued_at == Some(false)
            && request.payment.is_none()
            && current.master_user_id.is_none()
            && current.final_price == Some(0)
            && restores_decline(tx, &current, new_status.id).await?;
        if to_issued && request.without_repair.is_none() && !buyout {
            // «Обязательно при выдаче» задаёт весь набор: проверяется при каждом переходе в вид «Выдан».
            let required = crate::settings::load(tx).await?.issue_required;
            let empty = |req: IssueRequirement| match req {
                IssueRequirement::FinalPrice => current.final_price.is_none(),
                // Мастер — пользователь: текст без него («-» и имена из старой базы) не мастер.
                IssueRequirement::Master => current.master_user_id.is_none() && !restore_decline,
                IssueRequirement::WorkDone => current.work_done.trim().is_empty(),
                IssueRequirement::Warranty => current.warranty_text.trim().is_empty(),
            };
            let errors: Vec<FieldError> = [
                IssueRequirement::FinalPrice,
                IssueRequirement::Master,
                IssueRequirement::WorkDone,
                IssueRequirement::Warranty,
            ]
            .into_iter()
            .filter(|r| required.contains(r) && empty(*r))
            .map(|r| {
                FieldError::with_message(
                    r.as_str(),
                    "required_for_issue",
                    "Заполните перед выдачей",
                )
            })
            .collect();
            if !errors.is_empty() {
                return Err(CoreError::Validation(errors));
            }
        }
        let decision = if to_issued && !from_issued {
            if let Some(prior) = restored {
                Some(prior)
            } else {
                // Новая выдача берёт ставку нынешнего мастера даже при сохранённой
                // дате первой выдачи. Отмена возврата выше сохраняет прежний источник.
                crate::master_rates::clear_source(tx, id).await?;
                let priced = load(tx, id).await?;
                Some((settlement::issue_decision(&priced, paid, &request)?, 0))
            }
        } else if !to_issued && from_issued {
            Some((OrderSettlement::default(), 0))
        } else {
            None
        };
        let old_name = old_status
            .as_ref()
            .map_or_else(|| current.status_id.to_string(), |s| s.name.clone());

        let now = self.now();
        let issued_at: Option<NaiveDateTime> =
            if to_issued && request.stamp_issued_at.unwrap_or(true) {
                current.issued_at.or(Some(now))
            } else {
                current.issued_at
            };
        let mut transition = order::Entity::update_many();
        #[cfg(feature = "testing")]
        if matches!(intent, StatusIntent::Warranty) {
            for (column, snapshot) in [
                (order::Column::Checklist, current.checklist.as_deref()),
                (
                    order::Column::OutgoingChecklist,
                    current.outgoing_checklist.as_deref(),
                ),
            ] {
                if let Some(text) = snapshot
                    && let Some(previous) = crate::checklists::mark_previous_intake(text)?
                {
                    transition = transition.col_expr(column, Expr::value(previous));
                }
            }
        }
        if to_issued && !buyout && current.storage_rack_id.is_some() {
            transition = transition
                .col_expr(order::Column::StorageRackId, Expr::value(None::<i64>))
                .col_expr(order::Column::StorageShelf, Expr::value(None::<i32>))
                .col_expr(order::Column::StorageCell, Expr::value(None::<i32>));
        }
        let res = transition
            .col_expr(order::Column::StatusId, Expr::value(new_status.id))
            .col_expr(order::Column::IssuedAt, Expr::value(issued_at))
            .col_expr(order::Column::StatusChangedAt, Expr::value(Some(now)))
            .col_expr(order::Column::UpdatedAt, Expr::value(now))
            .col_expr(
                order::Column::Version,
                Expr::col(order::Column::Version).add(1),
            )
            .filter(order::Column::Id.eq(id))
            .filter(order::Column::Version.eq(transition_version))
            .filter(order::Column::DeletedAt.is_null())
            .exec(tx)
            .await?;
        check_affected(tx, res.rows_affected, id).await?;
        if from_issued != to_issued {
            super::devices::touch(tx, id).await?;
            restage_payments(tx, id).await?;
        }
        let title = if undo_id.is_some() {
            "Выдача отменена"
        } else {
            "Статус"
        };
        let mut summary = format!("{title}: «{old_name}» → «{}»", new_status.name);
        // Вид статуса можно поменять позднее. Границу гарантийного обращения определяет
        // факт выдачи в момент перехода.
        let mut details = json!({
            "from": current.status_id, "to": new_status.id,
            "from_kind": old_status.map(|s| s.kind), "to_kind": new_status.kind,
            "from_issued": from_issued, "to_issued": to_issued,
            "intent": match intent {
                StatusIntent::Edit => "edit",
                #[cfg(feature="testing")]
                StatusIntent::Warranty => "edit",
                StatusIntent::Issue => "issue",
                StatusIntent::UndoIssue { .. } => "undo_issue",
            },
        });
        if let Some(id) = undo_id {
            details["undo_issue_audit_id"] = json!(id);
        }
        if let Some(outcome) = request
            .without_repair
            .map(|r| r.outcome)
            .or_else(|| restore_decline.then_some(NoRepairOutcome::Declined))
        {
            summary.push_str(&format!("; без ремонта · {}", outcome.label()));
            details["without_repair"] = json!(outcome);
            details["issued_version"] = json!(transition_version + 1);
        }
        if to_issued
            && !buyout
            && let Some(previous) = super::types::storage_cell(&current)
        {
            details["released_cell"] = json!(previous);
        }
        if let Some((decision, _)) = &decision {
            details["settlement"] = json!(decision);
            if !to_issued {
                details["prior_settlement"] = json!(OrderSettlement::read(&current));
                details["prior_payment_id"] = json!(current.settlement_payment_id);
                details["returned_version"] = json!(transition_version + 1);
            }
            match decision.kind {
                SettlementKind::Buyout => summary.push_str(&format!(
                    " · выкуп сервисом, согласовано к выплате {}",
                    self.money_text(decision.buyout, MoneyText::Short)
                )),
                SettlementKind::Waived => summary.push_str(&format!(
                    " · уступка {}",
                    self.money_text(decision.waiver, MoneyText::Short)
                )),
                SettlementKind::Collectible => summary.push_str(" · остаток в долг"),
                _ => {}
            }
        }
        if let Some(amount) = request.payment.filter(|_| to_issued) {
            let row = insert_payment(
                tx,
                now,
                actor,
                id,
                PaymentRow {
                    payment_point_id: request.payment_point_id,
                    day: now.date(),
                    payment_method: request.payment_method,
                    payment_time: request.payment_time,
                    amount,
                    received_by: received_by_of(actor),
                    stage: PaymentStage::AtIssue,
                    legacy: false,
                    request_key: None,
                },
            )
            .await?;
            summary.push_str(&format!(
                "; принята оплата {}",
                self.money_text(amount, MoneyText::Short)
            ));
            details["payment"] = payment_details(&row);
        }
        let audit_id = write_audit_id(
            tx,
            now,
            actor,
            NewAuditEntry {
                action: "order.status_changed",
                order_id: Some(id),
                client_id: Some(current.client_id),
                stock_item_id: None,
                summary,
                details: Some(details),
            },
        )
        .await?;
        if current.issued_at.is_none() && issued_at.is_some() {
            dates::save(tx, id, audit_id, now, true).await?;
        }
        if let Some((mut decision, payment_id)) = decision {
            decision.decision_id = Some(audit_id);
            decision.save(tx, id, payment_id, snapshot).await?;
        }
        let updated = load(tx, id).await?;
        if matches!(intent, StatusIntent::Issue) && !from_issued && to_issued && !buyout {
            record(tx, audit_id, &updated, HandoffKind::Issue, now).await?;
        }
        if let Some(issue_id) = undo_id {
            cancel(tx, issue_id, audit_id).await?;
        }
        Ok((updated, true))
    }
}

/// Ноль затронутых строк: конфликт версий, если заказ есть, иначе «не найден».
async fn check_affected(conn: &impl ConnectionTrait, rows: u64, id: i64) -> Result<(), CoreError> {
    if rows > 0 {
        return Ok(());
    }
    let m = load(conn, id).await?;
    if m.deleted_at.is_some() {
        return Err(deleted_error());
    }
    Err(CoreError::Conflict {
        entity: ENTITY,
        id,
        current_version: m.version,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::sync::Arc;
    use std::time::Duration;

    use mw_domain::permission::{Permission, PermissionSet};

    use super::*;
    use crate::{Actor, FixedClock};

    /// Отказ без права на даты приходит сразу: блокировка записи для него не берётся.
    #[tokio::test]
    async fn dates_permission_is_checked_before_the_write_lock() {
        for (label, db) in mw_db::testing::all_backends().await {
            let clock = Arc::new(FixedClock::new(chrono::Utc::now()));
            let core = Core::open(db, clock, "UTC").await.unwrap();
            let mut set = PermissionSet::empty();
            set.insert(Permission::OrdersEdit);
            let editor = Actor::for_tests(None, "Тест", set);
            let held = core.begin_write().await.unwrap();
            let patch = OrderPatch {
                received_at: Some(core.now()),
                ..Default::default()
            };
            let result = tokio::time::timeout(
                Duration::from_secs(2),
                core.update_order(&editor, 1, 1, patch),
            )
            .await;
            held.rollback().await.ok();
            assert!(
                matches!(
                    result,
                    Ok(Err(CoreError::Forbidden(Permission::OrderDatesEdit)))
                ),
                "{label}: отказ ждал блокировку записи: {result:?}"
            );
        }
    }
}
