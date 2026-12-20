//! Поиск записей журнала по действию с выводом новых записей первыми.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_index(
            Index::create()
                .name("idx_audit_log_action_at")
                .table(Alias::new("audit_log"))
                .col(Alias::new("action"))
                .col(Alias::new("at"))
                .col(Alias::new("id"))
                .to_owned(),
        )
        .await
    }
}
