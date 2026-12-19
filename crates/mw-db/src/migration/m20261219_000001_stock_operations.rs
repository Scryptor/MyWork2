//! Только новые события. Из старых изменений остатка нельзя достоверно вывести движение денег.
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
        let table = "stock_operations";
        m.create_table(
            Table::create()
                .table(a(table))
                .col(
                    ColumnDef::new(a("id"))
                        .big_integer()
                        .not_null()
                        .auto_increment()
                        .primary_key(),
                )
                .col(ColumnDef::new(a("created_at")).timestamp().not_null())
                .col(
                    ColumnDef::new(a("stock_item_id"))
                        .big_integer()
                        .not_null()
                        .extra("REFERENCES stock_items (id)"),
                )
                .col(ColumnDef::new(a("item_name")).text().not_null())
                .col(ColumnDef::new(a("point_id")).big_integer().not_null())
                .col(ColumnDef::new(a("point")).text().not_null())
                .col(ColumnDef::new(a("kind")).text().not_null())
                .col(
                    ColumnDef::new(a("quantity"))
                        .big_integer()
                        .not_null()
                        .extra("CHECK (quantity > 0)"),
                )
                .col(
                    ColumnDef::new(a("unit_price"))
                        .big_integer()
                        .not_null()
                        .extra("CHECK (unit_price >= 0)"),
                )
                .col(ColumnDef::new(a("delta")).big_integer().not_null())
                .col(ColumnDef::new(a("cash")).big_integer().not_null())
                .col(ColumnDef::new(a("loss")).big_integer().not_null())
                .col(
                    ColumnDef::new(a("cash_entry_id"))
                        .big_integer()
                        .null()
                        .unique_key()
                        .extra("REFERENCES cash_entries (id)"),
                )
                .col(ColumnDef::new(a("settles_id")).big_integer().null())
                .col(
                    ColumnDef::new(a("reverses_id"))
                        .big_integer()
                        .null()
                        .unique_key(),
                )
                .col(ColumnDef::new(a("user_id")).big_integer().null())
                .col(ColumnDef::new(a("employee")).text().not_null())
                .col(ColumnDef::new(a("note")).text().not_null())
                .col(
                    ColumnDef::new(a("request_key"))
                        .text()
                        .not_null()
                        .unique_key(),
                )
                .col(ColumnDef::new(a("request_data")).text().not_null())
                .to_owned(),
        )
        .await?;
        for (name, columns) in [
            ("idx_stock_op_item", &["stock_item_id", "kind"][..]),
            ("idx_stock_op_time", &["created_at", "id"][..]),
            ("idx_stock_op_point", &["point_id", "created_at"][..]),
            ("idx_stock_op_settles", &["settles_id"][..]),
        ] {
            let mut index = Index::create();
            index.name(name).table(a(table));
            for column in columns {
                index.col(a(column));
            }
            m.create_index(index.to_owned()).await?;
        }
        Ok(())
    }
}
