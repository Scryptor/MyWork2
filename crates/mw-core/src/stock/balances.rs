//! Точка хранения относится к количеству, поэтому у одного артикула может быть несколько точек.
//! В таблице — только свободные штуки известных точек. Штуки в ячейках учитываются по шкафу,
//! всё оставшееся — свободный остаток без точки. Все изменения идут внутри begin_write.
use std::collections::{BTreeMap, HashMap, HashSet};

use mw_db::entity::{service_point, stock_balance, stock_item, stock_rack};
use mw_domain::{permission::Permission, stock::MAX_STOCK_QUANTITY};
use sea_orm::sea_query::OnConflict;
use sea_orm::{ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, Set};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    ENTITY, StockItem, StockPlace,
    places::{invalid, item_with_places, live_item, load_places, reduced_json, reduced_tail},
};
use crate::audit::write_audit_batch;
use crate::{Actor, Core, CoreError, NewAuditEntry, VersionedId, write_audit};

/// Остаток позиции на одной точке.
#[derive(
    Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
pub struct StockBalance {
    /// Номер точки. Если неизвестна — null.
    #[schema(required = true)]
    pub service_point_id: Option<i64>,
    /// Всего, включая ячейки.
    pub quantity: i64,
    /// Без ячейки.
    pub unplaced: i64,
    /// Местный порог «Докупить при». null — наследовать из карточки, 0 — отключить.
    #[schema(required = true)]
    pub restock_threshold: Option<i64>,
}

/// Установить фактическое количество на точке и местный порог.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StockBalanceUpdate {
    pub version: i64,
    /// Номер точки или 0 для остатка без точки.
    pub service_point_id: i64,
    pub quantity: i64,
    /// null — порог из карточки.
    #[schema(required = true)]
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub restock_threshold: Option<i64>,
}

/// Переместить количество между точками одной позиции. 0 — без точки.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StockTransfer {
    pub version: i64,
    pub from: i64,
    pub to: i64,
    pub quantity: i64,
}

/// Назначить одну точку свободным остаткам выбранных позиций без точки.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StockPointAssignment {
    pub service_point_id: i64,
    pub items: Vec<VersionedId>,
}

pub(super) fn summarize(
    total: i64,
    places: &[StockPlace],
    rows: Vec<stock_balance::Model>,
) -> Vec<StockBalance> {
    let mut by_point = BTreeMap::new();
    let mut remainder = total;
    for row in rows {
        remainder -= row.unplaced;
        let point = Some(row.service_point_id);
        by_point.insert(
            point,
            StockBalance {
                service_point_id: point,
                quantity: row.unplaced,
                unplaced: row.unplaced,
                restock_threshold: row.restock_threshold,
            },
        );
    }
    for p in places {
        remainder -= p.quantity;
        let b = by_point
            .entry(p.service_point_id)
            .or_insert_with(|| StockBalance {
                service_point_id: p.service_point_id,
                ..Default::default()
            });
        b.quantity += p.quantity;
    }
    if remainder > 0 {
        let b = by_point.entry(None).or_default();
        b.quantity += remainder;
        b.unplaced = remainder;
    }
    by_point.into_values().collect()
}

pub(super) async fn load(
    conn: &impl ConnectionTrait,
    ids: &[i64],
) -> Result<HashMap<i64, Vec<stock_balance::Model>>, CoreError> {
    let mut rows: HashMap<i64, Vec<stock_balance::Model>> = HashMap::new();
    if !ids.is_empty() {
        for row in stock_balance::Entity::find()
            .filter(stock_balance::Column::StockItemId.is_in(ids.iter().copied()))
            .all(conn)
            .await?
        {
            rows.entry(row.stock_item_id).or_default().push(row);
        }
    }
    Ok(rows)
}

pub(super) async fn read(
    conn: &impl ConnectionTrait,
    item: &stock_item::Model,
) -> Result<StockItem, CoreError> {
    let places = load_places(conn, &[item.id])
        .await?
        .remove(&item.id)
        .unwrap_or_default();
    let rows = load(conn, &[item.id])
        .await?
        .remove(&item.id)
        .unwrap_or_default();
    let devices = super::compatibility::read(conn, item.id).await?;
    Ok(super::stock_item(item.clone(), places, rows, devices))
}

fn at(item: &StockItem, point: Option<i64>) -> StockBalance {
    item.balances
        .iter()
        .find(|b| b.service_point_id == point)
        .cloned()
        .unwrap_or_default()
}

pub(super) fn point(id: i64) -> Result<Option<i64>, CoreError> {
    match id {
        0 => Ok(None),
        1.. => Ok(Some(id)),
        _ => Err(invalid("service_point_id", "invalid")),
    }
}

pub(super) async fn check_target(
    conn: &impl ConnectionTrait,
    point: Option<i64>,
) -> Result<(), CoreError> {
    if let Some(id) = point
        && !super::racks::point_is_live(conn, id).await?
    {
        return Err(invalid("service_point_id", "invalid"));
    }
    Ok(())
}

pub(super) async fn rack_point(
    conn: &impl ConnectionTrait,
    rack: i64,
) -> Result<Option<i64>, CoreError> {
    Ok(stock_rack::Entity::find_by_id(rack)
        .one(conn)
        .await?
        .ok_or_else(|| invalid("place", "no_such_place"))?
        .service_point_id)
}

pub(super) async fn point_label(
    conn: &impl ConnectionTrait,
    point: Option<i64>,
) -> Result<String, CoreError> {
    match point {
        Some(id) => Ok(service_point::Entity::find_by_id(id)
            .one(conn)
            .await?
            .ok_or_else(|| invalid("service_point_id", "invalid"))?
            .name),
        None => Ok("Без точки".into()),
    }
}

/// Записываем только известные точки. Неизвестный остаток всегда вычисляется по разности.
async fn set_loose(
    conn: &impl ConnectionTrait,
    id: i64,
    point: Option<i64>,
    quantity: i64,
    threshold: Option<i64>,
) -> Result<(), CoreError> {
    if let Some(p) = point {
        let row = stock_balance::ActiveModel {
            stock_item_id: Set(id),
            service_point_id: Set(p),
            unplaced: Set(quantity),
            restock_threshold: Set(threshold),
        };
        save_rows(conn, [row]).await?;
    }
    Ok(())
}

async fn save_rows(
    conn: &impl ConnectionTrait,
    rows: impl IntoIterator<Item = stock_balance::ActiveModel>,
) -> Result<(), CoreError> {
    use stock_balance::Column as C;
    stock_balance::Entity::insert_many(rows)
        .on_conflict(
            OnConflict::columns([C::StockItemId, C::ServicePointId])
                .update_columns([C::Unplaced, C::RestockThreshold])
                .to_owned(),
        )
        .exec_without_returning(conn)
        .await?;
    Ok(())
}

/// Возврат на исходную точку допустим и после её архивации.
pub(super) async fn credit(
    conn: &impl ConnectionTrait,
    id: i64,
    point: Option<i64>,
    quantity: i64,
) -> Result<(), CoreError> {
    if let Some(p) = point {
        let prev = stock_balance::Entity::find_by_id((id, p)).one(conn).await?;
        let amount = prev.as_ref().map_or(0, |row| row.unplaced);
        set_loose(
            conn,
            id,
            point,
            amount + quantity,
            prev.and_then(|row| row.restock_threshold),
        )
        .await?;
    }
    Ok(())
}

/// Сначала свободный остаток указанной точки, затем только её ячейки в порядке кодов.
/// Общий остаток и версию меняет вызывающий код. Передаётся состояние до списания.
pub(super) async fn consume(
    conn: &impl ConnectionTrait,
    item: &stock_item::Model,
    point: Option<i64>,
    quantity: i64,
) -> Result<Vec<(String, i64)>, CoreError> {
    let before = read(conn, item).await?;
    let b = at(&before, point);
    if quantity <= 0 || quantity > b.quantity {
        return Err(invalid("quantity", "not_enough_stock"));
    }
    let loose = b.unplaced.min(quantity);
    set_loose(
        conn,
        item.id,
        point,
        b.unplaced - loose,
        b.restock_threshold,
    )
    .await?;
    if quantity == loose {
        return Ok(Vec::new());
    }
    let cells = before.places.iter().filter(|p| p.service_point_id == point);
    let amounts: Vec<_> = cells.clone().map(|p| p.quantity).collect();
    let takes = mw_domain::stock_place::take_in_order(&amounts, b.quantity - quantity);
    let mut taken = Vec::new();
    for (cell, n) in cells.zip(takes) {
        if n > 0 {
            super::places::set_amount(conn, item.id, cell, cell.quantity - n).await?;
            taken.push((cell.code.clone(), n));
        }
    }
    Ok(taken)
}

pub(super) async fn put_from(
    conn: &impl ConnectionTrait,
    item: &stock_item::Model,
    source: Option<i64>,
    quantity: i64,
) -> Result<Option<i64>, CoreError> {
    let before = read(conn, item).await?;
    let point = match source {
        Some(id) => point(id)?,
        None => {
            let mut candidates = before.balances.iter().filter(|b| b.unplaced > 0);
            let first = candidates.next().and_then(|b| b.service_point_id);
            if candidates.next().is_some() {
                return Err(invalid("service_point_id", "required"));
            }
            first
        }
    };
    let b = at(&before, point);
    if b.unplaced < quantity {
        return Err(invalid("quantity", "places_exceed"));
    }
    set_loose(
        conn,
        item.id,
        point,
        b.unplaced - quantity,
        b.restock_threshold,
    )
    .await?;
    Ok(point)
}

/// Правка общего количества допустима только при однозначном источнике.
pub(super) async fn change_total(
    conn: &impl ConnectionTrait,
    item: &stock_item::Model,
    new_quantity: i64,
) -> Result<Vec<(String, i64)>, CoreError> {
    let before = read(conn, item).await?;
    let mut nonempty = before.balances.iter().filter(|b| b.quantity > 0);
    let point = nonempty
        .next()
        .or_else(|| {
            if before.balances.len() == 1 {
                before.balances.first()
            } else {
                None
            }
        })
        .and_then(|b| b.service_point_id);
    if nonempty.next().is_some() || (item.quantity == 0 && before.balances.len() > 1) {
        return Err(invalid("quantity", "point_required"));
    }
    if new_quantity > item.quantity {
        check_target(conn, point).await?;
        credit(conn, item.id, point, new_quantity - item.quantity).await?;
        Ok(vec![])
    } else {
        consume(conn, item, point, item.quantity - new_quantity).await
    }
}

pub(super) fn check_version(item: &stock_item::Model, version: i64) -> Result<(), CoreError> {
    if item.version != version {
        return Err(CoreError::Conflict {
            entity: ENTITY,
            id: item.id,
            current_version: item.version,
        });
    }
    Ok(())
}

struct Change {
    action: &'static str,
    summary: String,
    details: Value,
}

/// Одна версия и одна запись журнала на позицию в пакете переноса.
pub(super) async fn record_transfers(
    conn: &impl ConnectionTrait,
    now: chrono::NaiveDateTime,
    actor: &Actor,
    entries: Vec<NewAuditEntry>,
) -> Result<(), CoreError> {
    use sea_orm::sea_query::{Expr, ExprTrait};
    use stock_item::Column as C;
    let ids = entries.iter().filter_map(|entry| entry.stock_item_id);
    stock_item::Entity::update_many()
        .col_expr(C::UpdatedAt, Expr::value(now))
        .col_expr(C::Version, Expr::col(C::Version).add(1))
        .filter(C::Id.is_in(ids))
        .exec(conn)
        .await?;
    write_audit_batch(conn, now, actor, entries).await
}

impl Core {
    async fn record_balance(
        &self,
        conn: &impl ConnectionTrait,
        actor: &Actor,
        id: i64,
        change: Change,
    ) -> Result<(), CoreError> {
        let now = self.touch_item(conn, id).await?;
        write_audit(
            conn,
            now,
            actor,
            NewAuditEntry {
                action: change.action,
                order_id: None,
                client_id: None,
                stock_item_id: Some(id),
                summary: change.summary,
                details: Some(change.details),
            },
        )
        .await?;
        Ok(())
    }

    /// Исправить фактический остаток конкретной точки. На остальные точки правка не влияет.
    pub async fn save_stock_balance(
        &self,
        actor: &Actor,
        id: i64,
        cmd: StockBalanceUpdate,
    ) -> Result<StockItem, CoreError> {
        actor.require(Permission::StockEdit)?;
        actor.require(Permission::StockView)?;
        let p = point(cmd.service_point_id)?;
        let range = 0..=MAX_STOCK_QUANTITY;
        if !range.contains(&cmd.quantity) {
            return Err(invalid("quantity", "out_of_range"));
        }
        if let Some(threshold) = cmd.restock_threshold
            && (p.is_none() || !range.contains(&threshold))
        {
            return Err(invalid("restock_threshold", "invalid"));
        }
        let tx = self.begin_write().await?;
        let item = live_item(&tx, id).await?;
        let before = read(&tx, &item).await?;
        let old = at(&before, p);
        if cmd.quantity == old.quantity && cmd.restock_threshold == old.restock_threshold {
            return Ok(before);
        }
        check_version(&item, cmd.version)?;
        let delta = cmd.quantity - old.quantity;
        let total = item.quantity + delta;
        if !range.contains(&total) {
            return Err(invalid("quantity", "out_of_range"));
        }
        if delta > 0 || cmd.restock_threshold != old.restock_threshold {
            check_target(&tx, p).await?;
        }
        let taken = if delta < 0 {
            consume(&tx, &item, p, -delta).await?
        } else {
            vec![]
        };
        set_loose(
            &tx,
            id,
            p,
            (old.unplaced + delta).max(0),
            cmd.restock_threshold,
        )
        .await?;
        if delta != 0 {
            stock_item::ActiveModel {
                id: Set(id),
                quantity: Set(total),
                ..Default::default()
            }
            .update(&tx)
            .await?;
        }
        let label = point_label(&tx, p).await?;
        let mut summary = format!(
            "Остаток «{label}» — {} → {} шт.",
            old.quantity, cmd.quantity
        );
        if !taken.is_empty() {
            summary.push_str(&reduced_tail(&taken));
        }
        if old.restock_threshold != cmd.restock_threshold {
            let display =
                |n: Option<i64>| n.map_or_else(|| "из карточки".to_string(), |n| n.to_string());
            summary.push_str(&format!(
                ". Докупить при — {} → {}",
                display(old.restock_threshold),
                display(cmd.restock_threshold)
            ));
        }
        self.record_balance(
            &tx,
            actor,
            id,
            Change {
                action: "stock.balance_updated",
                summary,
                details: json!({
                    "service_point_id": p,
                    "old": old.quantity,
                    "quantity": cmd.quantity,
                    "threshold_before": old.restock_threshold,
                    "restock_threshold": cmd.restock_threshold,
                    "places_reduced": reduced_json(&taken)
                }),
            },
        )
        .await?;
        let out = item_with_places(&tx, id).await?;
        tx.commit().await?;
        self.stock_changes.send_replace(());
        Ok(out)
    }

    /// Передать на другую точку без изменения суммарного количества.
    pub async fn transfer_stock(
        &self,
        actor: &Actor,
        id: i64,
        cmd: StockTransfer,
    ) -> Result<StockItem, CoreError> {
        actor.require(Permission::StockEdit)?;
        actor.require(Permission::StockView)?;
        let from = point(cmd.from)?;
        let to = point(cmd.to)?;
        if !(1..=MAX_STOCK_QUANTITY).contains(&cmd.quantity) {
            return Err(invalid("quantity", "out_of_range"));
        }
        let tx = self.begin_write().await?;
        let item = live_item(&tx, id).await?;
        if from == to {
            return read(&tx, &item).await;
        }
        check_version(&item, cmd.version)?;
        check_target(&tx, to).await?;
        let taken = consume(&tx, &item, from, cmd.quantity).await?;
        credit(&tx, id, to, cmd.quantity).await?;
        let mut summary = format!(
            "Перемещено {} шт. — «{}» → «{}»",
            cmd.quantity,
            point_label(&tx, from).await?,
            point_label(&tx, to).await?
        );
        if !taken.is_empty() {
            summary.push_str(&reduced_tail(&taken));
        }
        self.record_balance(
            &tx,
            actor,
            id,
            Change {
                action: "stock.transferred",
                summary,
                details: json!({
                    "from": from,
                    "to": to,
                    "quantity": cmd.quantity,
                    "places_reduced": reduced_json(&taken)
                }),
            },
        )
        .await?;
        let out = item_with_places(&tx, id).await?;
        tx.commit().await?;
        self.stock_changes.send_replace(());
        Ok(out)
    }

    /// Распределение затрагивает только свободный остаток без точки. Даже шкафы без точки не меняются.
    pub async fn assign_stock_point(
        &self,
        actor: &Actor,
        cmd: StockPointAssignment,
    ) -> Result<(), CoreError> {
        actor.require(Permission::StockEdit)?;
        actor.require(Permission::StockView)?;
        let mut seen = HashSet::new();
        if !(1..=500).contains(&cmd.items.len())
            || cmd.items.iter().any(|entry| !seen.insert(entry.id))
        {
            return Err(invalid("items", "invalid"));
        }
        let target = Some(cmd.service_point_id);
        let tx = self.begin_write().await?;
        check_target(&tx, target).await?;
        let label = point_label(&tx, target).await?;
        let now = self.now();
        // На одну запись журнала нужно 9 параметров. Весь выбор остаётся
        // одной транзакцией, включая проверку версий в последней сотне.
        use stock_item::Column as C;
        for batch in cmd.items.chunks(100) {
            let ids: Vec<_> = batch.iter().map(|entry| entry.id).collect();
            let mut items: HashMap<_, _> = stock_item::Entity::find()
                .filter(C::Id.is_in(ids.iter().copied()))
                .filter(C::DeletedAt.is_null())
                .all(&tx)
                .await?
                .into_iter()
                .map(|row| (row.id, row))
                .collect();
            let mut places = load_places(&tx, &ids).await?;
            let mut balances = load(&tx, &ids).await?;
            let mut rows = Vec::with_capacity(batch.len());
            let mut entries = Vec::with_capacity(batch.len());
            for entry in batch {
                let id = entry.id;
                let item = items
                    .remove(&id)
                    .ok_or(CoreError::NotFound { entity: ENTITY, id })?;
                check_version(&item, entry.version)?;
                let before = super::stock_item(
                    item,
                    places.remove(&id).unwrap_or_default(),
                    balances.remove(&id).unwrap_or_default(),
                    // При массовом перемещении нужны только остатки.
                    Vec::new(),
                );
                let n = at(&before, None).unplaced;
                if n == 0 {
                    return Err(invalid("quantity", "not_enough_stock"));
                }
                let old = at(&before, target);
                rows.push(stock_balance::ActiveModel {
                    stock_item_id: Set(id),
                    service_point_id: Set(cmd.service_point_id),
                    unplaced: Set(old.unplaced + n),
                    restock_threshold: Set(old.restock_threshold),
                });
                entries.push(NewAuditEntry {
                    action: "stock.transferred",
                    order_id: None,
                    client_id: None,
                    stock_item_id: Some(id),
                    summary: format!("Перемещено {n} шт. — «Без точки» → «{label}»"),
                    details: Some(json!({"from":null,"to":target,"quantity":n})),
                });
            }
            save_rows(&tx, rows).await?;
            record_transfers(&tx, now, actor, entries).await?;
        }
        tx.commit().await?;
        self.stock_changes.send_replace(());
        Ok(())
    }
}
