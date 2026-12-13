use sea_orm::entity::prelude::*;

/// Сведения об исходном списании для проверки запоздалого повтора после возврата.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "returned_part_requests")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub order_id: i64,
    #[sea_orm(primary_key, auto_increment = false)]
    pub request_key: String,
    pub stock_item_id: i64,
    pub quantity: i64,
    /// Точка, с которой списана запчасть. У старых строк неизвестна.
    pub service_point_id: Option<i64>,
    pub added_by_id: Option<i64>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
