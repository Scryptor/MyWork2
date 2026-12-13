//! Проверяем реальные каналы процесса, включая журнал миграций и ошибки.
#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::process::Command;

use mw_core::TransferReport;
use sea_orm::{ConnectionTrait, DbBackend, Statement};

fn cli(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mw-server"));
    cmd.arg("--data-dir")
        .arg(dir)
        .env_remove("MW_DATABASE_URL")
        .env("MW_LOG", "info,sqlx=debug");
    cmd
}

fn json(cmd: &mut Command) -> TransferReport {
    let output = cmd.arg("--json").output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout.iter().filter(|&&b| b == b'\n').count(), 1);
    serde_json::from_slice(&output.stdout).unwrap()
}

#[tokio::test]
async fn stdout_only_contains_the_successful_json_report() {
    for (backend, target) in mw_db::testing::all_backends_up_to(0).await {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let copy = root.path().join("copy");
        std::fs::create_dir(&data).unwrap();
        let db = mw_db::connect(&mw_db::sqlite_url(&data.join("mywork.db")))
            .await
            .unwrap();
        mw_db::migrate(&db).await.unwrap();
        db.close().await.unwrap();

        let report = json(cli(&data).arg("export-sqlite").arg(&copy));
        let ordinary = cli(&data)
            .arg("export-sqlite")
            .arg(root.path().join("ordinary"))
            .output()
            .unwrap();
        assert!(ordinary.status.success());
        assert!(String::from_utf8_lossy(&ordinary.stdout).contains("Перенос завершён"));
        let failed = cli(&data)
            .arg("export-sqlite")
            .arg(&copy)
            .arg("--json")
            .output()
            .unwrap();
        assert!(!failed.status.success());
        assert!(failed.stdout.is_empty());
        assert!(!failed.stderr.is_empty());

        if backend == "postgres" {
            let schema: String = target
                .query_one_raw(Statement::from_string(
                    DbBackend::Postgres,
                    "SELECT current_schema()",
                ))
                .await
                .unwrap()
                .unwrap()
                .try_get_by_index(0)
                .unwrap();
            assert!(schema.starts_with("mw_t_"));
            let mut url = url::Url::parse(&std::env::var("MW_TEST_PG_URL").unwrap()).unwrap();
            url.query_pairs_mut()
                .append_pair("options[search_path]", &schema);
            let result = json(
                cli(&root.path().join("target"))
                    .env("MW_DATABASE_URL", url.as_str())
                    .arg("transfer-from-sqlite")
                    .arg(&copy),
            );
            assert_eq!(result, report);
        }
    }
}
