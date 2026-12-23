use sea_orm::entity::prelude::*;

/// Редакция осмотра. Цель отправителя отделена от выбранного сотрудником заказа.
/// У отклонённого отчёта остаются только реквизиты для сверки повторов.
#[derive(Clone, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "diagnostics")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub receipt: String,
    pub report_id: String,
    pub revision: i64,
    pub sha256: String,
    pub target_hash: String,
    pub source: String,
    pub state: String,
    pub size: i64,
    pub summary: Option<String>,
    pub target: Option<String>,
    pub order_id: Option<i64>,
    pub received_at: DateTime,
    pub received_utc: DateTime,
    pub decided_at: Option<DateTime>,
    pub decided_utc: Option<DateTime>,
    pub decided_by: Option<String>,
    pub note: Option<String>,
    pub version: i64,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

impl std::fmt::Debug for Model {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Diagnostic")
            .field("id", &self.id)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}
