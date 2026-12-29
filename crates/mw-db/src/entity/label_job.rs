use sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "label_jobs")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub request_key: String,
    pub fingerprint: String,
    pub owner_id: i64,
    pub author_name: String,
    pub printer_id: i64,
    pub printer_name: String,
    pub printer_version: i64,
    pub local: bool,
    pub profile: String,
    pub request: String,
    pub digest: String,
    pub count: i64,
    pub status: String,
    pub reason: String,
    pub created_at: DateTime,
    pub modified_utc: i64,
    pub hidden: bool,
}
#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}
impl ActiveModelBehavior for ActiveModel {}
