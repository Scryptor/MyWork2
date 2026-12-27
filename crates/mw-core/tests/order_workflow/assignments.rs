#![allow(clippy::unwrap_used)]

use crate::common::{actor_with, admin, cores, count_audit, make_master};
use chrono::Duration;
use mw_core::{
    Actor, AssignmentFilter, AssignmentMark, AssignmentNoticeUpdate, AssignmentPeriod,
    AssignmentScope, Core, CoreError, NewAssignment, PageRequest, UserPatch,
};
use mw_domain::permission::{Permission, PermissionSet};

async fn employee(core: &Core, name: &str, role: &str) -> Actor {
    let password = "тестовый-пароль";
    core.create_user(
        &admin(),
        mw_core::NewUser {
            login: name.to_owned(),
            display_name: name.to_owned(),
            role_id: crate::common::role_id_by_name(core, role).await,
            password: password.into(),
            can_sign_in: true,
            is_master: false,
        },
    )
    .await
    .unwrap();
    let session = core.login(name, password, "Тест поручений").await.unwrap();
    core.authenticate(&session.token).await.unwrap()
}

fn team(title: &str) -> NewAssignment {
    NewAssignment {
        title: title.into(),
        whole_team: true,
        ..Default::default()
    }
}

async fn listed(core: &Core, actor: &Actor, filter: AssignmentFilter) -> Vec<i64> {
    core.list_assignments(actor, &filter, PageRequest::default())
        .await
        .unwrap()
        .items
        .into_iter()
        .map(|a| a.id)
        .collect()
}

#[tokio::test]
async fn one_card_is_shared_by_the_assignees_and_updates_merge() {
    for t in cores().await {
        let c = &t.core;
        let anna = employee(c, "Анна", "Администратор").await;
        let ilya = employee(c, "Илья", "Мастер").await;
        let third = employee(c, "Егор", "Мастер").await;
        let ids = vec![anna.user_id().unwrap(), ilya.user_id().unwrap()];
        let a = c
            .create_assignment(
                &admin(),
                NewAssignment {
                    title: " Курьер ".into(),
                    assignee_ids: ids.clone(),
                    steps: vec![" Коробки ".into(), "Накладная".into()],
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(a.title, "Курьер");
        assert_eq!(a.author_name, admin().name());
        assert_eq!(a.assignees.iter().map(|p| p.id).collect::<Vec<_>>(), ids);
        assert!(a.can_complete);
        for actor in [&anna, &ilya] {
            assert_eq!(listed(c, actor, AssignmentFilter::default()).await, [a.id]);
        }
        assert!(
            listed(c, &third, AssignmentFilter::default())
                .await
                .is_empty()
        );
        assert!(!c.assignment(&third, a.id).await.unwrap().can_complete);
        let refusal = c
            .set_assignment_step(&third, a.id, 0, AssignmentMark { done: true })
            .await
            .unwrap_err();
        assert_eq!(
            refusal.to_string(),
            "Отмечать выполнение могут автор и исполнители поручения"
        );
        assert!(
            c.set_assignment_done(&anna, a.id, AssignmentMark { done: true })
                .await
                .is_err()
        );
        let mark = AssignmentMark { done: true };
        let (first, second) = tokio::join!(
            c.set_assignment_step(&anna, a.id, 0, mark),
            c.set_assignment_step(&ilya, a.id, 1, mark)
        );
        first.unwrap();
        second.unwrap();
        let card = c.assignment(&anna, a.id).await.unwrap();
        assert!(card.done && card.steps.iter().all(|s| s.done));
        assert_eq!(card.steps[0].title, "Коробки");
        assert_eq!(card.version, a.version + 2);
        let same = c.set_assignment_step(&ilya, a.id, 1, mark).await.unwrap();
        assert_eq!(same, card);
        assert_eq!(count_audit(c, "assignment.progress").await, 2);
        let reopened = c
            .set_assignment_step(&anna, a.id, 0, AssignmentMark { done: false })
            .await
            .unwrap();
        assert!(!reopened.done && reopened.steps[1].done);
    }
}

#[tokio::test]
async fn scopes_periods_and_pages_include_team_work_and_respect_enterprise_time() {
    for t in cores().await {
        let c = &t.core;
        let anna = employee(c, "Анна", "Администратор").await;
        let ilya = employee(c, "Илья", "Мастер").await;
        // В Москве уже следующий день, хотя по UTC ещё 21:00.
        t.clock.advance(Duration::hours(12));
        c.update_settings(
            &admin(),
            mw_core::SettingsPatch {
                timezone: Some("Europe/Moscow".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let now = c.now();
        let late = c
            .create_assignment(
                &anna,
                NewAssignment {
                    due_at: Some(now - Duration::days(1)),
                    urgent: true,
                    ..team("Вчера")
                },
            )
            .await
            .unwrap();
        let today = c
            .create_assignment(
                &ilya,
                NewAssignment {
                    title: "Сегодня".into(),
                    assignee_ids: vec![anna.user_id().unwrap()],
                    due_at: Some(now + Duration::minutes(5)),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let other = c
            .create_assignment(
                &admin(),
                NewAssignment {
                    title: "Потом".into(),
                    assignee_ids: vec![ilya.user_id().unwrap()],
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(
            listed(c, &anna, AssignmentFilter::default()).await,
            [late.id, today.id]
        );
        assert_eq!(
            listed(c, &admin(), AssignmentFilter::default()).await,
            [late.id]
        );
        let given = AssignmentFilter {
            scope: AssignmentScope::Given,
            ..Default::default()
        };
        assert_eq!(listed(c, &admin(), given).await, [other.id]);
        assert_eq!(listed(c, &anna, given).await, [late.id]);
        let all = AssignmentFilter {
            scope: AssignmentScope::All,
            ..Default::default()
        };
        let page = c
            .list_assignments(
                &anna,
                &all,
                PageRequest {
                    limit: 1,
                    offset: 1,
                },
            )
            .await
            .unwrap();
        assert_eq!((page.total, page.items[0].id), (3, today.id));
        assert_eq!(
            listed(
                c,
                &anna,
                AssignmentFilter {
                    period: AssignmentPeriod::Today,
                    ..all
                }
            )
            .await,
            [today.id]
        );
        assert_eq!(
            listed(
                c,
                &anna,
                AssignmentFilter {
                    urgent: true,
                    ..all
                }
            )
            .await,
            [late.id]
        );
        assert!(late.overdue && !late.today && today.today && !today.overdue);
        t.clock.advance(Duration::minutes(6));
        assert_eq!(
            listed(
                c,
                &anna,
                AssignmentFilter {
                    period: AssignmentPeriod::Overdue,
                    ..all
                }
            )
            .await,
            [late.id, today.id]
        );
        let closed = c
            .set_assignment_done(&ilya, late.id, AssignmentMark { done: true })
            .await
            .unwrap();
        assert!(closed.done && !closed.overdue && !closed.today);
        assert_eq!(
            listed(
                c,
                &anna,
                AssignmentFilter {
                    period: AssignmentPeriod::Overdue,
                    ..all
                }
            )
            .await,
            [today.id]
        );
    }
}

#[tokio::test]
async fn permission_and_recipient_validation_prevent_partial_creation() {
    for t in cores().await {
        let c = &t.core;
        let denied = actor_with(&[Permission::OrdersEdit]);
        assert!(matches!(
            c.assignment_people(&denied).await,
            Err(CoreError::Forbidden(_))
        ));
        assert!(matches!(
            c.list_assignments(
                &denied,
                &AssignmentFilter::default(),
                PageRequest::default()
            )
            .await,
            Err(CoreError::Forbidden(_))
        ));
        assert!(matches!(
            c.create_assignment(&denied, team("Дело")).await,
            Err(CoreError::Forbidden(_))
        ));
        assert!(matches!(
            c.assignment_notice(&denied).await,
            Err(CoreError::Forbidden(_))
        ));
        let id = make_master(c, "Сотрудник").await;
        let owner = actor_with(&[Permission::AssignmentsUse]);
        assert!(
            c.assignment_people(&owner)
                .await
                .unwrap()
                .iter()
                .any(|e| e.id == id)
        );
        let user = c
            .list_users(&admin())
            .await
            .unwrap()
            .into_iter()
            .find(|u| u.id == id)
            .unwrap();
        c.update_user(
            &admin(),
            id,
            user.version,
            UserPatch {
                active: Some(false),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert!(
            !c.assignment_people(&owner)
                .await
                .unwrap()
                .iter()
                .any(|e| e.id == id)
        );
        for n in [
            team("  "),
            NewAssignment {
                title: "Никому".into(),
                ..Default::default()
            },
            NewAssignment {
                assignee_ids: vec![id],
                ..team("Два способа")
            },
            NewAssignment {
                title: "Неактивный".into(),
                assignee_ids: vec![id],
                ..Default::default()
            },
            NewAssignment {
                steps: vec![" ".into()],
                ..team("Пустой шаг")
            },
        ] {
            assert!(matches!(
                c.create_assignment(&owner, n).await,
                Err(CoreError::Validation(_))
            ));
        }
        assert_eq!(count_audit(c, "assignment.create").await, 0);
        assert!(
            listed(c, &owner, AssignmentFilter::default())
                .await
                .is_empty()
        );
        let task = c.create_assignment(&owner, team("Курьер")).await.unwrap();
        let checklist = c
            .create_assignment(
                &owner,
                NewAssignment {
                    steps: vec!["Проверить".into()],
                    ..team("Выдача")
                },
            )
            .await
            .unwrap();
        let mark = AssignmentMark { done: true };
        assert!(matches!(
            c.set_assignment_done(&denied, task.id, mark).await,
            Err(CoreError::Forbidden(Permission::AssignmentsUse))
        ));
        assert!(matches!(
            c.set_assignment_step(&denied, checklist.id, 0, mark).await,
            Err(CoreError::Forbidden(Permission::AssignmentsUse))
        ));
        let before = c.assignment_notice(&owner).await.unwrap();
        let notice = AssignmentNoticeUpdate {
            version: before.version,
            text: "Изменение".into(),
        };
        assert!(matches!(
            c.set_assignment_notice(&denied, notice).await,
            Err(CoreError::Forbidden(Permission::AssignmentsUse))
        ));
        for original in [task, checklist] {
            assert_eq!(c.assignment(&owner, original.id).await.unwrap(), original);
        }
        assert_eq!(c.assignment_notice(&owner).await.unwrap(), before);
        assert_eq!(count_audit(c, "assignment.progress").await, 0);
        assert_eq!(count_audit(c, "assignment.notice").await, 0);
    }
}

#[tokio::test]
async fn shared_notice_checks_version_and_empty_text_unpins_it() {
    for t in cores().await {
        let c = &t.core;
        let user = admin();
        let initial = c.assignment_notice(&user).await.unwrap();
        let note = c
            .set_assignment_notice(
                &user,
                AssignmentNoticeUpdate {
                    version: initial.version,
                    text: " Курьер в 15:00 ".into(),
                },
            )
            .await
            .unwrap();
        assert_eq!(note.text, "Курьер в 15:00");
        assert_eq!(
            c.set_assignment_notice(
                &user,
                AssignmentNoticeUpdate {
                    version: initial.version,
                    text: note.text.clone()
                }
            )
            .await
            .unwrap(),
            note
        );
        assert!(matches!(
            c.set_assignment_notice(
                &user,
                AssignmentNoticeUpdate {
                    version: initial.version,
                    text: "Другое".into()
                }
            )
            .await,
            Err(CoreError::Conflict { .. })
        ));
        let cleared = c
            .set_assignment_notice(
                &user,
                AssignmentNoticeUpdate {
                    version: note.version,
                    text: String::new(),
                },
            )
            .await
            .unwrap();
        assert!(cleared.text.is_empty());
        assert_eq!(count_audit(c, "assignment.notice").await, 2);
    }
}

#[tokio::test]
async fn choosing_and_saving_recheck_whether_the_employee_can_receive_the_assignment() {
    for t in cores().await {
        let c = &t.core;
        let local = admin();
        let no_login = make_master(c, "Без входа").await;
        let assigned = |id| NewAssignment {
            title: "Принять поставку".into(),
            assignee_ids: vec![id],
            ..Default::default()
        };
        assert!(
            c.assignment_people(&local)
                .await
                .unwrap()
                .iter()
                .any(|p| p.id == no_login)
        );
        let old = c
            .create_assignment(&local, assigned(no_login))
            .await
            .unwrap();
        let owner = employee(c, "Анна", "Администратор").await;
        let worker = employee(c, "Илья", "Мастер").await;
        let id = worker.user_id().unwrap();
        let people = c.assignment_people(&owner).await.unwrap();
        assert!(
            !people.iter().any(|p| p.id == no_login),
            "В персональном режиме нужен пользователь со входом"
        );
        assert!(people.iter().any(|p| p.id == id));
        assert!(
            c.create_assignment(&owner, assigned(no_login))
                .await
                .is_err()
        );
        assert_eq!(
            c.assignment(&owner, old.id).await.unwrap().assignees[0].id,
            no_login
        );
        let role = c
            .create_role(
                &owner,
                mw_core::NewRole {
                    name: "Без доски".into(),
                    permissions: PermissionSet::empty(),
                },
            )
            .await
            .unwrap();
        let user = c
            .list_users(&owner)
            .await
            .unwrap()
            .into_iter()
            .find(|u| u.id == id)
            .unwrap();
        c.update_user(
            &owner,
            id,
            user.version,
            UserPatch {
                role_id: Some(role.id),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert!(
            !c.assignment_people(&owner)
                .await
                .unwrap()
                .iter()
                .any(|p| p.id == id)
        );
        crate::common::assert_validation(
            c.create_assignment(&owner, assigned(id)).await,
            &[("assignee_ids", "unavailable")],
        );
    }
}

#[test]
fn typescript_allows_the_same_minimal_creation_as_json() {
    use ts_rs::TS;
    let declaration = NewAssignment::decl(&ts_rs::Config::new());
    for name in ["whole_team", "assignee_ids", "urgent", "steps", "note"] {
        assert!(
            declaration.contains(&format!("{name}?:")),
            "{name}: {declaration}"
        );
    }
}
