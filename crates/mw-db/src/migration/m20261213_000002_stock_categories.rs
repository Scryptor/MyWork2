//! Иерархия категорий. Существующие позиции остаются без категории.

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
                .table(a("stock_categories"))
                .col(
                    ColumnDef::new(a("id"))
                        .big_integer()
                        .not_null()
                        .auto_increment()
                        .primary_key(),
                )
                // При переносе между СУБД категория может попасть в более раннюю
                // порцию, чем родитель. Проверяем ссылку при фиксации транзакции.
                .col(
                    ColumnDef::new(a("parent_id"))
                        .big_integer()
                        .null()
                        .extra("REFERENCES stock_categories (id) DEFERRABLE INITIALLY DEFERRED"),
                )
                .col(ColumnDef::new(a("name")).text().not_null())
                .col(
                    ColumnDef::new(a("version"))
                        .big_integer()
                        .not_null()
                        .default(1),
                )
                .to_owned(),
        )
        .await?;
        // Ядро запрещает удаление категории с живыми позициями. У удалённых
        // позиций ссылка очищается, если ветку до восстановления убрали.
        m.alter_table(
            Table::alter()
                .table(a("stock_items"))
                .add_column(
                    ColumnDef::new(a("category_id"))
                        .big_integer()
                        .null()
                        .extra("REFERENCES stock_categories (id) ON DELETE SET NULL"),
                )
                .to_owned(),
        )
        .await?;
        for (table, column) in [
            ("stock_categories", "parent_id"),
            ("stock_items", "category_id"),
        ] {
            m.create_index(
                Index::create()
                    .name(format!("idx_{table}_{column}"))
                    .table(a(table))
                    .col(a(column))
                    .to_owned(),
            )
            .await?;
        }
        Ok(())
    }
}
