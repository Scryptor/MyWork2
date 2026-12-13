//! Ключ приёма платежа остаётся занятым и после удаления платежа.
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
                .table(a("payment_requests"))
                .col(ColumnDef::new(a("order_id")).big_integer().not_null())
                .col(ColumnDef::new(a("request_key")).text().not_null())
                .col(ColumnDef::new(a("added_by_id")).big_integer().null())
                .col(
                    ColumnDef::new(a("payment_id"))
                        .big_integer()
                        .null()
                        .unique_key(),
                )
                .primary_key(Index::create().col(a("order_id")).col(a("request_key")))
                .foreign_key(
                    ForeignKey::create()
                        .from(a("payment_requests"), a("order_id"))
                        .to(a("orders"), a("id")),
                )
                .foreign_key(
                    ForeignKey::create()
                        .from(a("payment_requests"), a("payment_id"))
                        .to(a("order_payments"), a("id"))
                        .on_delete(ForeignKeyAction::SetNull),
                )
                .to_owned(),
        )
        .await?;
        // Записи без ключей (импорт, предоплата при приёме и оплата при выдаче) пропускаем.
        m.get_connection()
            .execute_unprepared(
                "INSERT INTO payment_requests (order_id, request_key, added_by_id, payment_id)
             SELECT order_id, request_key, added_by_id, id FROM order_payments
             WHERE request_key IS NOT NULL",
            )
            .await?;
        Ok(())
    }
}
