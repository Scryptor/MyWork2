//! Установка на прежнюю базу сохраняет позиции. Ссылки держит сама БД.
#![allow(clippy::unwrap_used)]
use crate::common::assert_constraint;
use mw_db::entity::{stock_category, stock_item};
use mw_db::testing::all_backends_up_to;
use sea_orm::{ActiveModelTrait, ConnectionTrait, EntityTrait, Set, TransactionTrait};
use sqlx::error::ErrorKind::ForeignKeyViolation;

#[tokio::test]
async fn existing_items_are_uncategorized_and_references_are_checked() {
    for (backend, db) in all_backends_up_to(36).await {
        db.execute_unprepared(
            "INSERT INTO stock_items (name, quantity, created_at, updated_at) VALUES ('Плата', 7, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
        ).await.unwrap();
        mw_db::migrate(&db).await.unwrap();
        let row = stock_item::Entity::find().one(&db).await.unwrap().unwrap();
        assert_eq!(
            (row.name.as_str(), row.quantity, row.category_id),
            ("Плата", 7, None),
            "{backend}"
        );
        let result = stock_item::ActiveModel {
            id: Set(row.id),
            category_id: Set(Some(42)),
            ..Default::default()
        }
        .update(&db)
        .await;
        assert_constraint(backend, ForeignKeyViolation, result);
        // Родитель может появиться в следующей порции переноса. Ссылка
        // проверяется при фиксации, а не в момент INSERT ... RETURNING.
        let tx = db.begin().await.unwrap();
        stock_category::ActiveModel {
            name: Set("Дочерняя".into()),
            parent_id: Set(Some(42)),
            ..Default::default()
        }
        .insert(&tx)
        .await
        .unwrap();
        assert_constraint(backend, ForeignKeyViolation, tx.commit().await);
    }
}
