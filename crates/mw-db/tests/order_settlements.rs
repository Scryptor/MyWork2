//! Обновление напрямую и через версию с разовой отметкой старых выдач.
use mw_db::entity::order;
use mw_db::testing::{all_backends, all_backends_up_to};
use sea_orm::{ConnectionTrait, DbErr, EntityTrait, QueryOrder};

#[tokio::test]
async fn settlements_survive_upgrade_and_transfer() -> Result<(), DbErr> {
    for version in [39, 40] {
        for (backend, db) in all_backends_up_to(version).await {
            db.execute_unprepared(
                "INSERT INTO clients (id, created_at, updated_at) VALUES (1, '2025-01-02', '2025-01-02');
                 INSERT INTO legacy_imports (id, imported_at, source_path, mode, report)
                    VALUES (1, '2025-01-02', '', 'into_empty', '{}');
                 INSERT INTO orders (id, client_id, status_id, final_price, received_at, created_at, updated_at, version)
                 SELECT n, 1, (SELECT id FROM statuses WHERE kind='issued' LIMIT 1), 100000,
                        '2024-12-01 10:00:00', '2024-12-01 10:00:00', '2024-12-03 10:00:00', 7
                 FROM (SELECT 1 AS n UNION ALL SELECT 2 UNION ALL SELECT 3 UNION ALL SELECT 4
                         UNION ALL SELECT 5 UNION ALL SELECT 6 UNION ALL SELECT 7 UNION ALL SELECT 8) AS numbers;
                 INSERT INTO legacy_rows (import_id, source, source_key, target_table, target_id, raw)
                    SELECT 1, 'Catalog', CAST(id AS TEXT), 'orders', id, '{}' FROM orders WHERE id <= 3;
                 UPDATE orders SET deleted_at = '2025-01-13 10:00:00' WHERE id = 1;
                 UPDATE orders SET status_id = (SELECT id FROM statuses WHERE kind='open' LIMIT 1) WHERE id = 3;
                 UPDATE orders SET final_price = NULL WHERE id = 4;
                 UPDATE orders SET discount = 70000 WHERE id IN (5,6);
                 UPDATE orders SET urgency_fee = 1 WHERE id = 6;
                 INSERT INTO order_payments (order_id, day, amount, stage, added_at, legacy)
                   SELECT id, '2025-01-15', 30000, 'after_issue', '2025-01-15 10:00:00', FALSE
                   FROM orders WHERE id IN (2,5,6);
                 INSERT INTO order_payments (order_id, day, amount, stage, added_at, legacy)
                   VALUES (7, '2025-01-15', 100001, 'at_issue', '2025-01-15 10:00:00', FALSE);",
            ).await?;
            if version == 40 {
                // У № 2 после первого обновления приняли 300 ₽ и сняли отметку.
                db.execute_unprepared("UPDATE orders SET legacy_issue = TRUE WHERE id = 1")
                    .await?;
            }
            mw_db::migrate(&db).await?;
            let states = order::Entity::find()
                .order_by_asc(order::Column::Id)
                .all(&db)
                .await?;
            let expected = [
                ("historical", true),
                (
                    if version == 39 {
                        "historical"
                    } else {
                        "previous"
                    },
                    true,
                ),
                ("open", false),
                ("review", false),
                ("settled", false),
                ("previous", false),
                ("settled", false),
                ("previous", false),
            ];
            assert_eq!(
                states
                    .iter()
                    .map(|o| (o.settlement_kind.as_str(), o.settlement_history))
                    .collect::<Vec<_>>(),
                expected,
                "{backend} / {version}"
            );
            db.execute_unprepared("UPDATE orders SET settlement_kind='verified_history', settlement_debt=80000 WHERE id=1").await?;
            let orders = order::Entity::find().order_by_asc(order::Column::Id);
            let before = orders.clone().all(&db).await?;
            assert!(before.iter().all(|o| o.version == 7));
            mw_db::migrate(&db).await?;
            assert_eq!(orders.all(&db).await?, before, "{backend}");
        }
    }
    for (backend, db) in all_backends().await {
        db.execute_unprepared(
            "INSERT INTO clients (id, created_at, updated_at) VALUES (1, '2025-01-02', '2025-01-02');
             INSERT INTO orders (id, client_id, status_id, received_at, created_at, updated_at)
                VALUES (1, 1, (SELECT id FROM statuses WHERE kind='open' LIMIT 1),
                 '2024-12-01 10:00:00', '2024-12-01 10:00:00', '2024-12-03 10:00:00');").await?;
        let open = order::Entity::find_by_id(1).one(&db).await?;
        assert!(
            open.is_some_and(|o| o.settlement_kind == "open"
                && !o.settlement_history
                && o.settlement_snapshot.is_none()),
            "{backend}"
        );
    }
    Ok(())
}
