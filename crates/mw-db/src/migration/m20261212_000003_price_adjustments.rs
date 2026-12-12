//! Скидки клиентов и заказов, наценка за срочность. Прежние скидки остаются фиксированными.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        for (table, name) in [("clients", "discount"), ("orders", "urgency_fee")] {
            m.alter_table(
                Table::alter()
                    .table(Alias::new(table))
                    .add_column(
                        ColumnDef::new(Alias::new(name))
                            .big_integer()
                            .not_null()
                            .default(0),
                    )
                    .to_owned(),
            )
            .await?;
        }
        for (table, name) in [
            ("clients", "discount_bps"),
            ("orders", "discount_bps"),
            ("orders", "urgency_bps"),
        ] {
            m.alter_table(
                Table::alter()
                    .table(Alias::new(table))
                    .add_column(ColumnDef::new(Alias::new(name)).integer().null())
                    .to_owned(),
            )
            .await?;
        }
        Ok(())
    }
}
