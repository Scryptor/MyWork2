use super::{CashCommand, CashOperation, add, invalid, neg, read};
use crate::money_text::MoneyText;
use crate::{Actor, Core, CoreError, NewAuditEntry, write_audit};
use chrono::{NaiveDate, NaiveDateTime};
use mw_db::entity::{cash_entry as entry, dictionary_item, service_point, stock_operation};
use mw_domain::{
    cash::CashKind,
    dictionary::DictionaryKind,
    money::Money,
    payment::{MAX_PAYMENT, amount_in_range},
    permission::Permission,
};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseTransaction, EntityTrait, NotSet, QueryFilter,
};
use serde_json::json;
use sha2::{Digest, Sha256};

pub(super) fn blank(
    actor: &Actor,
    now: NaiveDateTime,
    kind: CashKind,
    point_id: i64,
) -> entry::Model {
    entry::Model {
        id: 0,
        kind: kind.as_str().into(),
        day: now.date(),
        payment_time: Some(now.time()),
        point_id,
        target_point_id: None,
        method: None,
        amount: 0,
        category: String::new(),
        contact: String::new(),
        note: String::new(),
        employee: actor.name().into(),
        user_id: actor.user_id(),
        received_by: String::new(),
        created_at: now,
        order_id: None,
        warranty_order_id: None,
        payment_id: None,
        related_id: None,
        estimated: false,
        expected: None,
        counted: None,
        request_key: None,
        request_data: None,
    }
}

pub(super) async fn insert(tx: &DatabaseTransaction, row: entry::Model) -> Result<i64, CoreError> {
    let mut model = entry::ActiveModel::from(row).reset_all();
    model.id = NotSet;
    Ok(entry::Entity::insert(model).exec(tx).await?.last_insert_id)
}

pub(super) async fn point(
    tx: &DatabaseTransaction,
    id: i64,
    field: &'static str,
) -> Result<(), CoreError> {
    if id != 0
        && service_point::Entity::find_by_id(id)
            .one(tx)
            .await?
            .is_none_or(|p| p.archived)
    {
        let message = if field == "target_point_id" {
            "Выберите действующую точку назначения"
        } else {
            "Выберите действующую точку"
        };
        return Err(invalid(field, message));
    }
    Ok(())
}

pub(crate) fn text(value: &str, field: &'static str, required: bool) -> Result<String, CoreError> {
    let value = value.trim();
    if required && value.is_empty() {
        return Err(invalid(field, "Заполните поле"));
    }
    if value.chars().count() > 500 || value.contains('\0') {
        return Err(invalid(field, "Допускается до 500 знаков"));
    }
    Ok(value.into())
}

pub(crate) fn check_amount(amount: Money) -> Result<(), CoreError> {
    if !amount_in_range(amount) {
        return Err(invalid(
            "amount",
            "Введите положительную сумму до 999 999 999,99",
        ));
    }
    Ok(())
}

fn set_day(row: &mut entry::Model, day: NaiveDate) -> Result<(), CoreError> {
    use chrono::Datelike;
    if day > row.created_at.date() || day.year() < 1 {
        return Err(invalid("day", "Дата операции не может быть в будущем"));
    }
    row.day = day;
    if day != row.created_at.date() {
        row.payment_time = None;
    }
    Ok(())
}

pub(super) async fn original(tx: &DatabaseTransaction, id: i64) -> Result<entry::Model, CoreError> {
    entry::Entity::find_by_id(id)
        .one(tx)
        .await?
        .ok_or(CoreError::NotFound {
            entity: "операция кассы",
            id,
        })
}

pub(super) async fn reversed(tx: &DatabaseTransaction, id: i64) -> Result<bool, CoreError> {
    Ok(entry::Entity::find()
        .filter(entry::Column::RelatedId.eq(id))
        .filter(entry::Column::Kind.eq(CashKind::Reverse.as_str()))
        .one(tx)
        .await?
        .is_some())
}

pub(super) fn counter_entry(
    actor: &Actor,
    now: NaiveDateTime,
    source: &entry::Model,
    kind: CashKind,
) -> Result<entry::Model, CoreError> {
    let mut row = blank(actor, now, kind, source.point_id);
    if let Some(target) = source.target_point_id {
        // Встречное перемещение идёт от получателя к исходной точке.
        row.point_id = target;
        row.target_point_id = Some(source.point_id);
        row.amount = source.amount;
    } else {
        row.amount = neg(Money::from_kopecks(source.amount))?.kopecks();
    }
    row.contact.clone_from(&source.contact);
    row.category.clone_from(&source.category);
    row.method.clone_from(&source.method);
    row.order_id = source.order_id;
    row.related_id = Some(source.id);
    Ok(row)
}

impl CashOperation {
    fn authorize(&self, actor: &Actor) -> Result<(), CoreError> {
        actor.require(Permission::CashView)?;
        match self {
            Self::Income { .. } | Self::OpenShift { .. } | Self::CloseShift { .. } => {
                actor.require(Permission::Cash)
            }
            Self::WarrantyRefund { .. } => super::warranty::authorize(actor),
            Self::Refund { .. } => {
                actor.require(Permission::CashManage)?;
                actor.require(Permission::Cash)
            }
            _ => actor.require(Permission::CashManage),
        }
    }

    async fn prepare(
        self,
        tx: &DatabaseTransaction,
        actor: &Actor,
        now: NaiveDateTime,
    ) -> Result<Vec<entry::Model>, CoreError> {
        let expense = matches!(&self, Self::Expense { .. });
        let row = match self {
            Self::WarrantyRefund {
                expected,
                point_id,
                method,
                amount,
                note,
            } => {
                point(tx, point_id, "point_id").await?;
                check_amount(amount)?;
                let mut row = blank(actor, now, CashKind::Refund, point_id);
                row.note = text(&note, "note", true)?;
                row.method = Some(method.as_str().into());
                return super::warranty::post(tx, actor, expected, amount, row).await;
            }
            Self::Income {
                point_id,
                day,
                amount,
                method,
                category,
                contact,
                note,
            }
            | Self::Expense {
                point_id,
                day,
                amount,
                method,
                category,
                contact,
                note,
            } => {
                let (kind, dictionary) = if expense {
                    (CashKind::Expense, DictionaryKind::CashExpense)
                } else {
                    (CashKind::Income, DictionaryKind::CashIncome)
                };
                point(tx, point_id, "point_id").await?;
                check_amount(amount)?;
                let mut row = blank(actor, now, kind, point_id);
                set_day(&mut row, day)?;
                let category = text(&category, "category", true)?;
                let valid = dictionary_item::Entity::find()
                    .filter(dictionary_item::Column::Kind.eq(dictionary.as_str()))
                    .filter(dictionary_item::Column::Value.eq(&category))
                    .filter(dictionary_item::Column::Archived.eq(false))
                    .one(tx)
                    .await?;
                if valid.is_none() {
                    return Err(invalid("category", "Выберите действующую статью"));
                }
                row.category = category;
                row.contact = text(&contact, "contact", false)?;
                row.note = text(&note, "note", false)?;
                row.method = Some(method.as_str().into());
                row.amount = if expense { neg(amount)? } else { amount }.kopecks();
                Ok(row)
            }
            Self::Transfer {
                point_id,
                target_point_id,
                amount,
                method,
                day,
                note,
            } => {
                if point_id == target_point_id {
                    return Err(invalid(
                        "target_point_id",
                        "Выберите другую точку назначения",
                    ));
                }
                point(tx, point_id, "point_id").await?;
                point(tx, target_point_id, "target_point_id").await?;
                check_amount(amount)?;
                let mut row = blank(actor, now, CashKind::Transfer, point_id);
                set_day(&mut row, day)?;
                row.amount = neg(amount)?.kopecks();
                row.target_point_id = Some(target_point_id);
                row.method = Some(method.as_str().into());
                row.note = text(&note, "note", false)?;
                Ok(row)
            }
            Self::Opening {
                day,
                point_id,
                method,
                expected,
                counted,
                note,
            } => {
                point(tx, point_id, "point_id").await?;
                let mut row = blank(actor, now, CashKind::Opening, point_id);
                set_day(&mut row, day)?;
                if counted < Money::ZERO || counted > MAX_PAYMENT {
                    return Err(invalid(
                        "counted",
                        "Укажите остаток от нуля до 999 999 999,99",
                    ));
                }
                let current = read::opening(tx, point_id, day, method).await?;
                if current != expected {
                    return Err(invalid(
                        "expected",
                        "Остаток изменился. Обновите кассу и пересчитайте сумму",
                    ));
                }
                if method.is_none() && counted < current {
                    super::legacy::check_opening_reduction(tx, point_id, day).await?;
                }
                if counted == current {
                    return Err(invalid("counted", "Остаток уже совпадает"));
                }
                row.amount = add(counted, neg(current)?)?.kopecks();
                row.method = method.map(|m| m.as_str().to_owned());
                row.counted = Some(counted.kopecks());
                row.expected = Some(expected.kopecks());
                row.payment_time = None;
                row.note = text(&note, "note", false)?;
                Ok(row)
            }
            Self::OpenShift {
                point_id,
                counted,
                note,
            } => super::shifts::open(tx, actor, now, point_id, counted, &note).await,
            Self::CloseShift {
                entry_id,
                expected,
                counted,
                note,
            } => super::shifts::close(tx, actor, now, entry_id, expected, counted, &note).await,
            Self::Refund {
                entry_id,
                point_id,
                method,
                amount,
                expected,
                note,
            } => {
                point(tx, point_id, "point_id").await?;
                check_amount(amount)?;
                let source = original(tx, entry_id).await?;
                if read::kind(&source)? != CashKind::Payment {
                    return Err(invalid("entry_id", "Выберите исходную оплату заказа"));
                }
                let mut row = blank(actor, now, CashKind::Refund, point_id);
                row.note = text(&note, "note", true)?;
                row.method = Some(method.as_str().into());
                row.amount = neg(amount)?.kopecks();
                super::refunds::post(tx, actor, &source, &mut row, Some(expected)).await?;
                Ok(row)
            }
            Self::Reverse { entry_id, note } => {
                let source = original(tx, entry_id).await?;
                if stock_operation::Entity::find()
                    .filter(stock_operation::Column::CashEntryId.eq(entry_id))
                    .one(tx)
                    .await?
                    .is_some()
                {
                    return Err(invalid(
                        "entry_id",
                        "Связанную операцию отменяют в разделе «Отчёты → Склад»",
                    ));
                }
                if !read::kind(&source)?.reversible() || reversed(tx, entry_id).await? {
                    return Err(invalid("entry_id", "Эту операцию нельзя отменить повторно"));
                }
                let mut row = counter_entry(actor, now, &source, CashKind::Reverse)?;
                row.note = text(&note, "note", true)?;
                if read::kind(&source)? == CashKind::Refund {
                    actor.require(Permission::Cash)?;
                    if let Some(warranty_id) = source.warranty_order_id {
                        super::warranty::undo(tx, actor, warranty_id, &source, &mut row).await?;
                    }
                    super::refunds::post(tx, actor, &source, &mut row, None).await?;
                }
                Ok(row)
            }
        }?;
        Ok(vec![row])
    }
}

impl Core {
    pub async fn post_cash(&self, actor: &Actor, command: CashCommand) -> Result<i64, CoreError> {
        command.operation.authorize(actor)?;
        if !crate::attachments::valid_key(&command.request_key) {
            return Err(invalid("request_key", "Некорректный ключ операции"));
        }
        let fingerprint = hex::encode(Sha256::digest(
            serde_json::to_vec(&command.operation)
                .map_err(|e| CoreError::Internal(e.to_string()))?,
        ));
        let (tx, current_actor) = self.begin_write_as(actor).await?;
        let actor = &current_actor;
        command.operation.authorize(actor)?;
        if let Some(old) = entry::Entity::find()
            .filter(entry::Column::RequestKey.eq(&command.request_key))
            .one(&tx)
            .await?
        {
            if old.user_id != actor.user_id() || old.request_data.as_ref() != Some(&fingerprint) {
                return Err(invalid(
                    "request_key",
                    "Ключ уже используется другой операцией",
                ));
            }
            if old.order_id.is_some() {
                actor.require(Permission::Cash)?;
            }
            if old.warranty_order_id.is_some() {
                super::warranty::authorize(actor)?;
            }
            tx.commit().await?;
            return Ok(old.id);
        }
        let now = self.now();
        let mut rows = command
            .operation
            .prepare(&tx, actor, now)
            .await?
            .into_iter();
        let mut row = rows
            .next()
            .ok_or_else(|| invalid("amount", "Нет суммы для возврата"))?;
        row.request_key = Some(command.request_key);
        row.request_data = Some(fingerprint);
        let id = self.record_cash(&tx, actor, row).await?;
        for next in rows {
            self.record_cash(&tx, actor, next).await?;
        }
        tx.commit().await?;
        self.order_updates.send_replace(());
        Ok(id)
    }

    /// Запись и аудит в транзакции вызывающего кода. У склада свой ключ на всю операцию.
    pub(super) async fn record_cash(
        &self,
        tx: &DatabaseTransaction,
        actor: &Actor,
        row: entry::Model,
    ) -> Result<i64, CoreError> {
        let now = row.created_at;
        let kind = read::kind(&row)?;
        let order_id = row.order_id;
        let amount = Money::from_kopecks(row.amount);
        let mut details = json!({"kind":row.kind,"point_id":row.point_id,"target_point_id":row.target_point_id,
            "related_id":row.related_id,"day":row.day,"amount":amount,"method":row.method,"category":row.category,
            "note":row.note,"expected":row.expected,"counted":row.counted});
        if let Some(warranty_id) = row.warranty_order_id {
            details["warranty_order_id"] = json!(warranty_id);
        }
        let id = insert(tx, row).await?;
        details["cash_id"] = json!(id);
        write_audit(
            tx,
            now,
            actor,
            NewAuditEntry {
                action: "cash.recorded",
                order_id,
                client_id: None,
                stock_item_id: None,
                summary: format!(
                    "Касса · {} №{id} · {}",
                    kind.label_ru(),
                    self.money_text(amount, MoneyText::Short)
                ),
                details: Some(details),
            },
        )
        .await?;
        Ok(id)
    }
}
