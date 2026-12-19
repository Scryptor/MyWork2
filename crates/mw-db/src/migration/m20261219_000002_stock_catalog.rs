//! Предложения поставщиков и сохранённые результаты добавления позиций и импорта.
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
        let mut offers = Table::create();
        offers.table(a("stock_offers")).col(
            ColumnDef::new(a("id"))
                .big_integer()
                .not_null()
                .auto_increment()
                .primary_key(),
        );
        for name in [
            "supplier",
            "supplier_key",
            "sku",
            "identity_kind",
            "identity_key",
            "name",
            "name_key",
            "category_path",
            "part_type",
            "device_type",
            "brand",
            "model",
            "color",
            "search_text",
        ] {
            let mut column = ColumnDef::new(a(name));
            column.text().not_null();
            if !matches!(name, "identity_kind" | "identity_key" | "name" | "name_key") {
                column.default("");
            }
            offers.col(column);
        }
        offers
            .col(
                ColumnDef::new(a("price"))
                    .big_integer()
                    .null()
                    .extra("CHECK (price BETWEEN 0 AND 1000000000)"),
            )
            .col(
                ColumnDef::new(a("stock_item_id"))
                    .big_integer()
                    .null()
                    .extra("REFERENCES stock_items (id)"),
            )
            .col(
                ColumnDef::new(a("hidden"))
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
            .col(ColumnDef::new(a("created_at")).timestamp().not_null())
            .col(ColumnDef::new(a("updated_at")).timestamp().not_null());
        m.create_table(offers).await?;

        // Скрытое предложение по-прежнему занимает свой ключ.
        m.create_index(
            Index::create()
                .name("uq_stock_offers_identity")
                .table(a("stock_offers"))
                .col(a("supplier_key"))
                .col(a("identity_kind"))
                .col(a("identity_key"))
                .unique()
                .to_owned(),
        )
        .await?;
        for (name, columns) in [
            ("idx_stock_offers_item", &["stock_item_id"][..]),
            (
                "idx_stock_offers_supplier_name",
                &["supplier_key", "name_key"][..],
            ),
            (
                "idx_stock_offers_hidden_name",
                &["hidden", "name_key", "id"][..],
            ),
        ] {
            let mut index = Index::create();
            index.name(name).table(a("stock_offers"));
            for column in columns {
                index.col(a(column));
            }
            m.create_index(index.to_owned()).await?;
        }

        m.create_table(
            Table::create()
                .table(a("stock_entry_requests"))
                .col(
                    ColumnDef::new(a("request_key"))
                        .text()
                        .not_null()
                        .primary_key(),
                )
                .col(ColumnDef::new(a("kind")).text().not_null())
                .col(ColumnDef::new(a("user_id")).big_integer().null())
                .col(ColumnDef::new(a("fingerprint")).text().not_null())
                .col(ColumnDef::new(a("result_json")).text().not_null())
                .col(ColumnDef::new(a("created_at")).timestamp().not_null())
                .to_owned(),
        )
        .await
    }
}
