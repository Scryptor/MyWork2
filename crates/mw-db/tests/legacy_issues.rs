//! Уже выданные заказы из MyWork 2 при первом обновлении.
use mw_db::entity::{audit_log, order, order_payment};
use sea_orm::{ConnectionTrait, DbErr, EntityTrait, QueryOrder};

#[tokio::test]
async fn upgrade_marks_only_issued_orders_from_the_old_catalog_once() -> Result<(), DbErr> {
    for (backend, db) in mw_db::testing::all_backends_up_to(39).await {
        // № 1–3 выданы, № 4 ещё в работе. У № 2 нет даты выдачи, у № 4 осталась старая.
        // № 5 создан в новой программе, № 6 упоминается лишь в следах списания со склада.
        db.execute_unprepared(
            "INSERT INTO clients (id, created_at, updated_at) VALUES (1, '2025-01-02', '2025-01-02');
             INSERT INTO legacy_imports (id, imported_at, source_path, mode, report)
                VALUES (1, '2025-01-02', '', 'into_empty', '{}');
             INSERT INTO orders (id, client_id, status_id, received_at, issued_at, created_at, updated_at, version)
             SELECT n, 1, (SELECT id FROM statuses WHERE kind='issued' LIMIT 1),
                    '2024-12-01 10:00:00', '2024-12-03 10:00:00', '2024-12-01 10:00:00', '2024-12-03 10:00:00', 7
             FROM (SELECT 1 AS n UNION ALL SELECT 2 UNION ALL SELECT 3 UNION ALL SELECT 4
                     UNION ALL SELECT 5 UNION ALL SELECT 6) AS numbers;
             INSERT INTO legacy_rows (import_id, source, source_key, target_table, target_id, raw)
                SELECT 1, 'Catalog', CAST(id AS TEXT), 'orders', id, '{}' FROM orders WHERE id <= 4;
             INSERT INTO legacy_rows (import_id, source, source_key, target_table, target_id, raw)
                VALUES (1, 'StockMap', '1', 'orders', 6, '{}');
             UPDATE orders SET issued_at = NULL, deleted_at = '2025-01-13 10:00:00' WHERE id = 2;
             UPDATE orders SET status_id = (SELECT id FROM statuses WHERE kind='open' LIMIT 1) WHERE id = 4;
             INSERT INTO order_payments (order_id, day, amount, stage, added_at, legacy)
               VALUES (1, '2024-12-01', 50000, 'before_issue', '2024-12-01 10:00:00', TRUE),
                      (3, '2025-01-15', 30000, 'after_issue', '2025-01-15 10:00:00', FALSE);
             INSERT INTO audit_log (order_id, action, at) VALUES
               (1, 'legacy.status', '2024-12-03 10:00:00'),
               (3, 'order.status_changed', '2025-01-05 10:00:00');",
        )
        .await?;
        let history = audit_log::Entity::find().order_by_asc(audit_log::Column::Id);
        let payments = order_payment::Entity::find().order_by_asc(order_payment::Column::Id);
        let before = (
            history.clone().all(&db).await?,
            // Старая схема ещё не знает ссылок возврата. Сравниваем все поля платежа.
            order_payment::Entity::find()
                .from_raw_sql(sea_orm::Statement::from_string(
                    db.get_database_backend(),
                    "SELECT *, CAST(NULL AS BIGINT) AS reversal_of FROM order_payments ORDER BY id",
                ))
                .all(&db)
                .await?,
        );
        mw_db::migrate(&db).await?;
        assert_eq!(before, (history.all(&db).await?, payments.all(&db).await?));
        let orders = order::Entity::find()
            .order_by_asc(order::Column::Id)
            .all(&db)
            .await?;
        assert!(orders.iter().all(|o| o.version == 7));
        let ids: Vec<_> = orders
            .iter()
            .filter(|o| o.legacy_issue)
            .map(|o| o.id)
            .collect();
        assert_eq!(ids, [1, 2, 3], "{backend}");
        db.execute_unprepared(
            "UPDATE orders SET status_id = (SELECT id FROM statuses WHERE kind='issued' LIMIT 1) WHERE id = 4",
        ).await?;
        mw_db::migrate(&db).await?;
        let newly_issued = order::Entity::find_by_id(4).one(&db).await?;
        assert!(newly_issued.is_some_and(|o| !o.legacy_issue), "{backend}");
    }
    Ok(())
}
