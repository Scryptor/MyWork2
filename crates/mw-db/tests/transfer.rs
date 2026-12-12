#![allow(clippy::unwrap_used)]
use mw_db::testing::all_backends;
use mw_db::transfer::check_schema;
use sea_orm::ConnectionTrait;

#[tokio::test]
async fn a_new_or_unknown_table_cannot_be_silently_lost() {
    for (_, db) in all_backends().await {
        check_schema(&db).await.unwrap();
        db.execute_unprepared("CREATE TABLE extra_data (id BIGINT PRIMARY KEY)")
            .await
            .unwrap();
        assert!(check_schema(&db).await.is_err());
    }
}
