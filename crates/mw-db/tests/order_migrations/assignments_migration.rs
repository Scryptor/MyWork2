//! После обновления штатные роли получают доску поручений, а изменённая роль сохраняет свои права.
#![allow(clippy::unwrap_used)]

use mw_db::entity::role;
use mw_db::testing::all_backends_up_to;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};

#[tokio::test]
async fn board_permission_preserves_custom_roles_and_recognizes_full_administrators() {
    const BEFORE_ASSIGNMENTS: u32 = 22;
    for (label, db) in all_backends_up_to(BEFORE_ASSIGNMENTS).await {
        let admin = role::Entity::find()
            .filter(role::Column::Name.eq("Администратор"))
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        role::ActiveModel {
            name: Set("Директор".into()),
            permissions: Set(admin.permissions),
            version: Set(7),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        let master = role::Entity::find()
            .filter(role::Column::Name.eq("Мастер"))
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        let mut custom: role::ActiveModel = master.into();
        custom.permissions = Set("[]".into());
        custom.version = Set(8);
        custom.update(&db).await.unwrap();
        mw_db::migrate_up_to(&db, 2).await.unwrap();
        for row in role::Entity::find().all(&db).await.unwrap() {
            let permissions: Vec<String> = serde_json::from_str(&row.permissions).unwrap();
            assert_eq!(
                permissions.iter().any(|p| p == "assignments_use"),
                row.name != "Мастер",
                "{label}: {}",
                row.name
            );
            let expected_version = match row.name.as_str() {
                "Мастер" | "Директор" => 8,
                _ => 3,
            };
            assert_eq!(row.version, expected_version, "{label}: {}", row.name);
        }
    }
}
