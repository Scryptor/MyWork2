//! Обновление склада и ограничения справочника поставщиков.
#![allow(clippy::unwrap_used)]
use crate::common::assert_constraint;
use mw_db::entity::{stock_item, stock_offer};
use mw_db::ids::{IdTable, next_id, set_next_id};
use mw_db::testing::{all_backends, all_backends_up_to};
use sea_orm::{ConnectionTrait, DbErr, EntityTrait, Statement};
use sqlx::error::ErrorKind::{ForeignKeyViolation, UniqueViolation};

const OLD_ITEM: &str = "INSERT INTO stock_items (id, name, price, quantity, created_at, updated_at)
    VALUES (17, 'Дисплей', 220000, 3, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)";

#[tokio::test]
async fn catalog_upgrade_preserves_stock() -> Result<(), DbErr> {
    for (backend, db) in all_backends_up_to(50).await {
        db.execute_unprepared(OLD_ITEM).await?;
        set_next_id(&db, IdTable::StockItems, 40).await?;
        mw_db::migrate(&db).await?;
        mw_db::migrate(&db).await?;
        let item = stock_item::Entity::find_by_id(17).one(&db).await?.unwrap();
        assert_eq!((item.price, item.quantity), (220000, 3), "{backend}");
        assert_eq!(next_id(&db, IdTable::StockItems).await?, 40, "{backend}");
        let count = db
            .query_one_raw(Statement::from_string(
                db.get_database_backend(),
                "SELECT COUNT(*) FROM stock_offers",
            ))
            .await?
            .unwrap()
            .try_get_by_index::<i64>(0)?;
        assert_eq!(count, 0, "{backend}");
        mw_db::transfer::check_schema(&db).await?;
    }
    Ok(())
}

#[tokio::test]
async fn offer_key_is_scoped() -> Result<(), DbErr> {
    for (backend, db) in all_backends().await {
        db.execute_unprepared(OLD_ITEM).await?;
        let insert = |supplier: &str, key: &str, hidden: bool| {
            Statement::from_sql_and_values(
                db.get_database_backend(),
                "INSERT INTO stock_offers (supplier, supplier_key, sku, identity_kind, identity_key,
                    name, name_key, stock_item_id, hidden, created_at, updated_at)
                 VALUES ($1, $2, '0012', 'sku', '0012', 'Дисплей', 'дисплей',
                    17, $3, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
                [supplier.into(), key.into(), hidden.into()],
            )
        };
        db.execute_raw(insert("Вега", "вега", true)).await?;
        // скрытие не освобождает ключ
        assert_constraint(
            backend,
            UniqueViolation,
            db.execute_raw(insert("ВЕГА", "вега", false)).await,
        );
        db.execute_raw(insert("Маяк", "маяк", false)).await?;
        db.execute_unprepared(
            "INSERT INTO stock_offers (supplier, supplier_key, identity_kind, identity_key,
                name, name_key, created_at, updated_at)
             VALUES ('Вега', 'вега', 'name', '0012', '0012', '0012', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
        ).await?;
        // ссылка на несуществующую позицию
        assert_constraint(
            backend,
            ForeignKeyViolation,
            db.execute_unprepared("UPDATE stock_offers SET stock_item_id = 999")
                .await,
        );
    }
    Ok(())
}

#[tokio::test]
async fn offer_price_is_optional_and_bounded() -> Result<(), DbErr> {
    for (backend, db) in all_backends().await {
        db.execute_unprepared(
            "INSERT INTO stock_offers (identity_kind, identity_key, name, name_key, created_at, updated_at)
             VALUES ('name', 'шлейф', 'Шлейф', 'шлейф', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
        ).await?;
        let offer = stock_offer::Entity::find().one(&db).await?.unwrap();
        assert_eq!(offer.price, None, "{backend}: цена не задана");
        db.execute_unprepared("UPDATE stock_offers SET price = 0")
            .await?;
        let offer = stock_offer::Entity::find().one(&db).await?.unwrap();
        assert_eq!(offer.price, Some(0), "{backend}: указана нулевая цена");
        for price in [1_000_000_000, -1, 1_000_000_001] {
            let sql = format!("UPDATE stock_offers SET price = {price}");
            assert_eq!(
                db.execute_unprepared(&sql).await.is_ok(),
                (0..=1_000_000_000).contains(&price),
                "{backend}: цена {price}"
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn entry_request_key_is_unique_across_kinds() -> Result<(), DbErr> {
    for (backend, db) in all_backends().await {
        let insert = |kind: &str| {
            Statement::from_sql_and_values(
                db.get_database_backend(),
                "INSERT INTO stock_entry_requests (request_key, kind, fingerprint, result_json, created_at)
                 VALUES ('once', $1, 'abc', '{}', CURRENT_TIMESTAMP)",
                [kind.into()],
            )
        };
        db.execute_raw(insert("entry")).await?;
        assert_constraint(
            backend,
            UniqueViolation,
            db.execute_raw(insert("load")).await,
        );
    }
    Ok(())
}
