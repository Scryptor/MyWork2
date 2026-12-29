use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "label_bindings")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub printer_id: i64,
    pub verifier: String,
    pub device_key: String,
    pub seen_utc: i64,
    pub state: String,
    pub detail: String,
}
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}
impl ActiveModelBehavior for ActiveModel {}
