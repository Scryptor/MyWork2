//! Деталь клиента, статус приёма по гарантии и дополнительные поля поиска в справочнике клиентов.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261212_000001_order_catalogs"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.alter_table(
            Table::alter()
                .table(Alias::new("orders"))
                .add_column(ColumnDef::new(Alias::new("client_part")).text().null())
                .to_owned(),
        )
        .await?;
        m.alter_table(
            Table::alter()
                .table(Alias::new("statuses"))
                .add_column(
                    ColumnDef::new(Alias::new("warranty_intake"))
                        .boolean()
                        .not_null()
                        .default(false),
                )
                .to_owned(),
        )
        .await?;
        m.alter_table(
            Table::alter()
                .table(Alias::new("clients"))
                .add_column(
                    ColumnDef::new(Alias::new("directory_text"))
                        .text()
                        .not_null()
                        .default(""),
                )
                .to_owned(),
        )
        .await
    }
}
