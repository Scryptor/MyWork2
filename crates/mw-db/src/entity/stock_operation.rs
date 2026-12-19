use sea_orm::entity::prelude::*;

/// Снимок события. У отмены исходный вид и обратные знаки у delta, cash и loss.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "stock_operations")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub created_at: DateTime,
    pub stock_item_id: i64,
    pub item_name: String,
    pub point_id: i64,
    pub point: String,
    pub kind: String,
    pub quantity: i64,
    pub unit_price: i64,
    pub delta: i64,
    pub cash: i64,
    pub loss: i64,
    pub cash_entry_id: Option<i64>,
    pub settles_id: Option<i64>,
    pub reverses_id: Option<i64>,
    pub user_id: Option<i64>,
    pub employee: String,
    pub note: String,
    pub request_key: String,
    pub request_data: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
