//! Вход хранит исходный текст без преобразования чисел в браузере.
//! В ответе только решения и сведения, которых у сотрудника ещё не было.
use mw_domain::money::Money;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use utoipa::ToSchema;

use super::StockSourceCellKind;
use crate::stock::{StockItemRef, StockOfferLinkState};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StockLoadInput {
    pub options: StockLoadOptions,
    #[schema(min_items = 1, max_items = 50000)]
    pub rows: Vec<StockLoadRow>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct StockLoadOptions {
    pub catalog: bool,
    pub stock: bool,
    #[schema(max_length = 200)]
    pub supplier: String,
    /// Пропуск или ноль — без точки.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub service_point_id: Option<i64>,
    /// Общая категория применяется только к пустому пути.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub category_id: Option<i64>,
    pub use_price: bool,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS, ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum StockLoadField {
    Name,
    Sku,
    CategoryPath,
    PartType,
    DeviceType,
    Brand,
    Model,
    Color,
    Price,
}

/// Признак назначенной ячейки. Для обычного текста запись можно опустить.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StockLoadCell {
    pub field: StockLoadField,
    pub kind: StockSourceCellKind,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub currency: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct StockLoadRow {
    /// Не меняется после удаления заголовка, пропусков и разбивки на части.
    #[schema(minimum = 1, maximum = 50001)]
    pub source_row: u32,
    pub name: String,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub sku: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub category_path: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub part_type: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub device_type: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub brand: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub model: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub color: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub price: Option<String>,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false, max_items = 9)]
    pub cells: Option<Vec<StockLoadCell>>,
    /// Пропуск при первой проверке означает автоматический выбор.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub choice: Option<StockLoadChoice>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct StockLoadChoice {
    pub offer: StockLoadOfferChoice,
    pub stock: StockLoadItemChoice,
    pub category: StockLoadCategoryChoice,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub confirm_numeric_sku: Option<bool>,
    /// Создать по сохранённым полям без обновления предложения.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub use_saved: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum StockLoadOfferChoice {
    #[default]
    Auto,
    Skip,
    Insert,
    /// Только непустые изменившиеся поля. Артикул меняют в справочнике.
    Update(Vec<StockLoadField>),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum StockLoadItemChoice {
    #[default]
    Auto,
    Skip,
    Create,
    CreateSeparate,
    Link(StockItemRef),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum StockLoadCategoryChoice {
    #[default]
    Auto,
    None,
    Id(i64),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StockLoadStatus {
    Ready,
    #[default]
    Skipped,
    Empty,
    Invalid,
    Duplicate,
    Conflict,
    Compare,
    Hidden,
    Linked,
    Unchanged,
    NoAccess,
}

/// Доступные варианты без пропуска. Связь и отдельное создание всегда требуют подтверждения.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StockLoadAction {
    Insert,
    Update,
    UseSaved,
    Create,
    CreateSeparate,
    Link,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct StockLoadIssue {
    pub field: String,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct StockLoadItemMatch {
    pub id: i64,
    pub version: i64,
    pub display_name: String,
    pub model: String,
    pub color: String,
    pub deleted: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct StockLoadItemMatches {
    pub total: u64,
    #[schema(max_items = 5)]
    pub examples: Vec<StockLoadItemMatch>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct StockLoadOfferMatch {
    pub id: i64,
    pub sku: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct StockLoadOfferMatches {
    pub total: u64,
    #[schema(max_items = 5)]
    pub examples: Vec<StockLoadOfferMatch>,
}

/// Состояние до обновления. Пропущенный текст совпадает с полем исходной
/// строки после удаления пробелов по краям. Пропущенная цена означает отсутствие цены.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[ts(optional_fields)]
pub struct StockLoadExisting {
    pub id: i64,
    pub version: i64,
    pub link: StockOfferLinkState,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub category_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub part_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub device_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub brand: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub price: Option<Money>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[ts(optional_fields)]
pub struct StockLoadReview {
    pub source_row: u32,
    pub status: StockLoadStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub allowed: Option<Vec<StockLoadAction>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub errors: Option<Vec<StockLoadIssue>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub duplicate_of: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub conflict_with: Option<u32>,
    /// Точное действующее предложение до правки, с доступными сведениями о связи.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub offer: Option<StockLoadExisting>,
    /// Что изменится при выборе соответствующих полей из строки.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub differences: Option<Vec<StockLoadField>>,
    /// У того же поставщика совпало наименование при другом ключе.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub similar: Option<StockLoadOfferMatches>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub matches: Option<StockLoadItemMatches>,
    /// Подтверждённая действующая позиция, даже если её нет среди первых пяти.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub target: Option<StockLoadItemMatch>,
    /// Цена исходной строки в копейках, включая явно указанный ноль.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub price: Option<Money>,
    /// Итоговое наименование новой позиции, если отличается от исходного после trim.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub item_name: Option<String>,
    /// Итоговая цена только при создании позиции.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub item_price: Option<Money>,
    /// Только для выбранной строки. Все три действия разрешены до конкретного значения.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub choice: Option<StockLoadChoice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub token: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct StockLoadSummary {
    pub selected: u32,
    pub insert_offers: u32,
    pub update_offers: u32,
    pub create_items: u32,
    pub link_existing: u32,
    /// Все строки без записи, включая пустые.
    pub skipped: u32,
    pub empty: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct StockLoadPreview {
    pub rows: Vec<StockLoadReview>,
    pub summary: StockLoadSummary,
    pub currency: String,
    #[schema(required = true)]
    pub pending_import_id: Option<i64>,
}

/// Строка с конкретным выбором из предпросмотра и его контрольным значением.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StockLoadBatchRow {
    pub row: StockLoadRow,
    pub token: String,
}

/// Одна атомарная часть загрузки. Передаются только строки с действиями.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StockLoadBatch {
    /// Общий номер для группировки частей в журнале. Отличается от ключа повтора.
    #[schema(min_length = 1, max_length = 64, pattern = "^[A-Za-z0-9-]+$")]
    pub load_id: String,
    #[schema(min_length = 1, max_length = 64, pattern = "^[A-Za-z0-9-]+$")]
    pub request_key: String,
    /// Номер части с единицы.
    #[schema(minimum = 1, maximum = 50000)]
    pub batch_no: u32,
    #[schema(minimum = 1, maximum = 50000)]
    pub batch_count: u32,
    pub options: StockLoadOptions,
    /// Подтверждение закрытия отложенного переноса при первом создании позиций.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub acknowledged_import_id: Option<i64>,
    #[schema(min_items = 1, max_items = 500)]
    pub rows: Vec<StockLoadBatchRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct StockLoadResultRow {
    pub source_row: u32,
    /// Созданное, изменённое или привязанное предложение.
    #[schema(required = true)]
    pub offer_id: Option<i64>,
    /// Только новая позиция или явно подтверждённая цель привязки.
    #[schema(required = true)]
    pub item_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct StockLoadResult {
    pub summary: StockLoadSummary,
    pub rows: Vec<StockLoadResultRow>,
}
