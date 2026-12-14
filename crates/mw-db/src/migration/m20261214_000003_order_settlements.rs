//! Зафиксировать расчёт на момент перехода к явным решениям при выдаче.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let amount = |name| {
            ColumnDef::new(Alias::new(name))
                .big_integer()
                .not_null()
                .default(0)
                .take()
        };
        for column in [
            ColumnDef::new(Alias::new("settlement_kind"))
                .text()
                .not_null()
                .default("open")
                .take(),
            amount("settlement_waiver"),
            amount("settlement_debt"),
            amount("settlement_paid"),
            amount("settlement_payment_id"),
            amount("settlement_buyout"),
            ColumnDef::new(Alias::new("settlement_reason"))
                .text()
                .not_null()
                .default("")
                .take(),
            ColumnDef::new(Alias::new("settlement_decision_id"))
                .big_integer()
                .null()
                .take(),
            ColumnDef::new(Alias::new("settlement_history"))
                .boolean()
                .not_null()
                .default(false)
                .take(),
            ColumnDef::new(Alias::new("settlement_snapshot"))
                .text()
                .null()
                .take(),
        ] {
            m.alter_table(
                Table::alter()
                    .table(Alias::new("orders"))
                    .add_column(column)
                    .to_owned(),
            )
            .await?;
        }
        let db = m.get_connection();
        // В том числе удалённые заказы: после восстановления решение должно сохраниться.
        // Предоплата уже перенесена в order_payments и повторно из заказа не берётся.
        db.execute_unprepared(
            "UPDATE orders SET settlement_kind = CASE
                WHEN legacy_issue THEN 'historical'
                WHEN final_price IS NULL THEN 'review'
                WHEN final_price + urgency_fee - discount > COALESCE(
                    (SELECT SUM(amount) FROM order_payments WHERE order_id = orders.id), 0)
                    THEN 'previous'
                ELSE 'settled'
             END WHERE status_id IN (SELECT id FROM statuses WHERE kind = 'issued')",
        )
        .await?;
        // У перенесённой выдачи после доплаты между обновлениями отметка уже снята.
        // Оставляем видимый долг и возможность уточнить старый расчёт по этой выдаче.
        db.execute_unprepared(
            "UPDATE orders SET settlement_history = TRUE
             WHERE settlement_kind = 'historical'
                OR (settlement_kind = 'previous' AND id IN (
                    SELECT target_id FROM legacy_rows
                    WHERE target_table = 'orders' AND lower(source) = 'catalog'))",
        )
        .await?;
        Ok(())
    }
}
