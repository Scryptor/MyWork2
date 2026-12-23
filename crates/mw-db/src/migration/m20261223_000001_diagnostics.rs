//! Квитанция и исходные байты появляются в одной транзакции.
//! Ссылка на заказ возникает только после решения сотрудника.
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
                .table(a("diagnostics"))
                .col(
                    ColumnDef::new(a("id"))
                        .big_integer()
                        .not_null()
                        .auto_increment()
                        .primary_key(),
                )
                .col(ColumnDef::new(a("receipt")).text().not_null().unique_key())
                .col(ColumnDef::new(a("report_id")).text().not_null())
                .col(ColumnDef::new(a("revision")).big_integer().not_null())
                .col(ColumnDef::new(a("sha256")).text().not_null())
                .col(ColumnDef::new(a("target_hash")).text().not_null())
                .col(ColumnDef::new(a("source")).text().not_null())
                .col(ColumnDef::new(a("state")).text().not_null())
                .col(ColumnDef::new(a("size")).big_integer().not_null())
                .col(ColumnDef::new(a("summary")).text().null())
                .col(ColumnDef::new(a("target")).text().null())
                .col(ColumnDef::new(a("order_id")).big_integer().null())
                .col(ColumnDef::new(a("received_at")).timestamp().not_null())
                .col(ColumnDef::new(a("received_utc")).timestamp().not_null())
                .col(ColumnDef::new(a("decided_at")).timestamp().null())
                .col(ColumnDef::new(a("decided_utc")).timestamp().null())
                .col(ColumnDef::new(a("decided_by")).text().null())
                .col(ColumnDef::new(a("note")).text().null())
                .col(
                    ColumnDef::new(a("version"))
                        .big_integer()
                        .not_null()
                        .default(1),
                )
                .check(Expr::col(a("state")).is_in(["pending", "accepted", "rejected"]))
                .check(Expr::col(a("source")).is_in(["file", "lan"]))
                .check(Expr::cust("(state = 'accepted') = (order_id IS NOT NULL)"))
                .check(Expr::cust("revision BETWEEN 1 AND 4294967295"))
                .check(Expr::cust("size BETWEEN 0 AND 67108864"))
                .foreign_key(
                    ForeignKey::create()
                        .from(a("diagnostics"), a("order_id"))
                        .to(a("orders"), a("id")),
                )
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("idx_diagnostics_revision")
                .table(a("diagnostics"))
                .col(a("report_id"))
                .col(a("revision"))
                .unique()
                .to_owned(),
        )
        .await?;
        for (suffix, first, second) in [
            ("incoming", "state", "id"),
            ("order", "order_id", "id"),
            ("expires", "state", "received_utc"),
            ("purge", "state", "decided_utc"),
        ] {
            m.create_index(
                Index::create()
                    .name(format!("idx_diagnostics_{suffix}"))
                    .table(a("diagnostics"))
                    .col(a(first))
                    .col(a(second))
                    .to_owned(),
            )
            .await?;
        }
        m.create_table(
            Table::create()
                .table(a("diagnostic_chunks"))
                .col(ColumnDef::new(a("diagnostic_id")).big_integer().not_null())
                .col(ColumnDef::new(a("part")).integer().not_null())
                .col(ColumnDef::new(a("bytes")).blob().not_null())
                .primary_key(Index::create().col(a("diagnostic_id")).col(a("part")))
                .check(Expr::cust("part BETWEEN 0 AND 255"))
                .check(Expr::cust("length(bytes) BETWEEN 1 AND 262144"))
                .foreign_key(
                    ForeignKey::create()
                        .from(a("diagnostic_chunks"), a("diagnostic_id"))
                        .to(a("diagnostics"), a("id"))
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .to_owned(),
        )
        .await
    }
}
