use crate::common::{self, *};
use chrono::{Duration, NaiveDateTime};
use mw_core::{CoreError, LegacyWarrantyCase, OrderPatch, PageRequest};
use mw_domain::permission::Permission;
use mw_domain::status::StatusKind;
use sea_orm::{ActiveModelTrait, Set};
use serde_json::json;

fn visibility(audit_id: i64, hidden: bool) -> OrderPatch {
    OrderPatch {
        status_visibility: Some(mw_core::StatusVisibilityPatch { audit_id, hidden }),
        ..Default::default()
    }
}

#[tokio::test]
async fn hiding_a_transition_preserves_history_dates_and_payments_and_is_reversible()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let editor = actor_with(&[Permission::OrdersEdit, Permission::OrderDatesEdit]);
        let order = c
            .create_order(
                &admin(),
                mw_core::NewOrder {
                    prepayment: mw_domain::money::Money::from_rubles(125),
                    request_key: Some("paid-history".into()),
                    ..sample_new_order()
                },
            )
            .await?;
        let id = order.id;
        t.clock.advance(Duration::minutes(10));
        let second = c
            .change_status(
                &admin(),
                id,
                order.version,
                status_id_by_name(c, "Согласовано").await,
            )
            .await?;
        let audit_id = c
            .order_history(&editor, id, Default::default())
            .await?
            .items[0]
            .id;
        t.clock.advance(Duration::minutes(5));
        let third = c
            .change_status(
                &admin(),
                id,
                second.version,
                status_id_by_name(c, "Готов").await,
            )
            .await?;
        let corrected = c
            .update_order(
                &editor,
                id,
                third.version,
                OrderPatch {
                    status_date: Some(mw_core::StatusDatePatch {
                        audit_id,
                        at: order.received_at + Duration::minutes(8),
                    }),
                    ..Default::default()
                },
            )
            .await?;
        let history = c.order_history(&editor, id, Default::default()).await?;
        let payments = c.list_order_payments(&admin(), id).await?.payments;
        let last = status_changed_at(c, id).await;
        t.clock.advance(Duration::minutes(1));
        let hidden = c
            .update_order(&editor, id, corrected.version, visibility(audit_id, true))
            .await?;
        assert_eq!(hidden.version, corrected.version + 1);
        assert_eq!(hidden.hidden_status_ids, [audit_id]);
        assert_eq!(hidden, c.get_order(&admin(), id).await?);
        assert_eq!(hidden.status_dates, corrected.status_dates);
        assert_eq!(hidden.status_id, third.status_id);
        assert_eq!(hidden.paid, order.paid);
        assert_eq!(
            hidden,
            c.update_order(&editor, id, corrected.version, visibility(audit_id, true))
                .await?
        );
        assert_eq!(count_audit(c, "order.status_visibility").await, 1);
        // Справочник изменился после скрытия, восстановление должно остаться доступно.
        mw_db::entity::status::ActiveModel {
            id: Set(second.status_id),
            warranty_intake: Set(true),
            ..Default::default()
        }
        .update(c.db())
        .await?;
        let restored = c
            .update_order(&editor, id, hidden.version, visibility(audit_id, false))
            .await?;
        assert_eq!(
            restored,
            mw_core::Order {
                version: hidden.version + 1,
                updated_at: c.now(),
                ..corrected
            }
        );
        assert_eq!(last, status_changed_at(c, id).await);
        assert_eq!(
            payments,
            c.list_order_payments(&admin(), id).await?.payments
        );
        let after = c.order_history(&editor, id, Default::default()).await?;
        assert_eq!(&after.items[2..], &history.items);
        for (row, hidden) in after.items.iter().zip([false, true]) {
            assert_eq!(row.action, "order.status_visibility");
            assert_eq!(row.user_name, "Тест");
            assert_eq!(
                row.details,
                Some(json!({"audit_id":audit_id,"hidden":hidden,
                "from":order.status_id, "to":second.status_id}))
            );
        }
        assert_validation(
            c.update_order(&editor, id, restored.version, visibility(audit_id, true))
                .await,
            &[("status_visibility", "invalid")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn visibility_rejects_ambiguous_financial_and_handoff_events() -> Result<(), CoreError> {
    use mw_db::entity::audit_log;
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let issued = issued_order(&t).await?;
        let id = issued.id;
        let prev = status_id_by_kind(c, StatusKind::Diagnostics).await;
        let back = c
            .undo_issue(&a, id, issued.version, prev, issued.version)
            .await?;
        let mut protected = c
            .order_history(&a, id, Default::default())
            .await?
            .items
            .into_iter()
            .map(|e| e.id)
            .collect::<Vec<_>>();
        let valid = json!({"from":prev, "to":status_id_by_kind(c, StatusKind::Ready).await,
            "from_kind":"diagnostics", "to_kind":"ready", "from_issued":false, "to_issued":false, "intent":"edit"});
        for (key, value) in [
            ("intent", json!("issue")),
            ("from_kind", json!("issued")),
            ("to_kind", json!("unknown")),
            ("from_issued", json!(true)),
            ("to_issued", json!(null)),
            ("from", json!(0)),
            ("payment", json!({"amount":100})),
            ("settlement", json!({"kind":"waived"})),
            ("undo_issue_audit_id", json!(12)),
            ("warranty", json!(true)),
        ] {
            let mut data = valid.clone();
            if value.is_null() {
                data.as_object_mut().unwrap().remove(key);
            } else {
                data[key] = value;
            }
            let row = audit_log::ActiveModel {
                at: Set(c.now()),
                user_name: Set("Тест".into()),
                action: Set("order.status_changed".into()),
                order_id: Set(Some(id)),
                summary: Set("Прежняя запись".into()),
                details: Set(Some(data.to_string())),
                ..Default::default()
            }
            .insert(c.db())
            .await?;
            protected.push(row.id);
        }
        let current = c
            .change_status(&a, id, back.version, status_id_by_name(c, "Готов").await)
            .await?;
        for audit_id in protected {
            assert_validation(
                c.update_order(&a, id, current.version, visibility(audit_id, true))
                    .await,
                &[("status_visibility", "invalid")],
            );
        }
        assert_eq!(current, c.get_order(&a, id).await?);
        assert_eq!(count_audit(c, "order.status_visibility").await, 0);
    }
    Ok(())
}

async fn issued_order(t: &TestCore) -> Result<mw_core::Order, CoreError> {
    let o = t.core.create_order(&admin(), sample_new_order()).await?;
    let o = t
        .core
        .update_order(
            &admin(),
            o.id,
            1,
            OrderPatch {
                master_user_id: Some(Some(make_master(&t.core, "Антон").await)),
                work_done: Some("Замена дисплея".into()),
                final_price: Some(Some(mw_domain::money::Money::from_kopecks(100_000))),
                ..Default::default()
            },
        )
        .await?;
    common::settlements::issue_on_credit(&t.core, &admin(), o.id, o.version).await
}

fn case(complaint: &str) -> LegacyWarrantyCase {
    LegacyWarrantyCase {
        complaint: complaint.to_owned(),
        at: None,
    }
}

#[tokio::test]
async fn order_history_needs_no_audit_permission() -> Result<(), CoreError> {
    for t in cores().await {
        let o = t.core.create_order(&admin(), sample_new_order()).await?;
        t.clock.advance(Duration::minutes(5));
        let ready = status_id_by_kind(&t.core, StatusKind::Ready).await;
        t.core.change_status(&admin(), o.id, 1, ready).await?;
        let editor = actor_with(&[Permission::OrdersEdit]);
        let page = t
            .core
            .order_history(&editor, o.id, PageRequest::default())
            .await?;
        assert_eq!(page.total, 2, "{}", t.label);
        assert_eq!(page.items[0].action, "order.status_changed");
        assert_eq!(page.items[1].action, "order.created");
        let first = t
            .core
            .order_history(
                &editor,
                o.id,
                PageRequest {
                    limit: 1,
                    offset: 1,
                },
            )
            .await?;
        assert_eq!(first.items.len(), 1);
        assert_eq!(first.items[0].action, "order.created");
        assert!(matches!(
            t.core.list_audit(&editor, &Default::default(), 50, 0).await,
            Err(CoreError::Forbidden(Permission::AuditView))
        ));
        assert!(matches!(
            t.core
                .order_history(&editor, 9999, PageRequest::default())
                .await,
            Err(CoreError::NotFound { .. })
        ));
        assert_validation(
            t.core
                .order_history(
                    &editor,
                    o.id,
                    PageRequest {
                        limit: 0,
                        offset: 0,
                    },
                )
                .await,
            &[("limit", "out_of_range")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn warranty_case_moves_an_issued_order_and_writes_history() -> Result<(), CoreError> {
    for t in cores().await {
        let issued = issued_order(&t).await?;
        let issued_at = issued.issued_at;
        assert!(issued_at.is_some());
        t.clock.advance(Duration::days(3));
        let w = t
            .core
            .accept_legacy_warranty_case(
                &admin(),
                issued.id,
                issued.version,
                case("Снова не заряжается"),
            )
            .await?;
        assert_eq!(
            w.status_id,
            status_id_by_name(&t.core, "Принят по гарантии").await,
            "{}",
            t.label
        );
        assert_eq!(w.issued_at, issued_at);
        assert_eq!(
            status_changed_at(&t.core, w.id).await,
            Some("2026-11-14 09:00:00".to_owned())
        );
        let last = last_audit(&t.core, issued.id).await;
        assert_eq!(last.action, "order.warranty_case");
        assert_eq!(last.summary, "Принят по гарантии: Снова не заряжается");
        assert_eq!(
            last.details,
            Some(serde_json::json!({
                "complaint": "Снова не заряжается",
                "at": "2026-11-14T09:00:00"
            }))
        );
        let summaries = audit_summaries(&t.core, issued.id).await;
        assert!(
            summaries
                .iter()
                .any(|s| s == "Статус: «Выдан» → «Принят по гарантии»")
        );
    }
    Ok(())
}

#[tokio::test]
async fn warranty_case_rejects_wrong_input() -> Result<(), CoreError> {
    for t in cores().await {
        let o = t.core.create_order(&admin(), sample_new_order()).await?;
        assert_validation(
            t.core
                .accept_legacy_warranty_case(&admin(), o.id, o.version, case("Сломалось"))
                .await,
            &[("status", "invalid")],
        );
        let issued = issued_order(&t).await?;
        assert_validation(
            t.core
                .accept_legacy_warranty_case(&admin(), issued.id, issued.version, case("  "))
                .await,
            &[("complaint", "required")],
        );
        assert!(matches!(
            t.core
                .accept_legacy_warranty_case(&actor_with(&[]), issued.id, issued.version, case("x"))
                .await,
            Err(CoreError::Forbidden(Permission::OrdersEdit))
        ));
        assert!(matches!(
            t.core
                .accept_legacy_warranty_case(&admin(), issued.id, issued.version + 5, case("x"))
                .await,
            Err(CoreError::Conflict { .. })
        ));
        let warranty = status_id_by_name(&t.core, "Принят по гарантии").await;
        mw_db::entity::status::ActiveModel {
            id: Set(warranty),
            archived: Set(true),
            ..Default::default()
        }
        .update(t.core.db())
        .await
        .unwrap();
        assert_validation(
            t.core
                .accept_legacy_warranty_case(&admin(), issued.id, issued.version, case("Сломалось"))
                .await,
            &[("status", "invalid")],
        );
    }
    Ok(())
}

/// Жалоба с датой обращения; строки дат заданы в тесте руками.
#[allow(clippy::unwrap_used)]
fn case_on(at: &str) -> LegacyWarrantyCase {
    LegacyWarrantyCase {
        complaint: "Сломалось".to_owned(),
        at: Some(NaiveDateTime::parse_from_str(at, "%Y-%m-%dT%H:%M:%S").unwrap()),
    }
}

#[tokio::test]
async fn handoffs_record_only_real_warranty_cases() -> Result<(), CoreError> {
    use mw_db::entity::order_handoff;
    use sea_orm::{EntityTrait, QueryOrder};
    for t in cores().await {
        let c = &t.core;
        let issued = issued_order(&t).await?;
        let warranty = status_id_by_name(c, "Принят по гарантии").await;
        assert!(
            c.change_status(&admin(), issued.id, issued.version, warranty)
                .await
                .is_err()
        );
        let status = status_id_by_name(c, "Диагностика").await;
        let manual = c
            .change_status(&admin(), issued.id, issued.version, status)
            .await?;
        assert_eq!(manual.received_by, issued.received_by);
        assert_eq!(manual.issued_by, issued.issued_by);
        let restored = c
            .change_status_with(&admin(), issued.id, manual.version, issued.status_id, false)
            .await?;
        t.clock.advance(Duration::days(5));
        let case = case_on("2026-11-12T00:00:00");
        let at = case.at.unwrap();
        let reopened = c
            .accept_legacy_warranty_case(&admin(), issued.id, restored.version, case)
            .await?;
        let rows = order_handoff::Entity::find()
            .order_by_asc(order_handoff::Column::AuditId)
            .all(c.db())
            .await?;
        assert_eq!(
            rows.iter().map(|r| r.kind.as_str()).collect::<Vec<_>>(),
            ["intake", "issue", "warranty"]
        );
        assert_eq!(
            rows[2].audit_id,
            c.order_warranty_cases(&admin(), issued.id).await?[0].id
        );
        assert_eq!(rows[2].at, at);
        assert_eq!(reopened.received_by.unwrap().at, at);
        assert!(reopened.issued_by.is_none());
    }
    Ok(())
}

#[tokio::test]
async fn handoffs_undo_reopens_only_a_warranty_closed_by_that_issue() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let who = admin();
        let order = issued_order(&t).await?;
        let id = order.id;
        let warranty = c
            .accept_legacy_warranty_case(&who, id, order.version, case("Шум"))
            .await?;
        let issued = common::settlements::issue_on_credit(c, &who, id, warranty.version).await?;
        assert!(!c.order_warranty_cases(&who, id).await?[0].active);
        let undone = c
            .undo_issue(&who, id, issued.version, warranty.status_id, issued.version)
            .await?;
        assert!(c.order_warranty_cases(&who, id).await?[0].active);

        // Если выдачу сохранили и вернули заказ в работу, отмена следующей
        // выдачи не должна открыть жалобу, закрытую предыдущей.
        let issued = common::settlements::issue_on_credit(c, &who, id, undone.version).await?;
        let returned = c
            .change_status(
                &who,
                id,
                issued.version,
                status_id_by_kind(c, StatusKind::Ready).await,
            )
            .await?;
        assert!(!c.order_warranty_cases(&who, id).await?[0].active);
        let later = common::settlements::issue_on_credit(c, &who, id, returned.version).await?;
        c.undo_issue(&who, id, later.version, returned.status_id, later.version)
            .await?;
        assert!(!c.order_warranty_cases(&who, id).await?[0].active);
    }
    Ok(())
}

#[tokio::test]
async fn warranty_cases_follow_intake_order_and_stay_closed_after_return_to_work()
-> Result<(), CoreError> {
    for t in cores().await {
        let reader = actor_with(&[]);
        let order = issued_order(&t).await?;
        let id = order.id;
        assert!(t.core.order_warranty_cases(&reader, id).await?.is_empty());
        assert!(matches!(
            t.core.order_warranty_cases(&reader, 9999).await,
            Err(CoreError::NotFound { .. })
        ));

        // Одно и то же время в журнале. День повторного обращения указан вручную с полуночи.
        let first = t
            .core
            .accept_legacy_warranty_case(&admin(), id, order.version, case("Шум"))
            .await?;
        let ready = status_id_by_kind(&t.core, StatusKind::Ready).await;
        let repaired = t
            .core
            .change_status(&admin(), id, first.version, ready)
            .await?;
        let cases = t.core.order_warranty_cases(&reader, id).await?;
        assert_eq!(cases.len(), 1);
        assert!(cases[0].active);
        assert_eq!(cases[0].complaint, "Шум");
        let first_id = cases[0].id;

        let issued =
            common::settlements::issue_on_credit(&t.core, &admin(), id, repaired.version).await?;
        assert!(!t.core.order_warranty_cases(&reader, id).await?[0].active);
        // Обычный возврат в работу не открывает старую жалобу.
        let back = t
            .core
            .change_status(
                &admin(),
                id,
                issued.version,
                status_id_by_kind(&t.core, StatusKind::Ready).await,
            )
            .await?;
        assert!(!t.core.order_warranty_cases(&reader, id).await?[0].active);
        let issued =
            common::settlements::issue_on_credit(&t.core, &admin(), id, back.version).await?;
        let second = case_on("2026-11-11T00:00:00");
        let at = second.at;
        t.core
            .accept_legacy_warranty_case(&admin(), id, issued.version, second)
            .await?;
        let cases = t.core.order_warranty_cases(&reader, id).await?;
        assert_eq!(cases.len(), 2);
        assert_eq!(cases[1].id, first_id);
        assert!(cases[0].id > first_id);
        assert!(cases[0].active && !cases[1].active);
        assert_eq!(cases[0].complaint, "Сломалось");
        assert_eq!(Some(cases[0].at), at);
    }
    Ok(())
}

#[tokio::test]
async fn warranty_cases_keep_the_issue_boundary_after_a_status_kind_edit() -> Result<(), CoreError>
{
    for t in cores().await {
        let order = issued_order(&t).await?;
        let id = order.id;
        let first = t
            .core
            .accept_legacy_warranty_case(&admin(), id, order.version, case("Шум"))
            .await?;
        let other = t
            .core
            .create_status(
                &admin(),
                mw_core::NewStatus {
                    name: "Выдан со склада".into(),
                    kind: StatusKind::Issued,
                    color: "gray".into(),
                },
            )
            .await?;
        let issued = t
            .core
            .issue_order_with(
                &admin(),
                id,
                first.version,
                mw_core::IssueRequest {
                    status_id: Some(other.id),
                    stamp_issued_at: Some(false),
                    expected_paid: Some(first.paid),
                    settlement: Some(mw_core::IssueSettlement {
                        kind: mw_core::IssueDecision::Collectible,
                        reason: None,
                    }),
                    ..Default::default()
                },
            )
            .await?;
        t.core
            .change_status(
                &admin(),
                id,
                issued.version,
                status_id_by_kind(&t.core, StatusKind::Ready).await,
            )
            .await?;
        t.core
            .update_status(
                &admin(),
                other.id,
                mw_core::StatusPatch {
                    kind: Some(StatusKind::Open),
                    ..Default::default()
                },
            )
            .await?;
        assert!(!t.core.order_warranty_cases(&admin(), id).await?[0].active);
    }
    Ok(())
}

#[tokio::test]
async fn warranty_case_day_lies_between_the_issue_and_now() -> Result<(), CoreError> {
    for t in cores().await {
        // Выданы 2026-11-11 в 09:00, обращение — через три дня.
        let first = issued_order(&t).await?;
        let second = issued_order(&t).await?;
        let undated = issued_order(&t).await?;
        let undated = t
            .core
            .update_order(
                &admin(),
                undated.id,
                undated.version,
                OrderPatch {
                    issued_at: Some(None),
                    ..Default::default()
                },
            )
            .await?;
        t.clock.advance(Duration::days(3));
        for at in [
            "2026-11-14T09:00:01",
            "2026-11-15T00:00:00",
            "2026-11-10T23:59:59",
        ] {
            assert_validation(
                t.core
                    .accept_legacy_warranty_case(&admin(), first.id, first.version, case_on(at))
                    .await,
                &[("at", "invalid")],
            );
        }
        // Окно выбирает день: день выдачи годится и с полуночи.
        t.core
            .accept_legacy_warranty_case(
                &admin(),
                first.id,
                first.version,
                case_on("2026-11-11T00:00:00"),
            )
            .await?;
        t.core
            .accept_legacy_warranty_case(
                &admin(),
                second.id,
                second.version,
                case_on("2026-11-14T09:00:00"),
            )
            .await?;
        assert_eq!(
            last_audit(&t.core, second.id).await.details,
            Some(serde_json::json!({ "complaint": "Сломалось", "at": "2026-11-14T09:00:00" })),
            "{}",
            t.label
        );
        // Без даты выдачи проверяется только «не позже сейчас».
        t.core
            .accept_legacy_warranty_case(
                &admin(),
                undated.id,
                undated.version,
                case_on("2026-01-05T00:00:00"),
            )
            .await?;
    }
    Ok(())
}

/// Удалённый заказ отдаётся (`get_order`), поэтому и его история: в ней видно удаление.
#[tokio::test]
async fn history_of_a_deleted_order_shows_the_deletion() -> Result<(), CoreError> {
    for t in cores().await {
        let o = t.core.create_order(&admin(), sample_new_order()).await?;
        t.core.delete_order(&admin(), o.id, 1).await?;
        assert!(t.core.get_order(&admin(), o.id).await?.deleted_at.is_some());
        let page = t
            .core
            .order_history(&admin(), o.id, PageRequest::default())
            .await?;
        assert_eq!(page.total, 2, "{}", t.label);
        assert_eq!(page.items[0].action, "order.deleted", "{}", t.label);
        assert_eq!(page.items[1].action, "order.created");
        assert!(matches!(
            t.core
                .order_history(&admin(), 9999, PageRequest::default())
                .await,
            Err(CoreError::NotFound { .. })
        ));
    }
    Ok(())
}

#[tokio::test]
async fn order_history_cursor_follows_time_even_when_it_runs_backwards() -> Result<(), CoreError> {
    for t in cores().await {
        let o = t.core.create_order(&admin(), sample_new_order()).await?;
        let base = chrono::NaiveDate::from_ymd_opt(2030, 10, 27)
            .unwrap()
            .and_hms_opt(3, 0, 0)
            .unwrap();
        // Ids grow, the time does not: the clocks went back (autumn DST) and there are equal times.
        let minutes = [50, 10, 40, 40, 5, 30, 30, 30, 20, 55];
        for (i, m) in minutes.iter().enumerate() {
            mw_db::entity::audit_log::ActiveModel {
                at: Set(base + Duration::minutes(*m)),
                user_name: Set("Админ".into()),
                action: Set("order.updated".into()),
                order_id: Set(Some(o.id)),
                summary: Set(format!("Запись {i}")),
                ..Default::default()
            }
            .insert(t.core.db())
            .await
            .map_err(CoreError::from)?;
        }
        let whole = t
            .core
            .order_history(
                &admin(),
                o.id,
                PageRequest {
                    limit: 500,
                    offset: 0,
                },
            )
            .await?;
        let mut got = Vec::new();
        let mut cursor = None;
        loop {
            let page = t
                .core
                .order_history_before(
                    &admin(),
                    o.id,
                    PageRequest {
                        limit: 3,
                        offset: 0,
                    },
                    cursor,
                )
                .await?;
            let Some(last) = page.items.last() else { break };
            cursor = Some((last.at, last.id));
            got.extend(page.items.iter().map(|e| e.id));
        }
        let expected: Vec<i64> = whole.items.iter().map(|e| e.id).collect();
        assert_eq!(expected.len(), 11, "{}", t.label);
        assert_eq!(
            got, expected,
            "{}: every entry once, in display order",
            t.label
        );
        let times: Vec<_> = whole.items.iter().map(|e| (e.at, e.id)).collect();
        assert!(times.windows(2).all(|w| w[0] > w[1]), "{}", t.label);
    }
    Ok(())
}

#[tokio::test]
async fn renamed_warranty_status_keeps_its_role_even_when_the_old_name_is_reused()
-> Result<(), CoreError> {
    for t in cores().await {
        let issued = issued_order(&t).await?;
        let id = status_id_by_name(&t.core, "Принят по гарантии").await;
        let renamed = t
            .core
            .update_status(
                &admin(),
                id,
                mw_core::StatusPatch {
                    name: Some("Повторное обращение".into()),
                    ..Default::default()
                },
            )
            .await?;
        assert!(renamed.warranty_intake);
        let other = t
            .core
            .create_status(
                &admin(),
                mw_core::NewStatus {
                    name: "Принят по гарантии".into(),
                    kind: StatusKind::Open,
                    color: "teal".into(),
                },
            )
            .await?;
        assert!(!other.warranty_intake);
        let after = t
            .core
            .accept_legacy_warranty_case(&admin(), issued.id, issued.version, case("Повтор"))
            .await?;
        assert_eq!(after.status_id, id);
        assert_eq!(after.issued_at, issued.issued_at);
    }
    Ok(())
}

#[tokio::test]
async fn cancelled_buyout_keeps_active_warranty_complaint() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let issued = issued_order(&t).await?;
        let warranty = c
            .accept_legacy_warranty_case(
                &a,
                issued.id,
                issued.version,
                case("Повторная неисправность"),
            )
            .await?;
        let buy = c
            .issue_order_with(
                &a,
                issued.id,
                warranty.version,
                settlements::buyout_request(mw_domain::money::Money::ZERO, None),
            )
            .await?;
        c.resolve_order_settlement(
            &a,
            issued.id,
            buy.version,
            mw_core::SettlementRequest {
                kind: mw_core::SettlementAction::CancelBuyout,
                reason: "Отказ".into(),
                amount: None,
                expected_paid: mw_domain::money::Money::ZERO,
                expected_decision: buy.settlement.unwrap().decision_id,
            },
        )
        .await?;
        assert!(c.order_warranty_cases(&a, issued.id).await?[0].active);
    }
    Ok(())
}

#[tokio::test]
async fn closed_legacy_warranty_cannot_reopen_from_an_old_client_status_edit()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let first = issued_order(&t).await?;
        let id = first.id;
        let warranty = c
            .accept_legacy_warranty_case(a, id, first.version, case("Сбой"))
            .await?;
        let ready = status_id_by_kind(c, StatusKind::Ready).await;
        let repaired = c.change_status(a, id, warranty.version, ready).await?;
        let active = c
            .change_status(a, id, repaired.version, warranty.status_id)
            .await?;
        assert!(c.order_warranty_cases(a, id).await?[0].active);
        let done = common::settlements::issue_on_credit(c, a, id, active.version).await?;
        assert!(matches!(
            c.change_status(a, id, done.version, warranty.status_id)
                .await,
            Err(CoreError::Validation(_))
        ));
        let back = c.change_status(a, id, done.version, ready).await?;
        assert!(matches!(
            c.change_status(a, id, back.version, warranty.status_id)
                .await,
            Err(CoreError::Validation(_))
        ));
        assert!(!c.order_warranty_cases(a, id).await?[0].active);
    }
    Ok(())
}
