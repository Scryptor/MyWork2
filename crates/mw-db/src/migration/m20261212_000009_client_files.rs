//! Общие файлы клиента хранятся отдельно от вложений его заказов.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let a = Alias::new;
        m.alter_table(
            Table::alter()
                .table(a("attachments"))
                .add_column(ColumnDef::new(a("client_id")).big_integer().null())
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("idx_attachments_client_id")
                .table(a("attachments"))
                .col(a("client_id"))
                .to_owned(),
        )
        .await
    }
}
