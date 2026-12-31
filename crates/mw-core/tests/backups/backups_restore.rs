//! Восстановление из резервной копии: запрос, отмена, шаги при следующем запуске.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::common::*;
use chrono::{TimeZone, Utc};
use mw_core::backups::{
    BackupKind, BackupSettingsPatch, RESTORE_MARKER, RESTORE_RESULT, RESTORE_STAGING, RestoreStop,
    apply_pending_restore, apply_pending_restore_until,
};
use mw_core::{Core, CoreError, FixedClock};
use mw_db::entity::order;
use mw_domain::permission::Permission;
use mw_domain::validation::FieldError;
use sea_orm::{ConnectionTrait, DatabaseConnection, EntityTrait, PaginatorTrait, Statement};

const PG_REASON: &str = "Для PostgreSQL резервные копии делает pg_dump по расписанию на сервере";

fn clock() -> Arc<FixedClock> {
    Arc::new(FixedClock::new(
        Utc.with_ymd_and_hms(2026, 3, 10, 12, 30, 0).unwrap(),
    ))
}

fn noise() -> Vec<u8> {
    (0..4096u32).map(|i| (i * 37 % 251) as u8).collect()
}

fn validation(e: CoreError) -> Vec<(String, String)> {
    match e {
        CoreError::Validation(v) => v
            .into_iter()
            .map(|f: FieldError| (f.field, f.code))
            .collect(),
        other => panic!("ожидалась ошибка проверки, получено {other:?}"),
    }
}

/// Все файлы под `dir`, пути относительные.
fn files(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            if e.file_type().unwrap().is_dir() {
                walk(root, &e.path(), out);
            } else {
                out.push(
                    e.path()
                        .strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// Ядро над файловой SQLite в `<data>/mywork.db` (или над PostgreSQL) с копиями.
struct Env {
    label: &'static str,
    /// Держит временную папку до конца теста.
    _tmp: tempfile::TempDir,
    data: PathBuf,
    seed: DatabaseConnection,
}

async fn envs() -> Vec<Env> {
    let mut out = Vec::new();
    for (label, db) in mw_db::testing::all_backends().await {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        out.push(Env {
            label,
            _tmp: tmp,
            data,
            seed: db,
        });
    }
    out
}

impl Env {
    fn sqlite(&self) -> bool {
        self.label == "sqlite"
    }

    fn backups(&self) -> PathBuf {
        self.data.join("backups")
    }

    /// Открывает ядро. SQLite хранится в файле в папке данных.
    async fn open(&self) -> (Core, DatabaseConnection) {
        self.open_with(clock()).await
    }

    /// То же со своими часами.
    async fn open_with(&self, clock: Arc<FixedClock>) -> (Core, DatabaseConnection) {
        let db = if self.sqlite() {
            super::database::open_sqlite(&self.seed, &self.data.join("mywork.db")).await
        } else {
            self.seed.clone()
        };
        let core = Core::open(db.clone(), clock, "UTC")
            .await
            .unwrap()
            .with_attachments_dir(self.data.clone())
            .with_backups();
        (core, db)
    }
}

/// Имя страховочной копии из шага `.restore/phase.json`.
fn safety_of_phase(data: &Path) -> String {
    let phase: serde_json::Value = serde_json::from_slice(
        &std::fs::read(data.join(RESTORE_STAGING).join("phase.json")).unwrap(),
    )
    .unwrap();
    phase["safety"].as_str().unwrap().to_owned()
}

async fn orders_in(base: &Path) -> u64 {
    let db = mw_db::connect(&mw_db::sqlite_url(base)).await.unwrap();
    let n = order::Entity::find().count(&db).await.unwrap();
    db.close().await.unwrap();
    n
}

async fn close(core: Core, db: DatabaseConnection) {
    drop(core);
    db.close().await.unwrap();
}

async fn orders(core: &Core) -> u64 {
    order::Entity::find().count(core.db()).await.unwrap()
}

struct Prepared {
    core: Core,
    db: DatabaseConnection,
    name: String,
    files_a: Vec<String>,
    files_ab: Vec<String>,
}

/// Заказ 1 с вложением A, ручная копия, заказ 2 с вложением B.
async fn prepare(env: &Env) -> Prepared {
    prepare_kind(env, BackupKind::Manual).await
}

async fn prepare_kind(env: &Env, kind: BackupKind) -> Prepared {
    let (core, db) = env.open().await;
    let who = admin();
    let one = core.create_order(&who, sample_new_order()).await.unwrap();
    core.add_order_attachment(&who, one.id, "a.pdf", b"%PDF-1.4 A".to_vec())
        .await
        .unwrap();
    let name = core.create_backup(&who, kind).await.unwrap().name;
    let files_a = files(&env.data.join("attachments"));
    let two = core.create_order(&who, sample_new_order()).await.unwrap();
    core.add_order_attachment(&who, two.id, "b.pdf", b"%PDF-1.4 B".to_vec())
        .await
        .unwrap();
    let files_ab = files(&env.data.join("attachments"));
    assert_eq!(files_ab.len(), files_a.len() + 1);
    Prepared {
        core,
        db,
        name,
        files_a,
        files_ab,
    }
}

async fn check_restored(env: &Env, files_a: &[String], files_ab: &[String], safety: &str) {
    let (core, db) = env.open().await;
    assert_eq!(orders(&core).await, 1);
    assert_eq!(files(&env.data.join("attachments")), files_a);
    let dir = env.backups().join(safety);
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("mywork-backup.json")).unwrap()).unwrap();
    assert_eq!(manifest["kind"], "before_restore");
    assert_eq!(manifest["created_at"], "2026-03-10T12:30:00");
    let before = files(&dir);
    assert!(before.contains(&"mywork.db".to_owned()));
    assert!(
        before
            .iter()
            .all(|f| !f.ends_with("-wal") && !f.ends_with("-shm")),
        "{before:?}"
    );
    let check = mw_db::backup::inspect_copy(&dir.join("mywork.db"))
        .await
        .unwrap();
    assert!(check.intact && check.unknown_migrations.is_empty());
    assert_eq!(files(&dir), before);
    let old = mw_db::connect(&mw_db::sqlite_url(&dir.join("mywork.db")))
        .await
        .unwrap();
    assert_eq!(order::Entity::find().count(&old).await.unwrap(), 2);
    old.close().await.unwrap();
    assert_eq!(files(&dir.join("attachments")), files_ab);
    assert!(!env.data.join(RESTORE_MARKER).exists());
    assert!(!env.data.join(RESTORE_STAGING).exists());
    let overview = core.backup_overview(&admin()).await.unwrap();
    assert!(overview.pending.is_none());
    let last = overview.last_restore.unwrap();
    assert!(last.ok);
    assert_eq!(last.safety.as_deref(), Some(safety));
    assert_eq!(
        overview
            .copies
            .iter()
            .filter(|c| c.kind == BackupKind::BeforeRestore)
            .count(),
        1
    );
    close(core, db).await;
}

// Для PostgreSQL отказ одинаков во всех файловых сценариях. Проверяем его в catalog_survives_restore.
async fn refusal(env: &Env) {
    let (core, _db) = env.open().await;
    match core.request_restore(&admin(), "x").await.unwrap_err() {
        CoreError::Unavailable(m) => assert_eq!(m, PG_REASON),
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        core.cancel_restore(&admin()).await,
        Err(CoreError::Unavailable(_))
    ));
}

#[tokio::test]
async fn catalog_survives_restore() -> Result<(), CoreError> {
    use mw_db::entity::{stock_entry_request, stock_offer};

    for env in envs().await {
        if !env.sqlite() {
            refusal(&env).await;
            continue;
        }
        let (core, db) = env.open().await;
        let item = catalog::item(&core).await?;
        let offer = catalog::offer(&core, "Вега", Some(item), true).await?;
        let request = catalog::request(&core, None, item).await?;
        let backup = core.create_backup(&admin(), BackupKind::Manual).await?;
        stock_offer::Entity::delete_many().exec(&db).await?;
        stock_entry_request::Entity::delete_many().exec(&db).await?;
        core.request_restore(&admin(), &backup.name).await?;
        close(core, db).await;
        assert!(apply_pending_restore(&env.data).await.unwrap().unwrap().ok);
        let (core, db) = env.open().await;
        assert_eq!(stock_offer::Entity::find().all(&db).await?, [offer]);
        assert_eq!(
            stock_entry_request::Entity::find().all(&db).await?,
            [request]
        );
        close(core, db).await;
    }
    Ok(())
}

#[tokio::test]
async fn handoffs_survive_restore() -> Result<(), CoreError> {
    use mw_db::entity::{audit_log, order_handoff};

    for env in envs().await.into_iter().filter(Env::sqlite) {
        let p = prepare(&env).await;
        let kept = order_handoff::Entity::find()
            .all(&p.db)
            .await?
            .into_iter()
            .find(|row| row.order_id == 1)
            .unwrap();
        let entry = audit_log::Entity::find_by_id(kept.audit_id)
            .one(&p.db)
            .await?
            .unwrap();
        assert_eq!(entry.action, "order.created");
        p.core.request_restore(&admin(), &p.name).await?;
        close(p.core, p.db).await;
        assert!(apply_pending_restore(&env.data).await.unwrap().unwrap().ok);
        let (core, db) = env.open().await;
        assert_eq!(order_handoff::Entity::find().all(&db).await?, [kept]);
        assert_eq!(
            audit_log::Entity::find_by_id(entry.id).one(&db).await?,
            Some(entry)
        );
        close(core, db).await;
    }
    Ok(())
}

async fn open_old_for_backup(env: &Env, db: &DatabaseConnection) -> Result<Core, CoreError> {
    use mw_db::entity::setting;
    use sea_orm::Set;

    // У работавшей программы уже был индекс. Во время подготовки старой копии
    // нельзя строить его заново по моделям склада и заказов из новой схемы.
    setting::Entity::insert(setting::ActiveModel {
        key: Set("search_index_version".into()),
        value: Set(mw_core::SEARCH_INDEX_VERSION.to_string()),
    })
    .exec(db)
    .await?;
    Ok(Core::open(db.clone(), clock(), "UTC")
        .await?
        .with_attachments_dir(env.data.clone())
        .with_backups())
}

#[tokio::test]
async fn handoffs_migrate_when_restoring_an_old_backup() -> Result<(), CoreError> {
    use mw_db::entity::{audit_log, stock_item};
    use mw_domain::status::StatusKind;
    use sea_orm::{ActiveModelTrait, Set};

    for env in envs().await.into_iter().filter(Env::sqlite) {
        // Старая программа сохранила выданный заказ и два события в журнале.
        let db = mw_db::connect(&mw_db::sqlite_url(&env.data.join("mywork.db"))).await?;
        mw_db::migrate_up_to(&db, 34).await?;
        let old = open_old_for_backup(&env, &db).await?;
        let client = old
            .create_client(
                &admin(),
                mw_core::NewClient {
                    full_name: "Клиент".into(),
                    ..Default::default()
                },
            )
            .await?;
        let now = old.now();
        // В этой схеме ещё нет category_id. Возвращаем только номер вставки.
        let part = stock_item::Entity::insert(stock_item::ActiveModel {
            name: Set("Клавиатура".into()),
            name_key: Set("клавиатура".into()),
            search_text: Set("клавиатура".into()),
            quantity: Set(7),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        })
        .exec(&db)
        .await?;
        // До обновления нет и legacy_issue, поэтому здесь тоже нужен только номер.
        let order = order::Entity::insert(order::ActiveModel {
            client_id: Set(client.id),
            status_id: Set(status_id_by_kind(&old, StatusKind::Issued).await),
            received_at: Set(now),
            issued_at: Set(Some(now)),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        })
        .exec(&db)
        .await?;
        for action in ["order.created", "order.status_changed"] {
            audit_log::ActiveModel {
                action: Set(action.into()),
                at: Set(now),
                order_id: Set(Some(order.last_insert_id)),
                user_name: Set("Тест".into()),
                ..Default::default()
            }
            .insert(&db)
            .await?;
        }
        let backup = old.create_backup(&admin(), BackupKind::Manual).await?;
        close(old, db).await;

        let (current, db) = env.open().await;
        current.request_restore(&admin(), &backup.name).await?;
        close(current, db).await;
        assert!(apply_pending_restore(&env.data).await.unwrap().unwrap().ok);
        let (core, db) = env.open().await;
        let restored = core.get_order(&admin(), order.last_insert_id).await?;
        assert_eq!(restored.received_by.unwrap().at, now);
        assert_eq!(restored.issued_by, None);
        assert!(
            restored
                .settlement
                .is_some_and(|s| s.kind == mw_domain::settlement::SettlementKind::Review)
        );
        let item = core.get_stock_item(&admin(), part.last_insert_id).await?;
        assert_eq!(
            (item.name.as_str(), item.quantity, item.category_id),
            ("Клавиатура", 7, None)
        );
        assert_eq!(core.stock_categories(&admin()).await?.uncategorized, 1);
        close(core, db).await;
    }
    Ok(())
}

#[tokio::test]
async fn full_backup_restores_workfiles_and_keeps_current_files_in_safety_copy() {
    for env in envs().await {
        if !env.sqlite() {
            continue;
        }
        let (core, db) = env.open().await;
        let rel = "attachments/workfiles/4/5/boards/board.brd";
        let path = env.data.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"old").unwrap();
        let copy = core.create_manual_backup(&admin(), true).await.unwrap();
        assert!(copy.includes_workfiles);
        assert_eq!((copy.files, copy.files_bytes), (1, 3));
        std::fs::write(&path, b"new").unwrap();
        core.request_restore(&admin(), &copy.name).await.unwrap();
        close(core, db).await;
        let result = apply_pending_restore(&env.data).await.unwrap().unwrap();
        assert!(result.ok);
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        let saved = env.backups().join(result.safety.unwrap());
        assert_eq!(std::fs::read(saved.join(rel)).unwrap(), b"new");
        let source = mw_core::backups::RestoreSource::inspect(&env.data, &saved)
            .await
            .unwrap();
        assert!(source.copy().includes_workfiles);
        assert_eq!((source.copy().files, source.copy().files_bytes), (1, 3));
    }
}

#[tokio::test]
async fn workfiles_survive_interrupted_restore_without_copying_them() {
    for env in envs().await {
        if !env.sqlite() {
            continue;
        }
        let (core, db) = env.open().await;
        let (copy, guard) = core.backup_before_update(&admin()).await.unwrap();
        drop(guard);
        let rel = "attachments/workfiles/3/8/firmware.bin";
        let path = env.data.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"new").unwrap();
        #[cfg(unix)]
        let inode = std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(&path).unwrap());
        core.request_restore(&admin(), copy.file_name().unwrap().to_str().unwrap())
            .await
            .unwrap();
        close(core, db).await;
        assert!(
            apply_pending_restore_until(&env.data, RestoreStop::AfterMovedAside)
                .await
                .is_err()
        );
        // При утрате фазы временная папка может быть очищена. До переноса
        // базы живые папки должны оставаться с прежними данными.
        let safety = env.backups().join(safety_of_phase(&env.data));
        assert_eq!(std::fs::read(safety.join(rel)).unwrap(), b"new");
        assert!(!env.data.join(RESTORE_STAGING).join(rel).exists());
        let result = apply_pending_restore(&env.data).await.unwrap().unwrap();
        assert!(result.ok);
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        #[cfg(unix)]
        assert_eq!(
            inode,
            std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(&path).unwrap())
        );
        assert!(
            !env.backups()
                .join(result.safety.unwrap())
                .join(rel)
                .exists()
        );
    }
}

#[tokio::test]
async fn a_copy_without_the_missing_count_is_restored() {
    for env in envs().await.into_iter().filter(Env::sqlite) {
        let p = prepare(&env).await;
        let path = env.backups().join(&p.name).join("mywork-backup.json");
        let mut manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            manifest.as_object_mut().unwrap().remove("missing_files"),
            Some(serde_json::json!(0))
        );
        std::fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        let overview = p.core.backup_overview(&admin()).await.unwrap();
        assert!(overview.copies[0].missing_files.is_none());
        p.core.request_restore(&admin(), &p.name).await.unwrap();
        close(p.core, p.db).await;
        let result = apply_pending_restore(&env.data).await.unwrap().unwrap();
        assert!(result.ok, "{:?}", result.error);
    }
}

#[tokio::test]
async fn restore_brings_back_the_base_and_the_files() {
    for env in envs().await.into_iter().filter(Env::sqlite) {
        let p = prepare(&env).await;
        let pending = p.core.request_restore(&admin(), &p.name).await.unwrap();
        assert_eq!(pending.copy.name, p.name);
        assert_eq!(pending.requested_by, "Тест");
        assert_eq!(pending.requested_at.to_string(), "2026-03-10 12:30:00");
        let overview = p.core.backup_overview(&admin()).await.unwrap();
        assert_eq!(overview.pending.unwrap().copy.name, p.name);
        assert_eq!(count_audit(&p.core, "backup.restore_requested").await, 1);
        let data = env.data.clone();
        let (name, files_a, files_ab) = (p.name.clone(), p.files_a.clone(), p.files_ab.clone());
        close(p.core, p.db).await;

        let result = apply_pending_restore(&data).await.unwrap().unwrap();
        assert!(result.ok, "{:?}", result.error);
        assert_eq!(result.copy.name, name);
        assert_eq!(result.requested_by, "Тест");
        let safety = result.safety.clone().unwrap();
        // Второй запуск ничего не делает.
        assert!(apply_pending_restore(&data).await.unwrap().is_none());

        check_restored(&env, &files_a, &files_ab, &safety).await;
        let (core, db) = env.open().await;
        core.record_restore(&result).await.unwrap();
        assert_eq!(count_audit(&core, "backup.restored").await, 1);
        let text = audit_json(&core, "backup.restored").await;
        assert!(text.contains("Данные восстановлены из копии от 10.03.2026 12:30"));
        close(core, db).await;
    }
}

#[tokio::test]
async fn an_interrupted_restore_finishes_on_the_next_start() {
    for stop in [RestoreStop::AfterCopied, RestoreStop::AfterMovedAside] {
        for env in envs().await.into_iter().filter(Env::sqlite) {
            let p = prepare(&env).await;
            p.core.request_restore(&admin(), &p.name).await.unwrap();
            let data = env.data.clone();
            let (files_a, files_ab) = (p.files_a.clone(), p.files_ab.clone());
            close(p.core, p.db).await;

            assert!(apply_pending_restore_until(&data, stop).await.is_err());
            assert!(data.join(RESTORE_MARKER).exists());
            let result = apply_pending_restore(&data).await.unwrap().unwrap();
            assert!(result.ok, "{:?}", result.error);
            let safety = result.safety.unwrap();
            check_restored(&env, &files_a, &files_ab, &safety).await;
        }
    }
}

#[tokio::test]
async fn a_damaged_or_newer_copy_is_not_restored() {
    for env in envs().await.into_iter().filter(Env::sqlite) {
        let p = prepare(&env).await;
        let who = admin();
        let copy_db = env.backups().join(&p.name).join("mywork.db");

        // Испорчена до запроса.
        let good = std::fs::read(&copy_db).unwrap();
        std::fs::write(&copy_db, noise()).unwrap();
        let e = p.core.request_restore(&who, &p.name).await.unwrap_err();
        assert_eq!(
            validation(e),
            [("name".to_owned(), "backup_damaged".to_owned())]
        );
        std::fs::write(&copy_db, &good).unwrap();

        // Нет такой копии.
        let e = p.core.request_restore(&who, "nope").await.unwrap_err();
        assert_eq!(
            validation(e),
            [("name".to_owned(), "backup_missing".to_owned())]
        );

        // Лишняя миграция.
        let newer = p
            .core
            .create_backup(&who, BackupKind::Manual)
            .await
            .unwrap();
        let newer_db = env.backups().join(&newer.name).join("mywork.db");
        let conn = mw_db::connect(&mw_db::sqlite_url(&newer_db)).await.unwrap();
        conn.execute_raw(Statement::from_string(
            sea_orm::DatabaseBackend::Sqlite,
            "INSERT INTO seaql_migrations (version, applied_at) VALUES ('m29991231_000001_future', 1)",
        ))
        .await
        .unwrap();
        conn.close().await.unwrap();
        let e = p.core.request_restore(&who, &newer.name).await.unwrap_err();
        assert_eq!(
            validation(e),
            [("name".to_owned(), "backup_too_new".to_owned())]
        );

        // Описание от более новой версии формата.
        let future = p
            .core
            .create_backup(&who, BackupKind::Manual)
            .await
            .unwrap();
        let manifest_path = env.backups().join(&future.name).join("mywork-backup.json");
        let mut manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&manifest_path).unwrap()).unwrap();
        manifest["format"] = 2.into();
        std::fs::write(&manifest_path, manifest.to_string()).unwrap();
        let e = p
            .core
            .request_restore(&who, &future.name)
            .await
            .unwrap_err();
        assert_eq!(
            validation(e),
            [("name".to_owned(), "backup_too_new".to_owned())]
        );
        assert!(!env.data.join(RESTORE_MARKER).exists());

        // Исправна при запросе, испорчена до запуска.
        p.core.request_restore(&who, &p.name).await.unwrap();
        let data = env.data.clone();
        close(p.core, p.db).await;
        std::fs::write(&copy_db, noise()).unwrap();
        let result = apply_pending_restore(&data).await.unwrap().unwrap();
        assert!(!result.ok);
        assert_eq!(
            result.error.as_deref(),
            Some("Копия повреждена — выберите другую")
        );
        assert_eq!(result.safety, None);
        assert!(!data.join(RESTORE_MARKER).exists());
        assert!(!data.join(RESTORE_STAGING).exists());
        assert!(data.join(RESTORE_RESULT).exists());

        let (core, db) = env.open().await;
        assert_eq!(orders(&core).await, 2);
        let overview = core.backup_overview(&who).await.unwrap();
        assert!(
            overview
                .copies
                .iter()
                .all(|c| c.kind != BackupKind::BeforeRestore)
        );
        assert!(overview.pending.is_none());
        assert!(!overview.last_restore.unwrap().ok);
        close(core, db).await;
    }
}

#[tokio::test]
async fn a_vanished_copy_is_a_failed_restore() {
    for env in envs().await {
        if !env.sqlite() {
            continue;
        }
        let p = prepare(&env).await;
        p.core.request_restore(&admin(), &p.name).await.unwrap();
        let data = env.data.clone();
        let path = env.backups().join(&p.name);
        close(p.core, p.db).await;
        std::fs::remove_dir_all(&path).unwrap();
        let result = apply_pending_restore(&data).await.unwrap().unwrap();
        assert!(!result.ok);
        let error = result.error.unwrap();
        assert!(error.starts_with("Копии больше нет: "), "{error}");
        assert!(!data.join(RESTORE_MARKER).exists());
        let (core, db) = env.open().await;
        assert_eq!(orders(&core).await, 2);
        close(core, db).await;
    }
}

#[tokio::test]
async fn cancel_and_delete_with_a_pending_restore() {
    for env in envs().await.into_iter().filter(Env::sqlite) {
        let p = prepare(&env).await;
        let who = admin();
        p.core.request_restore(&who, &p.name).await.unwrap();
        let e = p.core.delete_backup(&who, &p.name).await.unwrap_err();
        assert_eq!(
            validation(e),
            [("name".to_owned(), "backup_pending".to_owned())]
        );
        let result = mw_core::backups::BackupRestoreResult {
            ok: false,
            copy: p.core.backup_overview(&who).await.unwrap().copies[0].clone(),
            requested_at: p.core.backup_overview(&who).await.unwrap().copies[0].created_at,
            requested_by: "Тест".to_owned(),
            safety: None,
            error: Some("x".to_owned()),
        };
        std::fs::write(
            env.data.join(RESTORE_RESULT),
            serde_json::to_vec(&result).unwrap(),
        )
        .unwrap();
        assert!(
            p.core
                .backup_overview(&who)
                .await
                .unwrap()
                .last_restore
                .is_some()
        );
        std::fs::create_dir_all(env.data.join(RESTORE_STAGING)).unwrap();
        std::fs::write(env.data.join(RESTORE_STAGING).join("x"), b"x").unwrap();
        p.core.cancel_restore(&who).await.unwrap();
        let overview = p.core.backup_overview(&who).await.unwrap();
        assert!(overview.pending.is_none());
        assert!(overview.last_restore.is_none());
        assert!(!env.data.join(RESTORE_RESULT).exists());
        assert!(!env.data.join(RESTORE_STAGING).exists());
        assert_eq!(count_audit(&p.core, "backup.restore_cancelled").await, 1);
        // Повторная отмена без отметки ничего не пишет.
        p.core.cancel_restore(&who).await.unwrap();
        assert_eq!(count_audit(&p.core, "backup.restore_cancelled").await, 1);
        p.core.delete_backup(&who, &p.name).await.unwrap();
        close(p.core, p.db).await;
    }
}

#[tokio::test]
async fn unreadable_marker_files_are_treated_as_absent() {
    for env in envs().await {
        if !env.sqlite() {
            continue;
        }
        let (core, db) = env.open().await;
        std::fs::write(env.data.join(RESTORE_MARKER), b"{ not json").unwrap();
        std::fs::write(env.data.join(RESTORE_RESULT), b"[1,").unwrap();
        let overview = core.backup_overview(&admin()).await.unwrap();
        assert!(overview.pending.is_none() && overview.last_restore.is_none());
        let data = env.data.clone();
        close(core, db).await;
        assert!(apply_pending_restore(&data).await.unwrap().is_none());
    }
}

#[tokio::test]
async fn a_lost_marker_after_moving_the_database_keeps_both_copies_for_recovery() {
    for env in envs().await {
        if !env.sqlite() {
            continue;
        }
        let p = prepare(&env).await;
        p.core.request_restore(&admin(), &p.name).await.unwrap();
        close(p.core, p.db).await;
        let data = &env.data;
        assert!(
            apply_pending_restore_until(data, RestoreStop::AfterMovedAside)
                .await
                .is_err()
        );
        let marker = data.join(RESTORE_MARKER);
        let original = std::fs::read(&marker).unwrap();
        let safety = safety_of_phase(data);
        let previous = env.backups().join(&safety).join("mywork.db");
        let staged = data.join(RESTORE_STAGING).join("mywork.db");
        let phase_path = data.join(RESTORE_STAGING).join("phase.json");
        let original_phase = std::fs::read(&phase_path).unwrap();
        let mut other_request: serde_json::Value = serde_json::from_slice(&original).unwrap();
        other_request["copy_path"] = serde_json::json!(data.join("missing-copy"));
        let other_request = serde_json::to_vec(&other_request).unwrap();
        let mut unknown_phase: serde_json::Value = serde_json::from_slice(&original_phase).unwrap();
        unknown_phase["phase"] = serde_json::json!("unknown");
        let unknown_phase = serde_json::to_vec(&unknown_phase).unwrap();
        let valid_marker = Some(original.as_slice());
        let valid_phase = Some(original_phase.as_slice());
        for (marker_bytes, phase_bytes) in [
            (None, valid_phase),
            (Some(b"{".as_slice()), valid_phase),
            (Some(other_request.as_slice()), valid_phase),
            (valid_marker, Some(b"{".as_slice())),
            (valid_marker, Some(unknown_phase.as_slice())),
            (valid_marker, None),
        ] {
            for (file, bytes) in [(&marker, marker_bytes), (&phase_path, phase_bytes)] {
                match bytes {
                    Some(bytes) => std::fs::write(file, bytes).unwrap(),
                    None => std::fs::remove_file(file).unwrap(),
                }
            }
            assert!(apply_pending_restore(data).await.is_err());
            assert_eq!(std::fs::read(&marker).ok().as_deref(), marker_bytes);
            assert_eq!(std::fs::read(&phase_path).ok().as_deref(), phase_bytes);
            assert!(!data.join("mywork.db").exists());
            assert!(previous.is_file() && staged.is_file());
        }
        std::fs::write(&phase_path, original_phase).unwrap();
        assert!(apply_pending_restore(data).await.unwrap().unwrap().ok);
        check_restored(&env, &p.files_a, &p.files_ab, &safety).await;
    }
}

#[tokio::test]
async fn restore_needs_both_rights() {
    for env in envs().await {
        let (core, _db) = env.open().await;
        for who in [
            actor_with(&[Permission::SettingsManage]),
            actor_with(&[Permission::UsersManage]),
        ] {
            let missing = if who.permissions().contains(Permission::UsersManage) {
                Permission::SettingsManage
            } else {
                Permission::UsersManage
            };
            assert!(matches!(
                core.request_restore(&who, "x").await,
                Err(CoreError::Forbidden(p)) if p == missing
            ));
            assert!(matches!(
                core.cancel_restore(&who).await,
                Err(CoreError::Forbidden(p)) if p == missing
            ));
        }
    }
}

/// Копия B с тремя заказами: проверка по содержимому, что восстановилась именно она.
async fn make_copy_of_three(core: &Core) -> String {
    let who = admin();
    core.create_order(&who, sample_new_order()).await.unwrap();
    let n = orders(core).await;
    assert_eq!(n, 3, "в базе должно быть три заказа");
    core.create_backup(&who, BackupKind::Manual)
        .await
        .unwrap()
        .name
}

#[tokio::test]
async fn a_stale_staging_never_decides_a_later_restore() {
    for env in envs().await {
        if !env.sqlite() {
            continue;
        }
        let who = admin();
        // (a) Остановка после `copied`, отмена и запрос другой копии.
        let p = prepare(&env).await;
        p.core.request_restore(&who, &p.name).await.unwrap();
        let data = env.data.clone();
        close(p.core, p.db).await;
        assert!(
            apply_pending_restore_until(&data, RestoreStop::AfterCopied)
                .await
                .is_err()
        );
        assert!(data.join(RESTORE_STAGING).exists());
        let (core, db) = env.open().await;
        core.cancel_restore(&who).await.unwrap();
        assert!(!data.join(RESTORE_STAGING).exists());
        let b = make_copy_of_three(&core).await;
        // Остаток снова на месте: отметка его не принимает.
        core.request_restore(&who, &b).await.unwrap();
        close(core, db).await;
        let result = apply_pending_restore(&data).await.unwrap().unwrap();
        assert!(result.ok);
        assert_eq!(result.copy.name, b);
        let (core, db) = env.open().await;
        assert_eq!(orders(&core).await, 3);
        close(core, db).await;
    }
    for env in envs().await {
        if !env.sqlite() {
            continue;
        }
        let who = admin();
        // (b) Шаг `moved_aside` от законченного восстановления и новый запрос.
        let p = prepare(&env).await;
        p.core.request_restore(&who, &p.name).await.unwrap();
        let data = env.data.clone();
        close(p.core, p.db).await;
        assert!(
            apply_pending_restore_until(&data, RestoreStop::AfterMovedAside)
                .await
                .is_err()
        );
        let stale = std::fs::read(data.join(RESTORE_STAGING).join("phase.json")).unwrap();
        assert!(apply_pending_restore(&data).await.unwrap().unwrap().ok);
        let (core, db) = env.open().await;
        assert_eq!(orders(&core).await, 1);
        let b = make_copy_of_three_from_one(&core).await;
        core.request_restore(&who, &b).await.unwrap();
        close(core, db).await;
        std::fs::create_dir_all(data.join(RESTORE_STAGING)).unwrap();
        std::fs::write(data.join(RESTORE_STAGING).join("phase.json"), stale).unwrap();
        let result = apply_pending_restore(&data).await.unwrap().unwrap();
        assert!(result.ok);
        assert_eq!(result.copy.name, b);
        let (core, db) = env.open().await;
        assert_eq!(orders(&core).await, 3);
        close(core, db).await;
    }
}

async fn make_copy_of_three_from_one(core: &Core) -> String {
    let who = admin();
    core.create_order(&who, sample_new_order()).await.unwrap();
    make_copy_of_three(core).await
}

/// Шаг 2 перенёс базу и упал на вложениях (на Windows папку держит Проводник), потом в папке данных
/// появилась новая база: следующий запуск отказывает и страховочную базу не затирает.
#[tokio::test]
async fn a_new_base_after_a_broken_step_two_never_replaces_the_safety_copy() {
    for env in envs().await.into_iter().filter(Env::sqlite) {
        let p = prepare(&env).await;
        p.core.request_restore(&admin(), &p.name).await.unwrap();
        let data = env.data.clone();
        let files_ab = p.files_ab.clone();
        close(p.core, p.db).await;
        assert!(
            apply_pending_restore_until(&data, RestoreStop::AfterCopied)
                .await
                .is_err()
        );
        let safety = env.backups().join(safety_of_phase(&data));
        std::fs::create_dir_all(&safety).unwrap();
        for name in ["mywork.db", "mywork.db-wal", "mywork.db-shm"] {
            if data.join(name).exists() {
                std::fs::rename(data.join(name), safety.join(name)).unwrap();
            }
        }
        // Подключение к папке данных создаёт пустую базу.
        let (core, db) = env.open().await;
        assert_eq!(orders(&core).await, 0);
        close(core, db).await;

        let e = apply_pending_restore(&data).await.unwrap_err();
        let text = e.to_string();
        assert!(text.contains("страховочная копия цела"), "{text}");
        assert!(
            text.contains("mywork.db") && text.contains("отдельную папку"),
            "{text}"
        );
        assert_eq!(orders_in(&safety.join("mywork.db")).await, 2);
        assert_eq!(orders_in(&data.join("mywork.db")).await, 0);
        assert_eq!(files(&data.join("attachments")), files_ab);
        assert!(!safety.join("attachments").exists());
        assert!(data.join(RESTORE_MARKER).exists());
    }
}

#[tokio::test]
async fn a_foreign_database_after_step_two_stays_untouched_until_moved_away() {
    for env in envs().await.into_iter().filter(Env::sqlite) {
        let p = prepare(&env).await;
        p.core.request_restore(&admin(), &p.name).await.unwrap();
        close(p.core, p.db).await;
        let data = &env.data;
        assert!(
            apply_pending_restore_until(data, RestoreStop::AfterMovedAside)
                .await
                .is_err()
        );
        let file = data.join("mywork.db");
        std::fs::write(&file, b"foreign").unwrap();
        let err = apply_pending_restore(data).await.unwrap_err().to_string();
        assert!(
            err.contains("mywork.db") && err.contains("отдельную папку"),
            "{err}"
        );
        assert_eq!(std::fs::read(&file).unwrap(), b"foreign");
        assert!(data.join(RESTORE_STAGING).join("mywork.db").is_file());
        assert!(!data.join("attachments").exists());
        std::fs::rename(file, data.join("foreign.db")).unwrap();
        // Журнал посторонней базы тоже не должен достаться восстанавливаемому файлу.
        for sidecar in ["mywork.db-shm", "mywork.db-wal", "mywork.db-journal"] {
            std::fs::write(data.join(sidecar), b"foreign").unwrap();
            let err = apply_pending_restore(data).await.unwrap_err().to_string();
            assert!(err.contains(sidecar), "{err}");
            assert_eq!(std::fs::read(data.join(sidecar)).unwrap(), b"foreign");
            assert!(data.join(RESTORE_STAGING).join("mywork.db").is_file());
            std::fs::remove_file(data.join(sidecar)).unwrap();
        }
        let result = apply_pending_restore(data).await.unwrap().unwrap();
        assert!(result.ok);
        check_restored(&env, &p.files_a, &p.files_ab, &result.safety.unwrap()).await;
    }
}

#[tokio::test]
async fn choosing_a_copy_does_not_replace_a_pending_request_or_foreign_staging() {
    for env in envs().await.into_iter().filter(Env::sqlite) {
        let p = prepare(&env).await;
        let at = p.core.now();
        let path = env.backups().join(&p.name);
        close(p.core, p.db).await;
        let data = &env.data;
        let stage = data.join(RESTORE_STAGING);
        std::fs::create_dir(&stage).unwrap();
        let foreign = stage.join("other.db");
        std::fs::write(&foreign, b"foreign").unwrap();
        assert!(
            mw_core::backups::schedule_restore(data, &path, at, "Тест")
                .await
                .is_err()
        );
        assert_eq!(std::fs::read(&foreign).unwrap(), b"foreign");
        assert!(!data.join(RESTORE_MARKER).exists());
        std::fs::rename(stage, data.join("other")).unwrap();
        mw_core::backups::schedule_restore(data, &path, at, "Тест")
            .await
            .unwrap();
        let original = std::fs::read(data.join(RESTORE_MARKER)).unwrap();
        assert!(
            mw_core::backups::schedule_restore(data, &path, at, "Другой")
                .await
                .is_err()
        );
        assert_eq!(std::fs::read(data.join(RESTORE_MARKER)).unwrap(), original);
    }
}

#[tokio::test]
async fn restore_rejects_an_incomplete_manual_copy_before_replacing_the_database() {
    for env in envs().await.into_iter().filter(Env::sqlite) {
        let p = prepare(&env).await;
        let copy = env.backups().join(&p.name);
        std::fs::remove_file(copy.join("attachments").join(&p.files_a[0])).unwrap();
        let err = p.core.request_restore(&admin(), &p.name).await.unwrap_err();
        assert_eq!(validation(err), [("name".into(), "backup_damaged".into())]);
        assert!(!env.data.join(RESTORE_MARKER).exists());
        assert_eq!(orders(&p.core).await, 2);
        close(p.core, p.db).await;
    }
}

/// После шага 3 базы на месте нет (её не оказалось в `.restore/`): это ошибка, а не успех — иначе
/// подключение создало бы пустую базу.
#[tokio::test]
async fn a_restore_without_the_base_in_place_is_not_a_success() {
    for env in envs().await.into_iter().filter(Env::sqlite) {
        let p = prepare(&env).await;
        p.core.request_restore(&admin(), &p.name).await.unwrap();
        let data = env.data.clone();
        close(p.core, p.db).await;
        assert!(
            apply_pending_restore_until(&data, RestoreStop::AfterMovedAside)
                .await
                .is_err()
        );
        std::fs::remove_file(data.join(RESTORE_STAGING).join("mywork.db")).unwrap();
        let e = apply_pending_restore(&data).await.unwrap_err();
        let text = e.to_string();
        assert!(text.contains("Восстановление не закончено"), "{text}");
        assert!(!data.join("mywork.db").exists());
        assert!(data.join(RESTORE_MARKER).exists());
        assert!(!data.join(RESTORE_RESULT).exists());
    }
}

/// Своя папка копий: страховочная копия ложится в папку по умолчанию, а список её всё равно показывает (общий
/// порядок, новые сверху) — её можно восстановить и удалить. Прочие копии папки по умолчанию не видны; при
/// одинаковом имени берётся копия выбранной папки.
#[tokio::test]
async fn the_safety_copy_is_listed_with_a_folder_of_own() {
    for env in envs().await.into_iter().filter(Env::sqlite) {
        let who = admin();
        let (core, db) = env.open().await;
        core.create_order(&who, sample_new_order()).await.unwrap();
        let in_default = core
            .create_backup(&who, BackupKind::Manual)
            .await
            .unwrap()
            .name;
        let own = tempfile::tempdir().unwrap();
        core.update_backup_settings(
            &who,
            BackupSettingsPatch {
                folder: Some(Some(own.path().to_string_lossy().into_owned())),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let copy = core
            .create_backup(&who, BackupKind::Manual)
            .await
            .unwrap()
            .name;
        assert_eq!(copy, in_default, "имена в разных папках совпадают");
        core.create_order(&who, sample_new_order()).await.unwrap();
        close(core, db).await;

        // Восстановление запрошено минутой позже копии.
        let later = Arc::new(FixedClock::new(
            Utc.with_ymd_and_hms(2026, 3, 10, 12, 31, 0).unwrap(),
        ));
        let (core, db) = env.open_with(later.clone()).await;
        core.request_restore(&who, &copy).await.unwrap();
        close(core, db).await;
        let result = apply_pending_restore(&env.data).await.unwrap().unwrap();
        assert!(result.ok, "{:?}", result.error);
        let safety = result.safety.unwrap();
        assert!(env.backups().join(&safety).is_dir());

        let (core, db) = env.open_with(later).await;
        assert_eq!(orders(&core).await, 1);
        let overview = core.backup_overview(&who).await.unwrap();
        assert_eq!(overview.folder, own.path().to_string_lossy());
        let listed: Vec<_> = overview
            .copies
            .iter()
            .map(|c| (c.name.clone(), c.kind))
            .collect();
        assert_eq!(
            listed,
            [
                (safety.clone(), BackupKind::BeforeRestore),
                (copy.clone(), BackupKind::Manual)
            ]
        );

        let pending = core.request_restore(&who, &safety).await.unwrap();
        assert_eq!(pending.copy.name, safety);
        let e = core.delete_backup(&who, &safety).await.unwrap_err();
        assert_eq!(
            validation(e),
            [("name".to_owned(), "backup_pending".to_owned())]
        );
        core.cancel_restore(&who).await.unwrap();
        core.delete_backup(&who, &safety).await.unwrap();
        assert!(!env.backups().join(&safety).exists());

        // Одинаковые имена: в списке и для удаления — копия выбранной папки.
        let manifest_path = env.backups().join(&in_default).join("mywork-backup.json");
        let mut manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&manifest_path).unwrap()).unwrap();
        manifest["kind"] = "before_restore".into();
        std::fs::write(&manifest_path, manifest.to_string()).unwrap();
        let listed: Vec<_> = core
            .backup_overview(&who)
            .await
            .unwrap()
            .copies
            .into_iter()
            .map(|c| (c.name, c.kind))
            .collect();
        assert_eq!(listed, [(copy.clone(), BackupKind::Manual)]);
        core.delete_backup(&who, &copy).await.unwrap();
        assert!(!own.path().join(&copy).exists());
        assert!(env.backups().join(&in_default).exists());
        close(core, db).await;
    }
}

/// Новый запрос восстановления стирает итог прошлого: иначе на экране обе выноски, и «Скрыть» итога
/// молча отменило бы новый запрос.
#[tokio::test]
async fn a_new_request_clears_the_last_result() {
    for env in envs().await.into_iter().filter(Env::sqlite) {
        let p = prepare(&env).await;
        let who = admin();
        p.core.request_restore(&who, &p.name).await.unwrap();
        let data = env.data.clone();
        let name = p.name.clone();
        close(p.core, p.db).await;
        assert!(apply_pending_restore(&data).await.unwrap().unwrap().ok);
        let result = std::fs::read(data.join(RESTORE_RESULT)).unwrap();

        let (core, db) = env.open().await;
        assert!(
            core.backup_overview(&who)
                .await
                .unwrap()
                .last_restore
                .is_some()
        );
        core.request_restore(&who, &name).await.unwrap();
        let overview = core.backup_overview(&who).await.unwrap();
        assert!(overview.pending.is_some());
        assert!(overview.last_restore.is_none());
        assert!(!data.join(RESTORE_RESULT).exists());
        close(core, db).await;

        // Запрос командой — так же.
        std::fs::remove_file(data.join(RESTORE_MARKER)).unwrap();
        std::fs::write(data.join(RESTORE_RESULT), &result).unwrap();
        mw_core::backups::schedule_restore(
            &data,
            &env.backups().join(&name),
            "2026-03-10T12:30:00".parse().unwrap(),
            "Тест",
        )
        .await
        .unwrap();
        assert!(data.join(RESTORE_MARKER).exists());
        assert!(!data.join(RESTORE_RESULT).exists());
    }
}

#[tokio::test]
async fn lost_staged_files_after_copied_leave_the_workshop_untouched() {
    for env in envs().await {
        if !env.sqlite() {
            continue;
        }
        let p = prepare_kind(&env, BackupKind::BeforeImport).await;
        p.core.request_restore(&admin(), &p.name).await.unwrap();
        close(p.core, p.db).await;
        let data = &env.data;
        assert!(
            apply_pending_restore_until(data, RestoreStop::AfterCopied)
                .await
                .is_err()
        );
        let safety = env.backups().join(safety_of_phase(data));
        std::fs::remove_dir_all(data.join(RESTORE_STAGING).join("attachments")).unwrap();
        let failed = apply_pending_restore(data).await.unwrap().unwrap();
        assert!(!failed.ok);
        assert!(failed.safety.is_none() && !safety.exists());
        assert_eq!(files(&data.join("attachments")), p.files_ab);
        assert_eq!(orders_in(&data.join("mywork.db")).await, 2);
        assert!(!data.join(RESTORE_MARKER).exists());

        // Тот же запрос можно повторить с исправной исходной копией.
        let (core, db) = env.open().await;
        core.request_restore(&admin(), &p.name).await.unwrap();
        close(core, db).await;
        let result = apply_pending_restore(data).await.unwrap().unwrap();
        assert!(result.ok);
        check_restored(&env, &p.files_a, &p.files_ab, &result.safety.unwrap()).await;
    }
}

#[tokio::test]
async fn resumed_placement_checks_both_staged_and_already_moved_files() {
    for env in envs().await {
        if !env.sqlite() {
            continue;
        }
        let p = prepare_kind(&env, BackupKind::BeforeImport).await;
        p.core.request_restore(&admin(), &p.name).await.unwrap();
        close(p.core, p.db).await;
        let data = &env.data;
        assert!(
            apply_pending_restore_until(data, RestoreStop::AfterMovedAside)
                .await
                .is_err()
        );
        let safety = safety_of_phase(data);
        let staging = data.join(RESTORE_STAGING);
        let staged = staging.join("attachments");
        let removed = data.join("removed");
        std::fs::rename(&staged, &removed).unwrap();
        assert!(apply_pending_restore(data).await.is_err());
        assert!(staging.join("mywork.db").is_file() && !data.join("mywork.db").exists());
        assert!(data.join(RESTORE_MARKER).exists() && !data.join(RESTORE_RESULT).exists());
        assert_eq!(
            files(&env.backups().join(&safety).join("attachments")),
            p.files_ab
        );

        // Перенос прервался между перемещением вложений и базы. Подмена уже
        // перенесённого файла того же размера тоже не даёт закончить восстановление.
        let placed = data.join("attachments");
        std::fs::rename(&removed, &placed).unwrap();
        let file = placed.join(&p.files_a[0]);
        let original = std::fs::read(&file).unwrap();
        std::fs::write(&file, vec![1; original.len()]).unwrap();
        assert!(apply_pending_restore(data).await.is_err());
        assert!(staging.join("mywork.db").is_file());
        std::fs::write(&file, original).unwrap();
        assert!(apply_pending_restore(data).await.unwrap().unwrap().ok);
        check_restored(&env, &p.files_a, &p.files_ab, &safety).await;
    }
}

#[tokio::test]
async fn restored_database_does_not_revive_a_revoked_session_even_after_a_restart() {
    for env in envs().await.into_iter().filter(Env::sqlite) {
        let (core, db) = env.open().await;
        let role_id = role_id_by_name(&core, "Администратор").await;
        core.create_user(
            &admin(),
            mw_core::NewUser {
                login: "operator".into(),
                display_name: "Тест".into(),
                role_id,
                password: "1234".into(),
                can_sign_in: true,
                is_master: false,
            },
        )
        .await
        .unwrap();
        let token = core.login("operator", "1234", "Тест").await.unwrap().token;
        let copy = core
            .create_backup(&admin(), BackupKind::Manual)
            .await
            .unwrap();
        core.logout(&token).await.unwrap();
        core.request_restore(&admin(), &copy.name).await.unwrap();
        close(core, db).await;
        assert!(apply_pending_restore(&env.data).await.unwrap().unwrap().ok);
        // Процесс оборвался после переноса файлов и до открытия базы.
        assert!(apply_pending_restore(&env.data).await.unwrap().is_none());
        let (core, db) = env.open().await;
        core.clear_restored_sessions().await.unwrap();
        assert!(matches!(
            core.authenticate(&token).await,
            Err(CoreError::Unauthenticated)
        ));
        let fresh = core.login("operator", "1234", "Тест").await.unwrap().token;
        core.clear_restored_sessions().await.unwrap();
        assert!(core.authenticate(&fresh).await.is_ok());
        close(core, db).await;
    }
}

#[tokio::test]
async fn backup_preserves_verified_balance_and_audit_entry() -> Result<(), CoreError> {
    use mw_db::entity::audit_log;
    use mw_domain::money::Money;
    for env in envs().await.into_iter().filter(Env::sqlite) {
        let (core, db) = env.open().await;
        core.import_bundle(&admin(), sample_bundle(), mw_core::ImportMode::IntoEmpty)
            .await?;
        let verified = settlements::verify_history(&core).await?;
        let audit = audit_log::Entity::find_by_id(
            verified.settlement.as_ref().unwrap().decision_id.unwrap(),
        );
        let before = audit.clone().one(&db).await?.unwrap();
        let backup = core.create_backup(&admin(), BackupKind::Manual).await?;
        settlements::pay_after_verification(&core).await?;
        assert_eq!(
            core.debt_report(&admin()).await?.total,
            Money::from_rubles(500)
        );
        core.request_restore(&admin(), &backup.name).await?;
        close(core, db).await;
        assert!(apply_pending_restore(&env.data).await.unwrap().unwrap().ok);
        let (core, db) = env.open().await;
        assert_eq!(audit.one(&db).await?, Some(before));
        assert_eq!(core.get_order(&admin(), 5).await?, verified);
        assert_eq!(
            core.debt_report(&admin()).await?.total,
            Money::from_rubles(800)
        );
        assert_eq!(
            core.list_order_payments(&admin(), 5).await?.paid,
            Money::from_rubles(500)
        );
        close(core, db).await;
    }
    Ok(())
}

#[tokio::test]
async fn restored_cash_keeps_refund_reversal_and_replay_keys() -> Result<(), CoreError> {
    use mw_core::{CashCommand, CashFilter, CashOperation};
    use mw_domain::{money::Money, payment::PaymentMethod};
    let rub = Money::from_rubles;
    for env in envs().await.into_iter().filter(Env::sqlite) {
        let (core, db) = env.open().await;
        let actor = admin();
        let mut new = sample_new_order();
        new.prepayment = rub(500);
        new.request_key = Some(uuid::Uuid::new_v4().to_string());
        new.payment_method = Some(PaymentMethod::Cash);
        let id = core.create_order(&actor, new).await?.id;
        let filter = CashFilter::default();
        let original = core.cash_book(&actor, &filter).await?.items[0].id;
        let refund = CashCommand {
            request_key: "cash-refund".into(),
            operation: CashOperation::Refund {
                entry_id: original,
                point_id: 0,
                method: PaymentMethod::Cash,
                amount: rub(100),
                expected: rub(500),
                note: "Операция до копии".into(),
            },
        };
        let refund_id = core.post_cash(&actor, refund.clone()).await?;
        let undo = CashCommand {
            request_key: "cash-undo".into(),
            operation: CashOperation::Reverse {
                entry_id: refund_id,
                note: "Ошибка".into(),
            },
        };
        let undo_id = core.post_cash(&actor, undo.clone()).await?;
        let before = core.cash_book(&actor, &filter).await?;
        assert_eq!(before.total, 3);
        assert_eq!(before.totals.closing, rub(500));
        assert_eq!(before.items[0].related_id, Some(refund_id));
        assert_eq!(before.items[1].related_id, Some(original));
        let backup = core.create_backup(&actor, BackupKind::Manual).await?;
        let mut extra = refund.clone();
        extra.request_key = "after-copy".into();
        core.post_cash(&actor, extra).await?;
        assert_eq!(core.get_order(&actor, id).await?.paid, rub(400));
        core.request_restore(&actor, &backup.name).await?;
        close(core, db).await;
        assert!(apply_pending_restore(&env.data).await.unwrap().unwrap().ok);
        let (core, db) = env.open().await;
        assert_eq!(core.post_cash(&actor, refund).await?, refund_id);
        assert_eq!(core.post_cash(&actor, undo).await?, undo_id);
        assert_eq!(core.get_order(&actor, id).await?.paid, rub(500));
        assert_eq!(core.cash_book(&actor, &filter).await?, before);
        close(core, db).await;
    }
    Ok(())
}

#[tokio::test]
async fn regular_copies_keep_accepted_order_files_left_in_drafts() -> Result<(), CoreError> {
    use mw_core::{ImportMode, ImportedLegacyRow, LegacyTarget};
    use std::fs;
    for kind in [BackupKind::Auto, BackupKind::Manual] {
        for env in envs().await {
            let (core, db) = env.open().await;
            if !env.sqlite() {
                assert!(matches!(
                    core.create_backup(&admin(), kind).await,
                    Err(CoreError::Unavailable(PG_REASON))
                ));
                continue;
            }
            let saved = "attachments/drafts/k/a.jpg";
            let unsaved = "attachments/drafts/k/unsaved.jpg";
            fs::create_dir_all(env.data.join("attachments/drafts/k")).unwrap();
            fs::write(env.data.join(saved), b"saved").unwrap();
            fs::write(env.data.join(unsaved), b"private").unwrap();
            let mut bundle = sample_bundle();
            bundle.legacy_rows.push(ImportedLegacyRow {
                source: "ClientFiles".into(),
                source_key: "ClientFiles/1/5/a.jpg".into(),
                target: Some(LegacyTarget::Order(5)),
                raw: serde_json::json!({"stored_as":saved,"size":5}),
            });
            core.import_bundle(&admin(), bundle, ImportMode::IntoEmpty)
                .await?;
            let copy = core.create_backup(&admin(), kind).await?;
            let dir = env.backups().join(&copy.name);
            assert!(dir.join(saved).is_file(), "{kind:?}");
            assert_eq!(fs::read(dir.join(saved)).unwrap(), b"saved");
            assert!(!dir.join(unsaved).exists());
            assert_eq!((copy.files, copy.files_bytes), (0, 0));
            assert!(!dir.join("mywork.db-wal").exists());
            assert!(!dir.join("mywork.db-shm").exists());
            fs::write(env.data.join(saved), b"later").unwrap();
            core.request_restore(&admin(), &copy.name).await?;
            close(core, db).await;
            let result = apply_pending_restore(&env.data).await.unwrap().unwrap();
            assert!(result.ok);
            assert_eq!(fs::read(env.data.join(saved)).unwrap(), b"saved");
            assert!(!env.data.join(unsaved).exists());
            let (core, db) = env.open().await;
            core.request_restore(&admin(), &result.safety.unwrap())
                .await?;
            close(core, db).await;
            assert!(apply_pending_restore(&env.data).await.unwrap().unwrap().ok);
            assert_eq!(fs::read(env.data.join(saved)).unwrap(), b"later");
        }
    }
    Ok(())
}

#[tokio::test]
async fn explorer_files_do_not_damage_a_copy() -> Result<(), CoreError> {
    use std::fs;
    for old in [false, true] {
        for env in envs().await.into_iter().filter(Env::sqlite) {
            let (core, db) = env.open().await;
            let file = "attachments/orders/1/a.pdf";
            fs::create_dir_all(env.data.join("attachments/orders/1")).unwrap();
            fs::write(env.data.join(file), b"order").unwrap();
            let copy = core.create_backup(&admin(), BackupKind::Manual).await?;
            let dir = env.backups().join(&copy.name);
            fs::write(dir.join("attachments/orders/1/Thumbs.db"), b"old").unwrap();
            if old {
                let manifest = dir.join("mywork-backup.json");
                let mut m: serde_json::Value =
                    serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
                m["files"] = 2.into();
                m["files_bytes"] = 8.into();
                fs::write(&manifest, serde_json::to_vec(&m).unwrap()).unwrap();
            } else {
                fs::write(dir.join("attachments/orders/1/desktop.ini"), b"new").unwrap();
            }
            core.request_restore(&admin(), &copy.name).await?;
            close(core, db).await;
            assert!(apply_pending_restore(&env.data).await.unwrap().unwrap().ok);
            assert_eq!(fs::read(env.data.join(file)).unwrap(), b"order");
        }
    }
    Ok(())
}

#[tokio::test]
async fn accepted_diagnostics_survive_restore_with_original_and_history() -> Result<(), CoreError> {
    use mw_core::{DiagnosticDecision, DiagnosticFilter};
    use mw_db::entity::diagnostic;
    for env in envs().await.into_iter().filter(Env::sqlite) {
        let (core, db) = env.open().await;
        let a = admin();
        let order = core.create_order(&a, sample_new_order()).await?;
        let original =
            include_bytes!("../../../../apps/pc-diagnostics/tests/fixtures/v1/03-keyboard.mwdiag")
                .to_vec();
        let item = core
            .import_diagnostic(&a, Some(order.id), original.clone())
            .await?;
        let accepted = core
            .decide_diagnostic(
                &a,
                item.id,
                DiagnosticDecision::Accept {
                    version: item.version,
                    order_id: order.id,
                    order_version: order.version,
                    reviewed: vec![],
                    note: "Отклик есть".into(),
                },
            )
            .await?;
        let backup = core.create_backup(&a, BackupKind::Manual).await?;
        diagnostic::Entity::delete_many().exec(&db).await?;
        core.request_restore(&a, &backup.name).await?;
        close(core, db).await;
        assert!(apply_pending_restore(&env.data).await.unwrap().unwrap().ok);
        let (core, db) = env.open().await;
        let list = core
            .diagnostics(
                &a,
                DiagnosticFilter {
                    order_id: Some(order.id),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(list.items[0].receipt, accepted);
        assert_eq!(core.diagnostic_original(&a, item.id).await?, original);
        assert_eq!(
            core.list_audit(
                &a,
                &mw_core::AuditFilter {
                    order_id: Some(order.id),
                    action_prefix: Some("order.diagnostic".into()),
                    ..Default::default()
                },
                10,
                0
            )
            .await?
            .total,
            1
        );
        close(core, db).await;
    }
    Ok(())
}

async fn change_contracts(
    core: &Core,
    intake: &str,
    issue: &str,
    formatted: bool,
) -> Result<(), CoreError> {
    use mw_core::{SettingsPatch, TermsGuard};
    use mw_domain::act_terms::TermsValue;

    let old = core.settings();
    let guard = |text, previous| {
        Some(TermsGuard {
            expected: TermsValue {
                text,
                formatted: previous,
            },
            formatted,
        })
    };
    core.update_settings(
        &admin(),
        SettingsPatch {
            intake_terms: Some(intake.into()),
            intake_terms_guard: guard(old.intake_terms, old.intake_terms_formatted),
            issue_terms: Some(issue.into()),
            issue_terms_guard: guard(old.issue_terms, old.issue_terms_formatted),
            ..Default::default()
        },
    )
    .await?;
    assert_eq!(core.settings().intake_terms, intake);
    assert_eq!(core.settings().issue_terms, issue);
    Ok(())
}

#[tokio::test]
async fn act_terms_survive_restore() -> Result<(), CoreError> {
    let html = "  <p>Условия <b>выдачи</b></p>\r\n";
    for env in envs().await.into_iter().filter(Env::sqlite) {
        let (core, db) = env.open().await;
        let who = admin();
        change_contracts(&core, "", html, false).await?;
        let copy = core.create_backup(&who, BackupKind::Manual).await?;
        change_contracts(&core, "Другой приём", "Другая выдача", true).await?;
        core.request_restore(&who, &copy.name).await?;
        close(core, db).await;
        assert!(apply_pending_restore(&env.data).await.unwrap().unwrap().ok);
        let (core, db) = env.open().await;
        let settings = core.settings();
        assert_eq!(settings.intake_terms, "");
        assert!(!settings.intake_terms_formatted);
        assert_eq!(settings.issue_terms, html);
        assert!(!settings.issue_terms_formatted);
        close(core, db).await;
    }
    Ok(())
}

#[tokio::test]
async fn act_terms_restore_before_migration_fills_only_missing_contract() -> Result<(), CoreError> {
    use mw_db::entity::setting;
    use mw_domain::act_terms::TERMS_V1;
    use sea_orm::Set;

    const BEFORE_ACT_TERMS: u32 = 55;
    let html = "  <p>До обновления</p>\r\n";
    for env in envs().await.into_iter().filter(Env::sqlite) {
        let db = mw_db::connect(&mw_db::sqlite_url(&env.data.join("mywork.db"))).await?;
        mw_db::migrate_up_to(&db, BEFORE_ACT_TERMS).await?;
        setting::Entity::delete_by_id("intake_terms")
            .exec(&db)
            .await?;
        setting::Entity::delete_by_id("issue_terms")
            .exec(&db)
            .await?;
        setting::Entity::insert(setting::ActiveModel {
            key: Set("issue_terms".into()),
            value: Set(serde_json::json!(html).to_string()),
        })
        .exec(&db)
        .await?;
        let core = open_old_for_backup(&env, &db).await?;
        let copy = core.create_backup(&admin(), BackupKind::Manual).await?;
        assert!(
            setting::Entity::find_by_id("intake_terms")
                .one(&db)
                .await?
                .is_none()
        );
        close(core, db).await;

        let (core, db) = env.open().await;
        change_contracts(&core, "Другой приём", "Другая выдача", true).await?;
        core.request_restore(&admin(), &copy.name).await?;
        close(core, db).await;
        assert!(apply_pending_restore(&env.data).await.unwrap().unwrap().ok);
        let (core, db) = env.open().await;
        assert_eq!(core.settings().intake_terms, TERMS_V1);
        assert!(core.settings().intake_terms_formatted);
        assert_eq!(core.settings().issue_terms, html);
        assert!(!core.settings().issue_terms_formatted);
        close(core, db).await;
    }
    Ok(())
}

#[tokio::test]
async fn restored_label_printer_requires_new_pairing_before_accepting_work() {
    use mw_core::{
        VersionedId,
        labels::{LabelDeviceState, LabelPrinterEdit},
    };
    use mw_domain::labels::LabelProfile;
    for env in envs().await.into_iter().filter(Env::sqlite) {
        let (core, db) = env.open().await;
        let a = admin();
        core.enable_labels(&a, true).await.unwrap();
        let printer = core
            .save_label_printer(
                &a,
                LabelPrinterEdit {
                    id: None,
                    version: 0,
                    name: "Проба".into(),
                    station: "Стол".into(),
                    shared: true,
                    emulator: true,
                    system: false,
                    profile: LabelProfile::large(),
                },
            )
            .await
            .unwrap();
        let id = VersionedId {
            id: printer.id,
            version: printer.version,
        };
        let ticket = core.label_pair_ticket(&a, id.clone(), false).await.unwrap();
        let key = "b".repeat(64);
        core.pair_label_executor(&ticket, &"d".repeat(64), &key)
            .await
            .unwrap();
        core.label_heartbeat(&key, LabelDeviceState::Ready)
            .await
            .unwrap();
        let copy = core.create_backup(&a, BackupKind::Manual).await.unwrap();
        core.request_restore(&a, &copy.name).await.unwrap();
        close(core, db).await;
        assert!(apply_pending_restore(&env.data).await.unwrap().unwrap().ok);
        let (core, db) = env.open().await;
        core.clear_restored_sessions().await.unwrap();
        let restored = core.label_printers(&a).await.unwrap().remove(0);
        assert_eq!(restored.profile, printer.profile);
        assert!(!restored.paired && !restored.shared && !restored.online);
        assert!(core.label_pair_ticket(&a, id, false).await.is_err());
        assert!(matches!(
            core.label_heartbeat(&key, LabelDeviceState::Ready).await,
            Err(CoreError::Unauthenticated)
        ));
        core.clear_restored_sessions().await.unwrap();
        assert_eq!(
            core.label_printers(&a).await.unwrap()[0].version,
            restored.version
        );
        close(core, db).await;
    }
}
