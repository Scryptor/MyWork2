#![allow(clippy::unwrap_used)]

use mw_db::testing::all_backends;
use mw_server::{Config, Server};
use std::path::Path;

fn config(root: &Path) -> Config {
    Config {
        listen: "127.0.0.1:0".parse().unwrap(),
        data_dir: root.to_owned(),
        timezone: Some("UTC".into()),
        database_url: None,
        ui_dir: None,
        render_worker: None,
    }
}

fn report(root: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(root.join("mywork-health.json")).unwrap()).unwrap()
}

#[tokio::test]
async fn missing_database_is_not_recreated() {
    for (label, _) in all_backends().await {
        if label == "sqlite" {
            let root = tempfile::tempdir().unwrap();
            let cfg = config(root.path());
            Server::start(&cfg)
                .await
                .unwrap()
                .serve(async {})
                .await
                .unwrap();
            std::fs::rename(root.path().join("mywork.db"), root.path().join("saved.db")).unwrap();
            assert!(Server::start(&cfg).await.is_err());
            assert!(!root.path().join("mywork.db").exists());
            assert_eq!(report(root.path())["state"], "Unavailable");
        }
    }
}

#[tokio::test]
async fn unclean_start_checks_before_writes() {
    for (label, db) in all_backends().await {
        let root = tempfile::tempdir().unwrap();
        let cfg = config(root.path());
        let first = Server::start_with_db(&cfg, db.clone()).await.unwrap();
        assert_eq!(report(root.path())["clean"], false, "{label}");
        drop(first);
        let second = Server::start_with_db(&cfg, db).await.unwrap();
        let checked = report(root.path());
        assert_eq!(checked["reason"], "unclean", "{label}");
        assert_eq!(checked["state"], "Ready", "{label}");
        second.serve(async {}).await.unwrap();
        assert_eq!(report(root.path())["clean"], true, "{label}");
    }
}
