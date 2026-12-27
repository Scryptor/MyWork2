// Помощники интеграционных тестов вне `#[test]`-функций: unwrap здесь допустим.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
use crate::common::assert_constraint;
use chrono::NaiveDate;
use mw_db::entity::{
    client, client_phone, dictionary_item, legacy_import, legacy_row, order, role, setting, status,
};
use mw_db::ids::IdTable;
use mw_domain::permission::PermissionSet;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, DbErr, EntityTrait,
    PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, Set, Statement,
};
use sqlx::error::ErrorKind::{ForeignKeyViolation, UniqueViolation};

fn now() -> chrono::NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 11, 11)
        .and_then(|d| d.and_hms_opt(12, 0, 0))
        .unwrap_or_default()
}

async fn insert_client_row(db: &DatabaseConnection, id: Option<i64>) -> i64 {
    let model = client::ActiveModel {
        id: id.map_or(sea_orm::NotSet, Set),
        full_name: Set("Иванов Иван".to_owned()),
        created_at: Set(now()),
        updated_at: Set(now()),
        ..Default::default()
    };
    client::Entity::insert(model)
        .exec(db)
        .await
        .unwrap()
        .last_insert_id
}

async fn insert_order_row_with_id(db: &DatabaseConnection, client_id: i64, id: i64) -> i64 {
    insert_order(db, client_id, Some(id)).await.unwrap()
}

async fn insert_order_row(db: &DatabaseConnection, client_id: i64) -> Result<i64, DbErr> {
    insert_order(db, client_id, None).await
}

async fn insert_order(
    db: &DatabaseConnection,
    client_id: i64,
    id: Option<i64>,
) -> Result<i64, DbErr> {
    let first_status = status::Entity::find()
        .order_by_asc(status::Column::SortOrder)
        .one(db)
        .await?
        .ok_or_else(|| DbErr::Custom("нет стартовых статусов".to_owned()))?;
    let model = order::ActiveModel {
        id: id.map_or(sea_orm::NotSet, Set),
        client_id: Set(client_id),
        status_id: Set(first_status.id),
        received_at: Set(now()),
        created_at: Set(now()),
        updated_at: Set(now()),
        ..Default::default()
    };
    Ok(model.insert(db).await?.id)
}

async fn pragma(db: &DatabaseConnection, name: &str) -> String {
    let row = db
        .query_one_raw(Statement::from_string(
            db.get_database_backend(),
            format!("PRAGMA {name}"),
        ))
        .await
        .unwrap()
        .unwrap();
    // Значение pragma бывает и числом (foreign_keys), и строкой (journal_mode).
    match row.try_get_by_index::<String>(0) {
        Ok(text) => text,
        Err(_) => row.try_get_by_index::<i64>(0).unwrap().to_string(),
    }
}

// До обновления схемы запрашиваем у INSERT только id. Остальные колонки
// современной модели могут ещё отсутствовать.
async fn old_order(db: &DatabaseConnection, client_id: i64, fields: order::ActiveModel) -> i64 {
    order::Entity::insert(order::ActiveModel {
        client_id: Set(client_id),
        status_id: Set(1),
        received_at: Set(now()),
        created_at: Set(now()),
        updated_at: Set(now()),
        ..fields
    })
    .exec(db)
    .await
    .unwrap()
    .last_insert_id
}

#[tokio::test]
async fn event_times_link_only_proven_issues_and_leave_history_intact() {
    use mw_db::entity::{audit_log, order_event_time};
    use serde_json::json;
    for (label, db) in mw_db::testing::all_backends_up_to(42).await {
        let client_id = insert_client_row(&db, None).await;
        let mut proven = None;
        for case in ["issue", "multiple", "manual", "cleared", "buyout"] {
            let id = old_order(
                &db,
                client_id,
                order::ActiveModel {
                    issued_at: Set((case != "cleared").then(now)),
                    ..Default::default()
                },
            )
            .await;
            let event = |action: &str, details: serde_json::Value| audit_log::ActiveModel {
                at: Set(now()),
                action: Set(action.into()),
                order_id: Set(Some(id)),
                user_name: Set("Мастер".into()),
                summary: Set("Выдан".into()),
                details: Set(Some(details.to_string())),
                ..Default::default()
            };
            let mut issue = json!({"from_issued":false,"to_issued":true,"intent":"issue"});
            if case == "buyout" {
                issue["without_repair"] = json!("buyout");
            }
            let row = event("order.status_changed", issue.clone())
                .insert(&db)
                .await
                .unwrap();
            match case {
                "issue" => proven = Some(row),
                "multiple" => {
                    event("order.status_changed", issue)
                        .insert(&db)
                        .await
                        .unwrap();
                }
                "manual" => {
                    event(
                        "order.updated",
                        json!({"changes":{"issued_at":[null, now()]}}),
                    )
                    .insert(&db)
                    .await
                    .unwrap();
                }
                _ => {}
            }
        }
        mw_db::migrate(&db).await.unwrap();
        mw_db::migrate(&db).await.unwrap();
        let row = proven.unwrap();
        assert_eq!(
            order_event_time::Entity::find().all(&db).await.unwrap(),
            vec![order_event_time::Model {
                audit_id: row.id,
                order_id: row.order_id.unwrap(),
                at: row.at,
                linked_issue: true
            }],
            "{label}"
        );
        assert_eq!(
            audit_log::Entity::find_by_id(row.id)
                .one(&db)
                .await
                .unwrap(),
            Some(row)
        );
    }
}

#[tokio::test]
async fn migration_creates_schema_and_seed_on_every_backend() {
    for (label, db) in mw_db::testing::all_backends().await {
        let statuses = status::Entity::find()
            .order_by_asc(status::Column::SortOrder)
            .all(&db)
            .await
            .unwrap();
        assert_eq!(
            statuses.iter().map(|s| s.name.as_str()).collect::<Vec<_>>()[7],
            "Выдан",
            "{label}"
        );
        assert_eq!(statuses.len(), 8, "{label}");
        // Готовые «Мастер» и «Приёмщик» проверяет `users_roles_migration.rs`.
        let roles = role::Entity::find()
            .order_by_asc(role::Column::Id)
            .all(&db)
            .await
            .unwrap();
        assert_eq!(roles.len(), 3, "{label}");
        assert_eq!(roles[0].name, "Администратор");
        let perms: PermissionSet = serde_json::from_str(&roles[0].permissions).unwrap();
        assert_eq!(perms, PermissionSet::all());
        assert!(
            dictionary_item::Entity::find().count(&db).await.unwrap() > 40,
            "{label}"
        );
        mw_db::migrate(&db).await.unwrap(); // повторно — без ошибок
    }
}

#[tokio::test]
async fn foreign_keys_are_enforced_on_every_backend() {
    for (label, db) in mw_db::testing::all_backends().await {
        let res = insert_order_row(&db, /*client_id*/ 999).await;
        // заказ с несуществующим клиентом должен отклоняться
        assert_constraint(label, ForeignKeyViolation, res);
    }
}

#[tokio::test]
async fn sqlite_file_database_uses_wal() {
    let dir = tempfile::tempdir().unwrap();
    let db = mw_db::connect(&mw_db::sqlite_url(&dir.path().join("t.db")))
        .await
        .unwrap();
    assert_eq!(pragma(&db, "journal_mode").await, "wal");
    assert_eq!(pragma(&db, "foreign_keys").await, "1");
    db.close().await.unwrap();
}

#[tokio::test]
async fn set_next_id_continues_numbering_after_explicit_ids() {
    for (label, db) in mw_db::testing::all_backends().await {
        let client_id = insert_client_row(&db, Some(500)).await; // явный id, как при импорте
        insert_order_row_with_id(&db, client_id, 10_480).await;
        assert_eq!(
            mw_db::ids::max_id(&db, IdTable::Orders).await.unwrap(),
            10_480,
            "{label}"
        );
        mw_db::ids::set_next_id(&db, IdTable::Orders, 20_000)
            .await
            .unwrap();
        assert_eq!(
            insert_order_row(&db, client_id).await.unwrap(),
            20_000,
            "{label}"
        );
        mw_db::ids::set_next_id(&db, IdTable::Clients, 501)
            .await
            .unwrap();
        assert_eq!(insert_client_row(&db, None).await, 501, "{label}");
    }
}

/// Начальные данные первой миграции заморожены литералами. Если константы `mw-domain` изменились,
/// этот тест падает: нужна НОВАЯ миграция данных, а не правка выпущенной.
#[tokio::test]
async fn seed_data_equals_current_domain_constants() {
    use mw_domain::dictionary::DEFAULT_DICTIONARY;
    use mw_domain::status::DEFAULT_STATUSES;
    for (label, db) in mw_db::testing::all_backends().await {
        let statuses = status::Entity::find()
            .order_by_asc(status::Column::SortOrder)
            .all(&db)
            .await
            .unwrap();
        let got: Vec<_> = statuses
            .iter()
            .map(|s| {
                (
                    s.name.as_str(),
                    s.kind.as_str(),
                    s.color.as_str(),
                    s.sort_order,
                )
            })
            .collect();
        let want: Vec<_> = (0_i32..)
            .zip(DEFAULT_STATUSES.iter())
            .map(|(i, s)| (s.name, s.kind.as_str(), s.color, i))
            .collect();
        assert_eq!(got, want, "{label}: статусы");

        let admin = role::Entity::find()
            .filter(role::Column::Name.eq("Администратор"))
            .all(&db)
            .await
            .unwrap();
        assert_eq!(admin.len(), 1, "{label}");
        assert_eq!(
            admin[0].permissions,
            serde_json::to_string(&PermissionSet::all()).unwrap(),
            "{label}: права администратора"
        );

        for (kind, values) in DEFAULT_DICTIONARY {
            let items = dictionary_item::Entity::find()
                .filter(dictionary_item::Column::Kind.eq(kind.as_str()))
                .order_by_asc(dictionary_item::Column::SortOrder)
                .all(&db)
                .await
                .unwrap();
            let got: Vec<_> = items.iter().map(|i| i.value.as_str()).collect();
            assert_eq!(got, values.to_vec(), "{label}: справочник {kind:?}");
        }
        let total: usize = DEFAULT_DICTIONARY.iter().map(|(_, v)| v.len()).sum();
        assert_eq!(
            dictionary_item::Entity::find().count(&db).await.unwrap() as usize,
            total,
            "{label}"
        );
    }
}

/// Строка клиента только с колонками первой миграции.
async fn insert_client_row_with_phone(db: &DatabaseConnection, phone: &str) -> i64 {
    let key = mw_domain::phone::phone_key(phone);
    let model = client::ActiveModel {
        full_name: Set("Иванов Иван".to_owned()),
        phone: Set(phone.to_owned()),
        phone_key: Set(key),
        created_at: Set(now()),
        updated_at: Set(now()),
        ..Default::default()
    };
    client::Entity::insert(model)
        .exec(db)
        .await
        .unwrap()
        .last_insert_id
}

/// Строка заказа только с колонками первой миграции (новых колонок ещё нет).
async fn insert_order_row_with_warranty(
    db: &DatabaseConnection,
    client_id: i64,
    warranty_days: Option<i32>,
) -> i64 {
    let first_status = status::Entity::find()
        .select_only()
        .column(status::Column::Id)
        .order_by_asc(status::Column::SortOrder)
        .into_tuple::<i64>()
        .one(db)
        .await
        .unwrap()
        .unwrap();
    let backend = db.get_database_backend();
    let sql = "INSERT INTO orders (client_id, status_id, received_at, created_at, updated_at, warranty_days) \
               VALUES ($1, $2, $3, $3, $3, $4) RETURNING id";
    let row = db
        .query_one_raw(Statement::from_sql_and_values(
            backend,
            sql,
            [
                client_id.into(),
                first_status.into(),
                now().into(),
                warranty_days.into(),
            ],
        ))
        .await
        .unwrap()
        .unwrap();
    row.try_get_by_index(0).unwrap()
}

async fn insert_legacy_import(db: &DatabaseConnection) -> i64 {
    let model = legacy_import::ActiveModel {
        imported_at: Set(now()),
        source_path: Set("C:/MyWork2".to_owned()),
        mode: Set("into_empty".to_owned()),
        report: Set("{}".to_owned()),
        ..Default::default()
    };
    model.insert(db).await.unwrap().id
}

async fn insert_legacy_row(
    db: &DatabaseConnection,
    import_id: i64,
    source: &str,
    key: &str,
) -> Result<(), DbErr> {
    let model = legacy_row::ActiveModel {
        import_id: Set(import_id),
        source: Set(source.to_owned()),
        source_key: Set(key.to_owned()),
        target_table: Set(None),
        target_id: Set(None),
        raw: Set("{}".to_owned()),
        ..Default::default()
    };
    legacy_row::Entity::insert(model).exec(db).await.map(|_| ())
}

#[tokio::test]
async fn legacy_import_migration_backfills_phones_and_warranty_text() {
    for (label, db) in mw_db::testing::all_backends_up_to(1).await {
        let client = insert_client_row_with_phone(&db, "79211234567").await;
        let _no_phone = insert_client_row_with_phone(&db, "").await;
        let thirty = insert_order_row_with_warranty(&db, client, Some(30)).await;
        let none = insert_order_row_with_warranty(&db, client, Some(0)).await;
        let unknown = insert_order_row_with_warranty(&db, client, None).await;
        mw_db::migrate(&db).await.unwrap();
        let phones = client_phone::Entity::find().all(&db).await.unwrap();
        assert!(phones.iter().all(|p| p.country.is_none()), "{label}");
        assert_eq!(
            phones
                .iter()
                .map(|p| (
                    p.client_id,
                    p.position,
                    p.phone.as_str(),
                    p.phone_key.as_str(),
                    p.note.as_str()
                ))
                .collect::<Vec<_>>(),
            vec![(client, 0, "79211234567", "9211234567", "")],
            "{label}"
        );
        let text = |id: i64| {
            let db = db.clone();
            async move {
                order::Entity::find_by_id(id)
                    .one(&db)
                    .await
                    .unwrap()
                    .unwrap()
                    .warranty_text
            }
        };
        assert_eq!(text(thirty).await, "30 дн.", "{label}");
        assert_eq!(text(none).await, "Без гарантии", "{label}");
        assert_eq!(text(unknown).await, "", "{label}");
    }
}

/// Миграций до графического ключа (`m20261124_000003_device_pattern`).
const BEFORE_DEVICE_PATTERN: u32 = 15;

#[tokio::test]
async fn orders_taken_before_the_pattern_key_get_an_empty_one() {
    for (label, db) in mw_db::testing::all_backends_up_to(BEFORE_DEVICE_PATTERN).await {
        let client = insert_client_row(&db, None).await;
        let id = insert_order_row_with_warranty(&db, client, None).await;
        mw_db::migrate(&db).await.unwrap();
        let row = order::Entity::find_by_id(id).one(&db).await.unwrap();
        assert_eq!(
            row.map(|o| o.device_pattern),
            Some(String::new()),
            "{label}"
        );
    }
}

#[tokio::test]
async fn legacy_rows_are_unique_per_source_row() {
    for (label, db) in mw_db::testing::all_backends().await {
        let import = insert_legacy_import(&db).await;
        insert_legacy_row(&db, import, "Catalog", "12")
            .await
            .unwrap();
        assert_constraint(
            label,
            UniqueViolation,
            insert_legacy_row(&db, import, "Catalog", "12").await,
        );
        assert!(
            insert_legacy_row(&db, import, "ClientsMap", "12")
                .await
                .is_ok(),
            "{label}"
        );
    }
}

#[tokio::test]
async fn vacuum_into_writes_a_consistent_copy_once() {
    let dir = tempfile::tempdir().unwrap();
    let db = mw_db::connect(&mw_db::sqlite_url(&dir.path().join("live.db")))
        .await
        .unwrap();
    mw_db::migrate(&db).await.unwrap();
    let copy = dir.path().join("backups").join("copy.db");
    mw_db::backup::vacuum_into(&db, &copy).await.unwrap();
    let restored = mw_db::connect(&mw_db::sqlite_url(&copy)).await.unwrap();
    assert_eq!(status::Entity::find().count(&restored).await.unwrap(), 8);
    assert!(mw_db::backup::vacuum_into(&db, &copy).await.is_err());
}

#[tokio::test]
async fn inspect_tells_good_damaged_and_newer_copies() {
    let dir = tempfile::tempdir().unwrap();
    let db = mw_db::connect(&mw_db::sqlite_url(&dir.path().join("live.db")))
        .await
        .unwrap();
    mw_db::migrate(&db).await.unwrap();

    let good = dir.path().join("good.db");
    mw_db::backup::vacuum_into(&db, &good).await.unwrap();
    let check = mw_db::backup::inspect_copy(&good).await.unwrap();
    assert!(check.intact);
    assert!(check.unknown_migrations.is_empty());
    let header_before = std::fs::read(&good).unwrap()[..32].to_vec();
    let listing = |dir: &std::path::Path| {
        let mut v: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        v.sort();
        v
    };
    let files_before = listing(dir.path());
    mw_db::backup::inspect_copy(&good).await.unwrap();
    assert_eq!(listing(dir.path()), files_before, "осмотр оставил файлы");

    let broken = dir.path().join("broken.db");
    let noise: Vec<u8> = (0..4096u32).map(|i| (i * 37 % 251) as u8).collect();
    std::fs::write(&broken, noise).unwrap();
    let check = mw_db::backup::inspect_copy(&broken).await.unwrap();
    assert!(!check.intact);

    let newer = dir.path().join("newer.db");
    mw_db::backup::vacuum_into(&db, &newer).await.unwrap();
    let copy_db = mw_db::connect(&mw_db::sqlite_url(&newer)).await.unwrap();
    copy_db
        .execute_raw(Statement::from_string(
            sea_orm::DatabaseBackend::Sqlite,
            "INSERT INTO seaql_migrations (version, applied_at) VALUES ('m29991231_000001_future', 1)",
        ))
        .await
        .unwrap();
    copy_db.close().await.unwrap();
    let check = mw_db::backup::inspect_copy(&newer).await.unwrap();
    assert!(check.intact);
    assert_eq!(check.unknown_migrations, ["m29991231_000001_future"]);

    // Нет таблицы миграций — копия не годится.
    let bare = dir.path().join("bare.db");
    let bare_db = mw_db::connect(&mw_db::sqlite_url(&bare)).await.unwrap();
    bare_db.close().await.unwrap();
    assert!(!mw_db::backup::inspect_copy(&bare).await.unwrap().intact);

    // Осмотр ничего не пишет и не создаёт.
    assert_eq!(std::fs::read(&good).unwrap()[..32], header_before[..]);
    let missing = dir.path().join("missing.db");
    assert!(mw_db::backup::inspect_copy(&missing).await.is_err());
    assert!(!missing.exists());
}

#[tokio::test]
async fn make_single_file_folds_the_wal_into_the_base() {
    let dir = tempfile::tempdir().unwrap();
    let live = dir.path().join("live.db");
    let db = mw_db::connect(&mw_db::sqlite_url(&live)).await.unwrap();
    mw_db::migrate(&db).await.unwrap();
    // Копируем файлы, пока соединение открыто: журнал WAL ещё не слит.
    let moved = dir.path().join("moved");
    std::fs::create_dir_all(&moved).unwrap();
    for name in ["live.db", "live.db-wal"] {
        std::fs::copy(
            dir.path().join(name),
            moved.join(name.replace("live", "mywork")),
        )
        .unwrap();
    }
    let target = moved.join("mywork.db");
    mw_db::backup::make_single_file(&target).await.unwrap();
    mw_db::backup::make_single_file(&target).await.unwrap();
    let mut names: Vec<_> = std::fs::read_dir(&moved)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["mywork.db"]);
    let check = mw_db::backup::inspect_copy(&target).await.unwrap();
    assert!(check.intact && check.unknown_migrations.is_empty());
    let header = std::fs::read(&target).unwrap();
    assert_eq!((header[18], header[19]), (1, 1), "обычный журнал");
    let after = mw_db::connect(&mw_db::sqlite_url(&target)).await.unwrap();
    assert_eq!(status::Entity::find().count(&after).await.unwrap(), 8);
}

async fn put_setting_row(db: &DatabaseConnection, key: &str, value: &str) {
    setting::Entity::insert(setting::ActiveModel {
        key: Set(key.to_owned()),
        value: Set(value.to_owned()),
    })
    .exec_without_returning(db)
    .await
    .unwrap();
}

async fn setting_row(db: &DatabaseConnection, key: &str) -> Option<String> {
    setting::Entity::find_by_id(key)
        .one(db)
        .await
        .unwrap()
        .map(|m| m.value)
}

#[tokio::test]
async fn default_warranty_days_setting_becomes_text() {
    for (value, expected) in [
        ("45", "\"45 дн.\""),
        ("0", "\"Без гарантии\""),
        ("null", "\"\""),
    ] {
        for (label, db) in mw_db::testing::all_backends_up_to(2).await {
            put_setting_row(&db, "default_warranty_days", value).await;
            mw_db::migrate(&db).await.unwrap();
            assert_eq!(
                setting_row(&db, "default_warranty").await.as_deref(),
                Some(expected),
                "{label} {value}"
            );
            assert_eq!(
                setting_row(&db, "default_warranty_days").await,
                None,
                "{label}"
            );
        }
    }
}

#[tokio::test]
async fn missing_default_warranty_days_setting_adds_nothing() {
    for (label, db) in mw_db::testing::all_backends_up_to(2).await {
        mw_db::migrate(&db).await.unwrap();
        assert_eq!(setting_row(&db, "default_warranty").await, None, "{label}");
    }
}

#[tokio::test]
async fn migrate_orders_preserves_renamed_builtin_warranty_status() {
    for (label, db) in mw_db::testing::all_backends_up_to(25).await {
        let client = insert_client_row(&db, None).await;
        let id = insert_order_row_with_warranty(&db, client, None).await;
        db.execute_raw(Statement::from_string(
            db.get_database_backend(),
            "UPDATE statuses SET name = 'Повторный приём' WHERE name = 'Принят по гарантии'",
        ))
        .await
        .unwrap();
        mw_db::migrate(&db).await.unwrap();
        let statuses = status::Entity::find()
            .filter(status::Column::WarrantyIntake.eq(true))
            .all(&db)
            .await
            .unwrap();
        assert_eq!(statuses.len(), 1, "{label}");
        assert_eq!(statuses[0].name, "Повторный приём");
        let o = order::Entity::find_by_id(id)
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(o.client_part, None);
    }
}

#[tokio::test]
async fn serial_kind_migration_keeps_legacy_numbers_automatic() -> Result<(), DbErr> {
    for (label, db) in mw_db::testing::all_backends_up_to(56).await {
        let client_id = insert_client_row(&db, None).await;
        let serial = "001234567890123";
        old_order(
            &db,
            client_id,
            order::ActiveModel {
                serial: Set(serial.to_owned()),
                ..Default::default()
            },
        )
        .await;
        mw_db::migrate(&db).await?;
        mw_db::migrate(&db).await?;
        let row = db
            .query_one_raw(Statement::from_string(
                db.get_database_backend(),
                "SELECT serial, serial_kind FROM orders",
            ))
            .await?
            .unwrap();
        assert_eq!(row.try_get_by_index::<String>(0)?, serial, "{label}");
        assert_eq!(row.try_get_by_index::<Option<String>>(1)?, None);
        for sql in [
            "UPDATE orders SET serial_kind = 'unknown'",
            "UPDATE orders SET serial = '', serial_kind = 'sn'",
        ] {
            assert_constraint(
                label,
                sqlx::error::ErrorKind::CheckViolation,
                db.execute_unprepared(sql).await,
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn partner_order_number_migration_keeps_old_orders() -> Result<(), DbErr> {
    for (label, db) in mw_db::testing::all_backends_up_to(46).await {
        let client_id = insert_client_row(&db, None).await;
        let id = old_order(
            &db,
            client_id,
            order::ActiveModel {
                serial: Set("СЦ-007/26".to_owned()),
                ..Default::default()
            },
        )
        .await;
        mw_db::migrate(&db).await?;
        mw_db::migrate(&db).await?;
        let row = db
            .query_one_raw(Statement::from_string(
                db.get_database_backend(),
                "SELECT id, serial, partner_order_number, partner_order_number_key FROM orders",
            ))
            .await?
            .unwrap();
        assert_eq!(row.try_get_by_index::<i64>(0)?, id, "{label}");
        assert_eq!(row.try_get_by_index::<String>(1)?, "СЦ-007/26");
        assert_eq!(row.try_get_by_index::<Option<String>>(2)?, None);
        assert_eq!(row.try_get_by_index::<String>(3)?, "");
        mw_db::transfer::check_schema(&db).await.unwrap();
    }
    Ok(())
}

#[tokio::test]
async fn client_part_migration_keeps_received_parts_and_absence() -> Result<(), DbErr> {
    for (label, db) in mw_db::testing::all_backends_up_to(45).await {
        let client_id = insert_client_row(&db, None).await;
        for name in [None, Some(""), Some("Дисплей")] {
            old_order(
                &db,
                client_id,
                order::ActiveModel {
                    client_part: Set(name.map(str::to_owned)),
                    ..Default::default()
                },
            )
            .await;
        }
        mw_db::migrate(&db).await?;
        mw_db::migrate(&db).await?;
        let rows = db
            .query_all_raw(Statement::from_string(
                db.get_database_backend(),
                "SELECT client_part, client_part_pending FROM orders ORDER BY id",
            ))
            .await?;
        assert_eq!(rows.len(), 3, "{label}");
        for (row, name) in rows.iter().zip([None, Some(""), Some("Дисплей")]) {
            assert_eq!(
                row.try_get_by_index::<Option<String>>(0)?.as_deref(),
                name,
                "{label}"
            );
            assert!(!row.try_get_by_index::<bool>(1)?, "{label}");
        }
        mw_db::transfer::check_schema(&db).await.unwrap();
    }
    Ok(())
}

#[tokio::test]
async fn device_migration_keeps_even_identical_orders_separate() {
    use sea_orm::FromQueryResult;
    for (label, db) in mw_db::testing::all_backends_up_to(43).await {
        let client_id = insert_client_row(&db, None).await;
        for serial in [" AA-15151 ", "aa-15151", "", ""] {
            old_order(
                &db,
                client_id,
                order::ActiveModel {
                    serial: Set(serial.to_owned()),
                    final_price: Set(Some(500_000)),
                    ..Default::default()
                },
            )
            .await;
        }
        let before = order::Model::find_by_statement(Statement::from_string(
            db.get_database_backend(),
            "SELECT *, FALSE AS client_part_pending, NULL AS partner_order_number, \
             '' AS partner_order_number_key FROM orders ORDER BY id",
        ))
        .all(&db)
        .await
        .unwrap();
        mw_db::migrate(&db).await.unwrap();
        mw_db::migrate(&db).await.unwrap();
        let count = |sql: &str| Statement::from_string(db.get_database_backend(), sql.to_owned());
        for (sql, expected) in [
            ("SELECT COUNT(*) FROM devices", 4),
            ("SELECT COUNT(*) FROM order_devices", 4),
            ("SELECT COUNT(DISTINCT device_id) FROM order_devices", 4),
            (
                "SELECT COUNT(*) FROM device_serials WHERE serial_key = 'aa-15151'",
                2,
            ),
        ] {
            let result: i64 = db
                .query_one_raw(count(sql))
                .await
                .unwrap()
                .unwrap()
                .try_get_by_index(0)
                .unwrap();
            assert_eq!(result, expected, "{label}: {sql}");
        }
        assert_eq!(
            order::Entity::find()
                .order_by_asc(order::Column::Id)
                .all(&db)
                .await
                .unwrap(),
            before
        );
        mw_db::transfer::check_schema(&db).await.unwrap();
    }
}

#[tokio::test]
async fn open_copy_neither_creates_nor_changes_the_database() {
    for (backend, db) in mw_db::testing::all_backends().await {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("копия #1.db");
        if backend != "sqlite" {
            assert!(mw_db::backup::vacuum_into(&db, &path).await.is_err());
            continue;
        }
        assert!(mw_db::backup::open_copy(&path).await.is_err());
        assert!(!path.exists());
        // VACUUM INTO для базы в памяти не создаёт файл.
        let live = tempfile::tempdir().unwrap();
        let db = mw_db::connect(&mw_db::sqlite_url(&live.path().join("live.db")))
            .await
            .unwrap();
        mw_db::migrate(&db).await.unwrap();
        mw_db::backup::vacuum_into(&db, &path).await.unwrap();
        let before = std::fs::read(&path).unwrap();
        let copy = mw_db::backup::open_copy(&path).await.unwrap();
        assert_eq!(status::Entity::find().count(&copy).await.unwrap(), 8);
        assert!(
            copy.execute_unprepared("PRAGMA user_version=1")
                .await
                .is_err()
        );
        copy.close().await.unwrap();
        assert_eq!(before, std::fs::read(&path).unwrap());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
