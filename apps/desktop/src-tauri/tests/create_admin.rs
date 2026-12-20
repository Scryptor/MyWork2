//! Запуск отдельного процесса с собственной переносной папкой и паролем из канала.
#![allow(clippy::unwrap_used)]

use mw_core::{Actor, Core, SystemClock};
use mw_domain::permission::Permission;
use mw_legacy::fixture::{FixtureOptions, FixtureVersion, write_fixture};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;

fn portable(root: &Path) -> PathBuf {
    let exe = Path::new(env!("CARGO_BIN_EXE_mw-desktop"));
    let program = root.join(exe.file_name().unwrap());
    if std::fs::hard_link(exe, &program).is_err() {
        std::fs::copy(exe, &program).unwrap();
    }
    std::fs::write(root.join(mw_server::PORTABLE_FILE), b"").unwrap();
    program
}

fn run(program: &Path, login: &str, input: &str) -> Output {
    let profile = program.with_file_name("profile");
    let mut child = Command::new(program)
        .args(["create-admin", "--login", login])
        .env("HOME", &profile)
        .env("APPDATA", &profile)
        .env("XDG_DATA_HOME", &profile)
        .env("MW_DATABASE_URL", "invalid")
        .env("MW_DATA_DIR", program.with_file_name("other"))
        .env("MW_PASSWORD", "ignored")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    let out = child.wait_with_output().unwrap();
    if !input.is_empty() {
        for bytes in [&out.stdout, &out.stderr] {
            assert!(!String::from_utf8_lossy(bytes).contains(input.trim()));
        }
    }
    out
}

fn refused(out: Output) {
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(!out.stderr.is_empty());
    assert!(out.stdout.is_empty());
}

#[tokio::test]
async fn desktop_admin_requires_a_closed_local_import_and_preserves_existing_users() {
    for (backend, _) in mw_db::testing::all_backends().await {
        if backend != "sqlite" {
            continue;
        }
        let root = tempfile::tempdir().unwrap();
        let exe = portable(root.path());
        let data = root.path().join("data");
        let path = data.join("mywork.db");
        let secret = "synthetic-credential\r\n";
        refused(run(&exe, "owner", secret));
        assert!(!data.exists());
        std::fs::create_dir(&data).unwrap();
        let config = mw_server::Config {
            listen: "127.0.0.1:0".parse().unwrap(),
            data_dir: data.clone(),
            database_url: None,
            timezone: Some("UTC".into()),
            ui_dir: None,
            render_worker: None,
        };
        let db = mw_db::connect(&mw_db::sqlite_url(&path)).await.unwrap();
        mw_db::migrate_up_to(&db, 2).await.unwrap();
        db.close().await.unwrap();
        let outdated = run(&exe, "owner", secret);
        assert!(String::from_utf8_lossy(&outdated.stderr).contains("откройте MyWork"));
        refused(outdated);
        let db = mw_db::connect(&config.database_url()).await.unwrap();
        assert!(mw_db::transfer::check_schema(&db).await.is_err());
        mw_db::migrate(&db).await.unwrap();
        db.close().await.unwrap();
        refused(run(&exe, "owner", secret));
        let db = mw_db::connect(&config.database_url()).await.unwrap();
        let src = root.path().join("source");
        write_fixture(
            &src,
            &FixtureOptions {
                version: FixtureVersion::V32,
                extra_orders: 0,
            },
        )
        .await
        .unwrap();
        mw_server::run_import_with_db(&config, db.clone(), &src, false)
            .await
            .unwrap();
        let core = Core::open(db.clone(), Arc::new(SystemClock), "UTC")
            .await
            .unwrap();
        // При первом открытии программа выбирает пояс системы, а импорт его сохраняет.
        let timezone = iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".into());
        assert_eq!(core.settings().timezone, timezone);
        let actor = Actor::unrestricted("Тест");
        let before = core.list_users(&actor).await.unwrap();
        drop(core);
        db.close().await.unwrap();

        let settings = data.join("network.json");
        let host = serde_json::json!({"host": 8443}).to_string();
        std::fs::write(&settings, &host).unwrap();
        let lock = mw_server::lock::acquire(&data).unwrap();
        refused(run(&exe, "owner", secret));
        drop(lock);
        let recovered = run(&exe, "host_owner", secret);
        assert!(recovered.status.success(), "{recovered:?}");
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), host);
        let pin = "f".repeat(64);
        for content in [
            "{".to_owned(),
            serde_json::json!({
                "peer":{"address":"127.0.0.1:8443","pin":pin},
                "pins":{"127.0.0.1:8443":pin}
            })
            .to_string(),
        ] {
            std::fs::write(&settings, content).unwrap();
            refused(run(&exe, "owner", secret));
        }
        std::fs::remove_file(settings).unwrap();
        let pending = data.join(mw_core::backups::RESTORE_MARKER);
        std::fs::write(&pending, b"{").unwrap();
        refused(run(&exe, "owner", secret));
        std::fs::remove_file(pending).unwrap();
        refused(run(&exe, "owner", ""));
        refused(run(&exe, "ИРИНА", secret));
        let ok = run(&exe, "owner", secret);
        assert!(ok.status.success(), "{ok:?}");
        assert!(String::from_utf8_lossy(&ok.stdout).contains("owner"));
        assert!(!root.path().join("other").exists());
        refused(run(&exe, "OWNER", "another-synthetic-password\n"));
        let db = mw_db::connect(&config.database_url()).await.unwrap();
        let core = Core::open(db, Arc::new(SystemClock), "UTC").await.unwrap();
        let after = core.list_users(&actor).await.unwrap();
        assert_eq!(after.len(), before.len() + 2);
        assert!(before.iter().all(|u| after.contains(u)));
        for name in ["owner", "host_owner"] {
            let login = core.login(name, secret.trim(), "Тест").await.unwrap();
            assert!(login.permissions.contains(Permission::UsersManage));
        }
        assert!(core.login("Ирина", "1234", "Тест").await.is_ok());
    }
}
