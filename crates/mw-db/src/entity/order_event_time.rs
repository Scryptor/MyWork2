use sea_orm::entity::prelude::*;

/// Фактическое время перехода без изменения исходной записи журнала.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "order_event_times")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub audit_id: i64,
    pub order_id: i64,
    pub at: DateTime,
    /// Именно этот переход установил дату выдачи, и связь ещё не снята.
    pub linked_issue: bool,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
