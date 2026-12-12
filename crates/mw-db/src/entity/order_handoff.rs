use sea_orm::entity::prelude::*;

/// Приём или выдача. Имя и номер сотрудника хранятся в связанной записи журнала.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "order_handoffs")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub audit_id: i64,
    pub order_id: i64,
    pub kind: String,
    pub at: DateTime,
    pub point_id: Option<i64>,
    /// Версия заказа после всех изменений при выдаче.
    pub issue_version: Option<i64>,
    pub cancelled_by_audit_id: Option<i64>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
