//! Изоляция тестовых баз и уборка временных схем PostgreSQL.
// Помощники интеграционных тестов вне `#[test]`-функций: unwrap здесь допустим.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, Instant};

use mw_db::entity::{role, setting, status};
use mw_db::testing::{all_backends, all_backends_up_to, postgres_isolated};
use sea_orm::{
    ConnectionTrait, Database, DatabaseConnection, DbBackend, EntityTrait, QueryOrder, Statement,
};

async fn seed_rows(
    db: &DatabaseConnection,
) -> (Vec<role::Model>, Vec<status::Model>, Vec<setting::Model>) {
    (
        role::Entity::find()
            .order_by_asc(role::Column::Id)
            .all(db)
            .await
            .unwrap(),
        status::Entity::find()
            .order_by_asc(status::Column::Id)
            .all(db)
            .await
            .unwrap(),
        setting::Entity::find()
            .order_by_asc(setting::Column::Key)
            .all(db)
            .await
            .unwrap(),
    )
}

// Случайный идентификатор мастерской проверяем отдельно от воспроизводимых стартовых данных.
fn take_label_scope(settings: &mut [setting::Model]) -> String {
    let row = settings
        .iter_mut()
        .find(|s| s.key == "thermal_labels_scope")
        .unwrap();
    let scope: String = serde_json::from_str(&row.value).unwrap();
    assert_eq!(hex::decode(&scope).unwrap().len(), 32);
    row.value.clear();
    scope
}

#[tokio::test]
async fn test_databases_match_fresh_migrations_and_are_independent() {
    let first = all_backends().await;
    for (label, db) in &first {
        mw_db::transfer::check_schema(db).await.unwrap();
        if db.get_database_backend() == DbBackend::Sqlite {
            let pool = db.get_sqlite_connection_pool();
            assert_eq!(pool.options().get_max_connections(), 1);
            let params: (i64, String, i64, i64) = sqlx::query_as(
                "SELECT foreign_keys, journal_mode, synchronous, timeout
                 FROM pragma_foreign_keys, pragma_journal_mode, pragma_synchronous, pragma_busy_timeout",
            )
            .fetch_one(pool)
            .await
            .unwrap();
            assert_eq!(params, (1, "memory".into(), 1, 5000));
        }
        let changed = db
            .execute_unprepared("UPDATE roles SET version = version + 1")
            .await
            .unwrap();
        assert!(changed.rows_affected() > 0, "{label}");
    }

    // Ветка с числом шагов всегда проходит настоящие миграции.
    let clean = all_backends_up_to(0).await;
    for ((label, copy), (other, reference)) in all_backends().await.into_iter().zip(clean) {
        assert_eq!(label, other);
        mw_db::migrate(&reference).await.unwrap();
        mw_db::transfer::check_schema(&copy).await.unwrap();
        let original = &first.iter().find(|(kind, _)| *kind == label).unwrap().1;
        let mut expected = seed_rows(&reference).await;
        let mut changed = seed_rows(original).await;
        let mut copied = seed_rows(&copy).await;
        let fresh_scope = take_label_scope(&mut expected.2);
        assert_ne!(take_label_scope(&mut copied.2), fresh_scope, "{label}");
        take_label_scope(&mut changed.2);
        assert_ne!(changed, expected, "{label}");
        assert_eq!(copied, expected, "{label}");
    }
}

/// Отдельное подключение к той же базе: смотреть на схемы со стороны.
async fn observer() -> Option<DatabaseConnection> {
    let url = std::env::var("MW_TEST_PG_URL").ok()?;
    Some(Database::connect(url).await.unwrap())
}

async fn holds(db: &DatabaseConnection, sql: &str, name: &str) -> bool {
    db.query_one_raw(Statement::from_sql_and_values(
        DbBackend::Postgres,
        sql,
        [name.into()],
    ))
    .await
    .unwrap()
    .unwrap()
    .try_get_by_index::<bool>(0)
    .unwrap()
}

async fn schema_exists(db: &DatabaseConnection, name: &str) -> bool {
    holds(
        db,
        "SELECT EXISTS (SELECT 1 FROM pg_namespace WHERE nspname = $1)",
        name,
    )
    .await
}

async fn current_schema(db: &DatabaseConnection) -> String {
    db.query_one_raw(Statement::from_string(
        DbBackend::Postgres,
        "SELECT current_schema()",
    ))
    .await
    .unwrap()
    .unwrap()
    .try_get_by_index::<String>(0)
    .unwrap()
}

/// Ждёт, пока PostgreSQL завершит сеансы закрытого пула: схема занята, пока есть сеанс
/// с `application_name`, равным её имени.
async fn wait_until_sessions_end(db: &DatabaseConnection, schema: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while holds(
        db,
        "SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE application_name = $1)",
        schema,
    )
    .await
    {
        assert!(
            Instant::now() < deadline,
            "сеансы схемы {schema} не завершились"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn abandoned_schema_is_dropped_when_next_one_is_created() {
    let Some(observer) = observer().await else {
        return;
    };
    let first = postgres_isolated().await.unwrap();
    let schema = current_schema(&first).await;
    first.close().await.unwrap();
    wait_until_sessions_end(&observer, &schema).await;

    let _next = postgres_isolated().await.unwrap();
    assert!(
        !schema_exists(&observer, &schema).await,
        "брошенная схема {schema} осталась"
    );
}

#[tokio::test]
async fn schema_with_live_pool_survives_next_creation() {
    let Some(observer) = observer().await else {
        return;
    };
    let first = postgres_isolated().await.unwrap();
    let schema = current_schema(&first).await;

    let _next = postgres_isolated().await.unwrap();
    assert!(
        schema_exists(&observer, &schema).await,
        "схему {schema} удалили, хотя её пул жив"
    );
    first
        .execute_unprepared("SELECT count(*) FROM seaql_migrations")
        .await
        .unwrap();
}

#[tokio::test]
async fn unmarked_schema_is_kept() {
    let Some(observer) = observer().await else {
        return;
    };
    // Так выглядят схемы из кода до уборки: ими может пользоваться тест старой ветки.
    let mut random = [0u8; 8];
    getrandom::fill(&mut random).unwrap();
    let schema = format!("mw_t_{}", hex::encode(random));
    observer
        .execute_unprepared(&format!("CREATE SCHEMA {schema}"))
        .await
        .unwrap();

    let _next = postgres_isolated().await.unwrap();
    let kept = schema_exists(&observer, &schema).await;
    observer
        .execute_unprepared(&format!("DROP SCHEMA IF EXISTS {schema}"))
        .await
        .unwrap();
    assert!(kept, "схему {schema} без пометки удалили");
}
