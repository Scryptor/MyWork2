#![allow(clippy::unwrap_used, clippy::expect_used)]

use mw_legacy::fixture::{FIXTURE_SMS_TOKEN, FixtureOptions, FixtureVersion, write_fixture};
use mw_server::Config;
use mw_server::import::run_import_with_db;
use std::path::Path;

fn test_config(data_dir: &Path) -> Config {
    Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        data_dir: data_dir.to_path_buf(),
        database_url: None,
        timezone: Some("UTC".into()),
        ui_dir: None,
        render_worker: None,
    }
}

#[tokio::test]
async fn import_legacy_command_imports_fixture_and_writes_report() {
    for (label, db) in mw_db::testing::all_backends().await {
        let (src, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        write_fixture(
            src.path(),
            &FixtureOptions {
                version: FixtureVersion::V32,
                extra_orders: 0,
            },
        )
        .await
        .unwrap();
        let config = test_config(data.path());
        let out = run_import_with_db(&config, db.clone(), src.path(), false)
            .await
            .unwrap();
        assert_eq!(out.report.summary.orders, 11, "{label}");
        let text = std::fs::read_to_string(&out.text_report).unwrap();
        assert!(
            text.contains("Перенесено") && text.contains("Не разобрана дата"),
            "{label}"
        );
        assert!(!text.contains(FIXTURE_SMS_TOKEN));
        assert!(
            serde_json::from_str::<serde_json::Value>(
                &std::fs::read_to_string(&out.json_report).unwrap()
            )
            .is_ok()
        );
        let again = run_import_with_db(&config, db, src.path(), false)
            .await
            .unwrap_err()
            .to_string();
        assert!(again.contains("--replace"), "{label}: {again}");
    }
}

#[tokio::test]
async fn open_mode_follows_imported_users() {
    for (label, db) in mw_db::testing::all_backends().await {
        let (src, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        write_fixture(
            src.path(),
            &FixtureOptions {
                version: FixtureVersion::V30,
                extra_orders: 0,
            },
        )
        .await
        .unwrap();
        let out = run_import_with_db(&test_config(data.path()), db, src.path(), false)
            .await
            .unwrap();
        assert!(out.open_mode, "{label}: V30 has no users");
    }
    for (label, db) in mw_db::testing::all_backends().await {
        let (src, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        write_fixture(
            src.path(),
            &FixtureOptions {
                version: FixtureVersion::V32,
                extra_orders: 0,
            },
        )
        .await
        .unwrap();
        let out = run_import_with_db(&test_config(data.path()), db, src.path(), false)
            .await
            .unwrap();
        assert!(!out.open_mode, "{label}: V32 has users");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn files_not_placed_still_writes_reports_and_names_staging() {
    for (label, db) in mw_db::testing::all_backends().await {
        let (src, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        write_fixture(
            src.path(),
            &FixtureOptions {
                version: FixtureVersion::V32,
                extra_orders: 0,
            },
        )
        .await
        .unwrap();
        let attachments = data.path().join("attachments");
        std::fs::create_dir_all(&attachments).unwrap();
        // Висячая ссылка: проверка перед импортом её пропускает, а поставить папку на её место нельзя.
        std::os::unix::fs::symlink(data.path().join("nowhere"), attachments.join("orders"))
            .unwrap();
        let error = run_import_with_db(&test_config(data.path()), db, src.path(), false)
            .await
            .unwrap_err();
        let text = error.to_string();
        let mw_server::ServerError::ImportFilesNotPlaced {
            staging,
            text_report,
            json_report,
            ..
        } = &error
        else {
            panic!("{label}: {error:?}");
        };
        assert!(
            text.contains(&staging.display().to_string()),
            "{label}: {text}"
        );
        assert!(text_report.exists() && json_report.exists(), "{label}");
    }
}

#[tokio::test]
async fn data_dir_inside_the_old_folder_is_refused_before_connecting() {
    use clap::Parser;
    let src = tempfile::tempdir().unwrap();
    write_fixture(
        src.path(),
        &FixtureOptions {
            version: FixtureVersion::V32,
            extra_orders: 0,
        },
    )
    .await
    .unwrap();
    let before: Vec<_> = std::fs::read_dir(src.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    for data in [src.path().join("data"), src.path().join("missing/../data")] {
        let cli = mw_server::Cli::parse_from([
            "mw-server".as_ref(),
            "--data-dir".as_ref(),
            data.as_os_str(),
            "import-legacy".as_ref(),
            src.path().as_os_str(),
        ]);
        let error = mw_server::run(cli).await.unwrap_err().to_string();
        assert!(error.contains("лежит внутри старой папки"), "{error}");
        let after: Vec<_> = std::fs::read_dir(src.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(before, after, "в старой папке ничего не создаётся");
        assert!(!src.path().join("data").exists());
    }
}

/// Повторный запуск в окне обслуживания сохраняет именно прежнюю базу вместе с файлами.
/// Отказ в создании копии оставляет рабочие данные нетронутыми.
#[tokio::test]
async fn command_replaces_only_after_exporting_a_complete_sqlite_copy() {
    for (label, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let config = test_config(data.path());
        let db = if label == "sqlite" {
            // VACUUM INTO выполняется на втором соединении.
            let file = mw_db::connect(&config.database_url()).await.unwrap();
            mw_db::migrate(&file).await.unwrap();
            file
        } else {
            db
        };
        let old = tempfile::tempdir().unwrap();
        let new = tempfile::tempdir().unwrap();
        for (src, extra_orders) in [(&old, 1), (&new, 0)] {
            write_fixture(
                src.path(),
                &FixtureOptions {
                    version: FixtureVersion::V32,
                    extra_orders,
                },
            )
            .await
            .unwrap();
        }
        let first = run_import_with_db(&config, db.clone(), old.path(), false)
            .await
            .unwrap();
        assert_eq!(first.report.summary.orders, 12, "{label}");
        let photo = "attachments/orders/1/old.bin";
        std::fs::write(data.path().join(photo), b"before").unwrap();
        let pending = data.path().join("attachments/.import-pending");
        std::fs::create_dir(&pending).unwrap();
        assert!(
            run_import_with_db(&config, db.clone(), new.path(), true)
                .await
                .is_err()
        );
        assert!(
            pending.is_dir(),
            "незавершённый импорт оставляем для восстановления"
        );
        std::fs::remove_dir(&pending).unwrap();
        let backups = data.path().join("backups");
        std::fs::write(&backups, b"busy").unwrap();
        assert!(
            run_import_with_db(&config, db.clone(), new.path(), true)
                .await
                .is_err()
        );
        assert_eq!(std::fs::read(data.path().join(photo)).unwrap(), b"before");
        std::fs::remove_file(&backups).unwrap();
        if label == "postgres" {
            let original = data.path().join("attachments/orders/1/photo.jpg");
            let moved = data.path().join("removed.jpg");
            std::fs::rename(&original, &moved).unwrap();
            let error = run_import_with_db(&config, db.clone(), new.path(), true)
                .await
                .expect_err("потерянный файл должен остановить замену");
            assert!(error.to_string().contains("вложение"), "{label}: {error}");
            assert!(!backups.exists() || std::fs::read_dir(&backups).unwrap().next().is_none());
            std::fs::rename(moved, original).unwrap();
        }
        let next = run_import_with_db(&config, db.clone(), new.path(), true)
            .await
            .unwrap();
        assert_eq!(next.report.summary.orders, 11, "{label}");
        let backup = next.report.backup.unwrap();
        assert!(!data.path().join(photo).exists());
        assert_eq!(std::fs::read(backup.join(photo)).unwrap(), b"before");
        let manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(backup.join("mywork-backup.json")).unwrap())
                .unwrap();
        assert_eq!(manifest["kind"], "before_import");
        assert!(manifest["sha256"]["attachments"].is_string());
        assert!(manifest["sha256"]["database"].is_string());
        // Проверка команды transfer-from-sqlite принимает неизменённую копию.
        mw_core::Core::verify_transfer_package(&backup)
            .await
            .unwrap();
        std::fs::write(backup.join(photo), b"broken").unwrap();
        assert!(
            mw_core::Core::verify_transfer_package(&backup)
                .await
                .is_err()
        );
        std::fs::write(backup.join(photo), b"before").unwrap();
        let file = backup.join("mywork.db");
        assert!(mw_db::backup::inspect_copy(&file).await.unwrap().intact);
        let snapshot = mw_db::connect(&mw_db::sqlite_url(&file)).await.unwrap();
        for (database, expected) in [(snapshot, 12), (db, 11)] {
            let core =
                mw_core::Core::open(database, std::sync::Arc::new(mw_core::SystemClock), "UTC")
                    .await
                    .unwrap();
            assert_eq!(
                core.import_target_state().await.unwrap().orders,
                expected,
                "{label}"
            );
        }
    }
}

fn legacy_zip(source: &Path) -> Vec<u8> {
    use std::io::{Cursor, Write};
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for file in ["baza.sqlite", "ClientFiles/1/1/photo.jpg"] {
        archive
            .start_file(
                format!("Мастерская/{file}"),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        archive
            .write_all(&std::fs::read(source.join(file)).unwrap())
            .unwrap();
    }
    archive.finish().unwrap().into_inner()
}

#[tokio::test]
async fn command_accepts_a_zip_file_and_keeps_the_original_name_in_reports() {
    for (label, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let source = tempfile::tempdir().unwrap();
        write_fixture(
            source.path(),
            &FixtureOptions {
                version: FixtureVersion::V32,
                extra_orders: 0,
            },
        )
        .await
        .unwrap();
        let archive = source.path().join("Мастерская.ZIP");
        let bytes = legacy_zip(source.path());
        std::fs::write(&archive, &bytes).unwrap();
        let result = run_import_with_db(&test_config(data.path()), db.clone(), &archive, false)
            .await
            .unwrap();
        assert_eq!(result.report.summary.orders, 11, "{label}");
        assert_eq!(result.report.source, archive);
        let core =
            mw_core::Core::open(db.clone(), std::sync::Arc::new(mw_core::SystemClock), "UTC")
                .await
                .unwrap();
        let row = core
            .legacy_import(
                &mw_core::Actor::unrestricted("Тест"),
                result.report.summary.import_id,
            )
            .await
            .unwrap();
        assert_eq!(row.source_path, archive.display().to_string());
        assert_eq!(
            std::fs::read(data.path().join("attachments/orders/1/photo.jpg")).unwrap(),
            std::fs::read(source.path().join("ClientFiles/1/1/photo.jpg")).unwrap()
        );
        assert_eq!(std::fs::read(&archive).unwrap(), bytes);
        std::fs::write(&archive, &bytes[..bytes.len() / 2]).unwrap();
        assert!(
            run_import_with_db(&test_config(data.path()), db, &archive, true)
                .await
                .is_err()
        );
        assert_eq!(core.import_target_state().await.unwrap().orders, 11);
        assert!(!data.path().join("backups").exists());
    }
}

#[tokio::test]
async fn command_reads_zip_from_standard_input() {
    use std::process::{Command, Stdio};
    for (label, _) in mw_db::testing::all_backends().await {
        // Отдельный процесс использует SQLite в своей временной папке.
        if label != "sqlite" {
            continue;
        }
        let source = tempfile::tempdir().unwrap();
        write_fixture(
            source.path(),
            &FixtureOptions {
                version: FixtureVersion::V32,
                extra_orders: 0,
            },
        )
        .await
        .unwrap();
        let data = tempfile::tempdir().unwrap();
        let archive = source.path().join("данные.zip");
        std::fs::write(&archive, legacy_zip(source.path())).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_mw-server"))
            .env_remove("MW_DATABASE_URL")
            .arg("--data-dir")
            .arg(data.path())
            .args(["import-legacy", "-"])
            .stdin(Stdio::from(std::fs::File::open(&archive).unwrap()))
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(data.path().join("attachments/orders/1/photo.jpg").is_file());
    }
}

#[test]
fn archive_may_sit_next_to_the_data_dir_but_never_in_replaced_attachments() {
    use mw_server::import::refuse_inside_source;
    let base = tempfile::tempdir().unwrap();
    let config = test_config(&base.path().join("data"));
    let archive = base.path().join("old.ZIP");
    std::fs::write(&archive, b"zip").unwrap();
    refuse_inside_source(&config, &archive).unwrap();
    let nested = config.data_dir.join("attachments/orders/5");
    std::fs::create_dir_all(&nested).unwrap();
    let inside = nested.join("old.zip");
    std::fs::write(&inside, b"zip").unwrap();
    assert!(refuse_inside_source(&config, &inside).is_err());
    assert!(refuse_inside_source(&config, &nested).is_err());
}
