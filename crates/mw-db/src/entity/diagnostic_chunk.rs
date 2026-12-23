use sea_orm::entity::prelude::*;

/// Последовательная часть исходного ZIP. Содержимое не включаем в журналы.
#[derive(Clone, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "diagnostic_chunks")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub diagnostic_id: i64,
    #[sea_orm(primary_key, auto_increment = false)]
    pub part: i32,
    pub bytes: Vec<u8>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}

impl std::fmt::Debug for Model {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DiagnosticChunk")
            .field("diagnostic_id", &self.diagnostic_id)
            .field("part", &self.part)
            .finish_non_exhaustive()
    }
}
