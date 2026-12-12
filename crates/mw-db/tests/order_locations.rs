//! Сохранённые ссылки на карточки, объединённые до обновления.
#![allow(clippy::unwrap_used)]
use chrono::NaiveDateTime;
use mw_db::entity::{audit_log, client};
use sea_orm::{EntityTrait, Set};

#[tokio::test]
async fn old_merges_recover_the_link_from_history() {
    for (_, db) in mw_db::testing::all_backends_up_to(30).await {
        let now = NaiveDateTime::default();
        for id in 1..=3 {
            client::Entity::insert(client::ActiveModel {
                id: Set(id),
                full_name: Set("Клиент".into()),
                created_at: Set(now),
                updated_at: Set(now),
                deleted_at: Set((id != 3).then_some(now)),
                ..Default::default()
            })
            .exec(&db)
            .await
            .unwrap();
        }
        for id in [1, 2] {
            audit_log::Entity::insert(audit_log::ActiveModel {
                at: Set(now),
                user_name: Set("Мастер".into()),
                action: Set("client.merged".into()),
                client_id: Set(Some(id + 1)),
                summary: Set("Объединение".into()),
                details: Set(Some(serde_json::json!({"sources":[{"id":id}]}).to_string())),
                ..Default::default()
            })
            .exec(&db)
            .await
            .unwrap();
        }
        mw_db::migrate(&db).await.unwrap();
        for id in [1, 2] {
            assert_eq!(
                client::Entity::find_by_id(id)
                    .one(&db)
                    .await
                    .unwrap()
                    .unwrap()
                    .merged_into_id,
                Some(id + 1)
            );
        }
    }
}
