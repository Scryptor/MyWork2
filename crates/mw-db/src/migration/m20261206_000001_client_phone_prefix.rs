//! Поиск по началу полного номера, включая городской и международный.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261206_000001_client_phone_prefix"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_index(
            Index::create()
                .name("idx_client_phones_phone")
                .table(Alias::new("client_phones"))
                .col(Alias::new("phone"))
                .to_owned(),
        )
        .await
    }
}
