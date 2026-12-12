//! Самостоятельный справочник запчастей от клиентов и закрепление статуса гарантийного приёма.

use mw_domain::search::normalize_search;
use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261212_000002_order_catalog_data"
    }
}

fn a(name: &str) -> Alias {
    Alias::new(name)
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    fn use_transaction(&self) -> Option<bool> {
        Some(true)
    }

    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        for (position, value) in (0_i32..).zip(["Дисплей", "Аккумулятор"]) {
            let mut insert = Query::insert();
            insert
                .into_table(a("dictionary_items"))
                .columns([a("kind"), a("value"), a("sort_order")])
                .values(["client_part".into(), value.into(), position.into()])
                .map_err(|e| DbErr::Migration(format!("стартовые данные: {e}")))?;
            m.exec_stmt(insert).await?;
        }

        // Старое правило выбирало статус по имени. Если его уже переименовали, в базе
        // без переноса из MyWork 2 можно однозначно узнать шестой стартовый статус.
        let db = m.get_connection();
        let mut select = Query::select();
        select
            .columns([a("id"), a("name")])
            .from(a("statuses"))
            .order_by(a("archived"), Order::Asc)
            .order_by(a("sort_order"), Order::Asc)
            .order_by(a("id"), Order::Asc);
        let key = normalize_search("Принят по гарантии");
        let mut target = None;
        for row in db.query_all(&select).await? {
            let name: String = row.try_get_by_index(1)?;
            if normalize_search(&name) == key {
                target = Some(row.try_get_by_index::<i64>(0)?);
                break;
            }
        }
        if target.is_none() {
            let mut imported = Query::select();
            imported.column(a("id")).from(a("legacy_imports")).limit(1);
            if db.query_one(&imported).await?.is_none() {
                target = Some(6);
            }
        }
        if let Some(id) = target {
            let mut update = Query::update();
            update
                .table(a("statuses"))
                .value(a("warranty_intake"), true)
                .and_where(Expr::col(a("id")).eq(id));
            db.execute(&update).await?;
        }
        Ok(())
    }
}
