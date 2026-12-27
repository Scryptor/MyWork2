//! Объединение сотрудников, в том числе дублей после импорта MyWork 2.
#![allow(clippy::unwrap_used)]

use crate::common::*;
use mw_core::{
    Core, CoreError, ImportMode, MergeUsers, NewAssignment, NewOrderComment, NewOrderPart,
    NewOrderPayment, NewStockItem, NewUser, OrderFilter, SettingsPatch, User, UserPatch,
    VersionedId,
};
use mw_domain::money::Money;
use mw_domain::permission::Permission;

async fn employee(core: &Core, name: &str, role: &str, password: &str) -> User {
    core.create_user(
        &admin(),
        NewUser {
            login: if password.is_empty() {
                String::new()
            } else {
                name.into()
            },
            display_name: name.into(),
            role_id: role_id_by_name(core, role).await,
            password: password.into(),
            can_sign_in: !password.is_empty(),
            is_master: role == "Мастер",
        },
    )
    .await
    .unwrap()
}

async fn choice(core: &Core, name: &str) -> VersionedId {
    let role = role_by_name(core, name).await;
    VersionedId {
        id: role.id,
        version: role.version,
    }
}

fn merge(target: &User, sources: &[&User], password: Option<&str>) -> MergeUsers {
    MergeUsers {
        target_id: target.id,
        target_version: target.version,
        role: None,
        sources: sources
            .iter()
            .map(|u| VersionedId {
                id: u.id,
                version: u.version,
            })
            .collect(),
        password: password.map(String::from),
    }
}

#[tokio::test]
async fn catalog_request_follows_merged_author() -> Result<(), CoreError> {
    use mw_db::entity::stock_entry_request;
    use sea_orm::EntityTrait;

    for t in cores().await {
        let c = &t.core;
        let keep = employee(c, "Пётр", "Мастер", "").await;
        let duplicate = employee(c, "Петя", "Мастер", "").await;
        let item = catalog::item(c).await?;
        let mut expected = catalog::request(c, Some(duplicate.id), item).await?;
        c.merge_users(&admin(), merge(&keep, &[&duplicate], None))
            .await?;
        expected.user_id = Some(keep.id);
        assert_eq!(
            stock_entry_request::Entity::find().all(c.db()).await?,
            [expected],
            "{}",
            t.label
        );
    }
    Ok(())
}

#[tokio::test]
async fn merge_without_password_keeps_open_mode_and_combines_assignments() -> Result<(), CoreError>
{
    for t in cores().await {
        let c = &t.core;
        let keep = employee(c, "Пётр", "Приёмщик", "").await;
        let a = employee(c, "Петя", "Мастер", "").await;
        let b = employee(c, "Пётр К", "Мастер", "").await;
        let other = employee(c, "Анна", "Мастер", "").await;
        let mut tasks = Vec::new();
        for ids in [
            vec![keep.id, a.id, b.id, other.id],
            vec![a.id, b.id, other.id],
        ] {
            let task = c
                .create_assignment(
                    &admin(),
                    NewAssignment {
                        title: "Приёмка".into(),
                        assignee_ids: ids,
                        ..Default::default()
                    },
                )
                .await?;
            tasks.push(task);
        }
        let order = create_order_with(&t, |o| o.master_user_id = Some(a.id)).await;
        c.update_settings(
            &admin(),
            SettingsPatch {
                default_master_user_id: Some(Some(b.id)),
                ..Default::default()
            },
        )
        .await?;
        let changes = c.subscribe_order_updates(&admin());
        let mut req = merge(&keep, &[&a, &b], None);
        req.role = Some(choice(c, "Приёмщик").await);
        let user = c.merge_users(&admin(), req).await?;
        assert_eq!(
            user,
            User {
                version: keep.version + 1,
                is_master: true,
                ..keep.clone()
            }
        );
        assert!(c.is_open_mode().await?);
        assert_eq!(c.list_users(&admin()).await?, [user, other.clone()]);
        assert_eq!(c.settings().default_master_user_id, Some(keep.id));
        assert!(changes.has_changed().unwrap());
        let moved = c.get_order(&admin(), order.id).await?;
        assert_eq!(
            (moved.master_user_id, moved.master.as_str()),
            (Some(keep.id), "Пётр")
        );
        assert_eq!(moved.version, order.version + 1);
        assert_eq!(
            list_ids(
                &t,
                OrderFilter {
                    master: Some("ПЕТР".into()),
                    ..Default::default()
                }
            )
            .await,
            [order.id]
        );
        for task in tasks {
            let updated = c.assignment(&admin(), task.id).await?;
            assert_eq!(
                updated
                    .assignees
                    .iter()
                    .map(|a| (a.id, a.name.as_str()))
                    .collect::<Vec<_>>(),
                [(keep.id, "Пётр"), (other.id, "Анна")]
            );
            assert_eq!(updated.version, task.version + 1);
        }
        assert_eq!(count_audit(c, "user.merged").await, 1);
    }
    Ok(())
}

#[tokio::test]
async fn merge_checks_rights_versions_and_every_source_before_writing() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let keep = employee(c, "Светлана", "Приёмщик", "").await;
        let a = employee(c, "Света", "Мастер", "").await;
        let b = employee(c, "Светлана К", "Мастер", "").await;
        let req = merge(&keep, &[&a, &b], None);
        assert!(matches!(
            c.merge_users(&actor_with(&[]), req.clone()).await,
            Err(CoreError::Forbidden(Permission::UsersManage))
        ));
        for sources in [vec![], vec![&a, &a], vec![&keep]] {
            assert_validation(
                c.merge_users(&admin(), merge(&keep, &sources, None)).await,
                &[("sources", "invalid")],
            );
        }
        let mut missing = req.clone();
        missing.sources[1].id = 99999;
        assert!(matches!(
            c.merge_users(&admin(), missing).await,
            Err(CoreError::NotFound { id: 99999, .. })
        ));
        let mut stale = req.clone();
        stale.target_version -= 1;
        assert!(
            matches!(c.merge_users(&admin(), stale).await, Err(CoreError::Conflict { id, .. }) if id == keep.id)
        );
        let changed = c
            .update_user(
                &admin(),
                b.id,
                b.version,
                UserPatch {
                    active: Some(false),
                    ..Default::default()
                },
            )
            .await?;
        assert!(
            matches!(c.merge_users(&admin(), req).await, Err(CoreError::Conflict { id, .. }) if id == b.id)
        );
        assert_eq!(c.list_users(&admin()).await?, [keep, a, changed]);
        assert_eq!(count_audit(c, "user.merged").await, 0);
    }
    Ok(())
}

#[tokio::test]
async fn any_password_requires_a_new_one_and_the_last_admin_is_protected() -> Result<(), CoreError>
{
    for t in cores().await {
        let c = &t.core;
        let boss = employee(c, "Лидия", "Администратор", "старый").await;
        let a = employee(c, "Лида", "Мастер", "").await;
        let token = c.login(&boss.login, "старый", "").await?.token;
        let actor = c.authenticate(&token).await?;
        let mut req = merge(&a, &[&boss], None);
        req.role = Some(choice(c, "Мастер").await);
        assert_validation(
            c.merge_users(&actor, req.clone()).await,
            &[("password", "required")],
        );
        assert_validation(
            c.merge_users(&actor, merge(&boss, &[&a], Some("три")))
                .await,
            &[("password", "too_short")],
        );
        req.password = Some("новый".into());
        assert!(!format!("{req:?}").contains("новый"));
        assert_validation(
            c.merge_users(&actor, req).await,
            &[("target_id", "last_admin")],
        );
        c.authenticate(&token).await?;
        assert_eq!(c.list_users(&actor).await?, [boss.clone(), a.clone()]);
        let mut keep_boss = merge(&boss, &[&a], Some("новый"));
        keep_boss.role = Some(choice(c, "Мастер").await);
        assert_validation(
            c.merge_users(&actor, keep_boss.clone()).await,
            &[("target_id", "last_admin")],
        );
        keep_boss.role = Some(choice(c, "Администратор").await);
        let user = c.merge_users(&actor, keep_boss).await?;
        assert!(user.is_master && user.has_password && user.can_sign_in);
        assert!(matches!(
            c.authenticate(&token).await,
            Err(CoreError::Unauthenticated)
        ));
        assert!(matches!(
            c.login(&boss.login, "старый", "").await,
            Err(CoreError::InvalidCredentials)
        ));
        assert_eq!(c.login(&boss.login, "новый", "").await?.user, user);
        let audit = audit_json(c, "user.merged").await;
        for private in ["старый", "новый", "argon2", "password_hash"] {
            assert!(!audit.contains(private));
        }
    }
    Ok(())
}

#[tokio::test]
async fn different_roles_require_a_choice_from_the_selected_users() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let keep = employee(c, "Антон П", "Приёмщик", "").await;
        let a = employee(c, "Антон", "Мастер", "").await;
        let mut req = merge(&keep, &[&a], None);
        assert_validation(
            c.merge_users(&admin(), req.clone()).await,
            &[("role", "required")],
        );
        req.role = Some(choice(c, "Администратор").await);
        assert_validation(
            c.merge_users(&admin(), req.clone()).await,
            &[("role", "invalid")],
        );
        let role = choice(c, "Мастер").await;
        req.role = Some(role.clone());
        let changed = c
            .update_role(
                &admin(),
                role.id,
                role.version,
                mw_core::RolePatch {
                    permissions: Some(mw_domain::permission::PermissionSet::from_codes([
                        "orders_edit",
                    ])),
                    ..Default::default()
                },
            )
            .await?;
        assert!(
            matches!(c.merge_users(&admin(), req.clone()).await, Err(CoreError::Conflict { entity: "роль", id, .. }) if id == role.id)
        );
        req.role = Some(VersionedId {
            id: role.id,
            version: changed.version,
        });
        let user = c.merge_users(&admin(), req).await?;
        assert_eq!((user.id, user.role_id), (keep.id, a.role_id));
        let b = employee(c, "Тоня", "Мастер", "").await;
        let same = merge(&user, &[&b], None);
        assert_eq!(c.merge_users(&admin(), same).await?.role_id, a.role_id);
    }
    Ok(())
}

#[tokio::test]
async fn merging_signed_in_users_preserves_authorship_and_idempotent_requests()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let keep = employee(c, "Виктор", "Администратор", "тест1").await;
        let a = employee(c, "Витя", "Администратор", "тест2").await;
        let old_token = c.login(&a.login, "тест2", "").await?.token;
        let author = c.authenticate(&old_token).await?;
        let order = c.create_order(&author, sample_new_order()).await?;
        let task = c
            .create_assignment(
                &author,
                NewAssignment {
                    title: "Звонок".into(),
                    assignee_ids: vec![a.id],
                    ..Default::default()
                },
            )
            .await?;
        let comment = NewOrderComment {
            body: "Осмотр".into(),
            request_key: "check".into(),
        };
        let row = c
            .add_order_comment(&author, order.id, comment.clone())
            .await?;
        let payment = NewOrderPayment {
            payment_point_id: None,
            expected_version: None,
            expected_paid: None,
            expected_decision: None,
            day: c.now().date(),
            payment_method: None,
            payment_time: None,
            amount: Money::from_rubles(10),
            received_by: "Витя".into(),
            request_key: "cash".into(),
        };
        let payments = c
            .add_order_payment(&author, order.id, payment.clone())
            .await?;
        let expense = mw_core::CashCommand {
            request_key: "petty-cash".into(),
            operation: mw_core::CashOperation::Expense {
                day: c.now().date(),
                point_id: 0,
                method: mw_domain::payment::PaymentMethod::Cash,
                amount: Money::from_rubles(10),
                category: "Расходники".into(),
                contact: String::new(),
                note: String::new(),
            },
        };
        let expense_id = c.post_cash(&author, expense.clone()).await?;
        let stock = c
            .create_stock_item(
                &author,
                NewStockItem {
                    name: "Плата".into(),
                    quantity: 3,
                    ..Default::default()
                },
            )
            .await?;
        let part = NewOrderPart {
            stock_item_id: stock.id,
            service_point_id: None,
            quantity: 1,
            request_key: "part".into(),
        };
        let returned = NewOrderPart {
            request_key: "returned".into(),
            ..part.clone()
        };
        let parts = c
            .add_order_part(&author, order.id, returned.clone())
            .await?;
        c.return_order_part(&author, order.id, parts.parts[0].id)
            .await?;
        c.add_order_part(&author, order.id, part.clone()).await?;

        let other = c
            .create_stock_item(
                &author,
                NewStockItem {
                    name: "Кабель".into(),
                    quantity: 2,
                    ..Default::default()
                },
            )
            .await?;
        let writeoff: mw_core::StockOperationCommand = serde_json::from_value(serde_json::json!({
            "version":other.version, "request_key":"damage", "note":"",
            "operation":{"kind":"damage","lot":{"point_id":0,"quantity":1,"unit_price":1700}}
        }))
        .unwrap();
        c.post_stock_operation(&author, other.id, writeoff.clone())
            .await?;
        assert!(
            c.post_stock_operation(&admin(), other.id, writeoff.clone())
                .await
                .is_err()
        );

        c.merge_users(&author, merge(&keep, &[&a], Some("обновлённый")))
            .await?;
        assert!(matches!(
            c.authenticate(&old_token).await,
            Err(CoreError::Unauthenticated)
        ));
        assert!(matches!(
            c.login(&a.login, "тест2", "").await,
            Err(CoreError::InvalidCredentials)
        ));
        let token = c.login(&keep.login, "обновлённый", "").await?.token;
        let actor = c.authenticate(&token).await?;
        assert_eq!(c.post_cash(&actor, expense).await?, expense_id);
        assert_eq!(
            c.post_stock_operation(&actor, other.id, writeoff)
                .await?
                .quantity,
            1
        );
        let cash = c.cash_book(&actor, &Default::default()).await?;
        assert_eq!(cash.total, 2);
        assert_eq!(cash.items.len(), 2, "{}", t.label);
        assert!(cash.items.iter().all(|l| l.employee == "Витя"));
        let received = c.get_order(&actor, order.id).await?.received_by.unwrap();
        assert_eq!(
            (received.user_id, received.name.as_str()),
            (Some(keep.id), "Витя")
        );
        let after = c.assignment(&actor, task.id).await?;
        assert_eq!(
            (after.author_id, after.author_name.as_str()),
            (Some(keep.id), "Витя")
        );
        assert_eq!(after.version, task.version + 1);
        assert_eq!(after.assignees[0].id, keep.id);
        assert_eq!(
            c.add_order_comment(&actor, order.id, comment).await?.id,
            row.id
        );
        assert_eq!(
            c.add_order_payment(&actor, order.id, payment).await?,
            payments
        );
        for request in [part, returned] {
            assert_eq!(
                c.add_order_part(&actor, order.id, request)
                    .await?
                    .parts
                    .len(),
                1
            );
        }
        assert_eq!(c.get_stock_item(&actor, stock.id).await?.quantity, 2);
    }
    Ok(())
}

#[tokio::test]
async fn imported_orders_and_import_links_follow_the_survivor() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        c.import_bundle(&admin(), sample_bundle(), ImportMode::IntoEmpty)
            .await?;
        let users = c.list_users(&admin()).await?;
        let find = |name| users.iter().find(|u| u.display_name == name).unwrap();
        let keep = find("Олег");
        let boss = find("Ирина");
        let master = find("Петров");
        let mut req = merge(keep, &[boss, master], Some("проверочный"));
        req.role = Some(choice(c, "Администратор").await);
        let updated = c.merge_users(&admin(), req).await?;
        assert_eq!(updated.role_id, boss.role_id);
        assert_eq!(user_scheme(c, &keep.login).await, "argon2");
        assert_eq!(
            legacy_target(c, "Users", "1").await,
            Some(("users".into(), keep.id))
        );
        assert_eq!(c.settings().default_master_user_id, Some(keep.id));
        for id in [5, 6, 10] {
            let order = c.get_order(&admin(), id).await?;
            assert_eq!(
                (order.master_user_id, order.master.as_str()),
                (Some(keep.id), "Олег")
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn cancel_buyout_restores_merged_master() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let keep = employee(c, "Антон", "Мастер", "").await;
        let original = employee(c, "Антон К", "Мастер", "").await;
        let o = create_order_with(&t, |o| o.master_user_id = Some(original.id)).await;
        c.issue_order_with(
            &a,
            o.id,
            o.version,
            settlements::buyout_request(Money::ZERO, None),
        )
        .await?;
        c.merge_users(&a, merge(&keep, &[&original], None)).await?;
        let current = c.get_order(&a, o.id).await?;
        let back = c
            .resolve_order_settlement(
                &a,
                o.id,
                current.version,
                mw_core::SettlementRequest {
                    kind: mw_core::SettlementAction::CancelBuyout,
                    reason: "Отказ".into(),
                    amount: None,
                    expected_paid: Money::ZERO,
                    expected_decision: current.settlement.unwrap().decision_id,
                },
            )
            .await?;
        assert_eq!(back.master_user_id, Some(keep.id));
        assert_eq!(back.master, keep.display_name);
    }
    Ok(())
}

async fn rate(core: &Core, user: &User, percent: u8, version: i64) -> Result<(), CoreError> {
    core.change_master_rate(
        &admin(),
        Some(user.id),
        mw_core::MasterRateChange {
            version,
            effective_at: None,
            percent: Some(percent),
            delete: false,
            confirm_past: false,
        },
    )
    .await?;
    Ok(())
}

async fn priced_order(
    core: &Core,
    master: &User,
    brand: &str,
) -> Result<mw_core::Order, CoreError> {
    let order = core
        .create_order(
            &admin(),
            mw_core::NewOrder {
                brand: brand.into(),
                master_user_id: Some(master.id),
                prepayment: Money::from_rubles(1000),
                request_key: Some(uuid::Uuid::new_v4().to_string()),
                ..sample_new_order()
            },
        )
        .await?;
    core.update_order(
        &admin(),
        order.id,
        order.version,
        mw_core::OrderPatch {
            final_price: Some(Some(Money::from_rubles(1000))),
            work_done: Some("Замена экрана".into()),
            ..Default::default()
        },
    )
    .await
}

async fn check_pay(core: &Core, brand: &str, rubles: i64) -> Result<(), CoreError> {
    let totals = core
        .order_report(
            &admin(),
            &mw_core::ReportFilter {
                brand: Some(brand.into()),
                ..Default::default()
            },
        )
        .await?
        .totals;
    assert_eq!(totals.orders, 1, "{brand}");
    assert_eq!(totals.master_pay, Money::from_rubles(rubles), "{brand}");
    Ok(())
}

#[tokio::test]
async fn merge_keeps_issue_rates_until_reassignment_or_new_issue() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let original = employee(c, "Антон К", "Мастер", "").await;
        let keep = employee(c, "Антон", "Мастер", "").await;
        let other = employee(c, "Мария", "Мастер", "").await;
        rate(c, &original, 40, 0).await?;
        rate(c, &keep, 60, 0).await?;
        rate(c, &other, 35, 0).await?;
        let first = priced_order(c, &original, "Первый").await?;
        let second = priced_order(c, &keep, "Второй").await?;
        let third = priced_order(c, &original, "Третий").await?;
        let issued = c.issue_order(a, first.id, first.version).await?;
        c.issue_order(a, second.id, second.version).await?;
        c.issue_order(a, third.id, third.version).await?;
        t.clock.advance(chrono::Duration::minutes(10));
        rate(c, &original, 45, 1).await?;
        rate(c, &keep, 65, 1).await?;
        rate(c, &other, 30, 1).await?;
        c.merge_users(a, merge(&keep, &[&original], None)).await?;
        check_pay(c, "Первый", 400).await?;
        check_pay(c, "Второй", 600).await?;

        let moved = c.get_order(a, first.id).await?;
        let corrected = c
            .update_order(
                a,
                first.id,
                moved.version,
                mw_core::OrderPatch {
                    issued_at: Some(Some(c.now())),
                    ..Default::default()
                },
            )
            .await?;
        check_pay(c, "Первый", 450).await?;
        let third = c.get_order(a, third.id).await?;
        c.update_order(
            a,
            third.id,
            third.version,
            mw_core::OrderPatch {
                master_user_id: Some(Some(other.id)),
                ..Default::default()
            },
        )
        .await?;
        check_pay(c, "Третий", 350).await?;

        let back = c
            .change_status(a, first.id, corrected.version, first.status_id)
            .await?;
        let restored = c
            .change_status_with(a, first.id, back.version, issued.status_id, false)
            .await?;
        check_pay(c, "Первый", 450).await?;
        let back = c
            .change_status(a, first.id, restored.version, first.status_id)
            .await?;
        t.clock.advance(chrono::Duration::minutes(10));
        rate(c, &keep, 70, 2).await?;
        let reissued = c.issue_order(a, first.id, back.version).await?;
        assert_eq!(reissued.issued_at, corrected.issued_at);
        check_pay(c, "Первый", 650).await?;
    }
    Ok(())
}

#[tokio::test]
async fn repeated_merge_preserves_general_rule_and_only_archives_issued_orders()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let original = employee(c, "Антон К", "Мастер", "").await;
        let middle = employee(c, "Антон", "Мастер", "").await;
        let keep = employee(c, "Антон П", "Мастер", "").await;
        rate(c, &middle, 60, 0).await?;
        rate(c, &keep, 70, 0).await?;
        let initial = priced_order(c, &original, "Общая").await?;
        let removed = priced_order(c, &middle, "Удалённый").await?;
        let waiting = priced_order(c, &original, "В работе").await?;
        let issue_time = c.now();
        c.issue_order(a, initial.id, initial.version).await?;
        let removed = c.issue_order(a, removed.id, removed.version).await?;
        c.delete_order(a, removed.id, removed.version).await?;
        let middle = c.merge_users(a, merge(&middle, &[&original], None)).await?;
        c.merge_users(a, merge(&keep, &[&middle], None)).await?;
        use mw_db::entity::{order_rate_source, setting};
        use sea_orm::EntityTrait;
        let sources = order_rate_source::Entity::find().all(c.db()).await?;
        assert_eq!(sources.len(), 2);
        assert!(sources.iter().any(|s| s.order_id == removed.id));
        assert!(
            setting::Entity::find_by_id(format!("master_rates:{}", middle.id))
                .one(c.db())
                .await?
                .is_none()
        );
        t.clock.advance(chrono::Duration::minutes(10));
        c.change_master_rate(
            a,
            None,
            mw_core::MasterRateChange {
                version: 0,
                effective_at: Some(issue_time),
                percent: Some(43),
                delete: false,
                confirm_past: true,
            },
        )
        .await?;
        check_pay(c, "Общая", 430).await?;
        let waiting = c.get_order(a, waiting.id).await?;
        c.issue_order(a, waiting.id, waiting.version).await?;
        check_pay(c, "В работе", 700).await?;
    }
    Ok(())
}

#[tokio::test]
async fn archived_rates_survive_transfer_and_disappear_on_replace() -> Result<(), CoreError> {
    for ((backend, target), t) in mw_db::testing::all_backends_up_to(0)
        .await
        .into_iter()
        .zip(cores().await)
    {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("мастерская");
        let copy = root.path().join("копия");
        let server = root.path().join("сервер");
        std::fs::create_dir(&data).unwrap();
        std::fs::create_dir(&server).unwrap();
        // Во время замены базы VACUUM INTO открывает второе соединение SQLite.
        let target = if backend == "sqlite" {
            mw_db::connect(&mw_db::sqlite_url(&root.path().join("mywork.db"))).await?
        } else {
            target
        };
        let c = t.core.with_attachments_dir(data);
        let a = &admin();
        let original = employee(&c, "Антон К", "Мастер", "").await;
        let keep = employee(&c, "Антон", "Мастер", "").await;
        rate(&c, &original, 40, 0).await?;
        rate(&c, &keep, 60, 0).await?;
        let order = priced_order(&c, &original, "Старый").await?;
        c.issue_order(a, order.id, order.version).await?;
        c.merge_users(a, merge(&keep, &[&original], None)).await?;
        c.export_workshop(a, &copy).await?;
        let verified = Core::verify_transfer_package(&copy).await?;
        let db = mw_db::connect(&mw_db::sqlite_url(&copy.join("mywork.db"))).await?;
        let package = Core::open(db, t.clock.clone(), "UTC")
            .await?
            .with_attachments_dir(copy);
        package
            .transfer_verified_workshop(a, &target, &server, verified)
            .await?;
        let restored = Core::open(target, t.clock, "UTC").await?;
        check_pay(&restored, "Старый", 400).await?;
        restored
            .import_bundle(
                a,
                sample_bundle(),
                ImportMode::Replace {
                    backup_dir: server.join("backups").join("before"),
                    attachments_dir: server.join("attachments"),
                },
            )
            .await?;
        use mw_db::entity::{order_rate_source, setting};
        use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
        assert!(
            order_rate_source::Entity::find()
                .one(restored.db())
                .await?
                .is_none()
        );
        assert!(
            setting::Entity::find()
                .filter(setting::Column::Key.starts_with("master_rates:"))
                .one(restored.db())
                .await?
                .is_none(),
            "{backend}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn cancel_buyout_restores_the_original_issue_rate_across_merges() -> Result<(), CoreError> {
    use mw_domain::status::StatusKind;

    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let technician = employee(c, "Антон К", "Мастер", "").await;
        let keep = employee(c, "Антон", "Мастер", "").await;
        let other = employee(c, "Мария", "Мастер", "").await;
        rate(c, &technician, 40, 0).await?;
        rate(c, &keep, 70, 0).await?;
        rate(c, &other, 60, 0).await?;
        let same = priced_order(c, &technician, "Тот же мастер").await?;
        let changed = priced_order(c, &other, "Другой мастер").await?;
        let fresh = priced_order(c, &technician, "Без выдачи").await?;
        let target = priced_order(c, &keep, "Оставшийся мастер").await?;
        let original = employee(c, "Антон П", "Мастер", "").await;
        let old = employee(c, "Антон Е", "Мастер", "").await;
        let general = employee(c, "Антон А", "Мастер", "").await;
        rate(c, &original, 30, 0).await?;
        rate(c, &old, 20, 0).await?;
        let previous = priced_order(c, &original, "Два дубля").await?;
        let archived = priced_order(c, &old, "Архив до выкупа").await?;
        let default = priced_order(c, &general, "Общая ставка").await?;
        let cases = [
            (&same, technician.id),
            (&changed, technician.id),
            (&target, technician.id),
            (&previous, technician.id),
            (&archived, other.id),
            (&default, other.id),
            (&fresh, technician.id),
        ];
        for (order, _) in cases {
            if order.id != fresh.id {
                c.issue_order(a, order.id, order.version).await?;
            }
        }
        let keep = c.merge_users(a, merge(&keep, &[&old], None)).await?;
        for (order, buyer) in cases {
            let current = c.get_order(a, order.id).await?;
            let version = if order.id == fresh.id {
                current.version
            } else {
                c.change_status(a, order.id, current.version, order.status_id)
                    .await?
                    .version
            };
            let mut buyout = settlements::buyout_request(order.paid, Some(buyer));
            buyout.expected_paid = Some(order.paid);
            buyout.payment = None;
            c.issue_order_with(a, order.id, version, buyout).await?;
        }
        let middle = c
            .merge_users(a, merge(&keep, &[&technician, &original, &general], None))
            .await?;
        check_pay(c, "Оставшийся мастер", 400).await?;
        check_pay(c, "Архив до выкупа", 600).await?;
        let last = employee(c, "Антон С", "Мастер", "").await;
        rate(c, &last, 80, 0).await?;
        c.merge_users(a, merge(&last, &[&middle], None)).await?;
        for (order, _) in cases {
            let current = c.get_order(a, order.id).await?;
            let back = c
                .resolve_order_settlement(
                    a,
                    current.id,
                    current.version,
                    mw_core::SettlementRequest {
                        kind: mw_core::SettlementAction::CancelBuyout,
                        reason: "Клиент забрал устройство".into(),
                        amount: None,
                        expected_paid: current.paid,
                        expected_decision: current.settlement.unwrap().decision_id,
                    },
                )
                .await?;
            assert_eq!(back.issued_at.is_some(), order.id != fresh.id);
        }
        // Смена вида статуса включает заказы в отчёт без оформления новой выдачи.
        c.update_status(
            a,
            same.status_id,
            mw_core::StatusPatch {
                kind: Some(StatusKind::Issued),
                ..Default::default()
            },
        )
        .await?;
        check_pay(c, "Тот же мастер", 400).await?;
        let fresh = c.get_order(a, fresh.id).await?;
        c.update_order(
            a,
            fresh.id,
            fresh.version,
            mw_core::OrderPatch {
                issued_at: Some(Some(c.now())),
                ..Default::default()
            },
        )
        .await?;
        check_pay(c, "Без выдачи", 800).await?;
        check_pay(c, "Другой мастер", 600).await?;
        check_pay(c, "Оставшийся мастер", 700).await?;
        check_pay(c, "Два дубля", 300).await?;
        check_pay(c, "Архив до выкупа", 200).await?;
        check_pay(c, "Общая ставка", 500).await?;
        c.update_status(
            a,
            same.status_id,
            mw_core::StatusPatch {
                kind: Some(StatusKind::Ready),
                ..Default::default()
            },
        )
        .await?;
        let back = c.get_order(a, archived.id).await?;
        c.issue_order(a, archived.id, back.version).await?;
        check_pay(c, "Архив до выкупа", 800).await?;
    }
    Ok(())
}
