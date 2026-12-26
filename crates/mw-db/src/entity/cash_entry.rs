use sea_orm::entity::prelude::*;

/// День движения и момент записи различаются. Точка 0 — общая касса без филиала.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "cash_entries")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub kind: String,
    pub day: Date,
    pub payment_time: Option<Time>,
    pub point_id: i64,
    pub target_point_id: Option<i64>,
    pub method: Option<String>,
    /// Изменение в исходной точке, в копейках. У отметок смены ноль.
    pub amount: i64,
    pub category: String,
    pub contact: String,
    pub note: String,
    pub employee: String,
    pub user_id: Option<i64>,
    pub received_by: String,
    pub created_at: DateTime,
    pub order_id: Option<i64>,
    pub warranty_order_id: Option<i64>,
    /// Ссылка на существующую оплату. Сумма и номер заказа остаются при её отмене.
    pub payment_id: Option<i64>,
    pub related_id: Option<i64>,
    pub estimated: bool,
    pub expected: Option<i64>,
    pub counted: Option<i64>,
    pub request_key: Option<String>,
    pub request_data: Option<String>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
