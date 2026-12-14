//! В MyWork 2 итоговая цена не подтверждает, что клиент остался должен.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.alter_table(
            Table::alter()
                .table(Alias::new("orders"))
                .add_column(
                    ColumnDef::new(Alias::new("legacy_issue"))
                        .boolean()
                        .not_null()
                        .default(false),
                )
                .to_owned(),
        )
        .await?;
        // Однократно берём текущее состояние перенесённых заказов, включая удалённые.
        // После возврата в работу дата выдачи может остаться в карточке. Важен вид статуса.
        m.get_connection()
            .execute_unprepared(
                "UPDATE orders SET legacy_issue = TRUE
                 WHERE status_id IN (SELECT id FROM statuses WHERE kind = 'issued')
                   AND id IN (SELECT target_id FROM legacy_rows
                              WHERE target_table = 'orders' AND lower(source) = 'catalog')",
            )
            .await?;
        Ok(())
    }
}
