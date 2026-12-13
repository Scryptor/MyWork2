use sea_orm::entity::prelude::*;

/// Остаток вне ячеек и местный порог. Нулевую строку сохраняем для «Докупить».
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "stock_balances")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub stock_item_id: i64,
    #[sea_orm(primary_key, auto_increment = false)]
    pub service_point_id: i64,
    pub unplaced: i64,
    pub restock_threshold: Option<i64>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
