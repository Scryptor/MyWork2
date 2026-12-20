//! Обновление существующей базы сохраняет за каждым заказом свой ключ.
#![allow(clippy::unwrap_used)]
use chrono::NaiveDateTime;
use mw_db::entity::{client, order, status};
use sea_orm::{ConnectionTrait, EntityTrait, Set};

#[tokio::test]
async fn tokens_cover_every_page() {
    for (label, db) in mw_db::testing::all_backends_up_to(31).await {
        const AT: &str = "'2026-11-01 10:00:00'";
        db.execute_unprepared(&format!(
            "INSERT INTO clients (id, full_name, created_at, updated_at) VALUES (1, 'Клиент', {AT}, {AT})"
        )).await.unwrap();
        db.execute_unprepared(&format!(
            "INSERT INTO orders (client_id, status_id, received_at, created_at, updated_at) \
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<257) \
             SELECT 1, (SELECT MIN(id) FROM statuses), {AT}, {AT}, {AT} FROM n"
        ))
        .await
        .unwrap();
        mw_db::migrate(&db).await.unwrap();

        let rows = order::Entity::find().all(&db).await.unwrap();
        assert_eq!(rows.len(), 257, "{label}");
        let mut tokens = std::collections::HashSet::new();
        for row in rows {
            let token = row.status_token.unwrap();
            assert_eq!(token.len(), 32, "{label}, заказ {}", row.id);
            assert!(tokens.insert(token), "{label}, заказ {}", row.id);
        }
    }
}

#[tokio::test]
async fn old_orders_receive_distinct_stable_status_tokens() {
    for (_, db) in mw_db::testing::all_backends_up_to(31).await {
        let now = NaiveDateTime::default();
        let client_id = client::Entity::insert(client::ActiveModel {
            full_name: Set("Тест".into()),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        })
        .exec(&db)
        .await
        .unwrap()
        .last_insert_id;
        let status_id = status::Entity::find().one(&db).await.unwrap().unwrap().id;
        for id in 1..=2 {
            order::Entity::insert(order::ActiveModel {
                id: Set(id),
                client_id: Set(client_id),
                status_id: Set(status_id),
                received_at: Set(now),
                created_at: Set(now),
                updated_at: Set(now),
                ..Default::default()
            })
            .exec(&db)
            .await
            .unwrap();
        }
        mw_db::migrate(&db).await.unwrap();
        let first = order::Entity::find_by_id(1)
            .one(&db)
            .await
            .unwrap()
            .unwrap()
            .status_token
            .unwrap();
        let second = order::Entity::find_by_id(2)
            .one(&db)
            .await
            .unwrap()
            .unwrap()
            .status_token
            .unwrap();
        assert_eq!(first.len(), 32);
        assert_ne!(first, second);
        mw_db::migrate(&db).await.unwrap();
        assert_eq!(
            order::Entity::find_by_id(1)
                .one(&db)
                .await
                .unwrap()
                .unwrap()
                .status_token
                .unwrap(),
            first
        );
    }
}
