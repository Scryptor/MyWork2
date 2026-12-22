//! Склад: позиции (`items`) — типы API, проверки и выводимое наименование; фото позиций
//! (`photos`); запчасти заказа — списание и возврат (`parts`).

mod balance_filter;
mod balances;
mod catalog;
mod categories;
mod compatibility;
pub use balances::{StockBalance, StockBalanceUpdate, StockPointAssignment, StockTransfer};
mod distribution;
mod entry;
pub use entry::{StockEntryCommand, StockEntryPurchase, StockEntryResult, StockOfferRef};
mod items;
mod load;
pub(crate) mod operations;
mod parts;
mod photos;
mod places;
pub(crate) use places::resolve_cell;
pub(crate) mod racks;

pub use catalog::{
    StockItemRef, StockOffer, StockOfferLink, StockOfferLinkState, StockOfferPage, StockOfferPatch,
    StockOfferQuery,
};
pub(crate) use categories::validate_name;
pub use categories::{NewStockCategory, StockCategories, StockCategory, StockCategoryPatch};
pub use distribution::{
    StockDistribution, StockDistributionGroup, StockDistributionItem, StockDistributionRequest,
    StockDistributionTarget,
};
pub use load::{
    StockLoadAction, StockLoadBatch, StockLoadBatchRow, StockLoadCategoryChoice, StockLoadCell,
    StockLoadChoice, StockLoadExisting, StockLoadField, StockLoadInput, StockLoadIssue,
    StockLoadItemChoice, StockLoadItemMatch, StockLoadItemMatches, StockLoadOfferChoice,
    StockLoadOfferMatch, StockLoadOfferMatches, StockLoadOptions, StockLoadPreview,
    StockLoadResult, StockLoadResultRow, StockLoadReview, StockLoadRow, StockLoadStatus,
    StockLoadSummary, StockSourceCell, StockSourceCellKind, StockSourceDelimiter,
    StockSourceEncoding, StockSourceFormat, StockSourceOptions, StockSourceRow, StockSourceTable,
};
pub use operations::{
    StockLot, StockOpenReturn, StockOperation, StockOperationCommand, StockPayment,
};
pub use parts::{NewOrderPart, OrderPart, OrderParts};
pub use racks::{NewStockRack, StockCell, StockRack, StockRackPatch};

use chrono::NaiveDateTime;
use mw_db::entity::stock_item;
use mw_domain::money::Money;
use mw_domain::stock::{MAX_STOCK_PRICE, MAX_STOCK_QUANTITY, StockNameParts, needs_restock};
use mw_domain::validation::FieldError;
use sea_orm::ConnectionTrait;
use serde::{Deserialize, Serialize};

use crate::CoreError;

/// Название сущности в ошибках «не найдено» и «изменена другим пользователем».
const ENTITY: &str = "позиция склада";

/// Наибольшая длина наименования и каждого из пяти полей позиции, знаков.
const MAX_TEXT_CHARS: usize = 200;
/// Наибольшая длина примечания позиции, знаков.
const MAX_NOTE_CHARS: usize = 2000;

pub(super) fn validate_text(errors: &mut Vec<FieldError>, field: &str, value: &str) {
    let limit = if field == "category_path" {
        1000
    } else {
        MAX_TEXT_CHARS
    };
    if value.chars().nth(limit).is_some() {
        errors.push(FieldError::with_message(
            field,
            "too_long",
            format!("Введите не больше {limit} знаков"),
        ));
    } else if value.contains('\0') {
        // PostgreSQL не принимает этот символ в текстовых полях.
        errors.push(FieldError::with_message(
            field,
            "invalid",
            "Удалите нулевой символ из текста",
        ));
    }
}

fn validate_search_text(fields: &[(&str, &str)]) -> Result<(), CoreError> {
    let mut errors = Vec::new();
    for &(field, text) in fields {
        validate_text(&mut errors, field, text);
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(CoreError::Validation(errors))
    }
}

/// Исходные длинные поля позиции из MyWork 2. Поле в пределах обычной длины не передаётся.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ts_rs::TS, utoipa::ToSchema)]
pub struct StockOriginalText {
    #[schema(required = true)]
    pub name: Option<String>,
    #[schema(required = true)]
    pub note: Option<String>,
}

/// Дополнительное устройство, к которому подходит запчасть.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StockCompatibleDevice {
    pub brand: String,
    pub model: String,
}

/// Позиция склада.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct StockItem {
    /// Номер позиции («Арт.»).
    pub id: i64,
    /// Категория позиции. Не зависит от мест хранения и полей подбора запчасти.
    #[serde(default)]
    #[schema(required = true)]
    pub category_id: Option<i64>,
    /// Наименование, как его ввели; пусто — выводится из полей позиции.
    pub name: String,
    /// Наименование для показа: введённое, иначе «тип запчасти, тип устройства, бренд, модель,
    /// цвет», иначе «Позиция №…».
    pub display_name: String,
    /// Тип устройства.
    pub device_type: String,
    /// Тип запчасти.
    pub part_type: String,
    /// Бренд.
    pub brand: String,
    /// Модель.
    pub model: String,
    /// Совместимые устройства, кроме основной пары бренда и модели.
    #[serde(default)]
    #[schema(required = true)]
    pub compatibility: Vec<StockCompatibleDevice>,
    /// Цвет.
    pub color: String,
    /// Примечание.
    pub note: String,
    /// Остаток, штук.
    pub quantity: i64,
    /// Цена за штуку («сколько стоит вам»), в копейках.
    pub price: Money,
    /// «Докупить при»: порог остатка; 0 — не напоминать.
    pub restock_threshold: i64,
    /// Остаток ниже порога «Докупить при».
    pub needs_restock: bool,
    /// Когда добавлена (местное время предприятия).
    pub created_at: NaiveDateTime,
    /// Когда изменена (местное время предприятия).
    pub updated_at: NaiveDateTime,
    /// Версия записи для проверки конфликтов правок.
    pub version: i64,
    /// Где лежит: ячейки по порядку кодов.
    pub places: Vec<StockPlace>,
    /// Остаток каждой точки с учётом ячеек. Строка без точки включает только нераспределённое.
    #[serde(default)]
    #[schema(required = true)]
    pub balances: Vec<StockBalance>,
    /// Сколько штук не разложено по ячейкам: остаток минус сумма мест.
    pub unplaced: i64,
}

/// Место позиции: сколько штук лежит в ячейке шкафа.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct StockPlace {
    /// Точка шкафа.
    #[serde(default)]
    #[schema(required = true)]
    pub service_point_id: Option<i64>,
    /// Номер шкафа.
    pub rack_id: i64,
    /// Номер полки, с 1.
    pub shelf: i32,
    /// Номер ячейки на полке, с 1.
    pub cell: i32,
    /// Код ячейки, например `B-2-4`.
    pub code: String,
    /// Сколько штук лежит в ячейке.
    pub quantity: i64,
}

/// Ячейка шкафа.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(deny_unknown_fields)]
pub struct StockCellRef {
    /// Номер шкафа.
    pub rack_id: i64,
    /// Номер полки, с 1.
    pub shelf: i32,
    /// Номер ячейки на полке, с 1.
    pub cell: i32,
}

/// Положить штуки из «Не разложено» в ячейку.
/// Версия позиции должна совпадать с той, для которой подтверждена раскладка.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(deny_unknown_fields)]
pub struct StockPut {
    /// Точка свободного остатка. 0 — явно без точки.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub service_point_id: Option<i64>,
    /// Ячейка.
    pub place: StockCellRef,
    /// Сколько штук положить, не больше остатка без ячейки.
    pub quantity: i64,
    pub version: i64,
}

/// Переложить штуки из одной ячейки в другую.
/// Версия позиции должна совпадать с той, для которой подтверждено перемещение.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(deny_unknown_fields)]
pub struct StockMove {
    /// Откуда.
    pub from: StockCellRef,
    /// Куда.
    pub to: StockCellRef,
    /// Сколько штук переложить, не больше остатка в `from`.
    pub quantity: i64,
    pub version: i64,
}

/// Позиция из строки БД и её мест (уже по порядку кодов).
pub(crate) fn stock_item(
    m: stock_item::Model,
    places: Vec<StockPlace>,
    loose: Vec<mw_db::entity::stock_balance::Model>,
    compatibility: Vec<StockCompatibleDevice>,
) -> StockItem {
    let placed: i64 = places.iter().map(|p| p.quantity).sum();
    StockItem {
        display_name: display_name(&m),
        needs_restock: needs_restock(m.quantity, m.restock_threshold),
        unplaced: (m.quantity - placed).max(0),
        balances: balances::summarize(m.quantity, &places, loose),
        places,
        id: m.id,
        category_id: m.category_id,
        name: m.name,
        device_type: m.device_type,
        part_type: m.part_type,
        brand: m.brand,
        model: m.model,
        compatibility,
        color: m.color,
        note: m.note,
        quantity: m.quantity,
        price: Money::from_kopecks(m.price),
        restock_threshold: m.restock_threshold,
        created_at: m.created_at,
        updated_at: m.updated_at,
        version: m.version,
    }
}

/// Новая позиция склада. Не переданное поле — пустое (ноль).
#[derive(
    Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(default, deny_unknown_fields)]
pub struct NewStockItem {
    /// Без ячейки по умолчанию 0 (без точки). При выборе ячейки пропустите поле или укажите точку шкафа.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false, default = 0)]
    pub service_point_id: Option<i64>,
    /// Категория. Если не выбрана, позиция появится в разделе «Без категории».
    pub category_id: Option<i64>,
    /// Наименование; пусто — выводится из полей позиции.
    pub name: String,
    /// Тип устройства.
    pub device_type: String,
    /// Тип запчасти.
    pub part_type: String,
    /// Бренд.
    pub brand: String,
    /// Модель.
    pub model: String,
    /// До 200 дополнительных устройств. У каждой пары заполнены оба поля.
    pub compatibility: Vec<StockCompatibleDevice>,
    /// Цвет.
    pub color: String,
    /// Примечание.
    pub note: String,
    /// Остаток, штук: 0…1 000 000.
    pub quantity: i64,
    /// Цена за штуку, в копейках: 0…10 000 000 ₽.
    pub price: Money,
    /// «Докупить при»: 0…1 000 000; 0 — не напоминать.
    pub restock_threshold: i64,
    /// Ячейка, куда сразу лечь всему остатку; при остатке 0 игнорируется.
    pub place: Option<StockCellRef>,
}

/// Частичная правка позиции склада; отсутствующее поле не меняется.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct StockItemPatch {
    /// Категория позиции. Явный `null` снимает привязку.
    #[serde(default, deserialize_with = "crate::patch::nullable")]
    pub category_id: Option<Option<i64>>,
    /// Наименование; пустая строка — выводить из полей позиции.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub name: Option<String>,
    /// Тип устройства.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub device_type: Option<String>,
    /// Тип запчасти.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub part_type: Option<String>,
    /// Бренд.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub brand: Option<String>,
    /// Модель.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub model: Option<String>,
    /// Заменить список дополнительных устройств. Пустой список снимает все связи.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub compatibility: Option<Vec<StockCompatibleDevice>>,
    /// Цвет.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub color: Option<String>,
    /// Примечание.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub note: Option<String>,
    /// Остаток, штук: 0…1 000 000.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub quantity: Option<i64>,
    /// Цена за штуку, в копейках: 0…10 000 000 ₽.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub price: Option<Money>,
    /// «Докупить при»: 0…1 000 000; 0 — не напоминать.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub restock_threshold: Option<i64>,
}

/// Поле сортировки списка склада.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum StockSortField {
    /// Номер позиции.
    Id,
    /// Выводимое наименование (по умолчанию).
    #[default]
    Name,
    /// Остаток.
    Quantity,
    /// Цена за штуку.
    Price,
}

/// Порядок списка склада; равные — по наименованию, затем по номеру.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StockSort {
    pub field: StockSortField,
    pub descending: bool,
}

/// Условия списка склада.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StockFilter {
    /// Номер точки, 0 — без точки. По умолчанию весь склад.
    pub service_point_id: Option<i64>,
    /// Только указанная категория и все её подкатегории.
    pub category_id: Option<i64>,
    /// Только позиции без категории.
    pub uncategorized: bool,
    /// Есть хотя бы одна штука без ячейки.
    pub unplaced_only: bool,
    /// Нулевой остаток.
    pub out_of_stock: bool,
    /// Слова поиска (все должны найтись); одно целое число находит ещё позицию с этим номером.
    /// Пусто — все позиции.
    pub query: String,
    /// Искать только среди удалённых позиций.
    pub deleted: bool,
    /// Точное совпадение бренда и модели после нормализации, если они заданы.
    pub brand: Option<String>,
    pub model: Option<String>,
    /// Только «Докупить»: остаток ниже порога.
    pub restock: bool,
    /// Код шкафа или ячейки (явный): только позиции оттуда, слова `query` действуют вместе с ним.
    pub place: Option<String>,
    /// Не узнавать код места в `query`: искать его как слова.
    pub as_text: bool,
    pub sort: StockSort,
}

impl StockFilter {
    fn validate_text(&self) -> Result<(), CoreError> {
        validate_search_text(&[
            ("query", &self.query),
            ("place", self.place.as_deref().unwrap_or_default()),
            ("brand", self.brand.as_deref().unwrap_or_default()),
            ("model", self.model.as_deref().unwrap_or_default()),
        ])
    }
}

/// Ответ поиска склада: страница и узнанное место.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StockListing {
    pub items: Vec<StockItem>,
    /// Сколько позиций подходит всего.
    pub total: u64,
    /// Канонический код узнанного места (шкаф или ячейка); иначе `None`.
    pub place: Option<String>,
}

/// Сводка склада.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct StockSummary {
    /// Сколько позиций надо докупить (остаток ниже порога «Докупить при»).
    pub restock: u64,
}

/// Выводимое наименование позиции (`mw_domain::stock::display_name`).
pub(crate) fn display_name(m: &stock_item::Model) -> String {
    let parts = StockNameParts {
        part_type: &m.part_type,
        device_type: &m.device_type,
        brand: &m.brand,
        model: &m.model,
        color: &m.color,
    };
    mw_domain::stock::display_name(&m.name, &parts, m.id)
}

/// При записи отличаем удалённую позицию от номера, которого нет на складе.
async fn live_item(conn: &impl ConnectionTrait, id: i64) -> Result<stock_item::Model, CoreError> {
    let item = items::load(conn, id).await?;
    require_live(&item)?;
    Ok(item)
}

fn require_live(item: &stock_item::Model) -> Result<(), CoreError> {
    if item.deleted_at.is_some() {
        return Err(deleted_error());
    }
    Ok(())
}

fn deleted_error() -> CoreError {
    CoreError::Validation(vec![FieldError::new("id", "deleted")])
}

/// Проверяет позицию: только поля, для которых `checked(поле)` — правка не мешает старым значениям
/// вне пределов, если их не трогает. Наименование обязательно, если тронуто хоть одно его поле.
fn validate(
    m: &stock_item::Model,
    current: Option<&stock_item::Model>,
    checked: impl Fn(&str) -> bool,
) -> Result<(), CoreError> {
    let mut errors = Vec::new();
    // Поля наименования: если все пусты, позицию не назвать. Один список — и для
    // обязательности, и для длины.
    let name_fields = [
        ("name", &m.name),
        ("device_type", &m.device_type),
        ("part_type", &m.part_type),
        ("brand", &m.brand),
        ("model", &m.model),
        ("color", &m.color),
    ];
    if name_fields.iter().any(|(f, _)| checked(f))
        && name_fields.iter().all(|(_, v)| v.trim().is_empty())
    {
        errors.push(FieldError::required("name"));
    }
    for (field, value, max) in name_fields
        .iter()
        .map(|(f, v)| (*f, *v, MAX_TEXT_CHARS))
        .chain([("note", &m.note, MAX_NOTE_CHARS)])
    {
        if !checked(field) {
            continue;
        }
        let length = value.chars().count();
        if length > max {
            // Перенесённый текст можно исправлять по частям. После каждого сохранения
            // превышение разрешено только в пределах оставшейся длины.
            let previous = match (field, current) {
                ("name", Some(old)) => old.name.chars().count(),
                ("note", Some(old)) => old.note.chars().count(),
                _ => 0,
            };
            if length > previous {
                errors.push(FieldError::new(field, "too_long"));
            }
        }
    }
    let quantity = 0..=MAX_STOCK_QUANTITY;
    for (field, value, range) in [
        ("quantity", m.quantity, quantity.clone()),
        ("price", m.price, 0..=MAX_STOCK_PRICE.kopecks()),
        ("restock_threshold", m.restock_threshold, quantity),
    ] {
        if checked(field) && !range.contains(&value) {
            errors.push(FieldError::new(field, "out_of_range"));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(CoreError::Validation(errors))
    }
}
