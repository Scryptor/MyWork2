//! Свободные остатки по точкам. Разложенные штуки по-прежнему учитываются в ячейках.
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
        m.create_table(
            Table::create()
                .table(a("stock_balances"))
                .col(
                    ColumnDef::new(a("stock_item_id"))
                        .big_integer()
                        .not_null()
                        .extra("REFERENCES stock_items (id) ON DELETE CASCADE"),
                )
                .col(
                    ColumnDef::new(a("service_point_id"))
                        .big_integer()
                        .not_null()
                        .extra("REFERENCES service_points (id)"),
                )
                .col(
                    ColumnDef::new(a("unplaced"))
                        .big_integer()
                        .not_null()
                        .default(0)
                        .extra("CHECK (unplaced >= 0)"),
                )
                .col(
                    ColumnDef::new(a("restock_threshold"))
                        .big_integer()
                        .null()
                        .extra("CHECK (restock_threshold BETWEEN 0 AND 1000000)"),
                )
                .primary_key(
                    Index::create()
                        .col(a("stock_item_id"))
                        .col(a("service_point_id")),
                )
                .to_owned(),
        )
        .await?;
        for table in ["order_parts", "returned_part_requests"] {
            m.alter_table(
                Table::alter()
                    .table(a(table))
                    .add_column(
                        ColumnDef::new(a("service_point_id"))
                            .big_integer()
                            .null()
                            .extra("REFERENCES service_points (id)"),
                    )
                    .to_owned(),
            )
            .await?;
        }
        Ok(())
    }
}
