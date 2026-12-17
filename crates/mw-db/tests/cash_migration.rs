//! Обновление рабочей базы без пересчёта сумм, повторов и расширения прав кассира.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use chrono::NaiveDate;
use mw_db::entity::{client, order, order_payment, role};
use mw_db::testing::all_backends_up_to;
use sea_orm::{ConnectionTrait, EntityTrait, Set, Statement};

#[tokio::test]
async fn existing_payments_enter_the_book_once_and_only_admin_gains_access() {
    for (backend, db) in all_backends_up_to(48).await {
        let stamp = NaiveDate::from_ymd_opt(2026, 12, 14)
            .unwrap()
            .and_hms_opt(9, 15, 0)
            .unwrap();
        let client_id = client::Entity::insert(client::ActiveModel {
            full_name: Set("Тестовый клиент".into()),
            created_at: Set(stamp),
            updated_at: Set(stamp),
            ..Default::default()
        })
        .exec(&db)
        .await
        .unwrap()
        .last_insert_id;
        for removed in [false, true] {
            let order_id = order::Entity::insert(order::ActiveModel {
                client_id: Set(client_id),
                status_id: Set(1),
                received_at: Set(stamp),
                created_at: Set(stamp),
                updated_at: Set(stamp),
                deleted_at: Set(removed.then_some(stamp)),
                ..Default::default()
            })
            .exec(&db)
            .await
            .unwrap()
            .last_insert_id;
            order_payment::Entity::insert(order_payment::ActiveModel {
                order_id: Set(order_id),
                day: Set(stamp.date()),
                amount: Set(12_345),
                stage: Set("before_issue".into()),
                added_at: Set(stamp),
                legacy: Set(false),
                ..Default::default()
            })
            .exec(&db)
            .await
            .unwrap();
        }
        let admin = r#"["orders_create","orders_edit","orders_delete","order_dates_edit","order_master_assign","reports_view","data_export","stock_view","stock_create","stock_edit","stock_delete","clients_view","clients_create","clients_edit","clients_delete","clients_merge","settings_manage","users_manage","audit_view","assignments_use","cash","future"]"#;
        let mut roles = Vec::new();
        for (name, permissions) in [("Все", admin), ("Кассир", r#"["cash"]"#)] {
            let id = role::Entity::insert(role::ActiveModel {
                name: Set(name.into()),
                permissions: Set(permissions.into()),
                version: Set(5),
                ..Default::default()
            })
            .exec(&db)
            .await
            .unwrap()
            .last_insert_id;
            roles.push(id);
        }
        mw_db::migrate(&db).await.unwrap();
        mw_db::migrate(&db).await.unwrap();
        let rows = db
            .query_all_raw(Statement::from_string(
                db.get_database_backend(),
                "SELECT amount, point_id, estimated, method, contact FROM cash_entries",
            ))
            .await
            .unwrap();
        assert_eq!(rows.len(), 1, "{backend}");
        assert_eq!(rows[0].try_get_by_index::<i64>(0).unwrap(), 12_345);
        assert_eq!(rows[0].try_get_by_index::<i64>(1).unwrap(), 0);
        assert!(rows[0].try_get_by_index::<bool>(2).unwrap());
        assert_eq!(rows[0].try_get_by_index::<Option<String>>(3).unwrap(), None);
        assert_eq!(
            rows[0].try_get_by_index::<String>(4).unwrap(),
            "Тестовый клиент"
        );
        let admin = role::Entity::find_by_id(roles[0])
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        for permission in ["cash_view", "cash_manage", "future"] {
            assert!(admin.permissions.contains(permission));
        }
        assert_eq!(admin.version, 6);
        let cashier = role::Entity::find_by_id(roles[1])
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(cashier.permissions, r#"["cash"]"#);
        assert_eq!(cashier.version, 5);
    }
}
