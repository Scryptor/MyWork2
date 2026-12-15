//! Снимки проверки устройства на момент приёма и выдачи.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        for name in ["checklist", "outgoing_checklist"] {
            m.alter_table(
                Table::alter()
                    .table(Alias::new("orders"))
                    .add_column(ColumnDef::new(Alias::new(name)).text().null())
                    .to_owned(),
            )
            .await?;
        }
        Ok(())
    }
}
