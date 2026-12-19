use chrono::NaiveDateTime;
use mw_domain::money::Money;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use utoipa::ToSchema;

/// Поиск в справочнике и раздел «Поставщики» одной позиции.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StockOfferQuery {
    #[schema(max_length = 200)]
    pub query: String,
    /// Пропуск — все поставщики, пустая строка — «Без поставщика».
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false, max_length = 200)]
    pub supplier: Option<String>,
    /// По умолчанию в списке только действующие, в карточке — также скрытые.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub hidden: Option<bool>,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub linked: Option<bool>,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub stock_item_id: Option<i64>,
    pub limit: u64,
    pub offset: u64,
}

impl Default for StockOfferQuery {
    fn default() -> Self {
        Self {
            query: String::new(),
            supplier: None,
            hidden: None,
            linked: None,
            stock_item_id: None,
            limit: crate::PageRequest::default().limit,
            offset: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct StockOfferPage {
    pub items: Vec<StockOffer>,
    pub total: u64,
}

/// Сведения о позиции выдаются только в доступном сотруднику варианте.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StockOfferLinkState {
    Free,
    Live {
        id: i64,
        version: i64,
        display_name: String,
    },
    Deleted {
        id: i64,
    },
    Unavailable,
}

/// Цена поставщика независима от цены позиции. Нулевая цена отличается от отсутствующей.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct StockOffer {
    pub id: i64,
    pub supplier: String,
    pub sku: String,
    pub name: String,
    pub category_path: String,
    pub part_type: String,
    pub device_type: String,
    pub brand: String,
    pub model: String,
    pub color: String,
    #[schema(required = true)]
    pub price: Option<Money>,
    pub link: StockOfferLinkState,
    pub hidden: bool,
    pub version: i64,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

/// Частичная правка предложения. Для изменения связи есть отдельная команда.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct StockOfferPatch {
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub supplier: Option<String>,
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub sku: Option<String>,
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub category_path: Option<String>,
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub part_type: Option<String>,
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub device_type: Option<String>,
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub brand: Option<String>,
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub model: Option<String>,
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub color: Option<String>,
    /// null снимает цену.
    #[serde(default, deserialize_with = "crate::patch::nullable")]
    pub price: Option<Option<Money>>,
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub hidden: Option<bool>,
}

/// Подтверждённая сотрудником версия складской позиции.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StockItemRef {
    pub id: i64,
    pub version: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StockOfferLink {
    /// Версия предложения.
    pub version: i64,
    /// Укажите позицию для связи или явно передайте null для отвязки.
    #[serde(deserialize_with = "crate::patch::required_nullable")]
    #[schema(required = true)]
    pub target: Option<StockItemRef>,
}
