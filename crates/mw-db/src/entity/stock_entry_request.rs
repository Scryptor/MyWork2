use sea_orm::entity::prelude::*;

/// Результат команды для повтора после обрыва связи. Исходные строки прайса не храним.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "stock_entry_requests")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub request_key: String,
    pub kind: String,
    pub user_id: Option<i64>,
    pub fingerprint: String,
    pub result_json: String,
    pub created_at: DateTime,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
