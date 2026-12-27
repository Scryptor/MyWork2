#![allow(clippy::unwrap_used)]
use clap::Parser;
use mw_server::{Cli, run};

#[tokio::test]
async fn requires_postgres_and_refuses_a_missing_source_before_connecting() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("нет");
    for (cmd, value) in [
        ("transfer-from-sqlite", "sqlite::memory:"),
        ("export-sqlite", "sqlite::memory:"),
        ("transfer-from-sqlite", "postgres://127.0.0.1:1/db"),
    ] {
        let cli = Cli::try_parse_from([
            "mw-server",
            "--database-url",
            value,
            "--data-dir",
            dir.path().to_str().unwrap(),
            cmd,
            source.to_str().unwrap(),
        ])
        .unwrap();
        let err = run(cli).await.unwrap_err().to_string();
        assert!(
            err.contains(if value.starts_with("sqlite:") {
                "PostgreSQL"
            } else {
                "mywork.db"
            }),
            "{err}"
        );
        assert!(!source.exists());
    }
}

#[tokio::test]
async fn refuses_overlapping_or_occupied_target_folders() {
    use mw_core::{Actor, Core, SystemClock};

    for (_, db) in mw_db::testing::all_backends().await {
        let root = tempfile::tempdir().unwrap();
        let package = root.path().join("copy");
        let source = Core::open(db, std::sync::Arc::new(SystemClock), "UTC")
            .await
            .unwrap()
            .with_attachments_dir(root.path().to_owned());
        source
            .export_workshop(&Actor::unrestricted("Тест"), &package)
            .await
            .unwrap();
        let command = |dir: &std::path::Path| {
            Cli::try_parse_from([
                "mw-server",
                "--database-url",
                "postgres://127.0.0.1:1/db",
                "--data-dir",
                dir.to_str().unwrap(),
                "transfer-from-sqlite",
                package.to_str().unwrap(),
            ])
            .unwrap()
        };
        let child = package.join("new/server");
        for dir in [child.as_path(), package.as_path(), root.path()] {
            let err = run(command(dir)).await.unwrap_err().to_string();
            assert!(err.contains("отдельную папку"), "{err}");
            assert!(!dir.join(mw_server::lock::LOCK_FILE).exists());
            assert!(!package.join("new").exists());
        }
        let occupied = root.path().join("occupied");
        std::fs::create_dir(&occupied).unwrap();
        let existing = occupied.join("restore.json");
        std::fs::write(&existing, "{}").unwrap();
        let err = run(command(&occupied)).await.unwrap_err().to_string();
        assert!(err.contains("пустую папку"), "{err}");
        assert_eq!(std::fs::read_to_string(existing).unwrap(), "{}");
    }
}

#[tokio::test]
async fn commands_move_more_than_a_page_and_the_files_to_an_isolated_workshop() {
    use mw_db::entity::order;
    use mw_legacy::fixture::{FixtureOptions, FixtureVersion, write_fixture};
    use sea_orm::{ConnectionTrait, DbBackend, EntityTrait, PaginatorTrait, Statement};

    for (backend, target) in mw_db::testing::all_backends_up_to(0).await {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("local");
        let fixture = root.path().join("old");
        let package = root.path().join("copy");
        std::fs::create_dir(&fixture).unwrap();
        write_fixture(
            &fixture,
            &FixtureOptions {
                version: FixtureVersion::V32,
                extra_orders: 155,
            },
        )
        .await
        .unwrap();
        let command = |dir: &std::path::Path, name: &str, path: &std::path::Path| {
            let mut cli = Cli::try_parse_from([
                "mw-server",
                "--data-dir",
                dir.to_str().unwrap(),
                name,
                path.to_str().unwrap(),
            ])
            .unwrap();
            cli.database_url = None;
            cli
        };
        run(command(&data, "import-legacy", &fixture))
            .await
            .unwrap();
        // Индекс версии 9 в передаваемой SQLite ещё не ограничивал длину ключа склада.
        let local = mw_db::connect(&mw_db::sqlite_url(&data.join("mywork.db")))
            .await
            .unwrap();
        local
            .execute_unprepared("UPDATE settings SET value='9' WHERE key='search_index_version'")
            .await
            .unwrap();
        local
            .execute_unprepared("UPDATE stock_items SET name_key=lower(hex(randomblob(6000)))")
            .await
            .unwrap();
        local.close().await.unwrap();
        run(command(&data, "export-sqlite", &package))
            .await
            .unwrap();
        mw_core::Core::verify_transfer_package(&package)
            .await
            .unwrap();
        let check = if backend == "postgres" {
            // Адрес изолированной тестовой схемы. Команда подключается своим пулом.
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
            let dir = root.path().join("server");
            let mut load = command(&dir, "transfer-from-sqlite", &package);
            load.database_url = Some(url.to_string());
            let file = package.join("mywork.db");
            let original = file.metadata().unwrap().permissions();
            let mut readonly = original.clone();
            readonly.set_readonly(true);
            std::fs::set_permissions(&file, readonly).unwrap();
            let result = run(load).await;
            assert!(file.metadata().unwrap().permissions().readonly());
            std::fs::set_permissions(&file, original).unwrap();
            result.unwrap();
            mw_core::Core::verify_transfer_package(&package)
                .await
                .unwrap();
            assert_eq!(order::Entity::find().count(&target).await.unwrap(), 166);
            let version = mw_db::entity::setting::Entity::find_by_id("search_index_version")
                .one(&target)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(version.value, mw_core::SEARCH_INDEX_VERSION.to_string());
            let back = root.path().join("back");
            let mut export = command(&dir, "export-sqlite", &back);
            export.database_url = Some(url.to_string());
            run(export).await.unwrap();
            mw_core::Core::verify_transfer_package(&back).await.unwrap();
            back
        } else {
            package
        };
        let db = mw_db::connect(&mw_db::sqlite_url(&check.join("mywork.db")))
            .await
            .unwrap();
        assert_eq!(order::Entity::find().count(&db).await.unwrap(), 166);
        assert!(check.join("attachments/orders").is_dir());
        db.close().await.unwrap();
    }
}

#[test]
fn transfer_accepts_json_report_without_changing_normal_export() {
    for command in ["transfer-from-sqlite", "export-sqlite"] {
        Cli::try_parse_from(["mw-server", command, "copy", "--json"]).unwrap();
        Cli::try_parse_from(["mw-server", command, "copy"]).unwrap();
    }
}
