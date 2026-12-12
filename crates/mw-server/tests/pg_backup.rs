#![allow(clippy::unwrap_used)]

use std::process::Command;

#[test]
fn pg_commands_require_postgres_and_the_workshop_lock() {
    let dir = tempfile::tempdir().unwrap();
    let copy = tempfile::tempdir().unwrap();
    let app = env!("CARGO_BIN_EXE_mw-server");
    for action in ["pg-backup", "pg-restore"] {
        let run = |url: &str| {
            Command::new(app)
                .env("MW_DATA_DIR", dir.path())
                .env("MW_DATABASE_URL", url)
                .arg(action)
                .arg(copy.path())
                .output()
                .unwrap()
        };
        let rejected = run("sqlite::memory:");
        assert!(!rejected.status.success());
        assert!(String::from_utf8_lossy(&rejected.stderr).contains("PostgreSQL"));
        let _lock = mw_server::lock::acquire(dir.path()).unwrap();
        let busy = run("postgres://guest@127.0.0.1:1/empty");
        assert!(!busy.status.success());
        assert!(String::from_utf8_lossy(&busy.stderr).contains("закройте"));
        assert!(!dir.path().join("mywork.db").exists());
    }
}

#[test]
fn pg_restore_never_creates_a_lock_inside_the_copy() {
    let dir = tempfile::tempdir().unwrap();
    let attachments = dir.path().join("attachments");
    std::fs::create_dir(&attachments).unwrap();
    let data = attachments.join("new");
    let result = Command::new(env!("CARGO_BIN_EXE_mw-server"))
        .env("MW_DATA_DIR", &data)
        .env("MW_DATABASE_URL", "postgres://guest@127.0.0.1:1/empty")
        .arg("pg-restore")
        .arg(dir.path())
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(!data.exists(), "внутри копии создана папка");
    assert!(String::from_utf8_lossy(&result.stderr).contains("отдельную папку"));
}
