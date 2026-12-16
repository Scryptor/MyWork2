use sea_orm::entity::prelude::*;

/// Дополнительная пара бренда и модели в порядке ввода.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "stock_compatibility")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub stock_item_id: i64,
    #[sea_orm(primary_key, auto_increment = false)]
    pub ordinal: i32,
    pub brand: String,
    pub model: String,
    pub brand_key: String,
    pub model_key: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
