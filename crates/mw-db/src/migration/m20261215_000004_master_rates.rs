//! До первого объединения все заказы используют историю своего мастера.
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
                .table(a("order_rate_sources"))
                .col(
                    ColumnDef::new(a("order_id"))
                        .big_integer()
                        .not_null()
                        .primary_key(),
                )
                .col(ColumnDef::new(a("rate_key")).text().not_null())
                .foreign_key(
                    ForeignKey::create()
                        .from(a("order_rate_sources"), a("order_id"))
                        .to(a("orders"), a("id")),
                )
                .foreign_key(
                    ForeignKey::create()
                        .from(a("order_rate_sources"), a("rate_key"))
                        .to(a("settings"), a("key")),
                )
                .to_owned(),
        )
        .await
    }
}
