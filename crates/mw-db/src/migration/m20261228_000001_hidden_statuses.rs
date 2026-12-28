//! Видимость перехода не меняет ни исходный журнал, ни поправки времени.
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
                .table(a("order_hidden_statuses"))
                .col(
                    ColumnDef::new(a("audit_id"))
                        .big_integer()
                        .not_null()
                        .primary_key(),
                )
                .col(ColumnDef::new(a("order_id")).big_integer().not_null())
                .foreign_key(
                    ForeignKey::create()
                        .from(a("order_hidden_statuses"), a("audit_id"))
                        .to(a("audit_log"), a("id")),
                )
                .foreign_key(
                    ForeignKey::create()
                        .from(a("order_hidden_statuses"), a("order_id"))
                        .to(a("orders"), a("id")),
                )
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("idx_order_hidden_statuses_order")
                .table(a("order_hidden_statuses"))
                .col(a("order_id"))
                .to_owned(),
        )
        .await
    }
}
