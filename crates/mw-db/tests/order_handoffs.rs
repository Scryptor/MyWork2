//! Только подтверждённые приёмы из журнала старой версии.
#![allow(clippy::unwrap_used)]
use chrono::{Duration, NaiveDateTime};
use mw_db::entity::{audit_log, client, order, order_handoff, status};
use sea_orm::{ActiveModelTrait, EntityTrait, QueryOrder, Set};

#[tokio::test]
async fn handoffs_migrate_only_proven_intakes() {
    for (backend, db) in mw_db::testing::all_backends_up_to(34).await {
        let now = NaiveDateTime::default();
        let case_at = now - Duration::days(3);
        let client = client::ActiveModel {
            full_name: Set("Клиент".into()),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        let status = status::Entity::find().one(&db).await.unwrap().unwrap();
        for id in [1, 2] {
            order::Entity::insert(order::ActiveModel {
                id: Set(id),
                client_id: Set(client.id),
                status_id: Set(status.id),
                received_at: Set(now),
                created_at: Set(now),
                updated_at: Set(now),
                version: Set(7),
                ..Default::default()
            })
            .exec(&db)
            .await
            .unwrap();
        }
        let case = serde_json::json!({"at":case_at}).to_string();
        let actions = [
            (1, "order.created", None),
            (1, "order.status_changed", Some(r#"{"to_issued":true}"#)),
            (1, "order.warranty_case", Some(case.as_str())),
            (1, "legacy.status", None),
            (1, "order.created", None),
            (99, "order.created", None),
            (99, "order.warranty_case", None),
            (2, "order.warranty_case", Some("{")),
            (2, "order.warranty_case", Some(r#"{"at":"???"}"#)),
        ];
        for (order_id, action, details) in actions {
            audit_log::Entity::insert(audit_log::ActiveModel {
                at: Set(now),
                user_name: Set("Анна".into()),
                action: Set(action.into()),
                order_id: Set(Some(order_id)),
                details: Set(details.map(str::to_owned)),
                ..Default::default()
            })
            .exec(&db)
            .await
            .unwrap();
        }
        let history = audit_log::Entity::find().order_by_asc(audit_log::Column::Id);
        let original = history.clone().all(&db).await.unwrap();
        mw_db::migrate(&db).await.unwrap();
        mw_db::migrate(&db).await.unwrap();
        assert_eq!(history.all(&db).await.unwrap(), original);
        assert_eq!(
            order::Entity::find_by_id(1)
                .one(&db)
                .await
                .unwrap()
                .unwrap()
                .version,
            7
        );
        let rows = order_handoff::Entity::find()
            .order_by_asc(order_handoff::Column::AuditId)
            .all(&db)
            .await
            .unwrap();
        let kinds: Vec<_> = rows
            .iter()
            .filter(|r| r.order_id == 1)
            .map(|r| r.kind.as_str())
            .collect();
        assert_eq!(kinds, ["intake", "warranty"], "{backend}");
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].audit_id, original[0].id);
        assert_eq!(rows[0].point_id, None);
        assert_eq!(rows[0].at, now);
        assert_eq!(rows[1].at, case_at);
        for row in &rows[2..] {
            assert_eq!(row.order_id, 2);
            assert_eq!(row.at, now);
            assert_eq!(row.kind, "warranty");
        }
    }
}
