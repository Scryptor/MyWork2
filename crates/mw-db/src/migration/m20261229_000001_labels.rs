//! Постоянные данные этикеток. Растры очереди и одноразовые разрешения на печать здесь не хранятся.
use sea_orm_migration::prelude::*;
#[derive(DeriveMigrationName)]
pub struct Migration;
fn a(s: &str) -> Alias {
    Alias::new(s)
}
#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table(a("label_templates"))
                .col(
                    ColumnDef::new(a("id"))
                        .big_integer()
                        .not_null()
                        .auto_increment()
                        .primary_key(),
                )
                .col(ColumnDef::new(a("name")).text().not_null())
                .col(ColumnDef::new(a("name_key")).text().not_null().unique_key())
                .col(ColumnDef::new(a("owner_id")).big_integer().not_null())
                .col(ColumnDef::new(a("shared")).boolean().not_null())
                .col(ColumnDef::new(a("profile")).text().not_null())
                .col(ColumnDef::new(a("spec")).text().not_null())
                .col(ColumnDef::new(a("version")).big_integer().not_null())
                .col(ColumnDef::new(a("updated_at")).timestamp().not_null())
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table(a("label_profiles"))
                .col(
                    ColumnDef::new(a("id"))
                        .big_integer()
                        .not_null()
                        .auto_increment()
                        .primary_key(),
                )
                .col(ColumnDef::new(a("name_key")).text().not_null().unique_key())
                .col(ColumnDef::new(a("profile")).text().not_null())
                .col(ColumnDef::new(a("version")).big_integer().not_null())
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table(a("label_printers"))
                .col(
                    ColumnDef::new(a("id"))
                        .big_integer()
                        .not_null()
                        .auto_increment()
                        .primary_key(),
                )
                .col(ColumnDef::new(a("name")).text().not_null())
                .col(ColumnDef::new(a("station")).text().not_null())
                .col(ColumnDef::new(a("shared")).boolean().not_null())
                .col(ColumnDef::new(a("emulator")).boolean().not_null())
                .col(ColumnDef::new(a("profile")).text().not_null())
                .col(ColumnDef::new(a("version")).big_integer().not_null())
                .col(ColumnDef::new(a("paused")).boolean().not_null())
                .col(ColumnDef::new(a("pending")).text().not_null())
                .col(ColumnDef::new(a("retired")).boolean().not_null())
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table(a("label_bindings"))
                .col(
                    ColumnDef::new(a("printer_id"))
                        .big_integer()
                        .not_null()
                        .primary_key(),
                )
                .col(ColumnDef::new(a("verifier")).text().not_null().unique_key())
                .col(
                    ColumnDef::new(a("device_key"))
                        .text()
                        .not_null()
                        .unique_key(),
                )
                .col(ColumnDef::new(a("seen_utc")).big_integer().not_null())
                .col(ColumnDef::new(a("state")).text().not_null())
                .col(ColumnDef::new(a("detail")).text().not_null())
                .foreign_key(
                    ForeignKey::create()
                        .from(a("label_bindings"), a("printer_id"))
                        .to(a("label_printers"), a("id"))
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table(a("label_jobs"))
                .col(
                    ColumnDef::new(a("id"))
                        .big_integer()
                        .not_null()
                        .auto_increment()
                        .primary_key(),
                )
                .col(
                    ColumnDef::new(a("request_key"))
                        .text()
                        .not_null()
                        .unique_key(),
                )
                .col(ColumnDef::new(a("fingerprint")).text().not_null())
                .col(ColumnDef::new(a("owner_id")).big_integer().not_null())
                .col(ColumnDef::new(a("author_name")).text().not_null())
                .col(ColumnDef::new(a("printer_id")).big_integer().not_null())
                .col(ColumnDef::new(a("printer_name")).text().not_null())
                .col(
                    ColumnDef::new(a("printer_version"))
                        .big_integer()
                        .not_null(),
                )
                .col(ColumnDef::new(a("local")).boolean().not_null())
                .col(ColumnDef::new(a("profile")).text().not_null())
                .col(ColumnDef::new(a("request")).text().not_null())
                .col(ColumnDef::new(a("digest")).text().not_null())
                .col(ColumnDef::new(a("count")).big_integer().not_null())
                .col(ColumnDef::new(a("status")).text().not_null())
                .col(ColumnDef::new(a("reason")).text().not_null())
                .col(ColumnDef::new(a("created_at")).timestamp().not_null())
                .col(ColumnDef::new(a("modified_utc")).big_integer().not_null())
                .col(ColumnDef::new(a("hidden")).boolean().not_null())
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table(a("label_images"))
                .col(
                    ColumnDef::new(a("attachment_id"))
                        .big_integer()
                        .not_null()
                        .primary_key(),
                )
                .col(ColumnDef::new(a("token")).text().not_null().unique_key())
                .col(ColumnDef::new(a("owner_id")).big_integer().not_null())
                .col(ColumnDef::new(a("digest")).text().not_null())
                .col(ColumnDef::new(a("created_utc")).big_integer().not_null())
                .foreign_key(
                    ForeignKey::create()
                        .from(a("label_images"), a("attachment_id"))
                        .to(a("attachments"), a("id"))
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table(a("label_image_uses"))
                .col(
                    ColumnDef::new(a("id"))
                        .big_integer()
                        .not_null()
                        .auto_increment()
                        .primary_key(),
                )
                .col(ColumnDef::new(a("image_id")).big_integer().not_null())
                .col(ColumnDef::new(a("owner_id")).big_integer().not_null())
                .col(ColumnDef::new(a("shared")).boolean().not_null())
                .col(ColumnDef::new(a("kind")).text().not_null())
                .col(ColumnDef::new(a("source_id")).big_integer().not_null())
                .foreign_key(
                    ForeignKey::create()
                        .from(a("label_image_uses"), a("image_id"))
                        .to(a("label_images"), a("attachment_id"))
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .to_owned(),
        )
        .await?;
        for (table, cols) in [
            ("label_jobs", &["printer_id", "status", "id"][..]),
            ("label_jobs", &["owner_id", "hidden", "id"]),
            ("label_image_uses", &["image_id", "owner_id"]),
            ("label_image_uses", &["kind", "source_id"]),
            ("label_images", &["owner_id", "digest"]),
        ] {
            let mut index = Index::create();
            index
                .table(a(table))
                .name(format!("idx_{table}_{}", cols[0]));
            for column in cols {
                index.col(a(column));
            }
            m.create_index(index.to_owned()).await?;
        }
        Ok(())
    }
}
