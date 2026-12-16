//! Основные ключи прежних позиций заполнит переиндексация при открытии базы.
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
        for key in ["brand_key", "model_key"] {
            m.alter_table(
                Table::alter()
                    .table(a("stock_items"))
                    .add_column(ColumnDef::new(a(key)).text().not_null().default(""))
                    .to_owned(),
            )
            .await?;
        }
        m.create_table(
            Table::create()
                .table(a("stock_compatibility"))
                .col(
                    ColumnDef::new(a("stock_item_id"))
                        .big_integer()
                        .not_null()
                        .extra("REFERENCES stock_items (id) ON DELETE CASCADE"),
                )
                .col(ColumnDef::new(a("ordinal")).integer().not_null())
                .col(ColumnDef::new(a("brand")).text().not_null())
                .col(ColumnDef::new(a("model")).text().not_null())
                .col(ColumnDef::new(a("brand_key")).text().not_null())
                .col(ColumnDef::new(a("model_key")).text().not_null())
                .primary_key(Index::create().col(a("stock_item_id")).col(a("ordinal")))
                .to_owned(),
        )
        .await?;
        for table in ["stock_items", "stock_compatibility"] {
            for key in ["brand_key", "model_key"] {
                let mut index = Index::create();
                index
                    .table(a(table))
                    .name(format!("idx_{table}_{key}"))
                    .col(a(key));
                // Старые позиции могут содержать значения длиннее страницы B-tree.
                // Подбор использует только равенство, хеш не ограничивает длину текста.
                if table == "stock_items"
                    && m.get_database_backend() == sea_orm::DbBackend::Postgres
                {
                    index.index_type(IndexType::Hash);
                }
                m.create_index(index).await?;
            }
        }
        Ok(())
    }
}
