//! Общая карточка поручения, её исполнители и закреплённое объявление смены.
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

fn a(name: &str) -> Alias {
    Alias::new(name)
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table(a("assignments"))
                .col(
                    ColumnDef::new(a("id"))
                        .big_integer()
                        .not_null()
                        .auto_increment()
                        .primary_key(),
                )
                .col(ColumnDef::new(a("title")).text().not_null())
                .col(ColumnDef::new(a("whole_team")).boolean().not_null())
                .col(ColumnDef::new(a("author_id")).big_integer().null())
                .col(ColumnDef::new(a("author_name")).text().not_null())
                .col(ColumnDef::new(a("due_at")).timestamp().null())
                .col(
                    ColumnDef::new(a("urgent"))
                        .boolean()
                        .not_null()
                        .default(false),
                )
                .col(ColumnDef::new(a("steps")).text().not_null().default("[]"))
                .col(ColumnDef::new(a("note")).text().not_null().default(""))
                .col(
                    ColumnDef::new(a("done"))
                        .boolean()
                        .not_null()
                        .default(false),
                )
                .col(
                    ColumnDef::new(a("version"))
                        .big_integer()
                        .not_null()
                        .default(1),
                )
                .foreign_key(
                    ForeignKey::create()
                        .from(a("assignments"), a("author_id"))
                        .to(a("users"), a("id")),
                )
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table(a("assignment_assignees"))
                .col(ColumnDef::new(a("assignment_id")).big_integer().not_null())
                .col(ColumnDef::new(a("user_id")).big_integer().not_null())
                .col(ColumnDef::new(a("name")).text().not_null())
                .primary_key(Index::create().col(a("assignment_id")).col(a("user_id")))
                .foreign_key(
                    ForeignKey::create()
                        .from(a("assignment_assignees"), a("assignment_id"))
                        .to(a("assignments"), a("id"))
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .foreign_key(
                    ForeignKey::create()
                        .from(a("assignment_assignees"), a("user_id"))
                        .to(a("users"), a("id")),
                )
                .to_owned(),
        )
        .await?;
        for (name, table, column) in [
            ("idx_assignments_author", "assignments", "author_id"),
            ("idx_assignments_due", "assignments", "due_at"),
            (
                "idx_assignment_assignees_user",
                "assignment_assignees",
                "user_id",
            ),
        ] {
            m.create_index(
                Index::create()
                    .name(name)
                    .table(a(table))
                    .col(a(column))
                    .to_owned(),
            )
            .await?;
        }
        m.create_table(
            Table::create()
                .table(a("assignment_notices"))
                .col(
                    ColumnDef::new(a("id"))
                        .big_integer()
                        .not_null()
                        .primary_key(),
                )
                .col(ColumnDef::new(a("text")).text().not_null())
                .col(ColumnDef::new(a("version")).big_integer().not_null())
                .to_owned(),
        )
        .await?;
        let mut insert = Query::insert();
        insert
            .into_table(a("assignment_notices"))
            .columns([a("id"), a("text"), a("version")])
            .values([1_i64.into(), "".into(), 1_i64.into()])
            .map_err(|e| DbErr::Migration(format!("объявление смены: {e}")))?;
        m.exec_stmt(insert).await
    }
}
