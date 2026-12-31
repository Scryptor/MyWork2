//! Существующие принтеры сохраняют прямой обмен или режим эмулятора.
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
                .table(Alias::new("label_printers"))
                .add_column(
                    ColumnDef::new(Alias::new("system_driver"))
                        .boolean()
                        .not_null()
                        .default(false)
                        .extra("CHECK (NOT (system_driver AND emulator))"),
                )
                .to_owned(),
        )
        .await
    }
}
