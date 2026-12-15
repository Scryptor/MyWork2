//! Фактические даты заказа. Исходные записи журнала задают порядок событий,
//! их время и идентификаторы для постраничного чтения остаются прежними.

use std::{borrow::Cow, collections::HashMap};

use chrono::{NaiveDate, NaiveDateTime, SubsecRound, Timelike};
use mw_db::entity::{audit_log, order, order_device, order_event_time as event, order_payment};
use mw_domain::validation::FieldError;
use sea_orm::sea_query::{Expr, OnConflict, Query};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect, Set,
};

use super::{OrderPatch, OrderWarrantyCase};
use crate::{AuditEntry, CoreError, export::dmy};

pub(super) async fn times(
    db: &impl ConnectionTrait,
    order_id: i64,
) -> Result<Vec<event::Model>, CoreError> {
    Ok(event::Entity::find()
        .filter(event::Column::OrderId.eq(order_id))
        .order_by_asc(event::Column::AuditId)
        .all(db)
        .await?)
}

pub(super) async fn save(
    tx: &DatabaseTransaction,
    order_id: i64,
    audit_id: i64,
    at: NaiveDateTime,
    linked_issue: bool,
) -> Result<(), CoreError> {
    event::Entity::insert(event::ActiveModel {
        audit_id: Set(audit_id),
        order_id: Set(order_id),
        at: Set(at),
        linked_issue: Set(linked_issue),
    })
    .on_conflict(
        OnConflict::column(event::Column::AuditId)
            .update_columns([event::Column::At, event::Column::LinkedIssue])
            .to_owned(),
    )
    .exec_without_returning(tx)
    .await?;
    Ok(())
}

pub(super) async fn unlink_issue(tx: &DatabaseTransaction, id: i64) -> Result<(), CoreError> {
    event::Entity::update_many()
        .col_expr(event::Column::LinkedIssue, Expr::value(false))
        .filter(event::Column::OrderId.eq(id))
        .filter(event::Column::LinkedIssue.eq(true))
        .exec(tx)
        .await?;
    Ok(())
}

/// До выкупа даты не было. Пока связь с этим переходом жива, его дата
/// отменяется вместе с ним. У прежних выкупов связи в таблице могло не быть.
pub(super) async fn issue_set_by_buyout(
    tx: &DatabaseTransaction,
    order: &order::Model,
) -> Result<bool, CoreError> {
    let Some(id) = order.settlement_decision_id else {
        return Ok(false);
    };
    if event::Entity::find_by_id(id)
        .filter(event::Column::OrderId.eq(order.id))
        .one(tx)
        .await?
        .is_some_and(|t| t.linked_issue)
    {
        return Ok(true);
    }

    // Без связи сохраняем дату, если после выкупа её вводили вручную
    // или журнал неполон. Совпадение времени не доказывает связь.
    let edits = audit_log::Entity::find()
        .filter(audit_log::Column::OrderId.eq(order.id))
        .filter(audit_log::Column::Id.gt(id))
        .filter(audit_log::Column::Action.eq("order.updated"))
        .all(tx)
        .await?;
    Ok(edits.into_iter().map(AuditEntry::from).all(|edit| {
        edit.details.is_some_and(|data| {
            data["changes"]
                .as_object()
                .is_some_and(|changes| !changes.contains_key("issued_at"))
        })
    }))
}

fn invalid(field: &str, message: impl Into<Cow<'static, str>>) -> CoreError {
    CoreError::Validation(vec![FieldError::with_message(field, "invalid", message)])
}

fn minute(t: NaiveDateTime) -> (NaiveDate, u32, u32) {
    (t.date(), t.hour(), t.minute())
}

// Календарь меняет день, но не округляет сохранённые секунды.
fn edit_time(old: NaiveDateTime, new: NaiveDateTime) -> NaiveDateTime {
    if (old.hour(), old.minute()) == (new.hour(), new.minute()) {
        new.date().and_time(old.time())
    } else {
        new.trunc_subsecs(0)
    }
}

pub(super) struct Transition {
    pub audit_id: i64,
    pub summary: String,
    pub before: NaiveDateTime,
    pub at: NaiveDateTime,
    linked_issue: bool,
    field: &'static str,
}

pub(super) struct Dates {
    pub received_at: NaiveDateTime,
    pub issued_at: Option<NaiveDateTime>,
    transitions: Vec<Transition>,
    first_warranty: Option<NaiveDate>,
}

impl Dates {
    pub(super) async fn prepare(
        tx: &DatabaseTransaction,
        current: &order::Model,
        patch: &OrderPatch,
    ) -> Result<Self, CoreError> {
        let mut dates = Self {
            received_at: patch.received_at.map_or(current.received_at, |new| {
                edit_time(current.received_at, new)
            }),
            issued_at: patch.issued_at.map_or(current.issued_at, |value| {
                value.map(|new| {
                    current
                        .issued_at
                        .map_or(new.trunc_subsecs(0), |old| edit_time(old, new))
                })
            }),
            transitions: Vec::new(),
            first_warranty: None,
        };
        if patch.status_date.is_none()
            && dates.received_at == current.received_at
            && dates.issued_at == current.issued_at
        {
            return Ok(dates);
        }

        let overrides: HashMap<_, _> = times(tx, current.id)
            .await?
            .into_iter()
            .map(|t| (t.audit_id, t))
            .collect();
        let rows = audit_log::Entity::find()
            .filter(audit_log::Column::OrderId.eq(current.id))
            .filter(audit_log::Column::Action.is_in([
                "order.status_changed",
                "legacy.status",
                "order.settlement_changed",
                "order.warranty_case",
            ]))
            .order_by_asc(audit_log::Column::Id)
            .all(tx)
            .await?;
        let mut requested = patch.status_date;
        for row in rows {
            if row.action == "order.warranty_case" {
                let day = OrderWarrantyCase::from(AuditEntry::from(row)).at.date();
                dates.first_warranty = Some(dates.first_warranty.map_or(day, |old| old.min(day)));
                continue;
            }
            // Отмена выкупа тоже возвращает заказ в работу. Она ограничивает соседей,
            // но запись расчёта недоступна для правки как обычный статус.
            let settlement = row.action == "order.settlement_changed";
            if settlement {
                let data = AuditEntry::from(row.clone()).details.unwrap_or_default();
                if data["before"]["kind"] != "buyout" || data["after"]["kind"] != "open" {
                    continue;
                }
            }
            let saved = overrides.get(&row.id);
            let before = saved.map_or(row.at, |t| t.at);
            let linked = saved.is_some_and(|t| t.linked_issue);
            // Идём по номерам записей. Если первую дату поставила повторная выдача,
            // её ограничивают только обращения после этого перехода.
            if linked {
                dates.first_warranty = None;
            }
            let mut transition = Transition {
                audit_id: row.id,
                summary: row.summary,
                before,
                at: before,
                linked_issue: linked && dates.issued_at.is_some(),
                field: "issued_at",
            };
            if !settlement && let Some(edit) = requested.take_if(|edit| edit.audit_id == row.id) {
                transition.at = edit_time(before, edit.at);
                transition.field = "status_date";
                if linked {
                    if patch.issued_at.is_some() && dates.issued_at != Some(transition.at) {
                        return Err(invalid(
                            "status_date",
                            "Укажите одно время для перехода и связанной с ним выдачи",
                        ));
                    }
                    dates.issued_at = Some(transition.at);
                }
            } else if linked && let Some(at) = dates.issued_at {
                transition.at = at;
            }
            dates.transitions.push(transition);
        }
        if requested.is_some() {
            return Err(invalid(
                "status_date",
                "Выберите смену статуса этого заказа",
            ));
        }
        Ok(dates)
    }

    pub(super) fn correction(&self) -> Option<&Transition> {
        self.transitions
            .iter()
            .find(|t| t.field == "status_date" && t.at != t.before)
    }

    pub(super) async fn validate_and_save(
        &self,
        tx: &DatabaseTransaction,
        current: &order::Model,
        order: &mut order::Model,
        now: NaiveDateTime,
    ) -> Result<(), CoreError> {
        let receipt_changed = self.received_at != current.received_at;
        let issue_changed = self.issued_at != current.issued_at;
        let issue_field = if self.correction().is_some_and(|t| t.linked_issue) {
            "status_date"
        } else {
            "issued_at"
        };

        if receipt_changed {
            check_future("received_at", self.received_at, now)?;
            if let Some(link) = order_device::Entity::find_by_id(current.id).one(tx).await?
                && let Some(source) = link.related_order_id
                && let Some(parent) = order::Entity::find_by_id(source).one(tx).await?
                && self.received_at.date() < parent.issued_at.unwrap_or(parent.received_at).date()
            {
                return Err(invalid(
                    "received_at",
                    format!("Дата обращения раньше выдачи заказа № {source}"),
                ));
            }
            let first_payment = order_payment::Entity::find()
                .select_only()
                .column(order_payment::Column::Day)
                .filter(order_payment::Column::OrderId.eq(current.id))
                .order_by_asc(order_payment::Column::Day)
                .into_tuple::<NaiveDate>()
                .one(tx)
                .await?;
            if let Some(day) = first_payment
                && self.received_at.date() > day
            {
                return Err(invalid(
                    "received_at",
                    format!(
                        "Дата приёма не может быть позже первого платежа от {}",
                        dmy(day)
                    ),
                ));
            }
        }
        if issue_changed || (receipt_changed && self.issued_at.is_none()) {
            let first = order::Entity::find()
                .select_only()
                .column(order::Column::ReceivedAt)
                .filter(
                    order::Column::Id.in_subquery(
                        Query::select()
                            .column(order_device::Column::OrderId)
                            .from(order_device::Entity)
                            .and_where(order_device::Column::RelatedOrderId.eq(current.id))
                            .to_owned(),
                    ),
                )
                .filter(order::Column::DeletedAt.is_null())
                .order_by_asc(order::Column::ReceivedAt)
                .into_tuple::<NaiveDateTime>()
                .one(tx)
                .await?;
            if let Some(day) = first
                && self.issued_at.unwrap_or(self.received_at).date() > day.date()
            {
                return Err(invalid(
                    if issue_changed {
                        issue_field
                    } else {
                        "received_at"
                    },
                    format!(
                        "Выдача не может быть позже повторного обращения от {}",
                        dmy(day.date())
                    ),
                ));
            }
        }
        let receipt = (self.received_at, receipt_changed.then_some("received_at"));
        if let Some(issued) = self.issued_at {
            if issue_changed {
                check_future(issue_field, issued, now)?;
                if let Some(day) = self.first_warranty
                    && issued.date() > day
                {
                    return Err(invalid(
                        issue_field,
                        format!(
                            "Дата выдачи не может быть позже первого обращения по гарантии от {}",
                            dmy(day)
                        ),
                    ));
                }
            }
            check_neighbors(receipt, (issued, issue_changed.then_some(issue_field)))?;
        }

        // Старые расхождения в других местах цепочки не мешают исправлению.
        let mut previous = receipt;
        for t in &self.transitions {
            let changed = t.at != t.before;
            if changed {
                check_future(t.field, t.at, now)?;
            }
            let next = (t.at, changed.then_some(t.field));
            check_neighbors(previous, next)?;
            previous = next;
        }

        if issue_changed && self.issued_at.is_none() {
            unlink_issue(tx, current.id).await?;
        }
        for t in self.transitions.iter().filter(|t| t.at != t.before) {
            save(tx, current.id, t.audit_id, t.at, t.linked_issue).await?;
        }
        if let Some(last) = self.transitions.last()
            && last.at != last.before
        {
            order.status_changed_at = Some(last.at);
        }
        Ok(())
    }
}

// Имя поля есть только у изменённой границы. Время соседнего события
// помогает исправить и тот переход, который остался на старой странице.
fn check_neighbors(
    (before, left): (NaiveDateTime, Option<&str>),
    (after, right): (NaiveDateTime, Option<&str>),
) -> Result<(), CoreError> {
    if minute(before) <= minute(after) {
        return Ok(());
    }
    if let Some(field) = right {
        return Err(invalid(
            field,
            format!(
                "Укажите время не раньше предыдущего события ({})",
                before.format("%d.%m.%Y %H:%M")
            ),
        ));
    }
    if let Some(field) = left {
        return Err(invalid(
            field,
            format!(
                "Укажите время не позже следующего события ({})",
                after.format("%d.%m.%Y %H:%M")
            ),
        ));
    }
    Ok(())
}

fn check_future(field: &str, at: NaiveDateTime, now: NaiveDateTime) -> Result<(), CoreError> {
    if minute(at) > minute(now) {
        return Err(invalid(
            field,
            "Укажите дату и время не позже текущего момента",
        ));
    }
    Ok(())
}
