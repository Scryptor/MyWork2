//! Единственный дом построителей `search_text` и переиндексации.
//!
//! Любая правка построителей или `mw_domain::search::normalize_search` обязана увеличить
//! `SEARCH_INDEX_VERSION`: при открытии `Core` устаревший индекс пересчитывается сам.

use std::collections::HashMap;

use mw_db::entity::{client, client_phone, order, setting, stock_compatibility, stock_item};
use mw_domain::permission::Permission;
use mw_domain::search::{index_text, normalize_search, partner_number_key};
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, Set,
};
use serde_json::{Value, json};

use crate::core::begin_write_on;
use crate::settings::put;
use crate::{Actor, Core, CoreError, NewAuditEntry, StockCompatibleDevice, write_audit};

/// Версия правил построения индекса: 1 — планы 1–2 (без NFC, один телефон клиента),
/// 2 — NFC и все телефоны клиента, 3 — ключи сортировки и фильтров заказа,
/// 4 — ключ имени клиента (`name_key`), 5 — позиции склада, 6 — поля справочника клиентов,
/// 7 — номер заказа партнёра или совместимые устройства в отдельных ветках,
/// 8 — оба изменения вместе с ключами подбора запчастей,
/// 9 — выполненные работы и внутренний комментарий заказа,
/// 10 — ограничение длины ключа сортировки наименования склада.
pub const SEARCH_INDEX_VERSION: i64 = 10;

/// Ключ настройки с версией сохранённого индекса (не входит в `AppSettings`).
const VERSION_KEY: &str = "search_index_version";

/// Сколько строк пришлось переписать при переиндексации.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReindexStats {
    pub clients: u64,
    pub orders: u64,
    pub stock_items: u64,
}

/// Текст для поиска по клиенту: ФИО и все номера.
pub(crate) fn client_search_text(full_name: &str, phones: &[String]) -> String {
    let mut parts: Vec<&str> = vec![full_name];
    parts.extend(phones.iter().map(String::as_str));
    index_text(&parts)
}

/// Дополнительные поля видны в справочнике. Поиск заказов не должен раскрывать
/// адреса и заметки, когда у сотрудника нет доступа к клиентам.
pub(crate) fn client_directory_text(
    address: &str,
    note: &str,
    source: &str,
    phones: &[crate::ClientPhone],
    blacklisted: bool,
) -> String {
    let mut parts = vec![address, note, source];
    parts.extend(phones.iter().map(|p| p.note.as_str()));
    if blacklisted {
        parts.push("Чёрный список");
    }
    index_text(&parts)
}

/// Текст для поиска по заказу (без данных клиента: поиск соединяет таблицы).
pub(crate) fn order_search_text(m: &order::Model) -> String {
    index_text(&[
        &m.id.to_string(),
        m.partner_order_number.as_deref().unwrap_or_default(),
        &m.device_type,
        &m.brand,
        &m.model,
        &m.serial,
        &m.barcode,
        &m.malfunction,
        &m.work_done,
        &m.internal_comment,
        &m.color,
    ])
}

/// Заполняет ключи поиска, сортировки и фильтров заказа.
pub(crate) fn set_order_keys(m: &mut order::Model) {
    m.partner_order_number_key =
        partner_number_key(m.partner_order_number.as_deref().unwrap_or_default());
    m.device_type_key = normalize_search(&m.device_type);
    m.brand_key = normalize_search(&m.brand);
    m.model_key = normalize_search(&m.model);
    m.master_key = normalize_search(&m.master);
}

/// Общий текст поиска включает дополнительные устройства. Сортировка остаётся по наименованию.
pub(crate) fn set_stock_keys(m: &mut stock_item::Model, devices: &[StockCompatibleDevice]) {
    let display = crate::stock::display_name(m);
    let mut fields: Vec<&str> = vec![
        &display,
        &m.name,
        &m.part_type,
        &m.device_type,
        &m.brand,
        &m.model,
        &m.color,
        &m.note,
    ];
    for pair in devices {
        fields.extend([pair.brand.as_str(), pair.model.as_str()]);
    }
    m.search_text = index_text(&fields);
    // В старой базе модель может занимать тысячи знаков, больше строки индекса
    // PostgreSQL. Отбор по полному тексту выше и ключи подбора не сокращаем.
    m.name_key = normalize_search(&display).chars().take(256).collect();
    m.brand_key = normalize_search(&m.brand);
    m.model_key = normalize_search(&m.model);
}

#[derive(Default)]
struct CompatibleDevices {
    pairs: Vec<StockCompatibleDevice>,
    changed: bool,
}

async fn reindex_devices(
    conn: &impl ConnectionTrait,
) -> Result<HashMap<i64, CompatibleDevices>, CoreError> {
    let mut devices = HashMap::<i64, CompatibleDevices>::new();
    let rows = stock_compatibility::Entity::find()
        .order_by_asc(stock_compatibility::Column::StockItemId)
        .order_by_asc(stock_compatibility::Column::Ordinal)
        .all(conn)
        .await?;
    for row in rows {
        let entry = devices.entry(row.stock_item_id).or_default();
        let brand_key = normalize_search(&row.brand);
        let model_key = normalize_search(&row.model);
        if brand_key != row.brand_key || model_key != row.model_key {
            stock_compatibility::ActiveModel {
                stock_item_id: Set(row.stock_item_id),
                ordinal: Set(row.ordinal),
                brand_key: Set(brand_key),
                model_key: Set(model_key),
                ..Default::default()
            }
            .update(conn)
            .await?;
            entry.changed = true;
        }
        entry.pairs.push(StockCompatibleDevice {
            brand: row.brand,
            model: row.model,
        });
    }
    Ok(devices)
}

/// Пересчитывает `search_text` всех клиентов, заказов и позиций склада, пишет только отличающиеся
/// строки.
pub(crate) async fn reindex_all(conn: &impl ConnectionTrait) -> Result<ReindexStats, CoreError> {
    let mut phones: HashMap<i64, Vec<crate::ClientPhone>> = HashMap::new();
    let rows = client_phone::Entity::find()
        .order_by_asc(client_phone::Column::ClientId)
        .order_by_asc(client_phone::Column::Position)
        .all(conn)
        .await?;
    for r in rows {
        phones
            .entry(r.client_id)
            .or_default()
            .push(crate::ClientPhone {
                phone: r.phone,
                note: r.note,
            });
    }

    let mut stats = ReindexStats {
        clients: 0,
        orders: 0,
        stock_items: 0,
    };
    for c in client::Entity::find().all(conn).await? {
        let list = phones.get(&c.id).map(Vec::as_slice).unwrap_or(&[]);
        let text = crate::clients::search_text(&c.full_name, list);
        let directory = client_directory_text(&c.address, &c.note, &c.source, list, c.blacklisted);
        let name_key = normalize_search(&c.full_name);
        if text != c.search_text || directory != c.directory_text || name_key != c.name_key {
            client::Entity::update_many()
                .col_expr(client::Column::SearchText, Expr::value(text))
                .col_expr(client::Column::DirectoryText, Expr::value(directory))
                .col_expr(client::Column::NameKey, Expr::value(name_key))
                .filter(client::Column::Id.eq(c.id))
                .exec(conn)
                .await?;
            stats.clients += 1;
        }
    }
    for o in order::Entity::find().all(conn).await? {
        let mut fresh = o.clone();
        fresh.search_text = order_search_text(&o);
        set_order_keys(&mut fresh);
        if fresh != o {
            order::Entity::update_many()
                .col_expr(order::Column::SearchText, Expr::value(fresh.search_text))
                .col_expr(
                    order::Column::PartnerOrderNumberKey,
                    Expr::value(fresh.partner_order_number_key),
                )
                .col_expr(
                    order::Column::DeviceTypeKey,
                    Expr::value(fresh.device_type_key),
                )
                .col_expr(order::Column::BrandKey, Expr::value(fresh.brand_key))
                .col_expr(order::Column::ModelKey, Expr::value(fresh.model_key))
                .col_expr(order::Column::MasterKey, Expr::value(fresh.master_key))
                .filter(order::Column::Id.eq(o.id))
                .exec(conn)
                .await?;
            stats.orders += 1;
        }
    }
    let mut devices = reindex_devices(conn).await?;
    for item in stock_item::Entity::find().all(conn).await? {
        let extra = devices.remove(&item.id).unwrap_or_default();
        let mut fresh = item.clone();
        set_stock_keys(&mut fresh, &extra.pairs);
        let changed = fresh != item;
        if changed {
            stock_item::Entity::update_many()
                .col_expr(
                    stock_item::Column::SearchText,
                    Expr::value(fresh.search_text),
                )
                .col_expr(stock_item::Column::NameKey, Expr::value(fresh.name_key))
                .col_expr(stock_item::Column::BrandKey, Expr::value(fresh.brand_key))
                .col_expr(stock_item::Column::ModelKey, Expr::value(fresh.model_key))
                .filter(stock_item::Column::Id.eq(item.id))
                .exec(conn)
                .await?;
        }
        if changed || extra.changed {
            stats.stock_items += 1;
        }
    }
    Ok(stats)
}

/// Вызывается из `Core::open`: если версия индекса в базе другая, пересчитывает его и
/// записывает версию в одной транзакции. Журнал не пишется.
pub(crate) async fn ensure_index(db: &sea_orm::DatabaseConnection) -> Result<(), CoreError> {
    let tx = begin_write_on(db).await?;
    let stored = setting::Entity::find_by_id(VERSION_KEY)
        .one(&tx)
        .await?
        .and_then(|r| serde_json::from_str::<Value>(&r.value).ok())
        .and_then(|v| v.as_i64());
    if stored != Some(SEARCH_INDEX_VERSION) {
        reindex_all(&tx).await?;
        put(&tx, VERSION_KEY, &json!(SEARCH_INDEX_VERSION)).await?;
    }
    tx.commit().await?;
    Ok(())
}

impl Core {
    /// Ручная переиндексация поиска.
    pub async fn reindex_search(&self, actor: &Actor) -> Result<ReindexStats, CoreError> {
        actor.require(Permission::SettingsManage)?;
        let tx = self.begin_write().await?;
        let stats = reindex_all(&tx).await?;
        put(&tx, VERSION_KEY, &json!(SEARCH_INDEX_VERSION)).await?;
        write_audit(
            &tx,
            self.now(),
            actor,
            NewAuditEntry {
                action: "search.reindexed",
                order_id: None,
                client_id: None,
                stock_item_id: None,
                summary: format!(
                    "Поиск переиндексирован: клиентов {}, заказов {}, позиций склада {}",
                    stats.clients, stats.orders, stats.stock_items
                ),
                details: Some(json!({
                    "clients": stats.clients,
                    "orders": stats.orders,
                    "stock_items": stats.stock_items,
                })),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(stats)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ClientRef, NewClient, NewOrder, OrderFilter, OrderPatch, SystemClock};
    use std::sync::Arc;

    #[tokio::test]
    async fn v8_orders_reindex_work_and_internal_comment_on_open() -> Result<(), CoreError> {
        for (label, db) in mw_db::testing::all_backends().await {
            let core = Core::open(db.clone(), Arc::new(SystemClock), "UTC").await?;
            let admin = Actor::unrestricted("Тест");
            let order = core
                .create_order(
                    &admin,
                    NewOrder {
                        client: ClientRef::New(NewClient {
                            full_name: "Тестовый клиент".into(),
                            ..Default::default()
                        }),
                        device_type: "Телефон".into(),
                        brand: "Бренд".into(),
                        model: "Пример".into(),
                        malfunction: "Не включается".into(),
                        internal_comment: "Вызвать курьера".into(),
                        ..Default::default()
                    },
                )
                .await?;
            let updated = core
                .update_order(
                    &admin,
                    order.id,
                    order.version,
                    OrderPatch {
                        work_done: Some("Замена экрана".into()),
                        ..Default::default()
                    },
                )
                .await?;
            let tx = core.begin_write().await?;
            order::Entity::update_many()
                .col_expr(order::Column::SearchText, Expr::value("старый индекс"))
                .filter(order::Column::Id.eq(order.id))
                .exec(&tx)
                .await?;
            put(&tx, VERSION_KEY, &json!(8)).await?;
            tx.commit().await?;
            let reopened = Core::open(db, Arc::new(SystemClock), "UTC").await?;
            let rows = reopened
                .list_orders(
                    &admin,
                    &OrderFilter {
                        query: "КУРЬЕРА экран".into(),
                        ..Default::default()
                    },
                    Default::default(),
                    10,
                    0,
                )
                .await?;
            assert_eq!(rows.total, 1, "{label}");
            assert_eq!(
                (rows.items[0].id, rows.items[0].version),
                (order.id, updated.version)
            );
        }
        Ok(())
    }
}
