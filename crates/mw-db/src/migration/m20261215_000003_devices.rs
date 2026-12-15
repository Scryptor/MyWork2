//! Один аппарат на каждый существующий заказ. Даже совпадающие номера требуют подтверждения.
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
                .table(a("devices"))
                .col(
                    ColumnDef::new(a("id"))
                        .string_len(32)
                        .not_null()
                        .primary_key(),
                )
                .col(ColumnDef::new(a("note")).text().not_null().default(""))
                .col(
                    ColumnDef::new(a("version"))
                        .big_integer()
                        .not_null()
                        .default(1),
                )
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table(a("order_devices"))
                .col(
                    ColumnDef::new(a("order_id"))
                        .big_integer()
                        .not_null()
                        .primary_key(),
                )
                .col(ColumnDef::new(a("device_id")).string_len(32).not_null())
                .col(ColumnDef::new(a("related_order_id")).big_integer())
                .col(
                    ColumnDef::new(a("warranty_state"))
                        .string_len(32)
                        .not_null()
                        .default(""),
                )
                .col(
                    ColumnDef::new(a("conclusion"))
                        .text()
                        .not_null()
                        .default(""),
                )
                .foreign_key(
                    ForeignKey::create()
                        .from(a("order_devices"), a("order_id"))
                        .to(a("orders"), a("id")),
                )
                .foreign_key(
                    ForeignKey::create()
                        .from(a("order_devices"), a("device_id"))
                        .to(a("devices"), a("id")),
                )
                .foreign_key(
                    ForeignKey::create()
                        .from(a("order_devices"), a("related_order_id"))
                        .to(a("orders"), a("id")),
                )
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table(a("device_serials"))
                .col(ColumnDef::new(a("order_id")).big_integer().not_null())
                .col(ColumnDef::new(a("serial_key")).text().not_null())
                .col(ColumnDef::new(a("serial")).text().not_null())
                .primary_key(Index::create().col(a("order_id")).col(a("serial_key")))
                .foreign_key(
                    ForeignKey::create()
                        .from(a("device_serials"), a("order_id"))
                        .to(a("order_devices"), a("order_id")),
                )
                .to_owned(),
        )
        .await?;
        for (table, column) in [
            ("order_devices", "device_id"),
            ("order_devices", "related_order_id"),
            ("device_serials", "serial_key"),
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
        crate::backfill::devices(m.get_connection()).await
    }
}
