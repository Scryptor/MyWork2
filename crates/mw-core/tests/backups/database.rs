#![allow(clippy::unwrap_used)]

use std::io::Write;
use std::path::Path;

use mw_db::entity::role;
use sea_orm::{ConnectionTrait, DatabaseConnection, EntityTrait, QueryOrder, sqlx};

/// Для новой файловой БД используем готовые миграции SQLite из all_backends().
/// Копии прежних версий и результат восстановления открываем с обычными миграциями.
pub(super) async fn open_sqlite(seed: &DatabaseConnection, path: &Path) -> DatabaseConnection {
    let existing = path.try_exists().unwrap();
    if !existing {
        let mut conn = seed.get_sqlite_connection_pool().acquire().await.unwrap();
        let image = conn.serialize(None).await.unwrap();
        std::fs::File::create_new(path)
            .unwrap()
            .write_all(image.as_ref())
            .unwrap();
    }
    let db = mw_db::connect(&mw_db::sqlite_url(path)).await.unwrap();
    if existing {
        mw_db::migrate(&db).await.unwrap();
    }
    db
}

async fn roles(db: &DatabaseConnection) -> Vec<role::Model> {
    role::Entity::find()
        .order_by_asc(role::Column::Id)
        .all(db)
        .await
        .unwrap()
}

#[tokio::test]
async fn file_fixture_uses_wal_and_preserves_its_own_changes_on_reopen() {
    for (label, seed) in mw_db::testing::all_backends().await {
        if label != "sqlite" {
            continue;
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("mywork.db");
        // Отличаем снимок от повторного запуска миграций на пустом файле.
        seed.execute_unprepared("UPDATE roles SET version = version + 1")
            .await
            .unwrap();
        let original = roles(&seed).await;
        let first = open_sqlite(&seed, &path).await;
        assert_eq!(roles(&first).await, original);
        let journal: String = sqlx::query_scalar("PRAGMA journal_mode")
            .fetch_one(first.get_sqlite_connection_pool())
            .await
            .unwrap();
        assert_eq!(journal, "wal");
        first
            .execute_unprepared("UPDATE roles SET version = version + 1")
            .await
            .unwrap();
        let changed = roles(&first).await;
        assert_ne!(changed, original);
        first.close().await.unwrap();

        let reopened = open_sqlite(&seed, &path).await;
        assert_eq!(roles(&reopened).await, changed);
        reopened.close().await.unwrap();
        assert_eq!(roles(&seed).await, original);
    }
}
