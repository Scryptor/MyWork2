//! Запись импорта из MyWork 2: одна транзакция, исходные номера, продолжение нумерации.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;

use common::*;
use mw_core::{AuditFilter, ClientPhone, Core, CoreError, ImportMode, LegacyTarget, NewClient};
use mw_domain::money::Money;
use mw_domain::permission::Permission;
use mw_domain::permission::PermissionSet;
use mw_domain::stock::{MAX_STOCK_PRICE, MAX_STOCK_QUANTITY};
use mw_domain::warranty::WarrantyTerm;
use sea_orm::{ActiveModelTrait, EntityTrait, PaginatorTrait};

#[tokio::test]
async fn pending_diagnostic_blocks_empty_target_and_is_backed_up_before_replace()
-> Result<(), CoreError> {
    use mw_db::entity::{diagnostic, diagnostic_chunk};
    use sea_orm::Set;
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let core = if t.core.database_kind() == mw_core::DatabaseKind::Sqlite {
            file_sqlite_core(&dir.path().join("mywork.db")).await
        } else {
            t.core
        };
        let row = diagnostic::ActiveModel {
            receipt: Set("вымышленный".into()),
            report_id: Set("12ac347e-9fd9-45f1-b236-000000000001".into()),
            revision: Set(1),
            sha256: Set("7d".repeat(32)),
            target_hash: Set("ee".repeat(32)),
            source: Set("file".into()),
            state: Set("pending".into()),
            size: Set(3),
            summary: Set(Some("{}".into())),
            received_at: Set(core.now()),
            received_utc: Set(core.now_utc().naive_utc()),
            ..Default::default()
        }
        .insert(core.db())
        .await?;
        let part = diagnostic_chunk::ActiveModel {
            diagnostic_id: Set(row.id),
            part: Set(0),
            bytes: Set(vec![0, 255, 1]),
        }
        .insert(core.db())
        .await?;
        assert!(!core.import_target_state().await?.is_empty());
        assert_validation(
            core.import_bundle(&admin(), sample_bundle(), ImportMode::IntoEmpty)
                .await,
            &[("database", "not_empty")],
        );
        let backup = dir.path().join("backups/before");
        core.import_bundle(
            &admin(),
            sample_bundle(),
            ImportMode::Replace {
                backup_dir: backup.clone(),
                attachments_dir: dir.path().join("attachments"),
            },
        )
        .await?;
        assert_eq!(diagnostic::Entity::find().count(core.db()).await?, 0);
        assert_eq!(diagnostic_chunk::Entity::find().count(core.db()).await?, 0);
        let saved = file_sqlite_core(&backup.join("mywork.db")).await;
        assert_eq!(diagnostic::Entity::find().all(saved.db()).await?, [row]);
        assert_eq!(
            diagnostic_chunk::Entity::find().all(saved.db()).await?,
            [part]
        );
    }
    Ok(())
}

#[tokio::test]
async fn catalog_replace() -> Result<(), CoreError> {
    use mw_db::entity::{stock_entry_request, stock_offer};

    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let core = if t.core.database_kind() == mw_core::DatabaseKind::Sqlite {
            file_sqlite_core(&dir.path().join("mywork.db")).await
        } else {
            t.core
        };
        let hidden = catalog::offer(&core, "", None, true).await?;
        let state = core.import_target_state().await?;
        assert_eq!(
            (state.stock_items, state.stock_offers),
            (0, 1),
            "{}",
            t.label
        );
        assert_validation(
            core.import_bundle(&admin(), sample_bundle(), ImportMode::IntoEmpty)
                .await,
            &[("database", "not_empty")],
        );
        assert_eq!(stock_offer::Entity::find().all(core.db()).await?, [hidden]);

        let item = catalog::item(&core).await?;
        catalog::offer(&core, "Вега", Some(item), false).await?;
        let request = catalog::request(&core, None, item).await?;
        let backup = dir.path().join("backups/before");
        core.import_bundle(
            &admin(),
            sample_bundle(),
            ImportMode::Replace {
                backup_dir: backup.clone(),
                attachments_dir: dir.path().join("attachments"),
            },
        )
        .await?;
        assert_eq!(stock_offer::Entity::find().count(core.db()).await?, 0);
        assert_eq!(
            stock_entry_request::Entity::find().count(core.db()).await?,
            0
        );
        let snapshot = file_sqlite_core(&backup.join("mywork.db")).await;
        assert_eq!(snapshot.import_target_state().await?.stock_offers, 2);
        assert_eq!(
            stock_entry_request::Entity::find()
                .all(snapshot.db())
                .await?,
            [request]
        );
    }
    Ok(())
}

#[tokio::test]
async fn stock_operations_survive_export_and_are_cleared_on_replace() -> Result<(), CoreError> {
    use mw_db::entity::stock_operation;
    for t in cores().await {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("мастерская");
        std::fs::create_dir(&data).unwrap();
        let c = if t.core.database_kind() == mw_core::DatabaseKind::Sqlite {
            file_sqlite_core(&data.join("mywork.db")).await
        } else {
            t.core
        }
        .with_attachments_dir(data.clone());
        let who = &admin();
        let item = c
            .create_stock_item(
                who,
                mw_core::NewStockItem {
                    name: "Плата".into(),
                    ..Default::default()
                },
            )
            .await?;
        let command = serde_json::from_value(serde_json::json!({
            "version":item.version,"request_key":"buy-one","note":"",
            "operation":{"kind":"purchase","lot":{"point_id":0,"quantity":1,"unit_price":45000},
            "payment":{"amount":45000,"method":"cash"}}
        }))
        .unwrap();
        c.post_stock_operation(who, item.id, command).await?;
        let copy = root.path().join("копия");
        c.export_workshop(who, &copy).await?;
        let db = mw_db::connect(&mw_db::sqlite_url(&copy.join("mywork.db"))).await?;
        let saved = stock_operation::Entity::find().one(&db).await?.unwrap();
        let payment = mw_db::entity::cash_entry::Entity::find_by_id(saved.cash_entry_id.unwrap())
            .one(&db)
            .await?
            .unwrap();
        assert_eq!((saved.stock_item_id, payment.amount), (item.id, -45000));
        c.import_bundle(
            who,
            sample_bundle(),
            ImportMode::Replace {
                backup_dir: root.path().join("backup").join("before"),
                attachments_dir: data.join("attachments"),
            },
        )
        .await?;
        assert_eq!(stock_operation::Entity::find().count(c.db()).await?, 0);
    }
    Ok(())
}

#[tokio::test]
async fn handoffs_are_cleared_on_replace() -> Result<(), CoreError> {
    use mw_db::entity::order_handoff;

    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let core = if t.core.database_kind() == mw_core::DatabaseKind::Sqlite {
            file_sqlite_core(&dir.path().join("mywork.db")).await
        } else {
            t.core
        };
        // В импортируемой базе заказ № 5 принадлежит другому клиенту.
        for id in 1..=5 {
            assert_eq!(
                core.create_order(&admin(), sample_new_order()).await?.id,
                id
            );
        }
        let old_device = core.get_order(&admin(), 5).await?.device.unwrap().device_id;
        assert_eq!(order_handoff::Entity::find().count(core.db()).await?, 5);
        core.import_bundle(
            &admin(),
            sample_bundle(),
            ImportMode::Replace {
                backup_dir: dir.path().join("backups").join("before"),
                attachments_dir: dir.path().join("attachments"),
            },
        )
        .await?;
        assert_eq!(order_handoff::Entity::find().count(core.db()).await?, 0);
        let imported = core.get_order(&admin(), 5).await?;
        assert_ne!(imported.device.unwrap().device_id, old_device);
        assert!(imported.received_by.is_none() && imported.issued_by.is_none());
    }
    Ok(())
}

#[tokio::test]
async fn import_into_empty_database_keeps_numbers_and_continues_them() {
    for t in cores().await {
        let s = t
            .core
            .import_bundle(&admin(), sample_bundle(), ImportMode::IntoEmpty)
            .await
            .unwrap();
        assert_eq!(
            (
                s.orders,
                s.deleted_orders,
                s.clients,
                s.client_phones,
                s.history,
                s.legacy_rows
            ),
            (3, 1, 2, 2, 2, 5),
            "{}",
            t.label
        );
        let o = t.core.get_order(&admin(), 10).await.unwrap();
        assert_eq!(
            (
                o.client_id,
                status_name(&t.core, o.status_id).await.as_str()
            ),
            (9, "Диагностика")
        );
        assert_eq!(
            (o.estimate_from, o.estimate_to),
            (
                Some(Money::from_rubles(1500)),
                Some(Money::from_rubles(1500))
            )
        );
        assert_eq!(
            t.core.get_order(&admin(), 5).await.unwrap().warranty_term,
            Some(WarrantyTerm::days(30))
        );
        assert!(
            t.core
                .get_order(&admin(), 6)
                .await
                .unwrap()
                .deleted_at
                .is_some()
        );
        assert_eq!(
            ids(t
                .core
                .find_orders_by_barcode(&admin(), "123456789012")
                .await
                .unwrap()),
            vec![5]
        );
        assert_eq!(
            ids(t
                .core
                .find_clients_by_phone(&admin(), "89117654321")
                .await
                .unwrap()),
            vec![7]
        );
        // Новый клиент идёт первым: заказ с новым клиентом заберёт следующий номер себе.
        assert_eq!(
            t.core
                .create_client(
                    &admin(),
                    NewClient {
                        full_name: "Новый".into(),
                        ..Default::default()
                    }
                )
                .await
                .unwrap()
                .id,
            15,
            "{}",
            t.label
        );
        assert_eq!(
            t.core
                .create_order(&admin(), sample_new_order())
                .await
                .unwrap()
                .id,
            16,
            "{}",
            t.label
        );
        let st = t.core.settings();
        assert_eq!(
            (
                st.currency_symbol.as_str(),
                st.timezone.as_str(),
                st.firm_name.as_str()
            ),
            ("руб.", "UTC", "СЕРВИС")
        );
        assert_eq!(
            st.default_service_point_id,
            Some(service_point_id_by_name(&t.core, "Ленина, 1").await)
        );
        let h = t
            .core
            .list_audit(
                &admin(),
                &AuditFilter {
                    order_id: Some(5),
                    ..Default::default()
                },
                50,
                0,
            )
            .await
            .unwrap();
        assert_eq!(
            h.items
                .iter()
                .map(|e| e.action.as_str())
                .collect::<Vec<_>>(),
            ["legacy.history", "legacy.status"]
        );
        assert_eq!(h.items[0].user_name, "ADMIN");
        assert_eq!(count_audit(&t.core, "legacy.imported").await, 1);
        assert_eq!(
            legacy_target(&t.core, "Catalog", "5").await,
            Some(("orders".to_owned(), 5))
        );
        assert_eq!(
            legacy_target(&t.core, "Users", "1").await.map(|x| x.0),
            Some("users".to_owned())
        );
        assert_eq!(
            legacy_target(&t.core, "Stock", "1").await,
            Some(("stock_items".to_owned(), 1))
        );
        assert_eq!(t.core.list_statuses(true).await.unwrap().len(), 9);
    }
}

/// Предоплата MyWork 2 становится перенесённым платежом, как при переносе предоплаты в базе.
#[tokio::test]
async fn legacy_prepayment_becomes_a_payment() {
    use mw_db::entity::{order, order_payment};
    use sea_orm::QueryOrder;
    for t in cores().await {
        t.core
            .import_bundle(&admin(), sample_bundle(), ImportMode::IntoEmpty)
            .await
            .unwrap();
        let rows = order_payment::Entity::find()
            .order_by_asc(order_payment::Column::Id)
            .all(t.core.db())
            .await
            .unwrap();
        assert_eq!(rows.len(), 1, "{}", t.label);
        let p = &rows[0];
        let stamp = chrono::NaiveDate::from_ymd_opt(2015, 3, 5)
            .unwrap()
            .and_hms_opt(14, 20, 0)
            .unwrap();
        assert_eq!(
            (
                p.order_id,
                p.day,
                p.amount,
                p.legacy,
                p.stage.as_str(),
                p.received_by.as_str(),
                p.added_by_name.as_str(),
                p.added_by_id,
                p.added_at,
                p.request_key.as_deref(),
            ),
            (
                5,
                stamp.date(),
                50_000,
                true,
                "before_issue",
                "",
                "",
                None,
                stamp,
                None
            ),
            "{}",
            t.label
        );
        let o = t.core.get_order(&admin(), 5).await.unwrap();
        assert_eq!(o.prepayment, mw_domain::money::Money::from_rubles(500));
        let entries = mw_db::entity::cash_entry::Entity::find()
            .all(t.core.db())
            .await
            .unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].order_id, Some(5));
        assert_eq!(entries[0].amount, 50_000);
        assert!(entries[0].estimated);
        assert!(entries[0].method.is_none());
        let stored = order::Entity::find_by_id(5)
            .one(t.core.db())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.prepaid_at, None, "{}", t.label);
    }
}

#[tokio::test]
async fn imported_issue_requires_confirmation_even_after_a_new_payment() -> Result<(), CoreError> {
    for t in cores().await {
        let core = &t.core;
        let actor = admin();
        core.import_bundle(&actor, sample_bundle(), ImportMode::IntoEmpty)
            .await?;

        // В старой базе известна только предоплата 500 ₽ при цене 1 500 ₽.
        let payments = core.list_order_payments(&actor, 5).await?;
        assert_eq!(payments.prepayment, Money::from_rubles(500));
        assert_eq!(payments.paid, payments.prepayment);
        assert!(
            core.debt_report(&actor).await?.clients.is_empty(),
            "{}",
            t.label
        );

        let payment = |rubles, key: &str| mw_core::NewOrderPayment {
            payment_point_id: None,
            expected_version: None,
            expected_paid: None,
            expected_decision: None,
            day: core.now().date(),
            payment_method: None,
            payment_time: None,
            amount: Money::from_rubles(rubles),
            received_by: String::new(),
            request_key: key.into(),
        };
        core.add_order_payment(&actor, 5, payment(300, "partial"))
            .await?;
        assert_eq!(core.debt_report(&actor).await?.total, Money::ZERO);
        let old = core.get_order(&actor, 5).await?;
        let confirmed = core
            .resolve_order_settlement(
                &actor,
                5,
                old.version,
                mw_core::SettlementRequest {
                    kind: mw_core::SettlementAction::VerifyHistory,
                    amount: Some(Money::from_rubles(700)),
                    reason: "Сверено".into(),
                    expected_paid: Money::from_rubles(800),
                    expected_decision: None,
                },
            )
            .await?;
        let report = core.debt_report(&actor).await?;
        assert_eq!(report.total, Money::from_rubles(700), "{}", t.label);
        assert_eq!(report.clients[0].orders[0].id, 5);
        core.add_order_payment(
            &actor,
            5,
            mw_core::NewOrderPayment {
                expected_paid: Some(Money::from_rubles(800)),
                expected_decision: Some(confirmed.settlement.and_then(|s| s.decision_id)),
                ..payment(700, "rest")
            },
        )
        .await?;
        assert!(core.debt_report(&actor).await?.clients.is_empty());
    }
    Ok(())
}

#[tokio::test]
async fn imported_issue_survives_only_status_changes_within_issued_kind() -> Result<(), CoreError> {
    use mw_domain::status::StatusKind;

    for t in cores().await {
        let core = &t.core;
        let actor = admin();
        let mut bundle = sample_bundle();
        bundle.orders[0].work_done = "Замена экрана".into();
        core.import_bundle(&actor, bundle, ImportMode::IntoEmpty)
            .await?;

        // Оба статуса означают выдачу, заказ в работу не возвращали.
        let order = core.get_order(&actor, 5).await?;
        let other = status_id_by_name(core, "Куплен").await;
        core.change_status(&actor, order.id, order.version, other)
            .await?;
        assert!(
            core.debt_report(&actor).await?.clients.is_empty(),
            "{}",
            t.label
        );

        // Смена вида в настройках возвращает заказ в работу, затем выдаёт заново.
        for kind in [StatusKind::Open, StatusKind::Issued] {
            core.update_status(
                &actor,
                other,
                mw_core::StatusPatch {
                    kind: Some(kind),
                    ..Default::default()
                },
            )
            .await?;
        }
        let report = core.debt_report(&actor).await?;
        assert_eq!(report.total, Money::ZERO, "{}", t.label);
        assert_eq!(report.review[0].id, 5);
        assert_eq!(report.review[0].remaining, Some(Money::from_rubles(1000)));
    }
    Ok(())
}

/// Склад пакета: позиции с исходными номерами и ключами поиска, запчасти заказов как
/// перенесённые; остаток позиции не меняется; следующая позиция — с номером пакета.
#[tokio::test]
async fn import_writes_stock_items_and_order_parts() {
    use mw_core::{NewStockItem, StockFilter};
    for t in cores().await {
        let s = t
            .core
            .import_bundle(&admin(), sample_bundle(), ImportMode::IntoEmpty)
            .await
            .unwrap();
        assert_eq!((s.stock_items, s.order_parts), (1, 2), "{}", t.label);
        let page = t
            .core
            .list_stock(&admin(), &StockFilter::default(), 50, 0)
            .await
            .unwrap();
        let item = &page.items[0];
        assert_eq!(
            (
                page.total,
                item.id,
                item.display_name.as_str(),
                item.quantity,
                item.price,
                item.restock_threshold,
                item.version,
                item.created_at,
            ),
            (
                1,
                1,
                "ДИСПЛЕЙ SAMSUNG A52  (ОРИГИНАЛ)",
                3,
                Money::from_rubles(2500),
                1,
                1,
                t.core.now()
            ),
            "{}",
            t.label
        );
        let found = t
            .core
            .list_stock(
                &admin(),
                &StockFilter {
                    query: "оригинал".into(),
                    ..Default::default()
                },
                50,
                0,
            )
            .await
            .unwrap();
        assert_eq!(found.total, 1, "{}", t.label);

        let parts = t.core.list_order_parts(&admin(), 5).await.unwrap();
        let p = &parts.parts[0];
        assert_eq!(
            (
                parts.parts.len(),
                p.stock_item_id,
                p.item_exists,
                p.name.as_str(),
                p.quantity,
                p.sum,
                p.added_by_name.as_str(),
                p.added_at,
                p.legacy,
            ),
            (
                1,
                Some(1),
                true,
                "ДИСПЛЕЙ SAMSUNG A52  (ОРИГИНАЛ)",
                1,
                Money::from_rubles(2500),
                "",
                t.core.now(),
                true
            ),
            "{}",
            t.label
        );
        // Удалённый заказ читается; позиции не было уже в MyWork 2.
        let gone = t.core.list_order_parts(&admin(), 6).await.unwrap();
        assert_eq!(
            (
                gone.parts[0].stock_item_id,
                gone.parts[0].item_exists,
                gone.parts[0].name.as_str(),
                gone.total,
            ),
            (
                None,
                false,
                "Позиция №99 (нет на складе)",
                Money::from_kopecks(60_100)
            ),
            "{}",
            t.label
        );
        assert!(
            t.core
                .list_order_parts(&admin(), 10)
                .await
                .unwrap()
                .parts
                .is_empty()
        );

        let next = t
            .core
            .create_stock_item(
                &admin(),
                NewStockItem {
                    name: "Новая".into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(next.id, 8, "{}", t.label);
        assert_eq!(t.core.import_target_state().await.unwrap().stock_items, 2);
    }
}

/// Без склада в пакете номера позиций начинаются с 1.
#[tokio::test]
async fn import_without_stock_starts_stock_numbers_at_one() {
    use mw_core::{ImportedStock, NewStockItem};
    for t in cores().await {
        let mut b = sample_bundle();
        b.stock = ImportedStock::default();
        b.legacy_rows.retain(|r| r.source != "Stock");
        let s = t
            .core
            .import_bundle(&admin(), b, ImportMode::IntoEmpty)
            .await
            .unwrap();
        assert_eq!((s.stock_items, s.order_parts), (0, 0), "{}", t.label);
        let item = t
            .core
            .create_stock_item(
                &admin(),
                NewStockItem {
                    name: "Первая".into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(item.id, 1, "{}", t.label);
    }
}

#[tokio::test]
async fn legacy_passwords_work_after_import() {
    for t in cores().await {
        t.core
            .import_bundle(&admin(), sample_bundle(), ImportMode::IntoEmpty)
            .await
            .unwrap();
        assert!(
            t.core
                .login("ирина", "1234", "x")
                .await
                .unwrap()
                .permissions
                .contains(Permission::UsersManage)
        );
        assert!(matches!(
            t.core.login("Олег", "1234", "x").await,
            Err(CoreError::InvalidCredentials)
        ));
        assert!(!t.core.is_open_mode().await.unwrap());
    }
}

#[tokio::test]
async fn import_refuses_non_empty_database_and_changes_nothing() {
    for t in cores().await {
        t.core
            .create_client(
                &admin(),
                NewClient {
                    full_name: "Уже есть".into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_validation(
            t.core
                .import_bundle(&admin(), sample_bundle(), ImportMode::IntoEmpty)
                .await,
            &[("database", "not_empty")],
        );
        assert_eq!(t.core.import_target_state().await.unwrap().clients, 1);
        assert_eq!(t.core.list_statuses(true).await.unwrap().len(), 8);
    }
}

#[tokio::test]
async fn import_rejects_unsupported_settings() {
    for t in cores().await {
        for field in [
            "ready_stale_days",
            "show_partner_order_number",
            "firm_links",
            "status_url",
            "client_part_warranty",
            "issue_required",
        ] {
            let mut bundle = sample_bundle();
            let patch = &mut bundle.settings.values;
            match field {
                "ready_stale_days" => patch.ready_stale_days = Some(30),
                "show_partner_order_number" => patch.show_partner_order_number = Some(false),
                "firm_links" => patch.firm_links = Some(vec![]),
                "status_url" => patch.status_url = Some(String::new()),
                "client_part_warranty" => patch.client_part_warranty = Some(String::new()),
                "issue_required" => patch.issue_required = Some(vec![]),
                _ => unreachable!(),
            }
            let result = t
                .core
                .import_bundle(&admin(), bundle, ImportMode::IntoEmpty)
                .await;
            assert!(
                matches!(result, Err(CoreError::Internal(message)) if message.contains(field)),
                "{field}"
            );
            assert!(t.core.import_target_state().await.unwrap().is_empty());
        }
    }
}

#[tokio::test]
async fn broken_bundle_rolls_back_everything() {
    for t in cores().await {
        let broken = [
            {
                let mut b = sample_bundle();
                b.orders[2].status = "Нет такого".into();
                b
            },
            {
                let mut b = sample_bundle();
                b.roles[0].permissions = PermissionSet::from_codes(["orders_create"]);
                b
            },
            {
                // Роль с правом есть, но все пользователи — в роли «Мастера».
                let mut b = sample_bundle();
                b.users.remove(0);
                b
            },
            {
                let mut b = sample_bundle();
                b.next_order_id = 10;
                b
            },
            {
                let mut b = sample_bundle();
                b.clients[0].phones.push(ClientPhone {
                    country: None,
                    phone: "+7 921 1234567".into(),
                    note: String::new(),
                });
                b
            },
            {
                // Запчасть к заказу, которого нет в пакете.
                let mut b = sample_bundle();
                b.stock.parts[0].order_id = 404;
                b
            },
            {
                // Запчасть к позиции, которой нет в пакете.
                let mut b = sample_bundle();
                b.stock.parts[0].stock_item_id = Some(2);
                b
            },
            {
                let mut b = sample_bundle();
                b.stock.items.push(b.stock.items[0].clone());
                b
            },
            {
                let mut b = sample_bundle();
                b.stock.items[0].quantity = MAX_STOCK_QUANTITY + 1;
                b
            },
            {
                let mut b = sample_bundle();
                b.stock.items[0].price = Money::from_kopecks(-1);
                b
            },
            {
                let mut b = sample_bundle();
                b.stock.parts[1].price = Money::from_kopecks(MAX_STOCK_PRICE.kopecks() + 1);
                b
            },
            {
                let mut b = sample_bundle();
                b.stock.parts[1].quantity = -1;
                b
            },
            {
                // Следующий номер позиции не больше занятого.
                let mut b = sample_bundle();
                b.stock.next_stock_item_id = 1;
                b
            },
            {
                // Номер позиции не больше нуля; запчасть и след указывают на неё же, чтобы отказал
                // именно номер.
                let mut b = sample_bundle();
                b.stock.items[0].id = 0;
                b.stock.parts[0].stock_item_id = Some(0);
                for row in &mut b.legacy_rows {
                    if row.target == Some(LegacyTarget::StockItem(1)) {
                        row.target = Some(LegacyTarget::StockItem(0));
                    }
                }
                b
            },
            {
                let mut b = sample_bundle();
                b.stock.items[0].restock_threshold = MAX_STOCK_QUANTITY + 1;
                b
            },
            {
                // След строки `Stock` — к позиции, которой нет в пакете.
                let mut b = sample_bundle();
                for row in &mut b.legacy_rows {
                    if row.target == Some(LegacyTarget::StockItem(1)) {
                        row.target = Some(LegacyTarget::StockItem(2));
                    }
                }
                b
            },
        ];
        for b in broken {
            assert!(
                matches!(
                    t.core
                        .import_bundle(&admin(), b, ImportMode::IntoEmpty)
                        .await,
                    Err(CoreError::Internal(_))
                ),
                "{}",
                t.label
            );
            assert!(t.core.import_target_state().await.unwrap().is_empty());
            assert_eq!(t.core.list_statuses(true).await.unwrap().len(), 8);
        }
    }
}

#[tokio::test]
async fn failure_inside_the_transaction_rolls_back_everything() {
    // Пакет проходит проверку, но нарушает уникальность в базе: вторая запись `legacy_rows`
    // с тем же ключом падает уже после записи заказов, пользователей и журнала.
    for t in cores().await {
        let mut b = sample_bundle();
        let dup = b.legacy_rows[0].clone();
        b.legacy_rows.push(dup);
        assert!(
            t.core
                .import_bundle(&admin(), b, ImportMode::IntoEmpty)
                .await
                .is_err()
        );
        assert!(t.core.import_target_state().await.unwrap().is_empty());
        assert_eq!(t.core.list_statuses(true).await.unwrap().len(), 8);
        assert!(t.core.is_open_mode().await.unwrap());
    }
}

#[tokio::test]
async fn import_needs_settings_and_users_rights() {
    for t in cores().await {
        assert!(matches!(
            t.core
                .import_bundle(
                    &actor_with(&[Permission::SettingsManage]),
                    sample_bundle(),
                    ImportMode::IntoEmpty
                )
                .await,
            Err(CoreError::Forbidden(Permission::UsersManage))
        ));
    }
}

#[tokio::test]
async fn past_imports_are_listed_and_read_with_the_summary_in_the_report() {
    use mw_core::{ImportSummary, LegacyImportMode};
    for t in cores().await {
        assert!(
            t.core
                .list_legacy_imports(&admin())
                .await
                .unwrap()
                .is_empty()
        );
        let s = t
            .core
            .import_bundle(&admin(), sample_bundle(), ImportMode::IntoEmpty)
            .await
            .unwrap();
        let list = t.core.list_legacy_imports(&admin()).await.unwrap();
        assert_eq!(list.len(), 1, "{}", t.label);
        let r = &list[0];
        assert_eq!(
            (r.id, r.source_path.as_str(), r.mode),
            (s.import_id, "fixture/MyWork2", LegacyImportMode::IntoEmpty)
        );
        assert_eq!(r.imported_at, t.core.now());
        // Отчёт пакета остаётся как был, к нему добавляется сводка записанного.
        assert_eq!(r.report["warnings"], serde_json::json!([]));
        let summary: ImportSummary = serde_json::from_value(r.report["summary"].clone()).unwrap();
        assert_eq!(summary, s);
        assert_eq!(
            &t.core.legacy_import(&admin(), s.import_id).await.unwrap(),
            r
        );
        assert!(matches!(
            t.core.legacy_import(&admin(), s.import_id + 100).await,
            Err(CoreError::NotFound { .. })
        ));
        let weak = actor_with(&[Permission::SettingsManage]);
        assert!(matches!(
            t.core.list_legacy_imports(&weak).await,
            Err(CoreError::Forbidden(Permission::UsersManage))
        ));
        assert!(matches!(
            t.core.legacy_import(&weak, s.import_id).await,
            Err(CoreError::Forbidden(Permission::UsersManage))
        ));
    }
}

#[tokio::test]
async fn target_with_only_cash_is_not_empty() {
    for t in cores().await {
        let empty = t.core.import_target_state().await.unwrap();
        assert!(empty.is_empty());
        assert!(
            !mw_core::ImportTarget {
                cash_entries: 1,
                ..empty
            }
            .is_empty()
        );
    }
}

#[tokio::test]
async fn import_target_counts_workshop_assignments_and_only_pinned_notices() {
    for t in cores().await {
        let target = t.core.import_target_state().await.unwrap();
        assert_eq!((target.assignments, target.assignment_notices), (0, 0));
        make_board_content(&t.core).await;
        let target = t.core.import_target_state().await.unwrap();
        assert_eq!((target.assignments, target.assignment_notices), (1, 1));
        assert_validation(
            t.core
                .import_bundle(&admin(), sample_bundle(), ImportMode::IntoEmpty)
                .await,
            &[("database", "not_empty")],
        );
    }
}

async fn make_board_content(core: &Core) {
    core.create_assignment(
        &admin(),
        mw_core::NewAssignment {
            title: "Сдать кассу".into(),
            whole_team: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let notice = core.assignment_notice(&admin()).await.unwrap();
    core.set_assignment_notice(
        &admin(),
        mw_core::AssignmentNoticeUpdate {
            text: "Курьер приедет после обеда".into(),
            version: notice.version,
        },
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn replace_mode_backs_up_both_backends_to_sqlite_before_wiping() {
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        // Блокировку писателя и VACUUM INTO обслуживают два соединения файловой SQLite.
        let core = if t.core.database_kind() == mw_core::DatabaseKind::Sqlite {
            file_sqlite_core(&dir.path().join("mywork.db")).await
        } else {
            t.core
        };
        core.import_bundle(&admin(), sample_bundle(), ImportMode::IntoEmpty)
            .await
            .unwrap();
        core.create_order(&admin(), sample_new_order())
            .await
            .unwrap();
        let mut parent_id = None;
        for name in ["Ноутбуки", "Матрицы"] {
            let category = core
                .create_stock_category(
                    &admin(),
                    mw_core::NewStockCategory {
                        parent_id,
                        name: name.into(),
                    },
                )
                .await
                .unwrap();
            parent_id = Some(category.id);
        }
        core.create_stock_item(
            &admin(),
            mw_core::NewStockItem {
                name: "Панель".into(),
                category_id: parent_id,
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let original_tree = core.stock_categories(&admin()).await.unwrap();
        let write_off = mw_core::NewOrderPart {
            stock_item_id: 1,
            service_point_id: Some(0),
            quantity: 1,
            request_key: "before-replace".into(),
        };
        let added = core
            .add_order_part(&admin(), 10, write_off.clone())
            .await
            .unwrap();
        core.return_order_part(&admin(), 10, added.parts[0].id)
            .await
            .unwrap();
        make_board_content(&core).await;
        let labels = core.label_state(&admin()).await.unwrap();
        assert!(labels.enabled);
        assert_eq!(labels.scope.len(), 64);
        core.enable_labels(&admin(), false).await.unwrap();
        let backup = dir.path().join("backups").join("before");
        core.import_bundle(
            &admin(),
            sample_bundle(),
            ImportMode::Replace {
                backup_dir: backup.clone(),
                attachments_dir: dir.path().join("attachments"),
            },
        )
        .await
        .unwrap();
        let snapshot = file_sqlite_core(&backup.join("mywork.db")).await;
        assert_eq!(snapshot.import_target_state().await.unwrap().orders, 4);
        assert_eq!(
            snapshot.label_state(&admin()).await.unwrap().scope,
            labels.scope
        );
        let replaced = core.label_state(&admin()).await.unwrap();
        assert!(!replaced.enabled);
        assert_eq!(replaced.scope.len(), 64);
        assert_ne!(replaced.scope, labels.scope);
        assert_eq!(
            snapshot.stock_categories(&admin()).await.unwrap(),
            original_tree
        );
        let tree = core.stock_categories(&admin()).await.unwrap();
        assert!(tree.categories.is_empty(), "{}", t.label);
        assert_eq!((tree.total, tree.uncategorized), (1, 1));
        assert!(backup.join("mywork-backup.json").is_file());
        let restored = core.import_target_state().await.unwrap();
        assert_eq!((restored.assignments, restored.assignment_notices), (0, 0));
        // Те же номера заказа и позиции после замены относятся уже к другой базе.
        let fresh = core.add_order_part(&admin(), 10, write_off).await.unwrap();
        assert_eq!(fresh.parts.len(), 1);
        assert_eq!(core.get_stock_item(&admin(), 1).await.unwrap().quantity, 2);
        make_board_content(&core).await;
        assert_eq!(core.import_target_state().await.unwrap().orders, 3);
        assert!(
            core.import_bundle(
                &admin(),
                sample_bundle(),
                ImportMode::Replace {
                    backup_dir: backup,
                    attachments_dir: dir.path().join("attachments")
                }
            )
            .await
            .is_err()
        );
        assert_eq!(core.import_target_state().await.unwrap().orders, 3);
    }
}

/// Замена стирает и склад: запчасть, списанная после прошлого импорта, держит заказ и позицию
/// внешними ключами — стирание начинается с запчастей.
#[tokio::test]
async fn replace_wipes_the_stock_written_after_the_previous_import() {
    use mw_core::{NewOrderPart, NewStockItem};
    let dir = tempfile::tempdir().unwrap();
    let core = file_sqlite_core(&dir.path().join("mywork.db")).await;
    core.import_bundle(&admin(), sample_bundle(), ImportMode::IntoEmpty)
        .await
        .unwrap();
    let point = common::service_point_id_by_name(&core, "Ленина, 1").await;
    let rack = core
        .create_stock_rack(
            &admin(),
            mw_core::NewStockRack {
                code: "B".into(),
                label: String::new(),
                shelves: 1,
                cells_per_shelf: 1,
                service_point_id: Some(point),
            },
        )
        .await
        .unwrap();
    let item = core
        .create_stock_item(
            &admin(),
            NewStockItem {
                name: "Шлейф".into(),
                quantity: 5,
                place: Some(mw_core::StockCellRef {
                    rack_id: rack.id,
                    shelf: 1,
                    cell: 1,
                }),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(item.id, 8);
    assert_eq!(item.places.len(), 1);
    core.add_order_part(
        &admin(),
        10,
        NewOrderPart {
            stock_item_id: item.id,
            service_point_id: Some(point),
            quantity: 1,
            request_key: "r1".into(),
        },
    )
    .await
    .unwrap();
    let day = chrono::NaiveDate::from_ymd_opt(2026, 11, 20).unwrap();
    mw_db::entity::order_payment::ActiveModel {
        order_id: sea_orm::Set(10),
        day: sea_orm::Set(day),
        amount: sea_orm::Set(10_000),
        received_by: sea_orm::Set(String::new()),
        stage: sea_orm::Set("before_issue".to_owned()),
        added_by_id: sea_orm::Set(None),
        added_by_name: sea_orm::Set(String::new()),
        added_at: sea_orm::Set(day.and_hms_opt(10, 0, 0).unwrap()),
        legacy: sea_orm::Set(false),
        request_key: sea_orm::Set(None),
        ..Default::default()
    }
    .insert(core.db())
    .await
    .unwrap();
    let s = core
        .import_bundle(
            &admin(),
            sample_bundle(),
            ImportMode::Replace {
                backup_dir: dir.path().join("backups").join("before"),
                attachments_dir: dir.path().join("attachments"),
            },
        )
        .await
        .unwrap();
    assert!(
        core.list_stock_racks(&admin(), &Default::default())
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        mw_db::entity::stock_place::Entity::find()
            .count(core.db())
            .await
            .unwrap(),
        0
    );
    let payments = mw_db::entity::order_payment::Entity::find()
        .all(core.db())
        .await
        .unwrap();
    assert_eq!(
        payments
            .iter()
            .map(|p| (p.order_id, p.legacy))
            .collect::<Vec<_>>(),
        [(5, true)]
    );
    assert_eq!((s.stock_items, s.order_parts), (1, 2));
    assert_eq!(core.import_target_state().await.unwrap().stock_items, 1);
    assert!(
        core.list_order_parts(&admin(), 10)
            .await
            .unwrap()
            .parts
            .is_empty()
    );
    assert_eq!(
        core.list_order_parts(&admin(), 5)
            .await
            .unwrap()
            .parts
            .len(),
        1
    );
    let again = core
        .create_stock_item(
            &admin(),
            NewStockItem {
                name: "Снова".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(again.id, 8);
}

#[tokio::test]
async fn import_splits_large_order_lists_into_batches() {
    for t in cores().await {
        let mut b = sample_bundle();
        let template = b.orders[2].clone();
        b.orders.truncate(2);
        for id in 100..1100 {
            let mut o = template.clone();
            o.id = id;
            o.barcode = format!("{id:012}");
            o.tracking = Vec::new();
            b.orders.push(o);
        }
        b.next_order_id = 2000;
        let s = t
            .core
            .import_bundle(&admin(), b, ImportMode::IntoEmpty)
            .await
            .unwrap();
        assert_eq!(s.orders, 1002, "{}", t.label);
        assert_eq!(t.core.import_target_state().await.unwrap().orders, 1002);
    }
}

#[tokio::test]
async fn import_fills_status_changed_at_from_the_last_legacy_status() {
    for t in cores().await {
        t.core
            .import_bundle(&admin(), sample_bundle(), ImportMode::IntoEmpty)
            .await
            .unwrap();
        let changed = |id: i64| {
            let t = &t;
            async move {
                mw_db::entity::order::Entity::find_by_id(id)
                    .one(t.core.db())
                    .await
                    .unwrap()
                    .unwrap()
                    .status_changed_at
            }
        };
        let expected = chrono::NaiveDate::from_ymd_opt(2015, 3, 5)
            .unwrap()
            .and_hms_opt(14, 20, 0)
            .unwrap();
        assert_eq!(changed(5).await, Some(expected), "{}", t.label);
        assert_eq!(changed(10).await, None, "{}", t.label);
    }
}

#[tokio::test]
async fn import_turns_master_names_into_master_users() {
    for t in cores().await {
        let s = t
            .core
            .import_bundle(&admin(), sample_bundle(), ImportMode::IntoEmpty)
            .await
            .unwrap();
        // «Петров» (файл мастеров, мастер по умолчанию и «ПЕТРОВ» в заказах) — новый мастер без
        // входа; «олег» — пользователь MyWork 2 «Олег», он получил отметку и не задвоен. Роли — две
        // из пакета и готовые «Мастер» и «Приёмщик».
        assert_eq!(
            (s.users, s.masters_created, s.masters_marked, s.roles),
            (2, 1, 1, 4),
            "{}",
            t.label
        );
        let users = t.core.list_users(&admin()).await.unwrap();
        assert_eq!(users.len(), 3, "{}", t.label);
        let by_name = |name: &str| users.iter().find(|u| u.display_name == name).unwrap();
        let (irina, oleg, petrov) = (by_name("Ирина"), by_name("Олег"), by_name("Петров"));
        assert_eq!(
            (irina.is_master, irina.can_sign_in),
            (false, true),
            "{}",
            t.label
        );
        assert_eq!(
            (oleg.is_master, oleg.can_sign_in, oleg.login.as_str()),
            (true, true, "Олег")
        );
        assert_eq!(
            (petrov.is_master, petrov.can_sign_in, petrov.login.as_str()),
            (true, false, "")
        );
        assert_eq!(petrov.role_id, role_id_by_name(&t.core, "Мастер").await);
        let roles = t.core.list_roles(&admin()).await.unwrap();
        let master_role = roles.iter().find(|r| r.name == "Мастер").unwrap();
        assert_eq!(
            master_role.permissions,
            PermissionSet::from_codes([
                "orders_edit",
                "stock_view",
                "clients_view",
                "assignments_use",
                "cash"
            ])
        );
        for id in [5, 6, 10] {
            let o = t.core.get_order(&admin(), id).await.unwrap();
            assert_eq!(
                (o.master.as_str(), o.master_user_id),
                ("ПЕТРОВ", Some(petrov.id)),
                "{}: заказ {id}",
                t.label
            );
        }
        assert_eq!(t.core.settings().default_master_user_id, Some(petrov.id));
        assert!(
            t.core
                .list_dictionary(mw_domain::dictionary::DictionaryKind::Master, true)
                .await
                .unwrap()
                .is_empty()
        );
        // Вход MyWork 2 у отмеченного пользователя прежний.
        assert!(t.core.login("Олег", "qwerty", "test").await.is_ok());
    }
}

#[tokio::test]
async fn masters_in_the_dictionary_of_a_bundle_are_refused() {
    for t in cores().await {
        let mut b = sample_bundle();
        for (kind, values) in &mut b.dictionary {
            if *kind == mw_domain::dictionary::DictionaryKind::Master {
                values.push("ПЕТРОВ".into());
            }
        }
        let err = t
            .core
            .import_bundle(&admin(), b, ImportMode::IntoEmpty)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("мастера"), "{}: {err}", t.label);
    }
}

/// Импорт стирает роли базы, но готовые «Мастер» и «Приёмщик» остаются в программе: их нет в пакете
/// — добавляются с готовыми правами; группа MyWork 2 с тем же названием (без учёта регистра и «ё»)
/// не задваивается и сохраняет свои права.
#[tokio::test]
async fn import_keeps_the_builtin_roles() {
    for t in cores().await {
        // Нет ни одного нового мастера: роль «Мастер» не нужна правилу мастеров, но остаётся.
        let mut b = sample_bundle();
        b.masters.clear();
        b.settings.default_master = None;
        for o in &mut b.orders {
            o.master = String::new();
        }
        let s = t
            .core
            .import_bundle(&admin(), b, ImportMode::IntoEmpty)
            .await
            .unwrap();
        assert_eq!(s.roles, 4, "{}", t.label);
        let roles = t.core.list_roles(&admin()).await.unwrap();
        let builtin = |key: &str| {
            roles
                .iter()
                .filter(|r| mw_domain::search::normalize_search(&r.name) == key)
                .collect::<Vec<_>>()
        };
        let clerk = builtin("приемщик");
        assert_eq!(clerk.len(), 1, "{}", t.label);
        assert_eq!(
            (clerk[0].name.as_str(), &clerk[0].permissions),
            (
                "Приёмщик",
                &PermissionSet::from_codes([
                    "orders_create",
                    "orders_edit",
                    "order_master_assign",
                    "stock_view",
                    "clients_view",
                    "clients_create",
                    "clients_edit",
                    "assignments_use",
                    "cash"
                ])
            ),
            "{}",
            t.label
        );
        let master = builtin("мастер");
        assert_eq!(master.len(), 1, "{}", t.label);
        assert_eq!(
            master[0].permissions,
            PermissionSet::from_codes([
                "orders_edit",
                "stock_view",
                "clients_view",
                "assignments_use",
                "cash"
            ])
        );
        assert_eq!(roles.len(), 4);
    }
    for t in cores().await {
        // Группы MyWork 2 «ПРИЕМЩИК» и «мастер» — те же роли: своих прав не теряют, не задваиваются.
        let mut b = sample_bundle();
        b.roles.push(mw_core::NewRole {
            name: "ПРИЕМЩИК".into(),
            permissions: PermissionSet::from_codes(["clients_view"]),
        });
        b.roles[1].name = "мастер".into();
        b.users[1].role = "мастер".into();
        for row in &mut b.legacy_rows {
            if let Some(mw_core::LegacyTarget::Role(name)) = &mut row.target {
                *name = "мастер".into();
            }
        }
        let s = t
            .core
            .import_bundle(&admin(), b, ImportMode::IntoEmpty)
            .await
            .unwrap();
        assert_eq!(s.roles, 3, "{}", t.label);
        let roles = t.core.list_roles(&admin()).await.unwrap();
        let names: Vec<_> = roles.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            names,
            ["Администратор", "мастер", "ПРИЕМЩИК"],
            "{}",
            t.label
        );
        assert_eq!(
            roles[2].permissions,
            PermissionSet::from_codes(["clients_view"])
        );
        assert_eq!(
            roles[1].permissions,
            PermissionSet::from_codes(["orders_edit"])
        );
    }
}

#[tokio::test]
async fn act_terms_import() -> Result<(), CoreError> {
    use mw_domain::act_terms::TERMS_V1;
    let custom = "  Свой <br>договор  ";
    for (intake, issue) in [
        (None, Some(custom)),
        (Some("Мои условия"), None),
        (Some("  \t\n"), Some("")),
        (Some(custom), Some("Без нумерации")),
        // Совпадение текста со стандартом не повод менять оформление.
        (Some(TERMS_V1), Some(TERMS_V1)),
    ] {
        for t in cores().await {
            let mut bundle = sample_bundle();
            bundle.settings.values.intake_terms = intake.map(String::from);
            bundle.settings.values.issue_terms = issue.map(String::from);
            // Импорт применяет правила инициализации независимо от служебных полей PATCH.
            let guard = mw_core::TermsGuard {
                expected: mw_domain::act_terms::initial_terms(Some("Другое рабочее место")),
                formatted: true,
            };
            bundle.settings.values.intake_terms_guard = Some(guard.clone());
            bundle.settings.values.issue_terms_guard = Some(guard);
            t.core
                .import_bundle(&admin(), bundle, ImportMode::IntoEmpty)
                .await?;
            let settings = t.core.settings();
            for (source, text, formatted) in [
                (
                    intake,
                    &settings.intake_terms,
                    settings.intake_terms_formatted,
                ),
                (issue, &settings.issue_terms, settings.issue_terms_formatted),
            ] {
                let supplied = source.filter(|s| !s.trim().is_empty());
                assert_eq!(text, supplied.unwrap_or(TERMS_V1), "{}", t.label);
                assert_eq!(formatted, supplied.is_none(), "{}", t.label);
            }
        }
    }
    Ok(())
}
