mod common;

use chrono::{Duration, NaiveDateTime};
use common::*;
use mw_core::{CoreError, NewWarrantyCase, OrderPatch, PageRequest};
use mw_domain::permission::Permission;
use mw_domain::status::StatusKind;
use sea_orm::{ActiveModelTrait, Set};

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
    t.core.issue_order(&admin(), o.id, o.version).await
}

fn case(complaint: &str) -> NewWarrantyCase {
    NewWarrantyCase {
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
            .accept_warranty_case(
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
                .accept_warranty_case(&admin(), o.id, o.version, case("Сломалось"))
                .await,
            &[("status", "invalid")],
        );
        let issued = issued_order(&t).await?;
        assert_validation(
            t.core
                .accept_warranty_case(&admin(), issued.id, issued.version, case("  "))
                .await,
            &[("complaint", "required")],
        );
        assert!(matches!(
            t.core
                .accept_warranty_case(&actor_with(&[]), issued.id, issued.version, case("x"))
                .await,
            Err(CoreError::Forbidden(Permission::OrdersEdit))
        ));
        assert!(matches!(
            t.core
                .accept_warranty_case(&admin(), issued.id, issued.version + 5, case("x"))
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
                .accept_warranty_case(&admin(), issued.id, issued.version, case("Сломалось"))
                .await,
            &[("status", "invalid")],
        );
    }
    Ok(())
}

/// Жалоба с датой обращения; строки дат заданы в тесте руками.
#[allow(clippy::unwrap_used)]
fn case_on(at: &str) -> NewWarrantyCase {
    NewWarrantyCase {
        complaint: "Сломалось".to_owned(),
        at: Some(NaiveDateTime::parse_from_str(at, "%Y-%m-%dT%H:%M:%S").unwrap()),
    }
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
                    .accept_warranty_case(&admin(), first.id, first.version, case_on(at))
                    .await,
                &[("at", "invalid")],
            );
        }
        // Окно выбирает день: день выдачи годится и с полуночи.
        t.core
            .accept_warranty_case(
                &admin(),
                first.id,
                first.version,
                case_on("2026-11-11T00:00:00"),
            )
            .await?;
        t.core
            .accept_warranty_case(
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
            .accept_warranty_case(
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
            .accept_warranty_case(&admin(), issued.id, issued.version, case("Повтор"))
            .await?;
        assert_eq!(after.status_id, id);
        assert_eq!(after.issued_at, issued.issued_at);
    }
    Ok(())
}
