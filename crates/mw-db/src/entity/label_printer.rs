use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "label_printers")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub name: String,
    pub station: String,
    pub shared: bool,
    pub emulator: bool,
    pub profile: String,
    pub version: i64,
    pub paused: bool,
    pub pending: String,
    pub retired: bool,
    pub system_driver: bool,
}
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}
impl ActiveModelBehavior for ActiveModel {}
