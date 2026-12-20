#![allow(clippy::unwrap_used)]

use super::*;
use mw_db::testing::all_backends;

#[tokio::test]
async fn pg_tools_refuse_sqlite_and_initialized_destinations() {
    for (name, db) in all_backends().await {
        let error = check_database(&db, true).await.unwrap_err();
        let expected = if name == "sqlite" {
            "PostgreSQL"
        } else {
            "пустую базу"
        };
        assert!(error.to_string().contains(expected), "{name}: {error}");
        if name == "postgres" {
            check_database(&db, false).await.unwrap();
        }
    }
}

#[test]
fn pg_restore_refuses_unsafe_or_damaged_input_before_connecting() {
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("copy");
    let data = dir.path().join("data");
    fs::create_dir_all(copy.join("attachments")).unwrap();
    fs::create_dir(&data).unwrap();
    fs::write(copy.join("mywork.dump"), b"broken").unwrap();
    fs::write(copy.join("mywork-postgres.json"), b"{}").unwrap();
    assert!(verify_copy(&copy).is_err());
    fs::write(data.join("mywork.db"), b"original").unwrap();
    assert!(check_destination(&data).is_err());
    fs::remove_file(data.join("mywork.db")).unwrap();
    fs::create_dir(data.join("attachments")).unwrap();
    assert!(check_destination(&data).is_err());
    fs::remove_dir(data.join("attachments")).unwrap();
    fs::write(data.join("mywork.lock"), b"").unwrap();
    check_destination(&data).unwrap();
}

#[test]
fn password_is_not_part_of_the_command_line() {
    let source = "postgresql://work:p%40ss%2Btest@db:5432/work?sslmode=require";
    let cmd = tool("pg_dump", source).unwrap();
    let args = cmd
        .get_args()
        .map(|arg| arg.to_string_lossy())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(args.contains("postgresql://work@db:5432/work?sslmode=require"));
    assert!(!args.contains("p%40ss"));
    assert!(!args.contains("p@ss"));
    assert!(
        cmd.get_envs()
            .any(|(key, value)| key == "PGPASSWORD" && value.unwrap() == "p@ss+test")
    );
    for var in ["MW_DATABASE_URL", "PGHOSTADDR", "PGSERVICE"] {
        assert!(
            cmd.get_envs()
                .any(|(key, value)| key == var && value.is_none())
        );
    }
    for bad in [
        "sqlite::memory:",
        "postgres://u@h/db?password=hidden",
        "postgres://u@h/db?dbname=other",
        "postgres://u@h/",
    ] {
        assert!(tool("pg_dump", bad).is_err());
    }
}

#[test]
fn changed_attachment_and_dump_are_both_detected() {
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path();
    let attachment = copy.join("attachments/example");
    fs::create_dir(copy.join("attachments")).unwrap();
    fs::write(&attachment, b"photo").unwrap();
    fs::write(copy.join(DUMP), b"dump").unwrap();
    let original = checksums(copy).unwrap();
    fs::write(copy.join(MANIFEST), serde_json::to_vec(&original).unwrap()).unwrap();
    verify_copy(copy).unwrap();
    fs::write(&attachment, b"other").unwrap();
    assert!(verify_copy(copy).is_err());
    fs::write(&attachment, b"photo").unwrap();
    fs::write(copy.join(DUMP), b"lost").unwrap();
    assert!(verify_copy(copy).is_err());
}

#[cfg(unix)]
#[test]
fn staging_data_stays_private() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let stage = crate::backups::private_tempdir(dir.path(), ".pg-stage-").unwrap();
    let mode = fs::metadata(stage.path()).unwrap().permissions().mode();
    assert_eq!(mode & 0o077, 0);
}

#[test]
fn old_checksums_still_cover_explorer_files() {
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path();
    let attachment = copy.join("attachments/workfiles/4/5/Thumbs.db");
    fs::create_dir_all(attachment.parent().unwrap()).unwrap();
    fs::write(&attachment, b"saved").unwrap();
    fs::write(copy.join(DUMP), b"dump").unwrap();
    let original = Checksums::read_scope(
        &copy.join(DUMP),
        &copy.join("attachments"),
        Scope::ALL.exact(),
    )
    .unwrap();
    fs::write(copy.join(MANIFEST), serde_json::to_vec(&original).unwrap()).unwrap();
    verify_copy(copy).unwrap();
    fs::write(&attachment, b"other").unwrap();
    assert!(verify_copy(copy).is_err());
}
