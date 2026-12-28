//! У старых номеров нет явного типа, даже если они похожи на IMEI.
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
                    ColumnDef::new(Alias::new("serial_kind"))
                        .text()
                        .null()
                        .extra("CHECK (serial_kind IS NULL OR (serial_kind IN ('imei', 'sn') AND trim(serial) <> ''))"),
                )
                .to_owned(),
        ).await
    }
}
