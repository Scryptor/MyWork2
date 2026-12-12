//! У прежних точек нет своих реквизитов, в актах остаются сведения фирмы.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        for name in ["address", "hours", "phone"] {
            m.alter_table(
                Table::alter()
                    .table(Alias::new("service_points"))
                    .add_column(
                        ColumnDef::new(Alias::new(name))
                            .text()
                            .not_null()
                            .default(""),
                    )
                    .to_owned(),
            )
            .await?;
        }
        Ok(())
    }
}
