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
async fn catalog_roundtrip() -> Result<(), CoreError> {
    use mw_db::entity::{stock_entry_request, stock_offer};
    use sea_orm::QueryOrder;

    for (t, (backend, target)) in cores()
        .await
        .into_iter()
        .zip(mw_db::testing::all_backends_up_to(0).await)
    {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("мастерская");
        let package = dir.path().join("копия");
        let server = dir.path().join("сервер");
        fs::create_dir(&data).unwrap();
        fs::create_dir(&server).unwrap();
        let source = t.core.with_attachments_dir(data);
        let author = make_master(&source, "Мария").await;
        source
            .update_settings(
                &admin(),
                serde_json::from_value(serde_json::json!({"phone_country":"BY"})).unwrap(),
            )
            .await?;
        let client = source
            .create_client(
                &admin(),
                mw_core::NewClient {
                    full_name: "Ольга".into(),
                    phones: serde_json::from_value(serde_json::json!([
                        {"phone":"375290000000","country":"BY","note":""},
                        {"phone":"0000123456","country":"none","note":""}
                    ]))
                    .unwrap(),
                    ..Default::default()
                },
            )
            .await?;
        let item = catalog::item(&source).await?;
        let first = catalog::offer(&source, "Вега", Some(item), false).await?;
        let second = catalog::offer(&source, "Маяк", Some(item), true).await?;
        let removed = catalog::offer(&source, "", None, false).await?;
        stock_offer::Entity::delete_by_id(removed.id)
            .exec(source.db())
            .await?;
        let request = catalog::request(&source, Some(author), item).await?;

        source.export_workshop(&admin(), &package).await?;
        let verified = Core::verify_transfer_package(&package).await?;
        let db = mw_db::connect(&mw_db::sqlite_url(&package.join("mywork.db"))).await?;
        let copy = Core::open(db.clone(), t.clock.clone(), "UTC")
            .await?
            .with_attachments_dir(package);
        copy.transfer_verified_workshop(&admin(), &target, &server, verified)
            .await?;
        let restored = Core::open(target.clone(), t.clock, "UTC").await?;
        assert_eq!(
            serde_json::to_value(restored.settings()).unwrap()["phone_country"],
            "BY"
        );
        assert_eq!(
            restored.get_client(&admin(), client.id).await?.phones,
            client.phones
        );
        let offers = stock_offer::Entity::find().order_by_asc(stock_offer::Column::Id);
        assert_eq!(offers.all(&target).await?, [first, second], "{backend}");
        assert_eq!(
            stock_entry_request::Entity::find().all(&target).await?,
            [request],
            "{backend}"
        );
        let next = catalog::offer(&restored, "", None, false).await?;
        assert_eq!(next.id, removed.id + 1, "{backend}");
        db.close().await?;
        target.close().await?;
    }
    Ok(())
}

#[tokio::test]
async fn handoffs_survive_transfer() -> Result<(), CoreError> {
    use mw_db::entity::{audit_log, order_event_time, order_handoff};
    use sea_orm::QueryOrder;

    for t in cores().await {
        let root = tempfile::tempdir().unwrap();
        let copy = root.path().join("копия");
        let data = root.path().join("мастерская");
        fs::create_dir(&data).unwrap();
        let core = t.core.with_attachments_dir(data);
        let who = admin();
        let order = core
            .create_order(
                &who,
                mw_core::NewOrder {
                    serial: "Тест-781".into(),
                    serial_kind: Some(mw_core::SerialKind::Sn),
                    ..sample_new_order()
                },
            )
            .await?;
        let reference = order.device.as_ref().unwrap();
        let order = core
            .change_device(
                &who,
                order.id,
                order.version,
                mw_core::DeviceChange {
                    device_id: reference.device_id.clone(),
                    device_version: reference.device_version,
                    action: mw_core::DeviceAction::Note {
                        text: "Старая плата".into(),
                    },
                },
            )
            .await?;
        core.update_settings(
            &who,
            mw_core::SettingsPatch {
                issue_required: Some(vec![]),
                ..Default::default()
            },
        )
        .await?;
        let order = core
            .change_status(
                &who,
                order.id,
                order.version,
                status_id_by_name(&core, "Готов").await,
            )
            .await?;
        let hidden_id = core
            .order_history(&who, order.id, Default::default())
            .await?
            .items[0]
            .id;
        let issued = core.issue_order(&who, order.id, order.version).await?;
        let back = core
            .undo_issue(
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
        t.clock.advance(chrono::Duration::minutes(10));
        let changed = core
            .update_order(
                &who,
                order.id,
                back.version,
                mw_core::OrderPatch {
                    status_date: Some(mw_core::StatusDatePatch {
                        audit_id: cancellation,
                        at: core.now(),
                    }),
                    ..Default::default()
                },
            )
            .await?;
        core.update_order(
            &who,
            order.id,
            changed.version,
            mw_core::OrderPatch {
                status_visibility: Some(mw_core::StatusVisibilityPatch {
                    audit_id: hidden_id,
                    hidden: true,
                }),
                ..Default::default()
            },
        )
        .await?;
        core.export_workshop(&who, &copy).await?;
        let db = mw_db::connect(&mw_db::sqlite_url(&copy.join("mywork.db"))).await?;
        let restored = Core::open(db.clone(), t.clock.clone(), "UTC").await?;
        let copied = restored.get_order(&who, order.id).await?;
        assert_eq!(copied.hidden_status_ids, [hidden_id]);
        assert_eq!(copied.serial_kind, Some(mw_core::SerialKind::Sn));
        let device = mw_db::entity::device::Entity::find_by_id(order.device.unwrap().device_id);
        assert_eq!(device.one(&db).await?.unwrap().note, "Старая плата");
        assert_eq!(
            mw_db::entity::device_serial::Entity::find()
                .one(&db)
                .await?
                .unwrap()
                .serial,
            "Тест-781"
        );
        assert_eq!(
            mw_db::entity::order_device::Entity::find().one(&db).await?,
            mw_db::entity::order_device::Entity::find()
                .one(core.db())
                .await?
        );
        let times =
            order_event_time::Entity::find().order_by_asc(order_event_time::Column::AuditId);
        let stored = times.all(&db).await?;
        assert_eq!(stored.len(), 2);
        assert!(stored[0].linked_issue);
        assert_eq!(stored[0].audit_id, before[1].audit_id);
        assert_eq!(stored[1].audit_id, cancellation);
        assert_eq!(stored[1].at, changed.status_dates[1].at);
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
        use sea_orm::ConnectionTrait;
        // Выданные номера удалённых последних строк не должны использоваться повторно.
        core.db().execute_unprepared(
            "INSERT INTO clients(created_at, updated_at) VALUES ('2026-01-17 01:02:03','2026-01-17 01:02:03');
             INSERT INTO orders(client_id,status_id,received_at,created_at,updated_at)
                 SELECT 15,status_id,received_at,created_at,updated_at FROM orders WHERE id=5;
             INSERT INTO stock_items(created_at, updated_at) VALUES ('2026-01-17 01:02:03','2026-01-17 01:02:03');
             DELETE FROM orders WHERE id=16;
             DELETE FROM clients WHERE id=15;
             DELETE FROM stock_items WHERE id=8;"
        ).await.unwrap();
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
        for (table, next) in [
            (IdTable::Orders, 17),
            (IdTable::Clients, 16),
            (IdTable::StockItems, 9),
        ] {
            let expected = next_id(core.db(), table).await.unwrap();
            assert_eq!(expected, next);
            assert_eq!(next_id(&db, table).await.unwrap(), expected);
        }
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
        let stock = core
            .create_stock_item(
                &admin(),
                mw_core::NewStockItem {
                    name: "Шлейф".into(),
                    compatibility: vec![mw_core::StockCompatibleDevice {
                        brand: "Honor".into(),
                        model: "X9".into(),
                    }],
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let verified_order = settlements::verify_history(&core).await.unwrap();
        settlements::pay_after_verification(&core).await.unwrap();
        let decision_id = verified_order.settlement.unwrap().decision_id.unwrap();
        let decision = mw_db::entity::audit_log::Entity::find_by_id(decision_id);
        let audit = decision.clone().one(core.db()).await.unwrap().unwrap();
        let debts = core.debt_report(&admin()).await.unwrap();
        assert_eq!(debts.total, mw_domain::money::Money::from_rubles(500));
        let receipts = core
            .receipts_report(&admin(), None, None, None)
            .await
            .unwrap();
        assert_eq!(
            receipts.totals.total,
            mw_domain::money::Money::from_rubles(800)
        );
        let revenue = core
            .order_report(&admin(), &Default::default())
            .await
            .unwrap()
            .totals;
        assert_eq!(revenue.revenue, mw_domain::money::Money::from_rubles(1500));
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
            payment_point_id: None,
            expected_version: None,
            expected_paid: None,
            expected_decision: None,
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
        let start = mw_core::CashCommand {
            request_key: "shift-before-copy".to_owned(),
            operation: mw_core::CashOperation::OpenShift {
                point_id: 0,
                counted: mw_domain::money::Money::from_rubles(500),
                note: "Смена до переноса".into(),
            },
        };
        let shift_id = core.post_cash(&admin(), start.clone()).await.unwrap();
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
        let item = again.get_stock_item(&admin(), stock.id).await.unwrap();
        assert_eq!(item.compatibility, stock.compatibility);
        assert_eq!(item.compatibility.len(), 1);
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
        for current in [&again, &restored] {
            let cash = mw_db::entity::cash_entry::Entity::find();
            let mut source = cash.clone().all(core.db()).await.unwrap();
            let mut copied = cash.all(current.db()).await.unwrap();
            source.sort_by_key(|e| e.id);
            copied.sort_by_key(|e| e.id);
            assert!(!source.is_empty());
            assert_eq!(copied, source);
            assert_eq!(
                current.post_cash(&admin(), start.clone()).await.unwrap(),
                shift_id
            );
            let shift = current
                .cash_book(
                    &admin(),
                    &mw_core::CashFilter {
                        point_id: Some(0),
                        ..Default::default()
                    },
                )
                .await
                .unwrap()
                .shift
                .unwrap();
            assert_eq!(shift.entry_id, shift_id);
            assert_eq!(shift.expected, mw_domain::money::Money::from_rubles(500));
            assert_eq!(
                decision.clone().one(current.db()).await.unwrap().as_ref(),
                Some(&audit)
            );
            assert_eq!(
                current.get_order(&admin(), 5).await.unwrap(),
                core.get_order(&admin(), 5).await.unwrap()
            );
            assert_eq!(current.debt_report(&admin()).await.unwrap(), debts);
            assert_eq!(
                current
                    .order_report(&admin(), &Default::default())
                    .await
                    .unwrap()
                    .totals,
                revenue
            );
            assert_eq!(
                current
                    .receipts_report(&admin(), None, None, None)
                    .await
                    .unwrap(),
                core.receipts_report(&admin(), None, None, None)
                    .await
                    .unwrap()
            );
        }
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

#[tokio::test]
async fn payment_between_upgrades_preserves_review_option() -> Result<(), CoreError> {
    use mw_core::{
        IssueDecision, IssueRequest, IssueSettlement, SettlementAction, SettlementRequest,
    };
    use mw_domain::{money::Money, settlement::SettlementKind, status::StatusKind};
    use sea_orm::ConnectionTrait;
    let rub = Money::from_rubles;
    for (backend, db) in mw_db::testing::all_backends_up_to(40).await {
        // Первая версия сняла отметку при доплате 300 ₽. Заказ № 2 с теми же условиями создан локально.
        db.execute_unprepared(
            "INSERT INTO clients (id, created_at, updated_at) VALUES (1, '2025-01-02 10:00:00', '2025-01-02 10:00:00');
             INSERT INTO legacy_imports (id, imported_at, source_path, mode, report)
                VALUES (1, '2025-01-02 10:00:00', '', 'into_empty', '{}');
             INSERT INTO orders (id, client_id, status_id, final_price, received_at, issued_at, created_at, updated_at, version)
             SELECT n, 1, (SELECT id FROM statuses WHERE kind='issued' LIMIT 1), 100000,
                    '2024-12-01 10:00:00', '2024-12-02 10:00:00', '2024-12-01 10:00:00', '2024-12-03 10:00:00', 7
             FROM (SELECT 1 AS n UNION ALL SELECT 2) AS numbers;
             INSERT INTO legacy_rows (import_id, source, source_key, target_table, target_id, raw)
                VALUES (1,'Catalog','1','orders',1,'{}');
             INSERT INTO order_payments (order_id, day, amount, stage, added_at, legacy)
               SELECT id, '2025-01-15', 30000, 'after_issue', '2025-01-15 10:00:00', FALSE FROM orders;"
        ).await?;
        mw_db::migrate(&db).await?;
        let clock = std::sync::Arc::new(mw_core::FixedClock::new(
            "2026-03-10T12:30:00Z".parse().unwrap(),
        ));
        let core = Core::open(db, clock, "UTC").await?;
        let a = admin();
        let debts = core.debt_report(&a).await?;
        assert_eq!(debts.total, rub(1400), "{backend}");
        assert_eq!(debts.clients[0].orders[0].remaining, rub(700));
        let request = SettlementRequest {
            kind: SettlementAction::VerifyHistory,
            amount: Some(rub(400)),
            reason: "Сверено по записи в журнале".into(),
            expected_paid: rub(300),
            expected_decision: None,
        };
        let prior = core.get_order(&a, 1).await?.settlement.unwrap();
        assert_eq!(prior.kind, SettlementKind::Previous);
        assert!(prior.can_verify);
        let cashier = actor_with(&[Permission::Cash]);
        assert!(matches!(
            core.resolve_order_settlement(&cashier, 1, 7, request.clone())
                .await,
            Err(CoreError::Forbidden(Permission::OrdersEdit))
        ));
        assert!(matches!(
            core.resolve_order_settlement(&a, 2, 7, request.clone())
                .await,
            Err(CoreError::Validation(_))
        ));
        let verified = core
            .resolve_order_settlement(&a, 1, 7, request.clone())
            .await?;
        assert_eq!(core.debt_report(&a).await?.total, rub(1100));
        core.update_settings(
            &a,
            mw_core::SettingsPatch {
                issue_required: Some(vec![]),
                ..Default::default()
            },
        )
        .await?;
        let open = status_id_by_kind(&core, StatusKind::Open).await;
        let reopened = core.change_status(&a, 1, verified.version, open).await?;
        let issued = core
            .issue_order_with(
                &a,
                1,
                reopened.version,
                IssueRequest {
                    expected_paid: Some(rub(300)),
                    settlement: Some(IssueSettlement {
                        kind: IssueDecision::Collectible,
                        reason: None,
                    }),
                    ..Default::default()
                },
            )
            .await?;
        let decision = issued.settlement.unwrap();
        assert!(!decision.can_verify);
        assert_eq!(core.debt_report(&a).await?.total, rub(1400));
        assert!(matches!(
            core.resolve_order_settlement(
                &a,
                1,
                issued.version,
                SettlementRequest {
                    expected_decision: decision.decision_id,
                    ..request
                }
            )
            .await,
            Err(CoreError::Validation(_))
        ));
    }
    Ok(())
}

#[tokio::test]
async fn old_serial_numbers_transfer_across_database_collations() -> Result<(), CoreError> {
    for t in cores().await {
        let root = tempfile::tempdir().unwrap();
        let copy = root.path().join("копия");
        let data = root.path().join("мастерская");
        fs::create_dir(&data).unwrap();
        let c = t.core.with_attachments_dir(data);
        let a = &admin();
        let mut o = c
            .create_order(
                a,
                mw_core::NewOrder {
                    serial: "Ä1234".into(),
                    ..sample_new_order()
                },
            )
            .await?;
        for serial in ["Z1234", "A-XY1", "AB-12", "NEW01"] {
            o = c
                .update_order(
                    a,
                    o.id,
                    o.version,
                    mw_core::OrderPatch {
                        serial: Some(serial.into()),
                        ..Default::default()
                    },
                )
                .await?;
        }
        let history = c.device_history(a, o.id).await?;
        assert_eq!(history.device.previous_serials.len(), 4);
        c.export_workshop(a, &copy).await?;
        let db = mw_db::connect(&mw_db::sqlite_url(&copy.join("mywork.db"))).await?;
        let restored = Core::open(db.clone(), t.clock.clone(), "UTC").await?;
        assert_eq!(
            restored.device_history(a, o.id).await?,
            history,
            "{}",
            t.label
        );
        drop(restored);
        db.close().await?;
    }
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn export_skips_links_in_order_folders() -> Result<(), CoreError> {
    for t in cores().await {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let copy = root.path().join("copy");
        let orders = data.join("attachments/workfiles/4/5");
        fs::create_dir_all(&orders).unwrap();
        fs::write(orders.join("part"), b"real").unwrap();
        std::os::unix::fs::symlink(root.path(), orders.join("link")).unwrap();
        let core = t.core.with_attachments_dir(data);
        let report = core.export_workshop(&admin(), &copy).await?;
        assert_eq!((report.files, report.bytes), (1, 4));
        assert!(!copy.join("attachments/workfiles/4/5/link").exists());
        Core::verify_transfer_package(&copy).await?;
    }
    Ok(())
}

#[tokio::test]
async fn transfer_to_postgres_drops_nul() -> Result<(), CoreError> {
    use mw_db::entity::client;
    use sea_orm::{ConnectionTrait, TransactionTrait};
    let t = cores()
        .await
        .into_iter()
        .find(|t| t.label == "sqlite")
        .unwrap();
    let original = make_client(&t, "Клиент", &[]).await;
    let db = t.core.db();
    db.execute_unprepared("UPDATE clients SET full_name='Иван' || char(0) || 'ов'")
        .await?;
    for (backend, target) in mw_db::testing::all_backends_up_to(0).await {
        let tx = target.begin().await?;
        mw_db::transfer::copy_records(db, &tx).await?;
        let copied = client::Entity::find_by_id(original.id)
            .one(&tx)
            .await?
            .unwrap();
        assert_eq!(
            copied.full_name,
            if backend == "postgres" {
                "Иванов"
            } else {
                "Иван\0ов"
            }
        );
        tx.rollback().await?;
    }
    assert_eq!(
        client::Entity::find_by_id(original.id)
            .one(db)
            .await?
            .unwrap()
            .full_name,
        "Иван\0ов"
    );
    Ok(())
}

#[tokio::test]
async fn act_terms_and_picture_survive_transfer() -> Result<(), CoreError> {
    use mw_core::{SettingsPatch, TemplateSave, TermsGuard};
    use mw_domain::act_terms::initial_terms;
    use mw_domain::document_template::BlockBody;
    use mw_domain::documents::DocumentKind;

    let kind = DocumentKind::IntakeAct;
    let html = "  <b>Свои условия выдачи</b>\r\n";
    for (t, (backend, target)) in cores()
        .await
        .into_iter()
        .zip(mw_db::testing::all_backends_up_to(0).await)
    {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("мастерская");
        let package = dir.path().join("копия");
        let server = dir.path().join("сервер");
        fs::create_dir(&data).unwrap();
        fs::create_dir(&server).unwrap();
        let source = t.core.with_attachments_dir(data);
        let guard = TermsGuard {
            expected: initial_terms(None),
            formatted: false,
        };
        source
            .update_settings(
                &admin(),
                SettingsPatch {
                    intake_terms: Some(String::new()),
                    intake_terms_guard: Some(guard.clone()),
                    issue_terms: Some(html.into()),
                    issue_terms_guard: Some(guard),
                    ..Default::default()
                },
            )
            .await?;
        let mut template = mw_docs::standard_template(kind);
        let BlockBody::Columns { columns, .. } = &mut template.blocks[0].body else {
            panic!("Нет шапки")
        };
        let logo = columns
            .iter_mut()
            .flatten()
            .find(|block| matches!(block.body, BlockBody::Logo { .. }))
            .unwrap();
        logo.print.as_mut().unwrap().picture.as_mut().unwrap().y_mm = 2.5;
        let saved = source
            .save_document_template(
                &admin(),
                kind,
                TemplateSave {
                    template,
                    version: 0,
                },
            )
            .await?;

        source.export_workshop(&admin(), &package).await?;
        let verified = Core::verify_transfer_package(&package).await?;
        let db = mw_db::connect(&mw_db::sqlite_url(&package.join("mywork.db"))).await?;
        let copy = Core::open(db.clone(), t.clock.clone(), "UTC")
            .await?
            .with_attachments_dir(package);
        copy.transfer_verified_workshop(&admin(), &target, &server, verified)
            .await?;
        mw_db::migrate(&target).await?;
        let reopened = Core::open(target.clone(), t.clock, "UTC").await?;
        let settings = reopened.settings();
        assert_eq!(settings.intake_terms, "", "{backend}");
        assert!(!settings.intake_terms_formatted);
        assert_eq!(settings.issue_terms, html, "{backend}");
        assert!(!settings.issue_terms_formatted);
        assert_eq!(
            reopened.get_document_template(&admin(), kind).await?,
            saved,
            "{backend}"
        );
        db.close().await?;
        target.close().await?;
    }
    Ok(())
}
