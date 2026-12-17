//! Запчасти заказа: списание со склада в заказ и возврат на склад.
//!
//! Списание и возврат идут одной транзакцией `begin_write()`: писатели в обеих СУБД выстроены по
//! одному, поэтому проверка ключа повтора и вставка строки не разделяются чужой записью, а
//! уникальный индекс `(order_id, request_key)` остаётся только страховкой (как у комментариев).
//! Остаток меняет условный `UPDATE`: он не уводит остаток ниже нуля, даже если проверка выше
//! чем-то обойдена. Версия заказа не меняется, версия позиции — меняется.

use std::collections::HashSet;

use chrono::NaiveDateTime;
use mw_db::entity::{order, order_part, returned_part_request, stock_item};
use mw_domain::money::Money;
use mw_domain::permission::Permission;
use mw_domain::stock::{MAX_STOCK_QUANTITY, part_sum};
use mw_domain::validation::FieldError;
use sea_orm::sea_query::{Expr, ExprTrait};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, NotSet, QueryFilter, QueryOrder,
    Set,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::balances::{consume, credit, point_label};
use super::places::{load_places, reduced_json, reduced_tail};
use super::{ENTITY, deleted_error, display_name};
use crate::attachments::valid_key;
use crate::money_text::MoneyText;
use crate::{Actor, Core, CoreError, NewAuditEntry, write_audit};

/// Название заказа в ошибке «не найдено» (как в `orders`).
const ORDER_ENTITY: &str = "заказ";
/// Название строки запчасти в ошибке «не найдено».
const PART_ENTITY: &str = "запчасть заказа";

/// Запчасть заказа: снимок наименования и цены позиции на момент списания.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct OrderPart {
    /// Номер строки.
    pub id: i64,
    /// Позиция склада; пусто — позиции не было уже в MyWork 2.
    #[schema(required = true)]
    pub stock_item_id: Option<i64>,
    /// Откуда списали запчасть. Без права просмотра склада точка скрыта.
    #[serde(default)]
    #[schema(required = true)]
    pub service_point_id: Option<i64>,
    /// Позиция есть на складе (не удалена).
    pub item_exists: bool,
    /// Наименование позиции на момент списания.
    pub name: String,
    /// Цена за штуку на момент списания, в копейках.
    pub price: Money,
    /// Сколько штук списано.
    pub quantity: i64,
    /// Цена × количество, в копейках.
    pub sum: Money,
    /// Кто списал (имя на момент списания); у перенесённых из MyWork 2 — пусто.
    pub added_by_name: String,
    /// Когда списана (местное время предприятия).
    pub added_at: NaiveDateTime,
    /// Перенесена из MyWork 2.
    pub legacy: bool,
    /// Текущие ячейки позиции в точке списания. Пусто без права `stock_view` или без позиции.
    pub places: Vec<String>,
}

/// Запчасти заказа по времени списания и сумма всех строк.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct OrderParts {
    /// Строки по времени списания, затем по номеру.
    pub parts: Vec<OrderPart>,
    /// Σ цена × количество, в копейках.
    pub total: Money,
}

/// Списание позиции склада в заказ.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewOrderPart {
    /// Номер позиции склада.
    pub stock_item_id: i64,
    /// Источник списания. Если не передан, используется точка заказа. Ноль — без точки.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub service_point_id: Option<i64>,
    /// Сколько штук списать: 1…1 000 000.
    pub quantity: i64,
    /// Ключ повтора запроса: от 1 до 64 латинских букв, цифр и дефисов. Повтор с тем же ключом и
    /// тем же содержимым возвращает запчасти заказа без нового списания.
    pub request_key: String,
}

/// Списание и возврат: правка заказа и доступ к складу.
fn require_write_off(actor: &Actor) -> Result<(), CoreError> {
    actor.require(Permission::OrdersEdit)?;
    actor.require(Permission::StockView)
}

fn validation(field: &str, code: &str) -> CoreError {
    CoreError::Validation(vec![FieldError::new(field, code)])
}

/// Сумма не помещается в копейки `i64`: при пределах позиции склада недостижимо.
fn overflow() -> CoreError {
    CoreError::Internal("сумма запчастей заказа не помещается в число".into())
}

async fn load_order(conn: &impl ConnectionTrait, id: i64) -> Result<order::Model, CoreError> {
    order::Entity::find_by_id(id)
        .one(conn)
        .await?
        .ok_or(CoreError::NotFound {
            entity: ORDER_ENTITY,
            id,
        })
}

/// Заказ есть и не удалён: у удалённого запчасти только читаются.
async fn live_order(conn: &impl ConnectionTrait, id: i64) -> Result<order::Model, CoreError> {
    let order = load_order(conn, id).await?;
    if order.deleted_at.is_some() {
        return Err(deleted_error());
    }
    Ok(order)
}

/// Запчасти заказа по времени списания и номеру, с признаком «позиция есть на складе» и суммой.
async fn order_parts(
    conn: &impl ConnectionTrait,
    order_id: i64,
    show_places: bool,
) -> Result<OrderParts, CoreError> {
    let rows = order_part::Entity::find()
        .filter(order_part::Column::OrderId.eq(order_id))
        .order_by_asc(order_part::Column::AddedAt)
        .order_by_asc(order_part::Column::Id)
        .all(conn)
        .await?;
    let item_ids: HashSet<i64> = rows.iter().filter_map(|r| r.stock_item_id).collect();
    let live: HashSet<i64> = if item_ids.is_empty() {
        HashSet::new()
    } else {
        stock_item::Entity::find()
            .filter(stock_item::Column::Id.is_in(item_ids))
            .filter(stock_item::Column::DeletedAt.is_null())
            .all(conn)
            .await?
            .into_iter()
            .map(|m| m.id)
            .collect()
    };
    let live_ids: Vec<i64> = live.iter().copied().collect();
    let places = if show_places {
        load_places(conn, &live_ids).await?
    } else {
        Default::default()
    };
    let mut total: i64 = 0;
    let mut parts = Vec::with_capacity(rows.len());
    for r in rows {
        let price = Money::from_kopecks(r.price);
        let sum = part_sum(price, r.quantity).ok_or_else(overflow)?;
        total = total.checked_add(sum.kopecks()).ok_or_else(overflow)?;
        parts.push(OrderPart {
            id: r.id,
            item_exists: r.stock_item_id.is_some_and(|id| live.contains(&id)),
            stock_item_id: r.stock_item_id,
            service_point_id: if show_places {
                r.service_point_id
            } else {
                None
            },
            name: r.name,
            price,
            quantity: r.quantity,
            sum,
            added_by_name: r.added_by_name,
            added_at: r.added_at,
            legacy: r.legacy,
            places: r
                .stock_item_id
                .and_then(|id| places.get(&id))
                .map(|list| {
                    list.iter()
                        .filter(|p| p.service_point_id == r.service_point_id)
                        .map(|p| p.code.clone())
                        .collect()
                })
                .unwrap_or_default(),
        });
    }
    Ok(OrderParts {
        parts,
        total: Money::from_kopecks(total),
    })
}

impl Core {
    /// Запчасти заказа. Права — как у самого заказа (достаточно войти); удалённый заказ читается.
    pub async fn list_order_parts(
        &self,
        actor: &Actor,
        order_id: i64,
    ) -> Result<OrderParts, CoreError> {
        load_order(&self.db, order_id).await?;
        let show_places = actor.require(Permission::StockView).is_ok();
        order_parts(&self.db, order_id, show_places).await
    }

    /// Списание позиции склада в заказ (права `orders_edit` и `stock_view`): остаток позиции
    /// уменьшается, её версия растёт, в заказе — строка со снимком наименования и цены. Версия
    /// заказа не меняется. Возвращает запчасти заказа.
    pub async fn add_order_part(
        &self,
        actor: &Actor,
        order_id: i64,
        new: NewOrderPart,
    ) -> Result<OrderParts, CoreError> {
        require_write_off(actor)?;
        let mut errors = Vec::new();
        if !(1..=MAX_STOCK_QUANTITY).contains(&new.quantity) {
            errors.push(FieldError::new("quantity", "out_of_range"));
        }
        if !valid_key(&new.request_key) {
            errors.push(FieldError::new("request_key", "invalid"));
        }
        if new.service_point_id.is_some_and(|id| id < 0) {
            errors.push(FieldError::new("service_point_id", "out_of_range"));
        }
        if !errors.is_empty() {
            return Err(CoreError::Validation(errors));
        }

        let tx = self.begin_write().await?;
        let order = live_order(&tx, order_id).await?;
        // Пока деталь в заказе, ключ хранится в её строке. После возврата проверяем
        // сохранённые параметры и возвращаем текущий список без нового списания.
        let previous = if let Some(row) = order_part::Entity::find()
            .filter(order_part::Column::OrderId.eq(order_id))
            .filter(order_part::Column::RequestKey.eq(&new.request_key))
            .one(&tx)
            .await?
        {
            Some((
                row.stock_item_id,
                row.quantity,
                row.added_by_id,
                row.service_point_id,
            ))
        } else {
            returned_part_request::Entity::find_by_id((order_id, new.request_key.clone()))
                .one(&tx)
                .await?
                .map(|r| {
                    (
                        Some(r.stock_item_id),
                        r.quantity,
                        r.added_by_id,
                        r.service_point_id,
                    )
                })
        };
        if let Some((item_id, quantity, author, source)) = previous {
            // Заказ за это время могли переместить. При повторе без явного выбора
            // не пересчитываем точку исходного запроса по текущей карточке заказа.
            if (item_id, quantity, author)
                != (Some(new.stock_item_id), new.quantity, actor.user_id())
                || new
                    .service_point_id
                    .is_some_and(|id| id != source.unwrap_or(0))
            {
                return Err(validation("request_key", "duplicate"));
            }
            let parts = order_parts(&tx, order_id, true).await?;
            tx.commit().await?;
            return Ok(parts);
        }

        let item = stock_item::Entity::find_by_id(new.stock_item_id)
            .one(&tx)
            .await?
            .ok_or(CoreError::NotFound {
                entity: ENTITY,
                id: new.stock_item_id,
            })?;
        if item.deleted_at.is_some() {
            return Err(validation("stock_item_id", "deleted"));
        }
        let now = self.now();
        let res = stock_item::Entity::update_many()
            .col_expr(
                stock_item::Column::Quantity,
                Expr::col(stock_item::Column::Quantity).sub(new.quantity),
            )
            .col_expr(
                stock_item::Column::Version,
                Expr::col(stock_item::Column::Version).add(1),
            )
            .col_expr(stock_item::Column::UpdatedAt, Expr::value(now))
            .filter(stock_item::Column::Id.eq(item.id))
            .filter(stock_item::Column::DeletedAt.is_null())
            .filter(stock_item::Column::Quantity.gte(new.quantity))
            .exec(&tx)
            .await?;
        // Позиция проверена живой в этой же транзакции: ноль строк — только нехватка.
        if res.rows_affected == 0 {
            return Err(validation("quantity", "not_enough_stock"));
        }

        let source = new
            .service_point_id
            .or(order.service_point_id)
            .filter(|id| *id != 0);
        let reduced = consume(&tx, &item, source, new.quantity).await?;
        let name = display_name(&item);
        let sum = part_sum(Money::from_kopecks(item.price), new.quantity).ok_or_else(overflow)?;
        let row = order_part::ActiveModel {
            id: NotSet,
            order_id: Set(order_id),
            stock_item_id: Set(Some(item.id)),
            service_point_id: Set(source),
            name: Set(name.clone()),
            price: Set(item.price),
            quantity: Set(new.quantity),
            added_by_id: Set(actor.user_id()),
            added_by_name: Set(actor.name().to_owned()),
            added_at: Set(now),
            legacy: Set(false),
            request_key: Set(Some(new.request_key)),
        }
        .insert(&tx)
        .await?;
        let summary = format!(
            "Списано со склада: {name} × {} — {}",
            new.quantity,
            self.money_text(sum, MoneyText::Short)
        );
        let mut details = json!({
            "part_id": row.id,
            "quantity": new.quantity,
            "price": item.price,
            "service_point_id": source,
        });
        let mut location = String::new();
        if source.is_some() {
            location = format!(" · {}", point_label(&tx, source).await?);
        }
        if !reduced.is_empty() {
            location.push_str(&reduced_tail(&reduced));
            details["places_reduced"] = reduced_json(&reduced);
        }
        if !location.is_empty() {
            details["stock_location"] = json!(location);
        }
        write_audit(
            &tx,
            now,
            actor,
            NewAuditEntry {
                action: "order.part_added",
                order_id: Some(order_id),
                client_id: Some(order.client_id),
                stock_item_id: Some(item.id),
                summary,
                details: Some(details),
            },
        )
        .await?;
        let parts = order_parts(&tx, order_id, true).await?;
        tx.commit().await?;
        self.stock_changes.send_replace(());
        self.order_updates.send_replace(());
        Ok(parts)
    }

    /// Возврат запчасти заказа (права `orders_edit` и `stock_view`): строка снимается; позиция
    /// жива — остаток растёт на списанное, её версия тоже; позиции нет (удалена или не было уже
    /// в MyWork 2) — только снятие строки. Строка другого заказа или уже возвращённая — «не
    /// найдена». Версия заказа не меняется. Возвращает оставшиеся запчасти заказа.
    pub async fn return_order_part(
        &self,
        actor: &Actor,
        order_id: i64,
        part_id: i64,
    ) -> Result<OrderParts, CoreError> {
        require_write_off(actor)?;
        let tx = self.begin_write().await?;
        let order = live_order(&tx, order_id).await?;
        let row = order_part::Entity::find_by_id(part_id)
            .filter(order_part::Column::OrderId.eq(order_id))
            .one(&tx)
            .await?
            .ok_or(CoreError::NotFound {
                entity: PART_ENTITY,
                id: part_id,
            })?;
        let now = self.now();
        // У старой строки количество бывает нулевым. Снимаем её без правки позиции.
        // Верхний предел проверяем в самом UPDATE, до снятия строки с заказа.
        let restocked = match row.stock_item_id {
            Some(item_id) if row.quantity > 0 => {
                let updated = stock_item::Entity::update_many()
                    .col_expr(
                        stock_item::Column::Quantity,
                        Expr::col(stock_item::Column::Quantity).add(row.quantity),
                    )
                    .col_expr(
                        stock_item::Column::Version,
                        Expr::col(stock_item::Column::Version).add(1),
                    )
                    .col_expr(stock_item::Column::UpdatedAt, Expr::value(now))
                    .filter(stock_item::Column::Id.eq(item_id))
                    .filter(stock_item::Column::DeletedAt.is_null())
                    .filter(stock_item::Column::Quantity.lte(MAX_STOCK_QUANTITY - row.quantity))
                    .exec(&tx)
                    .await?;
                if updated.rows_affected == 0
                    && stock_item::Entity::find_by_id(item_id)
                        .filter(stock_item::Column::DeletedAt.is_null())
                        .one(&tx)
                        .await?
                        .is_some()
                {
                    return Err(CoreError::Validation(vec![FieldError::with_message(
                        "quantity",
                        "out_of_range",
                        "После возврата на складе будет больше 1 000 000 шт. Запчасть осталась в заказе.",
                    )]));
                }
                if updated.rows_affected > 0 {
                    credit(&tx, item_id, row.service_point_id, row.quantity).await?;
                }
                updated.rows_affected > 0
            }
            _ => false,
        };
        // У перенесённых из MyWork 2 строк ключа запроса нет. Автор ключа — сотрудник,
        // который списал запчасть, даже если на склад её вернул другой сотрудник.
        if let (Some(key), Some(stock_item_id)) = (row.request_key, row.stock_item_id) {
            returned_part_request::Entity::insert(returned_part_request::ActiveModel {
                order_id: Set(order_id),
                request_key: Set(key),
                stock_item_id: Set(stock_item_id),
                service_point_id: Set(row.service_point_id),
                quantity: Set(row.quantity),
                added_by_id: Set(row.added_by_id),
            })
            .exec_without_returning(&tx)
            .await?;
        }
        order_part::Entity::delete_by_id(row.id).exec(&tx).await?;

        let sum = part_sum(Money::from_kopecks(row.price), row.quantity).ok_or_else(overflow)?;
        let what = format!(
            "{} × {} — {}",
            row.name,
            row.quantity,
            self.money_text(sum, MoneyText::Short)
        );
        let summary = if restocked {
            format!("Возвращено на склад: {what}")
        } else if row.quantity == 0 {
            format!("Снято с заказа без изменения остатка: {what}")
        } else {
            format!("Снято с заказа, позиции на складе нет: {what}")
        };
        let mut details = json!({
            "part_id": row.id,
            "quantity": row.quantity,
            "price": row.price,
            "restocked": restocked,
            "service_point_id": row.service_point_id,
        });
        if restocked && row.service_point_id.is_some() {
            details["stock_location"] = json!(format!(
                " · {}",
                point_label(&tx, row.service_point_id).await?
            ));
        }
        write_audit(
            &tx,
            now,
            actor,
            NewAuditEntry {
                action: "order.part_returned",
                order_id: Some(order_id),
                client_id: Some(order.client_id),
                stock_item_id: row.stock_item_id,
                summary,
                details: Some(details),
            },
        )
        .await?;
        let parts = order_parts(&tx, order_id, true).await?;
        tx.commit().await?;
        if restocked {
            self.stock_changes.send_replace(());
        }
        self.order_updates.send_replace(());
        Ok(parts)
    }
}
