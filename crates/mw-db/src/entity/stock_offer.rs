use sea_orm::entity::prelude::*;

/// Предложение поставщика с необязательной привязкой к позиции склада.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "stock_offers")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub supplier: String,
    pub supplier_key: String,
    pub sku: String,
    pub identity_kind: String,
    pub identity_key: String,
    pub name: String,
    pub name_key: String,
    pub category_path: String,
    pub part_type: String,
    pub device_type: String,
    pub brand: String,
    pub model: String,
    pub color: String,
    pub search_text: String,
    /// Цена поставщика в копейках. Отсутствие цены отличается от нулевой цены.
    pub price: Option<i64>,
    pub stock_item_id: Option<i64>,
    pub hidden: bool,
    pub version: i64,
    pub created_at: DateTime,
    pub updated_at: DateTime,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
