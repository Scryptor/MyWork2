//! Резервные копии: копия, список, хранение, автокопия, настройки.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use chrono::{TimeZone, Utc};
use common::*;
use mw_core::backups::{BackupKind, BackupSettingsPatch};
use mw_core::{Core, CoreError, FixedClock};
use mw_domain::permission::Permission;
use mw_domain::validation::FieldError;

const PG_REASON: &str = "Для PostgreSQL резервные копии делает pg_dump по расписанию на сервере";

struct T {
    label: &'static str,
    core: Core,
    clock: Arc<FixedClock>,
    /// Папка данных теста.
    data: PathBuf,
    /// Держит временную папку до конца теста.
    _tmp: tempfile::TempDir,
}

impl T {
    fn sqlite(&self) -> bool {
        self.label == "sqlite"
    }

    fn backups(&self) -> PathBuf {
        self.data.join("backups")
    }

    fn at(&self, day: u32, hour: u32) {
        self.clock
            .set(Utc.with_ymd_and_hms(2026, 3, day, hour, 0, 0).unwrap());
    }
}

async fn cores() -> Vec<T> {
    let mut out = Vec::new();
    for (label, db) in mw_db::testing::all_backends().await {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        // `VACUUM INTO` из базы в памяти файла не пишет: SQLite-ветка идёт по файловой базе.
        let db = if label == "sqlite" {
            let db = mw_db::connect(&mw_db::sqlite_url(&tmp.path().join("live.db")))
                .await
                .unwrap();
            mw_db::migrate(&db).await.unwrap();
            db
        } else {
            db
        };
        let clock = Arc::new(FixedClock::new(
            Utc.with_ymd_and_hms(2026, 3, 10, 12, 0, 0).unwrap(),
        ));
        let core = Core::open(db, clock.clone(), "UTC")
            .await
            .unwrap()
            .with_attachments_dir(data.clone())
            .with_backups();
        out.push(T {
            label,
            core,
            clock,
            data,
            _tmp: tmp,
        });
    }
    out
}

fn put(root: &Path, rel: &str, bytes: &[u8]) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[tokio::test]
async fn a_second_process_cannot_start_or_clean_up_a_running_copy() {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        let other_db = mw_db::connect(&mw_db::sqlite_url(&t._tmp.path().join("live.db")))
            .await
            .unwrap();
        let other = Core::open(other_db, t.clock.clone(), "UTC")
            .await
            .unwrap()
            .with_attachments_dir(t.data.clone())
            .with_backups();
        let source = t.data.canonicalize().unwrap();
        let partial = t.backups().join(".partial-x");
        let guard = t.core.hold_backup_lock_for_tests().unwrap();
        put(
            &partial,
            ".mywork-source",
            source.to_string_lossy().as_bytes(),
        );
        let result = other.create_backup(&admin(), BackupKind::Manual).await;
        assert!(matches!(result, Err(CoreError::InUse(_))), "{result:?}");
        assert!(partial.join(".mywork-source").is_file());
        drop(guard);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(
                t.data.join("backup.lock"),
                std::fs::Permissions::from_mode(0o444),
            )
            .unwrap();
        }
        other
            .create_backup(&admin(), BackupKind::Manual)
            .await
            .unwrap();
        assert!(!partial.exists());
    }
}

#[tokio::test]
async fn backup_lock_errors_are_not_silently_treated_as_another_backup() {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        std::fs::create_dir(t.data.join("backup.lock")).unwrap();
        assert!(matches!(
            t.core.run_auto_backup_if_due().await,
            Err(CoreError::Internal(_))
        ));
    }
}

async fn add_original(t: &T) -> (i64, PathBuf) {
    let order = t
        .core
        .create_order(&admin(), sample_new_order())
        .await
        .unwrap();
    let file = t
        .core
        .add_order_attachment(&admin(), order.id, "test.pdf", b"%PDF-1.4 test".to_vec())
        .await
        .unwrap();
    let original = t
        .core
        .attachment_file(&admin(), file.id, mw_core::AttachmentVariant::Full)
        .await
        .unwrap();
    (file.id, original.path)
}

async fn check_loss(initial: usize, total: usize, progressive: bool) {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        t.core
            .update_backup_settings(
                &admin(),
                BackupSettingsPatch {
                    keep: Some(1),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let mut paths = vec![];
        for _ in 0..total {
            paths.push(add_original(&t).await.1);
        }
        for path in &paths[..initial] {
            std::fs::remove_file(path).unwrap();
        }
        t.at(1, 10);
        let first = t.core.run_auto_backup_if_due().await.unwrap().unwrap();
        if progressive {
            std::fs::remove_file(&paths[initial]).unwrap();
        } else {
            std::fs::remove_dir_all(t.data.join("attachments")).unwrap();
        }
        t.at(2, 10);
        let second = t.core.run_auto_backup_if_due().await.unwrap().unwrap();
        if progressive {
            std::fs::remove_dir_all(t.data.join("attachments")).unwrap();
        }
        t.at(3, 10);
        let third = t.core.run_auto_backup_if_due().await.unwrap().unwrap();
        assert!(t.backups().join(&first.name).is_dir());
        assert!(!t.backups().join(&second.name).exists());
        assert!(t.backups().join(&third.name).is_dir());
        let overview = t.core.backup_overview(&admin()).await.unwrap();
        assert_eq!(overview.copies, [third, first]);
        assert_eq!(overview.auto_missing_files, Some(total as u64));
        // После возврата всех файлов обычный предел снова действует.
        for path in &paths {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"%PDF-1.4 test").unwrap();
        }
        t.at(4, 10);
        let fourth = t.core.run_auto_backup_if_due().await.unwrap().unwrap();
        assert_eq!(
            t.core.backup_overview(&admin()).await.unwrap().copies,
            [fourth]
        );
    }
}

#[tokio::test]
async fn pruning_keeps_the_last_copy_with_all_attachments() {
    check_loss(0, 1, false).await;
}

#[tokio::test]
async fn one_lost_file_does_not_hide_a_bigger_loss() {
    check_loss(1, 3, false).await;
}

#[tokio::test]
async fn progressive_loss_keeps_the_only_complete_copy() {
    check_loss(0, 2, true).await;
}

#[tokio::test]
async fn missing_originals_are_reported_but_deleted_rows_are_not() {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        let (id, path) = add_original(&t).await;
        std::fs::write(path, b"short").unwrap();
        let copy = t
            .core
            .create_backup(&admin(), BackupKind::Manual)
            .await
            .unwrap();
        assert_eq!(copy.missing_files, Some(1));
        let overview = t.core.backup_overview(&admin()).await.unwrap();
        assert!(
            overview
                .job
                .unwrap()
                .note
                .unwrap()
                .contains("не хватает файлов вложений: 1")
        );
        t.core.delete_attachment(&admin(), id).await.unwrap();
        let copy = t
            .core
            .create_backup(&admin(), BackupKind::Manual)
            .await
            .unwrap();
        assert_eq!(copy.missing_files, Some(0));
        assert!(
            t.core
                .backup_overview(&admin())
                .await
                .unwrap()
                .job
                .unwrap()
                .note
                .is_none()
        );
    }
}

#[tokio::test]
async fn workfiles_are_excluded_from_all_ordinary_copies_and_checksums() {
    for t in cores().await {
        if !t.sqlite() {
            continue;
        }
        let rel = "attachments/workfiles/4/5/dump.bin";
        put(&t.data, rel, b"firmware");
        put(&t.data, "attachments/orders/5/workfiles/test", b"legacy");
        let auto = t.core.run_auto_backup_if_due().await.unwrap().unwrap();
        let manual = t
            .core
            .create_backup(&admin(), BackupKind::Manual)
            .await
            .unwrap();
        for copy in [auto, manual] {
            assert!(
                !t.backups()
                    .join(&copy.name)
                    .join("attachments/workfiles")
                    .exists()
            );
            assert_eq!((copy.files, copy.files_bytes), (1, 6));
        }
        let before = t
            .core
            .create_backup(&admin(), BackupKind::BeforeImport)
            .await
            .unwrap();
        assert_eq!(before.files, 1);
        let (update, _guard) = t.core.backup_before_update(&admin()).await.unwrap();
        assert!(!update.join("attachments/workfiles").exists());
    }
}

#[tokio::test]
async fn update_backup_is_independent_verified_and_blocks_import_until_shutdown() {
    use mw_core::backups::RestoreSource;

    for t in cores().await {
        let core = &t.core;
        let operator = actor_with(&[Permission::SettingsManage]);
        assert!(matches!(
            core.backup_before_update(&actor_with(&[])).await,
            Err(CoreError::Forbidden(Permission::SettingsManage))
        ));
        if !t.sqlite() {
            assert!(matches!(
                core.backup_before_update(&operator).await,
                Err(CoreError::Unavailable(PG_REASON))
            ));
            continue;
        }
        let path = "attachments/clients/1/binary";
        put(&t.data, path, b"saved");
        let earlier = core
            .create_backup(&operator, BackupKind::Manual)
            .await
            .unwrap();
        let (folder, lock) = core.backup_before_update(&operator).await.unwrap();
        assert!(core.hold_backup_lock_for_tests().is_err());
        assert!(
            core.create_backup(&operator, BackupKind::Manual)
                .await
                .is_err()
        );
        assert!(folder.starts_with(t.backups()));
        assert_ne!(folder, t.backups().join(&earlier.name));
        put(&t.backups().join(&earlier.name), path, b"other");
        assert_eq!(std::fs::read(folder.join(path)).unwrap(), b"saved");
        let checked = RestoreSource::inspect(&t.data, &folder).await.unwrap();
        assert_eq!(checked.copy().kind, BackupKind::Manual);
        assert_eq!(checked.copy().files, 1);
        assert_eq!(checked.copy().files_bytes, 5);
        drop(lock);
        assert!(core.hold_backup_lock_for_tests().is_ok());
        // Повреждение такой же длины должно обнаруживаться и при восстановлении.
        put(&folder, path, b"wrong");
        assert!(RestoreSource::inspect(&t.data, &folder).await.is_err());
    }
}

#[tokio::test]
async fn update_backup_refuses_pending_restore_background_work_and_missing_original() {
    for t in cores().await {
        if !t.sqlite() {
            continue;
        }
        let core = &t.core;
        let (resume, waiter) = tokio::sync::oneshot::channel::<()>();
        let task = core.spawn_background(waiter);
        assert!(core.backup_before_update(&admin()).await.is_err());
        resume.send(()).unwrap();
        task.await.unwrap().unwrap();
        let marker = mw_core::backups::RESTORE_MARKER;
        put(&t.data, marker, b"unfinished");
        assert!(core.backup_before_update(&admin()).await.is_err());
        assert_eq!(std::fs::read(t.data.join(marker)).unwrap(), b"unfinished");
        std::fs::remove_file(t.data.join(marker)).unwrap();
        let client = core
            .create_client(
                &admin(),
                mw_core::NewClient {
                    full_name: "Тест".into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let file = core
            .add_client_attachment(&admin(), client.id, "example.bin", vec![1, 2, 3])
            .await
            .unwrap();
        let original = core
            .attachment_file(&admin(), file.id, mw_core::AttachmentVariant::Full)
            .await
            .unwrap();
        std::fs::remove_file(original.path).unwrap();
        assert!(core.backup_before_update(&admin()).await.is_err());
        assert!(core.hold_backup_lock_for_tests().is_ok());
        let overview = core.backup_overview(&admin()).await.unwrap();
        assert!(overview.copies.is_empty());
        assert!(overview.job.unwrap().error.is_some());
    }
}

fn count_files(dir: &Path) -> u64 {
    let mut n = 0;
    for e in std::fs::read_dir(dir).unwrap() {
        let e = e.unwrap();
        if e.file_type().unwrap().is_dir() {
            n += count_files(&e.path());
        } else {
            n += 1;
        }
    }
    n
}

fn manifest(dir: &Path, name: &str, kind: &str, created: &str, source: &str) {
    put(
        dir,
        &format!("{name}/mywork.db"),
        b"SQLite format 3\0 not a real base",
    );
    put(
        dir,
        &format!("{name}/mywork-backup.json"),
        serde_json::json!({
            "format": 1, "kind": kind, "created_at": created, "app_version": "0.0.1",
            "source": source, "database_bytes": 1, "files": 0, "files_bytes": 0
        })
        .to_string()
        .as_bytes(),
    );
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

fn data_source(t: &T) -> String {
    std::fs::canonicalize(&t.data)
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

/// Ядро PostgreSQL отказывает в копиях.
async fn check_refusal(t: &T) {
    let overview = t.core.backup_overview(&admin()).await.unwrap();
    assert!(!overview.supported, "{}", t.label);
    assert_eq!(overview.reason.as_deref(), Some(PG_REASON));
    match t
        .core
        .create_backup(&admin(), BackupKind::Manual)
        .await
        .unwrap_err()
    {
        CoreError::Unavailable(m) => assert_eq!(m, PG_REASON),
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        t.core.start_backup(&admin(), false).await,
        Err(CoreError::Unavailable(_))
    ));
    assert!(matches!(
        t.core
            .update_backup_settings(&admin(), BackupSettingsPatch::default())
            .await,
        Err(CoreError::Unavailable(_))
    ));
    assert!(matches!(
        t.core.delete_backup(&admin(), "x").await,
        Err(CoreError::Unavailable(_))
    ));
    assert!(t.core.run_auto_backup_if_due().await.unwrap().is_none());
}

#[tokio::test]
async fn a_copy_has_the_base_and_the_files() {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        let who = admin();
        let order = t.core.create_order(&who, sample_new_order()).await.unwrap();
        t.core
            .add_order_attachment(&who, order.id, "Акт.PDF", b"%PDF-1.4 test".to_vec())
            .await
            .unwrap();
        put(&t.data, "attachments/drafts/k/x.jpg", b"draft");
        put(&t.data, "attachments/.import-1/y.jpg", b"import");

        let copy = t
            .core
            .create_backup(&who, BackupKind::Manual)
            .await
            .unwrap();
        assert_eq!(copy.name, "20260310-120000");
        assert_eq!(copy.kind, BackupKind::Manual);
        assert_eq!(copy.created_at.to_string(), "2026-03-10 12:00:00");
        assert!(copy.database_bytes > 0);
        assert_eq!(copy.files, count_files(&t.data.join("attachments/orders")));
        assert!(copy.files >= 1);

        let dir = t.backups().join(&copy.name);
        let db = mw_db::connect(&mw_db::sqlite_url(&dir.join("mywork.db")))
            .await
            .unwrap();
        use sea_orm::EntityTrait;
        let orders = mw_db::entity::order::Entity::find().all(&db).await.unwrap();
        assert_eq!(orders.len(), 1);
        assert_eq!(orders[0].id, order.id);

        assert_eq!(
            count_files(&dir.join("attachments/orders")),
            count_files(&t.data.join("attachments/orders"))
        );
        assert!(!dir.join("attachments/drafts").exists());
        assert!(!dir.join("attachments/.import-1").exists());
        assert!(
            names(&t.backups())
                .iter()
                .all(|n| !n.starts_with(".partial-"))
        );
        let manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("mywork-backup.json")).unwrap())
                .unwrap();
        assert_eq!(manifest["kind"], "manual");
        assert_eq!(manifest["created_at"], "2026-03-10T12:00:00");
        assert_eq!(manifest["source"], data_source(&t));
        assert_eq!(count_audit(&t.core, "backup.created").await, 1);
    }
}

#[tokio::test]
async fn names_follow_the_time_and_never_collide() {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        let a = t
            .core
            .create_backup(&admin(), BackupKind::Manual)
            .await
            .unwrap();
        let b = t
            .core
            .create_backup(&admin(), BackupKind::Manual)
            .await
            .unwrap();
        assert_eq!(a.name, "20260310-120000");
        assert_eq!(b.name, "20260310-120000-2");
        let overview = t.core.backup_overview(&admin()).await.unwrap();
        assert!(overview.supported);
        assert_eq!(overview.reason, None);
        assert_eq!(
            overview
                .copies
                .iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>(),
            ["20260310-120000-2", "20260310-120000"]
        );
        assert_eq!(overview.folder, t.backups().to_string_lossy());
        assert_eq!(overview.folder_problem, None);
        assert!(overview.pending.is_none() && overview.last_restore.is_none());
        assert!(overview.legacy.is_none());
    }
}

#[tokio::test]
async fn auto_copy_is_made_once_a_day_and_keeps_the_last_n() {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        let who = admin();
        t.core
            .update_backup_settings(
                &who,
                BackupSettingsPatch {
                    keep: Some(2),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let dir = t.backups();
        let manual = {
            t.at(1, 9);
            t.core
                .create_backup(&who, BackupKind::Manual)
                .await
                .unwrap()
        };
        std::fs::create_dir_all(dir.join("20200101-000000")).unwrap();
        put(&dir, "20200101-000000/mywork.db", b"import");
        manifest(
            &dir,
            "foreign-auto",
            "auto",
            "2020-01-01T00:00:00",
            "/somewhere/else",
        );

        let mut made = Vec::new();
        for day in 1..=4 {
            t.at(day, 10);
            let first = t.core.run_auto_backup_if_due().await.unwrap();
            made.push(first.expect("автокопия дня").name);
            assert!(
                t.core.run_auto_backup_if_due().await.unwrap().is_none(),
                "второй раз за день не делается"
            );
        }
        let overview = t.core.backup_overview(&who).await.unwrap();
        let own_auto: Vec<_> = overview
            .copies
            .iter()
            .filter(|c| c.kind == BackupKind::Auto && c.name != "foreign-auto")
            .map(|c| c.name.clone())
            .collect();
        assert_eq!(own_auto, [made[3].clone(), made[2].clone()]);
        let present = names(&dir);
        assert!(present.contains(&manual.name));
        assert!(present.contains(&"20200101-000000".to_owned()));
        assert!(present.contains(&"foreign-auto".to_owned()));
        assert!(!present.contains(&made[0]) && !present.contains(&made[1]));
        // Автокопии в журнал не пишутся: там только ручная копия дня 1.
        assert_eq!(count_audit(&t.core, "backup.created").await, 1);

        t.core
            .update_backup_settings(
                &who,
                BackupSettingsPatch {
                    auto: Some(false),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        t.at(5, 10);
        assert!(t.core.run_auto_backup_if_due().await.unwrap().is_none());
    }
}

#[tokio::test]
async fn settings_preserve_existing_files_in_both_folders() {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        let folder = t._tmp.path().join("copies");
        put(&folder, ".mywork-write-test", b"existing");
        put(&t.data, "backup-settings.json.tmp", b"untouched");
        t.core
            .update_backup_settings(
                &admin(),
                BackupSettingsPatch {
                    folder: Some(Some(folder.to_string_lossy().into_owned())),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(names(&folder), [".mywork-write-test"]);
        assert_eq!(t.core.backup_folder(&admin()).unwrap(), folder);
        assert!(matches!(
            t.core.backup_folder(&actor_with(&[])),
            Err(CoreError::Forbidden(_))
        ));
        assert_eq!(
            std::fs::read(folder.join(".mywork-write-test")).unwrap(),
            b"existing"
        );
        assert_eq!(
            std::fs::read(t.data.join("backup-settings.json.tmp")).unwrap(),
            b"untouched"
        );
    }
}

#[tokio::test]
async fn settings_merge_concurrent_patches_and_legacy_choice() {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        let who = admin();
        let other = t.core.clone();
        let (auto, keep, legacy) = tokio::join!(
            t.core.update_backup_settings(
                &who,
                BackupSettingsPatch {
                    auto: Some(false),
                    ..Default::default()
                }
            ),
            other.update_backup_settings(
                &who,
                BackupSettingsPatch {
                    keep: Some(19),
                    ..Default::default()
                }
            ),
            other.choose_legacy_backup(&who, false)
        );
        auto.unwrap();
        keep.unwrap();
        legacy.unwrap();
        let settings = t.core.backup_overview(&who).await.unwrap().settings;
        assert!(!settings.auto);
        assert_eq!(settings.keep, 19);
        assert!(settings.legacy_reviewed);
        assert_eq!(count_audit(&t.core, "backup.settings").await, 2);
    }
}

#[tokio::test]
async fn settings_are_checked_and_kept_in_the_data_folder() {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        let who = admin();
        let overview = t.core.backup_overview(&who).await.unwrap();
        assert!(overview.settings.auto);
        assert_eq!(overview.settings.keep, 10);
        assert_eq!(overview.settings.folder, None);
        assert!(!overview.settings.legacy_reviewed);

        for keep in [0u16, 101] {
            let e = t
                .core
                .update_backup_settings(
                    &who,
                    BackupSettingsPatch {
                        keep: Some(keep),
                        ..Default::default()
                    },
                )
                .await
                .unwrap_err();
            assert_eq!(validation(e), [("keep".into(), "out_of_range".into())]);
        }
        let folder_error = |folder: String| BackupSettingsPatch {
            folder: Some(Some(folder)),
            ..Default::default()
        };
        let other = tempfile::tempdir().unwrap();
        let cases = [
            ("relative/dir".to_owned(), "folder_relative"),
            (
                other.path().join("missing").to_string_lossy().into_owned(),
                "folder_missing",
            ),
        ];
        for (folder, code) in cases {
            let e = t
                .core
                .update_backup_settings(&who, folder_error(folder))
                .await
                .unwrap_err();
            assert_eq!(validation(e), [("folder".into(), code.into())]);
        }
        std::fs::create_dir_all(t.data.join("x")).unwrap();
        let e = t
            .core
            .update_backup_settings(
                &who,
                folder_error(t.data.join("x").to_string_lossy().into()),
            )
            .await
            .unwrap_err();
        assert_eq!(
            validation(e),
            [("folder".into(), "folder_inside_data".into())]
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let ro = other.path().join("ro");
            std::fs::create_dir(&ro).unwrap();
            std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o555)).unwrap();
            let is_root = std::fs::File::create(ro.join("probe")).is_ok();
            if !is_root {
                let e = t
                    .core
                    .update_backup_settings(&who, folder_error(ro.to_string_lossy().into()))
                    .await
                    .unwrap_err();
                assert_eq!(
                    validation(e),
                    [("folder".into(), "folder_read_only".into())]
                );
            }
            std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        assert_eq!(count_audit(&t.core, "backup.settings").await, 0);
        let own = other.path().join("copies");
        std::fs::create_dir(&own).unwrap();
        let saved = t
            .core
            .update_backup_settings(&who, folder_error(own.to_string_lossy().into()))
            .await
            .unwrap();
        assert_eq!(saved.folder.as_deref(), Some(own.to_str().unwrap()));
        assert!(t.data.join("backup-settings.json").is_file());
        assert_eq!(count_audit(&t.core, "backup.settings").await, 1);

        // Правка без изменений ничего не пишет.
        t.core
            .update_backup_settings(&who, folder_error(own.to_string_lossy().into()))
            .await
            .unwrap();
        t.core
            .update_backup_settings(
                &who,
                BackupSettingsPatch {
                    keep: Some(10),
                    auto: Some(true),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(count_audit(&t.core, "backup.settings").await, 1);

        // Новое ядро на той же папке читает те же значения.
        let db2 = mw_db::testing::sqlite_memory().await;
        let core2 = Core::open(db2, t.clock.clone(), "UTC")
            .await
            .unwrap()
            .with_attachments_dir(t.data.clone())
            .with_backups();
        let again = core2.backup_overview(&who).await.unwrap();
        assert_eq!(
            again.settings.folder.as_deref(),
            Some(own.to_str().unwrap())
        );
        assert_eq!(again.folder, own.to_string_lossy());

        let reset = t
            .core
            .update_backup_settings(
                &who,
                BackupSettingsPatch {
                    folder: Some(None),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(reset.folder, None);
        let overview = t.core.backup_overview(&who).await.unwrap();
        assert_eq!(overview.folder, t.backups().to_string_lossy());
        assert_eq!(count_audit(&t.core, "backup.settings").await, 2);

        let weak = actor_with(&[Permission::OrdersEdit]);
        assert!(matches!(
            t.core
                .update_backup_settings(&weak, BackupSettingsPatch::default())
                .await,
            Err(CoreError::Forbidden(Permission::SettingsManage))
        ));
        assert!(matches!(
            t.core.backup_overview(&weak).await,
            Err(CoreError::Forbidden(Permission::SettingsManage))
        ));

        // Испорченный файл — умолчания.
        std::fs::write(t.data.join("backup-settings.json"), b"{ not json").unwrap();
        let broken = t.core.backup_overview(&who).await.unwrap();
        assert!(broken.settings.auto);
        assert_eq!(broken.settings.keep, 10);
        assert_eq!(broken.settings.folder, None);
    }
}

#[tokio::test]
async fn a_missing_folder_sends_the_auto_copy_to_the_default_one() {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        let who = admin();
        let other = tempfile::tempdir().unwrap();
        let chosen = other.path().join("usb");
        std::fs::create_dir(&chosen).unwrap();
        t.core
            .update_backup_settings(
                &who,
                BackupSettingsPatch {
                    folder: Some(Some(chosen.to_string_lossy().into())),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        std::fs::remove_dir_all(&chosen).unwrap();

        let overview = t.core.backup_overview(&who).await.unwrap();
        assert_eq!(overview.folder, t.backups().to_string_lossy());
        assert!(
            overview
                .folder_problem
                .as_deref()
                .unwrap()
                .contains(chosen.to_str().unwrap())
        );

        let copy = t.core.run_auto_backup_if_due().await.unwrap().unwrap();
        assert!(t.backups().join(&copy.name).join("mywork.db").is_file());
        let overview = t.core.backup_overview(&who).await.unwrap();
        let job = overview.job.unwrap();
        assert!(job.note.unwrap().contains(chosen.to_str().unwrap()));
        assert_eq!(job.copy.as_deref(), Some(copy.name.as_str()));
        assert!(job.finished_at.is_some());

        let e = t
            .core
            .create_backup(&who, BackupKind::Manual)
            .await
            .unwrap_err();
        assert_eq!(validation(e), [("folder".into(), "folder_missing".into())]);
    }
}

#[tokio::test]
async fn an_interrupted_copy_is_not_listed_and_is_cleaned_up() {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        let dir = t.backups();
        put(
            &dir,
            ".partial-20260309-100000/.mywork-source",
            t.data.canonicalize().unwrap().to_str().unwrap().as_bytes(),
        );
        put(&dir, ".partial-20260309-100000/mywork.db", b"half");
        put(
            &dir,
            ".partial-20260309-100000/attachments/orders/1/a.jpg",
            b"half",
        );
        put(&dir, "20260309-110000/mywork.db", b"no manifest");
        let before = t.core.backup_overview(&admin()).await.unwrap();
        assert!(before.copies.is_empty());

        let copy = t
            .core
            .create_backup(&admin(), BackupKind::Manual)
            .await
            .unwrap();
        let present = names(&dir);
        assert!(!present.iter().any(|n| n.starts_with(".partial-")));
        assert!(present.contains(&"20260309-110000".to_owned()));
        assert!(present.contains(&copy.name));
        let overview = t.core.backup_overview(&admin()).await.unwrap();
        assert_eq!(overview.copies.len(), 1);
    }
}

#[tokio::test]
async fn deleting_a_copy() {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        let who = admin();
        let copy = t
            .core
            .create_backup(&who, BackupKind::Manual)
            .await
            .unwrap();
        put(&t.data, "x/keep.txt", b"outside");

        for bad in ["nope", "../x", "x", ""] {
            let e = t.core.delete_backup(&who, bad).await.unwrap_err();
            assert_eq!(
                validation(e),
                [("name".into(), "backup_missing".into())],
                "{bad}"
            );
        }
        assert!(t.data.join("x/keep.txt").exists());

        let weak = actor_with(&[Permission::SettingsManage]);
        assert!(matches!(
            t.core.delete_backup(&weak, &copy.name).await,
            Err(CoreError::Forbidden(Permission::UsersManage))
        ));
        assert!(t.backups().join(&copy.name).exists());

        t.core.delete_backup(&who, &copy.name).await.unwrap();
        assert!(!t.backups().join(&copy.name).exists());
        assert_eq!(count_audit(&t.core, "backup.deleted").await, 1);
    }
}

#[tokio::test]
async fn a_manual_copy_runs_in_the_background() {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        let job = t.core.start_backup(&admin(), false).await.unwrap();
        assert_eq!(job.kind, BackupKind::Manual);
        assert!(job.finished_at.is_none());
        // `wait_background` отменяет знак остановки и прервал бы копию: сначала ждём её конец.
        for _ in 0..200 {
            let job = t.core.backup_overview(&admin()).await.unwrap().job.unwrap();
            if job.finished_at.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(t.core.wait_background(Duration::from_secs(10)).await);
        let overview = t.core.backup_overview(&admin()).await.unwrap();
        let job = overview.job.unwrap();
        let name = job.copy.clone().expect("копия готова");
        assert!(job.finished_at.is_some());
        assert_eq!(job.error, None);
        assert!(overview.copies.iter().any(|c| c.name == name));
        assert_eq!(count_audit(&t.core, "backup.created").await, 1);
    }
}

#[tokio::test]
async fn a_second_copy_while_one_runs_is_refused() {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        let held = t.core.hold_backup_lock_for_tests().unwrap();
        for result in [
            t.core.create_backup(&admin(), BackupKind::Manual).await,
            t.core
                .start_backup(&admin(), false)
                .await
                .map(|_| unreachable!()),
        ] {
            match result {
                Err(CoreError::InUse(m)) => assert_eq!(m, "Копия уже делается — дождитесь её"),
                other => panic!("{other:?}"),
            }
        }
        assert!(t.core.run_auto_backup_if_due().await.unwrap().is_none());
        assert!(t.backups().read_dir().is_err() || names(&t.backups()).is_empty());
        drop(held);
        t.core
            .create_backup(&admin(), BackupKind::Manual)
            .await
            .unwrap();
    }
}

#[cfg(unix)]
#[tokio::test]
async fn deleting_a_read_only_copy_logs_only_a_successful_removal() {
    use std::os::unix::fs::PermissionsExt;
    for t in cores().await {
        if !t.sqlite() {
            continue;
        }
        let copy = t
            .core
            .create_backup(&admin(), BackupKind::Manual)
            .await
            .unwrap();
        let dir = t.backups().join(&copy.name);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        // Процесс с дополнительными правами может удалить даже содержимое папки 0555.
        let can_write = std::fs::File::create(dir.join("probe")).is_ok();
        let result = t.core.delete_backup(&admin(), &copy.name).await;
        if can_write {
            result.unwrap();
            assert!(!dir.exists());
            assert_eq!(count_audit(&t.core, "backup.deleted").await, 1);
            continue;
        }
        assert!(matches!(result, Err(CoreError::Internal(_))), "{result:?}");
        assert!(dir.exists());
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(count_audit(&t.core, "backup.deleted").await, 0);
    }
}

/// Ежедневная чистка не удаляет копию, которая ждёт восстановления; удаление проверяет ожидание уже под
/// замком копий.
#[tokio::test]
async fn pruning_keeps_the_copy_waiting_for_a_restore() {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        let who = admin();
        t.core
            .update_backup_settings(
                &who,
                BackupSettingsPatch {
                    keep: Some(1),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let auto = |day| {
            t.at(day, 10);
            let core = t.core.clone();
            async move { core.run_auto_backup_if_due().await.unwrap().unwrap().name }
        };
        let first = auto(1).await;
        t.core.request_restore(&who, &first).await.unwrap();
        let second = auto(2).await;
        assert!(t.backups().join(&first).is_dir(), "ждущая копия цела");
        let third = auto(3).await;
        assert!(t.backups().join(&first).is_dir(), "ждущая копия цела");
        assert!(!t.backups().join(&second).exists());

        let held = t.core.hold_backup_lock_for_tests().unwrap();
        assert!(
            matches!(
                t.core.delete_backup(&who, &first).await,
                Err(CoreError::InUse(_))
            ),
            "сначала замок копий, потом проверка ожидания"
        );
        drop(held);
        let e = t.core.delete_backup(&who, &first).await.unwrap_err();
        assert_eq!(validation(e), [("name".into(), "backup_pending".into())]);

        t.core.cancel_restore(&who).await.unwrap();
        let fourth = auto(4).await;
        let present = names(&t.backups());
        assert_eq!(present, [fourth], "{third} и {first} убраны");
    }
}

#[tokio::test]
async fn auto_status_survives_manual_jobs_and_restart_then_clears_after_success() {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        let who = admin();
        let core = &t.core;
        let old = core.run_auto_backup_if_due().await.unwrap().unwrap();
        t.at(11, 12);
        // Путь существует, но по нему больше нельзя создать копию.
        let saved = t.data.join("saved");
        std::fs::rename(t.backups(), &saved).unwrap();
        std::fs::write(t.backups(), b"file").unwrap();
        assert!(core.run_auto_backup_if_due().await.is_err());
        let failed = core.backup_overview(&who).await.unwrap();
        assert!(failed.list_error.is_some());
        assert_eq!(failed.last_auto_at, Some(old.created_at));
        assert!(failed.auto_error.as_ref().is_some_and(|e| !e.is_empty()));

        std::fs::remove_file(t.backups()).unwrap();
        std::fs::rename(&saved, t.backups()).unwrap();
        core.create_backup(&who, BackupKind::Manual).await.unwrap();
        let reopened = Core::open(core.db().clone(), t.clock.clone(), "UTC")
            .await
            .unwrap()
            .with_attachments_dir(t.data.clone())
            .with_backups();
        let o = reopened.backup_overview(&who).await.unwrap();
        assert_eq!(o.auto_error, failed.auto_error);
        assert_eq!(o.last_auto_at, Some(old.created_at));
        assert!(o.list_error.is_none());
        let new = reopened.run_auto_backup_if_due().await.unwrap().unwrap();
        let o = reopened.backup_overview(&who).await.unwrap();
        assert_eq!(o.last_auto_at, Some(new.created_at));
        assert!(o.auto_error.is_none());
    }
}

#[tokio::test]
async fn last_auto_without_history_is_derived_only_from_own_automatic_copies() {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        let dir = t.backups();
        let source = data_source(&t);
        manifest(&dir, "own", "auto", "2026-03-10T12:00:00", &source);
        manifest(&dir, "manual", "manual", "2026-03-11T12:00:00", &source);
        manifest(&dir, "foreign", "auto", "2026-03-12T12:00:00", "/other");
        let o = t.core.backup_overview(&admin()).await.unwrap();
        assert_eq!(o.last_auto_at, Some(t.core.now()));
    }
}

#[tokio::test]
async fn backup_cleanup_preserves_unrelated_and_other_workshops_folders() -> Result<(), CoreError> {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        let dir = t.backups();
        // Одно имя даже при полном совпадении времени не доказывает принадлежность папки.
        put(&dir, ".partial-20260310-120000/mywork.db", b"unrelated");
        put(&dir, ".partial-else/keep", b"keep");
        put(
            &dir,
            ".partial-20260310-110000/.mywork-source",
            b"another workshop",
        );
        let copy = t.core.create_backup(&admin(), BackupKind::Manual).await?;
        assert_eq!(
            std::fs::read(dir.join(".partial-else/keep")).unwrap(),
            b"keep"
        );
        assert_eq!(
            std::fs::read(dir.join(".partial-20260310-120000/mywork.db")).unwrap(),
            b"unrelated"
        );
        assert!(
            dir.join(".partial-20260310-110000/.mywork-source")
                .is_file()
        );
        assert_eq!(copy.name, "20260310-120000-2");
        assert!(!dir.join(copy.name).join(".mywork-source").exists());
    }
    Ok(())
}

#[tokio::test]
async fn unreadable_settings_do_not_prune_auto_copies() {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        t.core
            .update_backup_settings(
                &admin(),
                BackupSettingsPatch {
                    keep: Some(50),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        for day in 1..=12 {
            t.at(day, 10);
            t.core.run_auto_backup_if_due().await.unwrap().unwrap();
        }
        t.at(13, 10);
        std::fs::write(t.data.join("backup-settings.json"), b"{").unwrap();
        t.core.run_auto_backup_if_due().await.unwrap().unwrap();
        let overview = t.core.backup_overview(&admin()).await.unwrap();
        assert_eq!(overview.copies.len(), 13);
        assert!(
            overview
                .folder_problem
                .unwrap()
                .contains("старые не удаляются")
        );
        assert_eq!(overview.settings.keep, 10);
        assert!(
            overview
                .job
                .unwrap()
                .note
                .unwrap()
                .contains("Настройки копий не прочитаны")
        );

        let (_, original) = add_original(&t).await;
        std::fs::remove_file(original).unwrap();
        t.core
            .create_backup(&admin(), BackupKind::Manual)
            .await
            .unwrap();
        let note = t
            .core
            .backup_overview(&admin())
            .await
            .unwrap()
            .job
            .unwrap()
            .note
            .unwrap();
        assert!(
            note.contains("Настройки копий не прочитаны")
                && note.contains("не хватает файлов вложений: 1")
        );
    }
}

#[tokio::test]
async fn damaged_settings_can_be_saved_again() {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        let file = t.data.join("backup-settings.json");
        std::fs::write(&file, b"{").unwrap();
        t.core
            .update_backup_settings(
                &admin(),
                BackupSettingsPatch {
                    keep: Some(10),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(saved["keep"], 10);
        assert!(
            t.core
                .backup_overview(&admin())
                .await
                .unwrap()
                .folder_problem
                .is_none()
        );

        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        assert!(matches!(
            t.core
                .update_backup_settings(&admin(), BackupSettingsPatch::default())
                .await,
            Err(CoreError::Internal(_))
        ));
        assert!(matches!(
            t.core.choose_legacy_backup(&admin(), false).await,
            Err(CoreError::Internal(_))
        ));
        assert!(file.is_dir());
        let (before_update, _guard) = t.core.backup_before_update(&admin()).await.unwrap();
        assert!(before_update.starts_with(t.backups()));
        assert!(
            t.core
                .backup_overview(&admin())
                .await
                .unwrap()
                .job
                .unwrap()
                .note
                .unwrap()
                .contains("Настройки копий не прочитаны")
        );
    }
}

#[tokio::test]
async fn old_default_copies_stay_listed_after_folder_change() {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        let manual = t
            .core
            .create_backup(&admin(), BackupKind::Manual)
            .await
            .unwrap();
        t.at(11, 10);
        let auto = t.core.run_auto_backup_if_due().await.unwrap().unwrap();
        manifest(
            &t.backups(),
            "foreign",
            "manual",
            "2020-01-01T10:00:00",
            "/other",
        );
        let own = t._tmp.path().join("chosen");
        std::fs::create_dir(&own).unwrap();
        t.core
            .update_backup_settings(
                &admin(),
                BackupSettingsPatch {
                    folder: Some(Some(own.to_string_lossy().into_owned())),
                    keep: Some(1),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let overview = t.core.backup_overview(&admin()).await.unwrap();
        assert_eq!(overview.copies, [auto.clone(), manual.clone()]);
        t.core
            .request_restore(&admin(), &manual.name)
            .await
            .unwrap();
        t.core.cancel_restore(&admin()).await.unwrap();
        t.core.delete_backup(&admin(), &manual.name).await.unwrap();
        assert!(!t.backups().join(&manual.name).exists());
        assert!(t.backups().join("foreign").exists());
        // При одинаковых именах выбор однозначен, очистка не затрагивает прежнюю папку.
        manifest(&own, &auto.name, "manual", "2020-01-01T12:00:00", "/other");
        let overview = t.core.backup_overview(&admin()).await.unwrap();
        assert_eq!(overview.copies.len(), 1);
        assert_eq!(overview.copies[0].kind, BackupKind::Manual);
        t.core.delete_backup(&admin(), &auto.name).await.unwrap();
        assert!(!own.join(&auto.name).exists());
        t.at(12, 10);
        t.core.run_auto_backup_if_due().await.unwrap().unwrap();
        assert!(t.backups().join(&auto.name).exists());
    }
}

#[tokio::test]
async fn a_copy_is_ready_even_if_the_audit_entry_fails() {
    use sea_orm::ConnectionTrait;
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        t.core
            .db()
            .execute_unprepared(
                "CREATE TRIGGER reject_backup BEFORE INSERT ON audit_log
             WHEN NEW.action='backup.created' BEGIN SELECT RAISE(ABORT, 'test'); END;",
            )
            .await
            .unwrap();
        let copy = t
            .core
            .create_backup(&admin(), BackupKind::Manual)
            .await
            .unwrap();
        assert_eq!(names(&t.backups()), std::slice::from_ref(&copy.name));
        let job = t.core.backup_overview(&admin()).await.unwrap().job.unwrap();
        assert!(job.error.is_none());
        assert_eq!(job.copy.as_ref(), Some(&copy.name));
        let (before_update, _guard) = t.core.backup_before_update(&admin()).await.unwrap();
        assert!(before_update.join("mywork.db").is_file());
    }
}

#[tokio::test]
async fn reducing_keep_needs_users_manage() -> Result<(), CoreError> {
    for t in cores().await {
        if !t.sqlite() {
            check_refusal(&t).await;
            continue;
        }
        let c = &t.core;
        let operator = actor_with(&[Permission::SettingsManage]);
        let patch = |keep| BackupSettingsPatch {
            keep: Some(keep),
            ..Default::default()
        };
        assert!(matches!(
            c.update_backup_settings(&operator, patch(1)).await,
            Err(CoreError::Forbidden(Permission::UsersManage))
        ));
        assert_eq!(c.backup_overview(&operator).await?.settings.keep, 10);
        assert_eq!(count_audit(c, "backup.settings").await, 0);
        assert_eq!(
            c.update_backup_settings(&operator, patch(20)).await?.keep,
            20
        );
        let manager = actor_with(&[Permission::SettingsManage, Permission::UsersManage]);
        assert_eq!(c.update_backup_settings(&manager, patch(1)).await?.keep, 1);
    }
    Ok(())
}
