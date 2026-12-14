//! Объединение сотрудников, в том числе дублей после импорта MyWork 2.
#![allow(clippy::unwrap_used)]
mod common;

use common::*;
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
