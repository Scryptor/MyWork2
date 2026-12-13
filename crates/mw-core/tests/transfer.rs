//! Перенос мастерской между СУБД и обратная выгрузка.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;

use common::*;
use mw_core::{Core, CoreError, ImportMode, ImportedLegacyRow, LegacyTarget};
use mw_db::entity::{client_phone, legacy_row, order, order_part, order_payment, session};
use mw_db::ids::{IdTable, next_id};
use mw_domain::permission::Permission;
use sea_orm::{EntityTrait, PaginatorTrait};
use std::fs;

#[tokio::test]
async fn handoffs_survive_transfer() -> Result<(), CoreError> {
    use mw_db::entity::{audit_log, order_handoff};
    use sea_orm::QueryOrder;

    for t in cores().await {
        let root = tempfile::tempdir().unwrap();
        let copy = root.path().join("копия");
        let data = root.path().join("мастерская");
        fs::create_dir(&data).unwrap();
        let core = t.core.with_attachments_dir(data);
        let who = admin();
        let order = core.create_order(&who, sample_new_order()).await?;
        core.update_settings(
            &who,
            mw_core::SettingsPatch {
                issue_required: Some(vec![]),
                ..Default::default()
            },
        )
        .await?;
        let issued = core.issue_order(&who, order.id, order.version).await?;
        core.undo_issue(
            &who,
            order.id,
            issued.version,
            order.status_id,
            issued.version,
        )
        .await?;
        let handoffs = order_handoff::Entity::find().order_by_asc(order_handoff::Column::AuditId);
        let before = handoffs.clone().all(core.db()).await?;
        assert_eq!(before.len(), 2);
        let cancellation = before[1].cancelled_by_audit_id.unwrap();
        core.export_workshop(&who, &copy).await?;
        let db = mw_db::connect(&mw_db::sqlite_url(&copy.join("mywork.db"))).await?;
        assert_eq!(handoffs.all(&db).await?, before);
        for id in [before[0].audit_id, before[1].audit_id, cancellation] {
            let entry = audit_log::Entity::find_by_id(id);
            assert_eq!(entry.clone().one(&db).await?, entry.one(core.db()).await?);
        }
        db.close().await?;
    }
    Ok(())
}

#[tokio::test]
async fn export_preserves_records_files_and_gaps_but_does_not_copy_sessions() {
    for t in cores().await {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("мастерская");
        let copy = root.path().join("копия");
        let path = "attachments/orders/5/check.txt";
        let board = "attachments/workfiles/1/5/check.brd";
        fs::create_dir_all(data.join("attachments/workfiles/1/5")).unwrap();
        fs::write(data.join(board), b"board").unwrap();
        fs::create_dir_all(data.join("attachments/orders/5")).unwrap();
        fs::write(data.join(path), b"check").unwrap();
        let mut bundle = sample_bundle();
        bundle.legacy_rows.push(ImportedLegacyRow {
            source: "ClientFiles".into(),
            source_key: "ClientFiles/1/5/check.txt".into(),
            target: Some(LegacyTarget::Order(5)),
            raw: serde_json::json!({"stored_as":path, "size":5}),
        });
        let core = t.core.with_attachments_dir(data);
        core.import_bundle(&admin(), bundle, ImportMode::IntoEmpty)
            .await
            .unwrap();
        core.login("Ирина", "1234", "test").await.unwrap();
        assert_eq!(core.workshop_estimate(&admin()).await.unwrap(), 10);
        let report = core.export_workshop(&admin(), &copy).await.unwrap();
        assert_eq!((report.orders, report.clients, report.files), (3, 2, 2));
        assert_eq!(fs::read(copy.join(board)).unwrap(), b"board");
        assert_eq!(fs::read(copy.join(path)).unwrap(), b"check");
        let file = copy.join("mywork.db");
        assert!(mw_db::backup::inspect_copy(&file).await.unwrap().intact);
        let db = mw_db::connect(&mw_db::sqlite_url(&file)).await.unwrap();
        let restored = Core::open(db.clone(), t.clock.clone(), "UTC")
            .await
            .unwrap();
        assert_eq!(restored.settings().firm_name, "СЕРВИС");
        assert_eq!(next_id(&db, IdTable::Orders).await.unwrap(), 16);
        assert_eq!(next_id(&db, IdTable::Clients).await.unwrap(), 15);
        assert_eq!(next_id(&db, IdTable::StockItems).await.unwrap(), 8);
        assert_eq!(session::Entity::find().count(&db).await.unwrap(), 0);
        assert_eq!(session::Entity::find().count(core.db()).await.unwrap(), 1);
        assert_eq!(client_phone::Entity::find().count(&db).await.unwrap(), 2);
        assert_eq!(legacy_row::Entity::find().count(&db).await.unwrap(), 6);
        assert_eq!(order_part::Entity::find().count(&db).await.unwrap(), 2);
        assert_eq!(
            order_payment::Entity::find().count(&db).await.unwrap(),
            order_payment::Entity::find()
                .count(core.db())
                .await
                .unwrap()
        );
        assert_eq!(
            order::Entity::find_by_id(5).one(&db).await.unwrap(),
            order::Entity::find_by_id(5).one(core.db()).await.unwrap()
        );
        restored.login("Ирина", "1234", "test").await.unwrap();
        db.close().await.unwrap();
        assert!(core.export_workshop(&admin(), &copy).await.is_err());
        assert_eq!(fs::read(copy.join(path)).unwrap(), b"check");
    }
}

#[tokio::test]
async fn missing_attachment_or_missing_rights_never_publishes_a_copy() {
    for t in cores().await {
        let root = tempfile::tempdir().unwrap();
        let copy = root.path().join("копия");
        fs::create_dir(root.path().join("data")).unwrap();
        let core = t.core.with_attachments_dir(root.path().join("data"));
        let mut bundle = sample_bundle();
        bundle.legacy_rows.push(ImportedLegacyRow {
            source: "ClientFiles".into(),
            source_key: "ClientFiles/1/5/missing.txt".into(),
            target: Some(LegacyTarget::Order(5)),
            raw: serde_json::json!({"stored_as":"attachments/orders/5/missing.txt", "size":5}),
        });
        core.import_bundle(&admin(), bundle, ImportMode::IntoEmpty)
            .await
            .unwrap();
        for p in [Permission::SettingsManage, Permission::UsersManage] {
            assert!(matches!(
                core.export_workshop(&actor_with(&[p]), &copy).await,
                Err(CoreError::Forbidden(_))
            ));
        }
        let err = core.export_workshop(&admin(), &copy).await.unwrap_err();
        assert!(err.to_string().contains("вложен"), "{err}");
        assert!(!copy.exists());
    }
}

#[tokio::test]
async fn fresh_target_only_and_roundtrip_to_both_backends() {
    for (backend, target) in mw_db::testing::all_backends_up_to(0).await {
        let t = cores().await.remove(0);
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let server = root.path().join("server");
        fs::create_dir_all(data.join("attachments/orders")).unwrap();
        fs::write(data.join("attachments/orders/old.txt"), "текст").unwrap();
        let core = t.core.with_attachments_dir(data);
        core.import_bundle(&admin(), sample_bundle(), ImportMode::IntoEmpty)
            .await
            .unwrap();
        let client_file = core
            .add_client_attachment(&admin(), 9, "прошивка.bin", vec![0, 0xFE])
            .await
            .unwrap();
        // Различающиеся регистром ключи должны переноситься даже при разной локали СУБД.
        let request = |key: &str| mw_core::NewOrderPart {
            stock_item_id: 1,
            service_point_id: Some(0),
            quantity: 1,
            request_key: key.to_owned(),
        };
        for key in ["B", "a"] {
            let added = core
                .add_order_part(&admin(), 10, request(key))
                .await
                .unwrap();
            core.return_order_part(&admin(), 10, added.parts[0].id)
                .await
                .unwrap();
        }
        let payment = |key: &str| mw_core::NewOrderPayment {
            day: core.now().date(),
            amount: mw_domain::money::Money::from_rubles(10),
            payment_time: None,
            payment_method: None,
            received_by: String::new(),
            request_key: key.to_owned(),
        };
        let removed = core
            .add_order_payment(&admin(), 10, payment("removed"))
            .await
            .unwrap();
        let payment_id = removed.payments.last().unwrap().id;
        core.remove_order_payment(&admin(), 10, payment_id)
            .await
            .unwrap();
        let recorded = core
            .add_order_payment(&admin(), 10, payment("recorded"))
            .await
            .unwrap();
        fs::create_dir_all(&server).unwrap();
        let package = root.path().join("package");
        let source_report = core.export_workshop(&admin(), &package).await.unwrap();
        let verified = Core::verify_transfer_package(&package).await.unwrap();
        let db_path = package.join("mywork.db");
        verified.verify_database(&db_path).await.unwrap();
        let db = mw_db::connect(&mw_db::sqlite_url(&db_path)).await.unwrap();
        let core = Core::open(db.clone(), t.clock.clone(), "UTC")
            .await
            .unwrap()
            .with_attachments_dir(package);

        let bad = root.path().join("damaged");
        fs::create_dir(&bad).unwrap();
        let file = root.path().join("package/attachments/orders/old.txt");
        fs::write(&file, "отказ").unwrap();
        assert!(
            core.transfer_verified_workshop(&admin(), &target, &bad, verified.clone())
                .await
                .is_err()
        );
        assert!(!bad.join("attachments").exists());
        fs::write(&file, "текст").unwrap();
        let result = core
            .transfer_verified_workshop(&admin(), &target, &server, verified.clone())
            .await
            .unwrap();
        assert_eq!(source_report, result, "{backend}");
        assert_eq!(
            (result.orders, result.clients, result.files),
            (3, 2, 2),
            "{backend}"
        );
        assert_eq!(next_id(&target, IdTable::Orders).await.unwrap(), 16);
        let other = root.path().join("other");
        fs::create_dir(&other).unwrap();
        assert!(
            core.transfer_verified_workshop(&admin(), &target, &other, verified)
                .await
                .is_err()
        );
        assert!(!other.join("attachments").exists());
        let again = Core::open(target.clone(), t.clock.clone(), "UTC")
            .await
            .unwrap()
            .with_attachments_dir(server);
        assert_eq!(
            again.list_client_attachments(&admin(), 9).await.unwrap(),
            vec![client_file.clone()]
        );
        let original = again
            .attachment_file(&admin(), client_file.id, mw_core::AttachmentVariant::Full)
            .await
            .unwrap();
        assert_eq!(fs::read(original.path).unwrap(), [0, 0xFE]);
        let dst = root.path().join("обратно");
        let back = again.export_workshop(&admin(), &dst).await.unwrap();
        assert_eq!(back, result);
        let copy = mw_db::connect(&mw_db::sqlite_url(&dst.join("mywork.db")))
            .await
            .unwrap();
        let restored = Core::open(copy.clone(), t.clock, "UTC").await.unwrap();
        assert_eq!(
            restored
                .add_order_payment(&admin(), 10, payment("recorded"))
                .await
                .unwrap(),
            recorded
        );
        assert_validation(
            restored
                .add_order_payment(&admin(), 10, payment("removed"))
                .await,
            &[("request_key", "duplicate")],
        );
        for key in ["B", "a"] {
            let replay = restored
                .add_order_part(&admin(), 10, request(key))
                .await
                .unwrap();
            assert!(
                replay.parts.is_empty(),
                "{backend}: повтор списания после переноса"
            );
        }
        assert_eq!(
            restored.get_stock_item(&admin(), 1).await.unwrap().quantity,
            3
        );
        copy.close().await.unwrap();
        assert_eq!(
            fs::read_to_string(dst.join("attachments/orders/old.txt")).unwrap(),
            "текст"
        );
        db.close().await.unwrap();
        target.close().await.unwrap();
    }
}

#[tokio::test]
async fn package_detects_damage_before_transfer() {
    for t in cores().await {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let copy = root.path().join("copy");
        fs::create_dir_all(data.join("attachments")).unwrap();
        fs::write(data.join("attachments/x"), "abc").unwrap();
        let core = t.core.with_attachments_dir(data);
        core.export_workshop(&admin(), &copy).await.unwrap();
        let verified = Core::verify_transfer_package(&copy).await.unwrap();
        let damaged = root.path().join("damaged.db");
        fs::write(&damaged, "changed").unwrap();
        assert!(verified.verify_database(&damaged).await.is_err());
        fs::write(copy.join("attachments/x"), "xyz").unwrap();
        assert!(Core::verify_transfer_package(&copy).await.is_err());
    }
}

#[tokio::test]
async fn copies_only_saved_order_files_left_behind_in_drafts() {
    for t in cores().await {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let copy = root.path().join("copy");
        let path = "attachments/drafts/k/a.jpg";
        let unsaved = "attachments/drafts/k/unsaved.jpg";
        fs::create_dir_all(data.join("attachments/drafts/k")).unwrap();
        fs::write(data.join(path), b"saved").unwrap();
        fs::write(data.join(unsaved), b"private").unwrap();
        let mut bundle = sample_bundle();
        bundle.legacy_rows.push(ImportedLegacyRow {
            source: "ClientFiles".into(),
            source_key: "ClientFiles/1/5/a.jpg".into(),
            target: Some(LegacyTarget::Order(5)),
            raw: serde_json::json!({"stored_as":path, "size":5}),
        });
        let core = t.core.with_attachments_dir(data);
        core.import_bundle(&admin(), bundle, ImportMode::IntoEmpty)
            .await
            .unwrap();
        let report = core.export_workshop(&admin(), &copy).await.unwrap();
        assert_eq!((report.files, report.bytes), (1, 5));
        assert_eq!(fs::read(copy.join(path)).unwrap(), b"saved");
        assert!(!copy.join(unsaved).exists());
        Core::verify_transfer_package(&copy).await.unwrap();
        fs::write(copy.join(path), b"other").unwrap();
        assert!(Core::verify_transfer_package(&copy).await.is_err());
    }
}
