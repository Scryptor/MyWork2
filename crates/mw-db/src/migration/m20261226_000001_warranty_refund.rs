//! Обычные возвраты не меняют начисление за ремонт.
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
                .table(Alias::new("cash_entries"))
                .add_column(
                    ColumnDef::new(Alias::new("warranty_order_id"))
                        .big_integer()
                        .null()
                        .extra("REFERENCES orders (id)"),
                )
                .to_owned(),
        )
        .await
    }
}
