//! Ключи повторов списания сохраняются после возврата запчасти на склад.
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
                .table(a("returned_part_requests"))
                .col(ColumnDef::new(a("order_id")).big_integer().not_null())
                .col(ColumnDef::new(a("request_key")).text().not_null())
                .col(ColumnDef::new(a("stock_item_id")).big_integer().not_null())
                .col(ColumnDef::new(a("quantity")).big_integer().not_null())
                .col(ColumnDef::new(a("added_by_id")).big_integer().null())
                .primary_key(Index::create().col(a("order_id")).col(a("request_key")))
                .foreign_key(
                    ForeignKey::create()
                        .from(a("returned_part_requests"), a("order_id"))
                        .to(a("orders"), a("id")),
                )
                .to_owned(),
        )
        .await
    }
}
