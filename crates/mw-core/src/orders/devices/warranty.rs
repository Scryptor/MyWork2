//! Проверка гарантии проходит в самостоятельном заказе. Статус описывает этап работы,
//! решение определяет доступные способы расчёта.
use super::{DeviceSelection, state};
use crate::money_text::MoneyText;
use crate::orders::{handoffs::with_handoffs, settlement, update};
use crate::{
    Actor, ClientRef, Core, CoreError, IssueRequest, NewAuditEntry, NewOrder, NewWarrantyCase,
    Order, write_audit,
};
use chrono::NaiveDateTime;
use mw_db::entity::{order, order_device as link, service_point, status};
use mw_domain::{
    money::Money, permission::Permission, settlement::SettlementKind, status::StatusKind,
    validation::FieldError, warranty::WarrantyState,
};
use sea_orm::sea_query::{Expr, ExprTrait, Query};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct WarrantyDecision {
    pub state: WarrantyState,
    pub conclusion: String,
}

fn invalid(message: &'static str) -> CoreError {
    CoreError::Validation(vec![FieldError::with_message(
        "warranty_state",
        "invalid",
        message,
    )])
}

fn conflict(o: &order::Model) -> CoreError {
    CoreError::Conflict {
        entity: "заказ",
        id: o.id,
        current_version: o.version,
    }
}

pub(in crate::orders) fn check_replay(
    choice: Option<&DeviceSelection>,
    o: &Order,
) -> Result<(), CoreError> {
    let new_warranty = choice.filter(|s| s.warranty);
    let old_warranty = o.device.as_ref().filter(|d| d.warranty_state.is_some());
    if new_warranty.is_some() != old_warranty.is_some()
        || new_warranty.and_then(|s| s.related_order_id)
            != old_warranty.and_then(|d| d.related_order_id)
    {
        return Err(CoreError::Validation(vec![FieldError::new(
            "request_key",
            "duplicate",
        )]));
    }
    Ok(())
}

pub(in crate::orders) async fn intake_status(
    tx: &DatabaseTransaction,
    new: &NewOrder,
    at: NaiveDateTime,
) -> Result<i64, CoreError> {
    if new.malfunction.trim().is_empty() {
        return Err(CoreError::Validation(vec![FieldError::required(
            "malfunction",
        )]));
    }
    if new.prepayment != Money::ZERO {
        return Err(invalid("До решения по гарантии оплату принять нельзя"));
    }
    let s = new
        .device
        .as_ref()
        .ok_or_else(|| invalid("Выберите устройство"))?;
    let id = s
        .related_order_id
        .ok_or_else(|| invalid("Выберите заказ, по которому проверяется гарантия"))?;
    check_source(tx, s, id, at).await?;
    // Связь исходного заказа с выбранным устройством и версия самой карточки
    // проверяются в attach в этой же транзакции.
    let found = status::Entity::find()
        .filter(status::Column::WarrantyIntake.eq(true))
        .filter(status::Column::Archived.eq(false))
        .filter(status::Column::Kind.ne(StatusKind::Issued.as_str()))
        .one(tx)
        .await?;
    found.map(|s| s.id).ok_or_else(|| {
        invalid("В настройках нужен активный статус гарантийного приёма из числа открытых статусов")
    })
}

pub(in crate::orders) async fn check_source(
    tx: &DatabaseTransaction,
    s: &DeviceSelection,
    id: i64,
    at: NaiveDateTime,
) -> Result<(), CoreError> {
    let current = update::load(tx, id).await?;
    if current.deleted_at.is_some() {
        return Err(update::deleted_error());
    }
    if (s.warranty || s.related_version.is_some()) && s.related_version != Some(current.version) {
        return Err(conflict(&current));
    }
    if current.settlement_kind == SettlementKind::Buyout.as_str()
        || status::Entity::find_by_id(current.status_id)
            .one(tx)
            .await?
            .is_none_or(|s| s.kind != StatusKind::Issued.as_str())
    {
        return Err(super::invalid(
            "Основанием может быть только выданный ремонт",
        ));
    }
    if at.date() < current.issued_at.unwrap_or(current.received_at).date() {
        return Err(CoreError::Validation(vec![FieldError::with_message(
            "received_at",
            "invalid",
            "Дата обращения раньше выдачи исходного заказа",
        )]));
    }
    Ok(())
}

async fn read_state(
    db: &impl ConnectionTrait,
    id: i64,
) -> Result<Option<WarrantyState>, CoreError> {
    match link::Entity::find_by_id(id).one(db).await? {
        Some(row) => state(&row.warranty_state),
        None => Ok(None),
    }
}

/// Для уже начатых до обновления обращений доступен прежний рабочий статус.
pub(in crate::orders) async fn has_case(
    tx: &DatabaseTransaction,
    current: &order::Model,
) -> Result<bool, CoreError> {
    use mw_db::entity::audit_log;
    if read_state(tx, current.id).await?.is_some() {
        return Ok(true);
    }
    let Some(last) = audit_log::Entity::find()
        .filter(audit_log::Column::OrderId.eq(current.id))
        .filter(audit_log::Column::Action.eq("order.warranty_case"))
        .order_by_desc(audit_log::Column::Id)
        .one(tx)
        .await?
    else {
        return Ok(false);
    };
    crate::orders::history::active_legacy(tx, current, last.id).await
}

pub(in crate::orders) async fn guard_payment(
    tx: &DatabaseTransaction,
    id: i64,
) -> Result<(), CoreError> {
    match read_state(tx, id).await? {
        Some(WarrantyState::Pending) => Err(invalid("Сначала укажите результат проверки гарантии")),
        Some(WarrantyState::Covered) => Err(invalid(
            "По подтверждённой бесплатной гарантии оплата не предусмотрена",
        )),
        _ => Ok(()),
    }
}

fn free(m: &order::Model) -> bool {
    m.final_price.unwrap_or(0) == 0
        && m.urgency_fee == 0
        && m.discount == 0
        && m.urgency_bps.unwrap_or(0) == 0
        && m.discount_bps.unwrap_or(0) == 0
}

/// После скидки клиенту должна остаться согласованная цена допработ.
/// Решение об уступке при расчёте проверяется отдельно.
fn positive_extras(m: &order::Model) -> Result<bool, CoreError> {
    Ok(settlement::OrderSettlement::default()
        .for_order(m, Money::ZERO)?
        .service_revenue
        .is_some_and(|sum| sum > Money::ZERO))
}

pub(in crate::orders) async fn guard_price(
    tx: &DatabaseTransaction,
    m: &order::Model,
) -> Result<(), CoreError> {
    let state = read_state(tx, m.id).await?;
    if state == Some(WarrantyState::Extras)
        && m.settlement_kind != SettlementKind::Open.as_str()
        && !positive_extras(m)?
    {
        return Err(invalid(
            "Укажите стоимость согласованных дополнительных работ",
        ));
    }
    if (!free(m) || m.final_price.is_none()) && state == Some(WarrantyState::Covered) {
        return Err(invalid(
            "По гарантии цена равна нулю. Для платных услуг измените решение",
        ));
    }
    Ok(())
}

pub(in crate::orders) async fn guard_issue(
    tx: &DatabaseTransaction,
    current: &order::Model,
    request: &IssueRequest,
    restoring: bool,
) -> Result<(), CoreError> {
    use WarrantyState::*;
    let Some(state) = read_state(tx, current.id).await? else {
        return Ok(());
    };
    if request.buyout.is_some() {
        return Err(invalid(
            "Проверку гарантии нельзя закрыть выкупом устройства",
        ));
    }
    match state {
        Pending => Err(invalid(
            "Укажите результат проверки гарантии и заключение мастера",
        )),
        Covered
            if !free(current)
                || request.payment.is_some()
                || request
                    .without_repair
                    .as_ref()
                    .is_some_and(|r| r.diagnostic_price != Money::ZERO) =>
        {
            Err(invalid("Бесплатная гарантия не предусматривает доплаты"))
        }
        Extras if request.without_repair.is_some() || !positive_extras(current)? => Err(invalid(
            "Укажите стоимость согласованных дополнительных работ",
        )),
        NoFault if request.without_repair.is_none() && !restoring => Err(invalid(
            "Если неисправность не обнаружена, выберите «Выдать без ремонта»",
        )),
        _ => Ok(()),
    }
}

pub(in crate::orders) async fn guard_reclassify(
    tx: &DatabaseTransaction,
    id: i64,
) -> Result<(), CoreError> {
    if order::Entity::find()
        .filter(order::Column::StatusId.eq(id))
        .filter(order::Column::DeletedAt.is_null())
        .filter(
            order::Column::Id.in_subquery(
                Query::select()
                    .column(link::Column::OrderId)
                    .from(link::Entity)
                    .and_where(link::Column::WarrantyState.ne(""))
                    .to_owned(),
            ),
        )
        .one(tx)
        .await?
        .is_some()
    {
        return Err(invalid(
            "В этом статусе есть гарантийные обращения. Измените их статус в самих заказах",
        ));
    }
    Ok(())
}

impl Core {
    /// Быстрый приём подставляет только клиента, реквизиты устройства и действующую точку.
    /// При записи приём ещё раз сверит обе версии и основание под блокировкой.
    pub async fn accept_warranty_case(
        &self,
        actor: &Actor,
        id: i64,
        expected_version: i64,
        case: NewWarrantyCase,
    ) -> Result<Order, CoreError> {
        actor.require(Permission::OrdersCreate)?;
        actor.require(Permission::OrdersEdit)?;
        if case.complaint.trim().is_empty() {
            return Err(CoreError::Validation(vec![FieldError::required(
                "complaint",
            )]));
        }
        let source = self.get_order_model(actor, id).await?;
        let point = match source.service_point_id {
            Some(id) => service_point::Entity::find_by_id(id)
                .one(&self.db)
                .await?
                .filter(|p| !p.archived)
                .map(|p| p.id),
            None => None,
        };
        // После замены платы или корпуса старый заказ остаётся основанием проверки,
        // но в новом акте нужны идентификаторы из последнего приёма устройства.
        use order::Column as O;
        let (device_type, brand, model, color, serial, serial_kind) =
            super::members(&case.device_id)
                .select_only()
                .columns([
                    O::DeviceType,
                    O::Brand,
                    O::Model,
                    O::Color,
                    O::Serial,
                    O::SerialKind,
                ])
                .order_by_desc(O::ReceivedAt)
                .order_by_desc(O::Id)
                .into_tuple::<(String, String, String, String, String, Option<String>)>()
                .one(&self.db)
                .await?
                .unwrap_or((
                    source.device_type,
                    source.brand,
                    source.model,
                    source.color,
                    source.serial,
                    source.serial_kind,
                ));
        self.create_order(
            actor,
            NewOrder {
                client: ClientRef::Existing(source.client_id),
                service_point_id: point,
                device_type,
                brand,
                model,
                color,
                serial,
                serial_kind: crate::orders::types::serial_kind(serial_kind.as_deref()),
                malfunction: case.complaint,
                received_at: case.at,
                request_key: Some(case.request_key),
                device: Some(DeviceSelection {
                    device_id: case.device_id,
                    device_version: case.device_version,
                    confirm_open: case.confirm_open,
                    related_order_id: Some(id),
                    related_version: Some(expected_version),
                    warranty: true,
                }),
                ..Default::default()
            },
        )
        .await
    }

    pub async fn decide_warranty(
        &self,
        actor: &Actor,
        id: i64,
        expected_version: i64,
        decision: WarrantyDecision,
    ) -> Result<Order, CoreError> {
        actor.require(Permission::OrdersEdit)?;
        let text = decision.conclusion.trim();
        if decision.state == WarrantyState::Pending || text.is_empty() {
            return Err(invalid("Выберите результат и запишите заключение мастера"));
        }
        let tx = self.begin_write().await?;
        let current = update::load(&tx, id).await?;
        if current.deleted_at.is_some() {
            return Err(update::deleted_error());
        }
        let row = link::Entity::find_by_id(id)
            .one(&tx)
            .await?
            .filter(|r| !r.warranty_state.is_empty() && r.related_order_id.is_some())
            .ok_or_else(|| invalid("В этом заказе нет обращения по гарантии"))?;
        if row.warranty_state == decision.state.as_str() && row.conclusion == text {
            let result = with_handoffs(&tx, current.into()).await?;
            tx.rollback().await?;
            return Ok(result);
        }
        if current.version != expected_version {
            return Err(conflict(&current));
        }
        if status::Entity::find_by_id(current.status_id)
            .one(&tx)
            .await?
            .is_some_and(|s| s.kind == StatusKind::Issued.as_str())
        {
            return Err(invalid(
                "Заказ уже выдан. Для изменения решения верните его в работу",
            ));
        }
        let now = self.now();
        let mut change = order::Entity::update_many();
        let price = if decision.state == WarrantyState::Covered {
            if settlement::paid(&tx, id).await? != Money::ZERO || !free(&current) {
                return Err(invalid(
                    "В заказе есть стоимость, скидка, доплата или платёж. Сверьте расчёт до подтверждения бесплатной гарантии",
                ));
            }
            Some(Money::ZERO.kopecks())
        } else if row.warranty_state == WarrantyState::Covered.as_str()
            && current.final_price == Some(0)
        {
            None
        } else {
            current.final_price
        };
        let mut details = json!({
            "from": row.warranty_state,
            "to": decision.state,
            "conclusion": text,
            "related_order_id": row.related_order_id,
        });
        let mut summary = decision.state.label().to_owned();
        if price != current.final_price {
            change = change.col_expr(order::Column::FinalPrice, Expr::value(price));
            details["changes"] = json!({"final_price": [current.final_price, price]});
            if price.is_some() {
                summary.push_str(&format!(
                    ". Базовая цена: {}",
                    self.money_text(Money::ZERO, MoneyText::Short)
                ));
            } else {
                summary.push_str(". Базовая цена снята");
            }
        }
        change
            .col_expr(
                order::Column::Version,
                Expr::col(order::Column::Version).add(1),
            )
            .col_expr(order::Column::UpdatedAt, Expr::value(now))
            .filter(order::Column::Id.eq(id))
            .exec(&tx)
            .await?;
        link::Entity::update_many()
            .col_expr(
                link::Column::WarrantyState,
                Expr::value(decision.state.as_str()),
            )
            .col_expr(link::Column::Conclusion, Expr::value(text))
            .filter(link::Column::OrderId.eq(id))
            .exec(&tx)
            .await?;
        write_audit(
            &tx,
            now,
            actor,
            NewAuditEntry {
                action: "order.warranty_decision",
                order_id: Some(id),
                client_id: Some(current.client_id),
                stock_item_id: None,
                summary: format!("{summary}. {text}"),
                details: Some(details),
            },
        )
        .await?;
        let result = with_handoffs(&tx, update::load(&tx, id).await?.into()).await?;
        tx.commit().await?;
        self.order_updates.send_replace(());
        Ok(result)
    }
}
