//! У прежних телефонов нет признака страны. Номера при обновлении не меняются.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.alter_table(
            Table::alter()
                .table(Alias::new("client_phones"))
                .add_column(ColumnDef::new(Alias::new("country")).text().null())
                .to_owned(),
        )
        .await
    }
}
