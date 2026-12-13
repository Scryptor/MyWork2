#![allow(clippy::unwrap_used)]

use mw_db::health::{DatabaseProbe, check_sqlite, probe};
use mw_db::testing::{all_backends, all_backends_up_to};

#[tokio::test]
async fn network_loss_is_not_corruption() {
    for (label, db) in all_backends().await {
        assert_eq!(probe(&db).await.unwrap(), DatabaseProbe::Ready, "{label}");
        let closed = db.clone();
        db.close().await.unwrap();
        assert!(probe(&closed).await.is_err(), "{label}");
    }
}

#[tokio::test]
async fn known_upgrade_is_not_corruption() {
    for (label, db) in all_backends_up_to(1).await {
        assert_eq!(probe(&db).await.unwrap(), DatabaseProbe::Upgrade, "{label}");
        mw_db::migrate(&db).await.unwrap();
        assert_eq!(probe(&db).await.unwrap(), DatabaseProbe::Ready, "{label}");
    }
}

#[tokio::test]
async fn damaged_sqlite_copy_is_never_rewritten() {
    for (label, _) in all_backends().await {
        if label == "sqlite" {
            let tmp = tempfile::tempdir().unwrap();
            let path = tmp.path().join("mywork.db");
            assert!(check_sqlite(&path).await.is_err());
            assert!(!path.exists());
            let file = mw_db::connect(&mw_db::sqlite_url(&path)).await.unwrap();
            mw_db::migrate(&file).await.unwrap();
            file.close().await.unwrap();
            assert!(path.exists());
            assert!(mw_db::backup::inspect_copy(&path).await.unwrap().intact);
            check_sqlite(&path).await.unwrap();
            let mut damaged = std::fs::read(&path).unwrap();
            damaged[..16].fill(0xff);
            std::fs::write(&path, &damaged).unwrap();
            assert!(check_sqlite(&path).await.is_err());
            assert_eq!(std::fs::read(path).unwrap(), damaged);
        }
    }
}
