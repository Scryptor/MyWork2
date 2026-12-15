mod common;

use chrono::{Duration, NaiveDateTime};
use common::*;
use mw_core::{
    Actor, CoreError, ImportMode, LegacyWarrantyCase, Order, OrderFilter, OrderPatch, PageRequest,
    SettlementAction, SettlementRequest, StatusDatePatch,
};
use mw_domain::money::Money;
use mw_domain::permission::Permission;
use mw_domain::status::StatusKind;
use serde_json::json;

fn correction(audit_id: i64, at: NaiveDateTime) -> OrderPatch {
    OrderPatch {
        status_date: Some(StatusDatePatch { audit_id, at }),
        ..Default::default()
    }
}

#[tokio::test]
async fn only_selected_transition_changes() -> Result<(), CoreError> {
    for t in cores().await {
        let o = t.core.create_order(&admin(), sample_new_order()).await?;
        let ready = status_id_by_kind(&t.core, StatusKind::Ready).await;
        t.clock.advance(Duration::hours(1));
        let recorded = t.core.now();
        t.core.change_status(&admin(), o.id, 1, ready).await?;
        t.clock.advance(Duration::hours(1));
        t.core.change_status(&admin(), o.id, 2, o.status_id).await?;
        t.clock.advance(Duration::hours(1));
        t.core.change_status(&admin(), o.id, 3, ready).await?;
        let latest = t.core.now();
        let before = t
            .core
            .order_history(&admin(), o.id, PageRequest::default())
            .await?;
        let audit_id = before.items[2].id;
        let chosen = recorded - Duration::minutes(10);
        t.clock.advance(Duration::hours(1));
        let editor = Actor::unrestricted("Мария");
        let saved = t
            .core
            .update_order(&editor, o.id, 4, correction(audit_id, chosen))
            .await?;
        assert_eq!(saved.version, 5);
        assert_eq!(saved.status_id, ready);
        assert_eq!(
            status_changed_at(&t.core, o.id).await,
            Some(latest.to_string())
        );
        let stored = t.core.get_order(&admin(), o.id).await?;
        for order in [saved, stored] {
            assert_eq!(
                order.status_dates,
                [StatusDatePatch {
                    audit_id,
                    at: chosen
                }]
            );
        }
        let history = t
            .core
            .order_history(&admin(), o.id, PageRequest::default())
            .await?;
        assert_eq!(history.items[1..], before.items);
        let change = &history.items[0];
        assert_eq!(change.action, "order.updated");
        assert_eq!(change.user_name, "Мария");
        assert_eq!(change.at, t.core.now());
        assert!(change.summary.contains("Готов"));
        let details = change.details.as_ref().unwrap();
        assert_eq!(details["changes"]["status_date"], json!([recorded, chosen]));
        assert_eq!(details["status_audit_id"], audit_id);
        let retry = t
            .core
            .update_order(&editor, o.id, 4, correction(audit_id, chosen))
            .await?;
        assert_eq!(retry.version, 5);
        assert_eq!(count_audit(&t.core, "order.updated").await, 1);
    }
    Ok(())
}

async fn prepared(t: &TestCore) -> Result<Order, CoreError> {
    let order = t.core.create_order(&admin(), sample_new_order()).await?;
    t.core
        .update_order(
            &admin(),
            order.id,
            order.version,
            OrderPatch {
                master_user_id: Some(Some(make_master(&t.core, "Антон").await)),
                work_done: Some("Замена экрана".into()),
                final_price: Some(Some(Money::ZERO)),
                ..Default::default()
            },
        )
        .await
}

async fn last_id(t: &TestCore, id: i64) -> Result<i64, CoreError> {
    Ok(t.core
        .order_history(&admin(), id, PageRequest::default())
        .await?
        .items[0]
        .id)
}

fn issue_date(at: Option<NaiveDateTime>) -> OrderPatch {
    OrderPatch {
        issued_at: Some(at),
        ..Default::default()
    }
}

#[tokio::test]
async fn first_issue_link_survives_return() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let o = prepared(&t).await?;
        t.clock.advance(Duration::hours(2));
        let issued = c.issue_order(&a, o.id, o.version).await?;
        let first = last_id(&t, o.id).await?;
        t.clock.advance(Duration::days(1));
        let back = c
            .change_status(&a, o.id, issued.version, o.status_id)
            .await?;
        t.clock.advance(Duration::days(1));
        let again = c.issue_order(&a, o.id, back.version).await?;
        let second = last_id(&t, o.id).await?;
        let chosen = o.received_at + Duration::minutes(20);
        let moved = c
            .update_order(&a, o.id, again.version, correction(first, chosen))
            .await?;
        assert_eq!(moved.issued_at, Some(chosen));
        let later = chosen + Duration::minutes(30);
        let card = c
            .update_order(&a, o.id, moved.version, issue_date(Some(later)))
            .await?;
        assert_eq!(
            card.status_dates,
            [StatusDatePatch {
                audit_id: first,
                at: later
            }]
        );
        let latest = c.now() - Duration::minutes(15);
        let result = c
            .update_order(&a, o.id, card.version, correction(second, latest))
            .await?;
        assert_eq!(result.issued_at, Some(later));
        assert_eq!(result.issued_by, again.issued_by);
        assert_eq!(result.settlement, again.settlement);
        assert_eq!(status_changed_at(c, o.id).await, Some(latest.to_string()));
    }
    Ok(())
}

#[tokio::test]
async fn clearing_issue_breaks_link() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let o = prepared(&t).await?;
        t.clock.advance(Duration::hours(2));
        let issued = c.issue_order(&a, o.id, o.version).await?;
        let first = last_id(&t, o.id).await?;
        let cleared = c
            .update_order(&a, o.id, issued.version, issue_date(None))
            .await?;
        let manual = issued.issued_at;
        let card = c
            .update_order(&a, o.id, cleared.version, issue_date(manual))
            .await?;
        let chosen = c.now() - Duration::minutes(10);
        let result = c
            .update_order(&a, o.id, card.version, correction(first, chosen))
            .await?;
        assert_eq!(result.issued_at, manual);
        let other = c
            .update_order(&a, o.id, result.version, issue_date(Some(o.received_at)))
            .await?;
        assert_eq!(
            other.status_dates,
            [StatusDatePatch {
                audit_id: first,
                at: chosen
            }]
        );
    }
    Ok(())
}

#[tokio::test]
async fn issue_without_a_stamp_stays_independent() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let o = prepared(&t).await?;
        let target = status_id_by_kind(c, StatusKind::Issued).await;
        t.clock.advance(Duration::hours(2));
        let issued = c
            .change_status_with(&a, o.id, o.version, target, false)
            .await?;
        let event = last_id(&t, o.id).await?;
        let actual = c.now() - Duration::minutes(10);
        let saved = c
            .update_order(&a, o.id, issued.version, correction(event, actual))
            .await?;
        assert_eq!(saved.issued_at, None);
        let manual = c
            .update_order(&a, o.id, saved.version, issue_date(Some(c.now())))
            .await?;
        assert_eq!(manual.status_dates, saved.status_dates);
        assert_eq!(status_changed_at(c, o.id).await, Some(actual.to_string()));
    }
    Ok(())
}

#[tokio::test]
async fn correction_is_atomic() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let o = c.create_order(&a, sample_new_order()).await?;
        let created = last_id(&t, o.id).await?;
        let ready = status_id_by_kind(c, StatusKind::Ready).await;
        t.clock.advance(Duration::hours(2));
        let moved = c.change_status(&a, o.id, 1, ready).await?;
        let event = last_id(&t, o.id).await?;
        let other = make_order_for(&t, o.client_id).await;
        let chosen = o.received_at + Duration::hours(1);
        let patch = correction(event, chosen);
        for (actor, missing) in [
            (
                actor_with(&[Permission::OrdersEdit]),
                Permission::OrderDatesEdit,
            ),
            (
                actor_with(&[Permission::OrderDatesEdit]),
                Permission::OrdersEdit,
            ),
        ] {
            let result = c.update_order(&actor, o.id, 2, patch.clone()).await;
            assert!(matches!(result, Err(CoreError::Forbidden(p)) if p == missing));
        }
        assert_validation(
            c.update_order(&a, other.id, 1, patch.clone()).await,
            &[("status_date", "invalid")],
        );
        assert_validation(
            c.update_order(&a, o.id, 2, correction(created, chosen))
                .await,
            &[("status_date", "invalid")],
        );
        assert!(matches!(
            c.update_order(&a, o.id, 1, patch.clone()).await,
            Err(CoreError::Conflict {
                current_version: 2,
                ..
            })
        ));
        let bad = OrderPatch {
            extra_costs: Some(Money::from_rubles(-1)),
            ..patch
        };
        assert_validation(
            c.update_order(&a, o.id, 2, bad).await,
            &[("extra_costs", "out_of_range")],
        );
        assert_eq!(c.get_order(&a, o.id).await?, moved);
        assert_eq!(count_audit(c, "order.updated").await, 0);
    }
    Ok(())
}

#[tokio::test]
async fn imported_events_keep_identity() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let mut bundle = sample_bundle();
        bundle.orders[2].status = "Готов".into();
        let recorded = c.now() - Duration::days(1);
        let mut event = bundle.history[0].clone();
        event.order_id = Some(10);
        event.at = recorded;
        event.summary = "Установлен статус «Готов»".into();
        bundle.history.push(event);
        c.import_bundle(&a, bundle, ImportMode::IntoEmpty).await?;
        let filter = || OrderFilter {
            stale_ready: true,
            ..Default::default()
        };
        assert!(list_ids(&t, filter()).await.is_empty());
        let before = c.order_history(&a, 10, PageRequest::default()).await?;
        let id = before.items[0].id;
        let chosen = c.now() - Duration::days(40);
        let saved = c.update_order(&a, 10, 1, correction(id, chosen)).await?;
        assert_eq!(list_ids(&t, filter()).await, vec![10]);
        let page = c
            .order_history(
                &a,
                10,
                PageRequest {
                    limit: 1,
                    offset: 1,
                },
            )
            .await?;
        let entry = &page.items[0];
        assert_eq!(entry.at, recorded);
        assert_eq!(entry, &before.items[0]);
        let date = &saved.status_dates[0];
        assert_eq!(date.audit_id, id);
        assert_eq!(date.at, chosen);
        assert_eq!(saved.issued_at, None);
        let unknown = c.order_history(&a, 5, PageRequest::default()).await?.items[0].id;
        assert_validation(
            c.update_order(&a, 5, 1, correction(unknown, chosen)).await,
            &[("status_date", "invalid")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn old_discrepancies_do_not_block_unrelated_edits() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let mut bundle = sample_bundle();
        // Первое известное событие было записано до указанного в карточке приёма.
        bundle.history[0].at -= Duration::days(1);
        let recorded = bundle.history[0].at;
        c.import_bundle(&a, bundle, ImportMode::IntoEmpty).await?;
        let edit = OrderPatch {
            model: Some("A52 5G".into()),
            ..Default::default()
        };
        let order = c.update_order(&a, 5, 1, edit).await?;
        let issued_at = order.issued_at.unwrap() + Duration::hours(1);
        let saved = c
            .update_order(&a, 5, order.version, issue_date(Some(issued_at)))
            .await?;
        assert_eq!(saved.issued_at, Some(issued_at));
        assert_eq!(saved.model, "A52 5G");
        assert!(saved.status_dates.is_empty());
        assert_eq!(status_changed_at(c, 5).await, Some(recorded.to_string()));
    }
    Ok(())
}

#[tokio::test]
async fn check_only_changed_boundaries_to_the_minute() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        t.clock.advance(Duration::seconds(46));
        let o = c.create_order(&a, sample_new_order()).await?;
        t.clock.advance(Duration::hours(1));
        let ready = status_id_by_kind(c, StatusKind::Ready).await;
        let first = c.change_status(&a, o.id, 1, ready).await?;
        let recorded = c.now();
        let event = last_id(&t, o.id).await?;
        t.clock.advance(Duration::hours(1));
        c.change_status(&a, o.id, first.version, o.status_id)
            .await?;
        t.clock.advance(Duration::hours(1));
        let next = c.now() - Duration::hours(1);
        for at in [
            o.received_at - Duration::minutes(1),
            next + Duration::minutes(1),
        ] {
            assert_validation(
                c.update_order(&a, o.id, 3, correction(event, at)).await,
                &[("status_date", "invalid")],
            );
        }
        let intake = |at| OrderPatch {
            received_at: Some(at),
            ..Default::default()
        };
        assert_validation(
            c.update_order(&a, o.id, 3, intake(recorded + Duration::minutes(1)))
                .await,
            &[("received_at", "invalid")],
        );
        assert_validation(
            c.update_order(
                &a,
                o.id,
                3,
                issue_date(Some(c.now() + Duration::minutes(1))),
            )
            .await,
            &[("issued_at", "invalid")],
        );
        let too_early = issue_date(Some(o.received_at - Duration::minutes(1)));
        let Err(CoreError::Validation(fields)) = c.update_order(&a, o.id, 3, too_early).await
        else {
            panic!("Выдача раньше приёма")
        };
        assert_eq!(fields[0].field, "issued_at");
        assert!(fields[0].message_ru().contains("11.11.2026 09:00"));
        let same_minute = o.received_at - Duration::seconds(46);
        let same = c.update_order(&a, o.id, 1, intake(same_minute)).await?;
        assert_eq!(same.received_at, o.received_at);
        assert_eq!(same.version, 3);
        let edit = c
            .update_order(&a, o.id, 3, correction(event, same_minute))
            .await?;
        let other_day = c
            .update_order(
                &a,
                o.id,
                edit.version,
                intake(same_minute - Duration::days(1)),
            )
            .await?;
        assert_eq!(other_day.received_at, o.received_at - Duration::days(1));
    }
    Ok(())
}

#[tokio::test]
async fn payment_and_warranty_limit_only_the_day() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let order = create_order_with(&t, |o| o.prepayment = Money::from_rubles(10)).await;
        let before = c.list_order_payments(&a, order.id).await?;
        let intake = |at| OrderPatch {
            received_at: Some(at),
            ..Default::default()
        };
        t.clock.advance(Duration::days(2));
        let Err(CoreError::Validation(fields)) =
            c.update_order(&a, order.id, 1, intake(c.now())).await
        else {
            panic!("Приём после оплаты")
        };
        assert_eq!(fields[0].field, "received_at");
        assert!(fields[0].message_ru().contains("11.11.2026"));
        c.update_order(
            &a,
            order.id,
            1,
            intake(order.received_at + Duration::hours(2)),
        )
        .await?;
        let after = c.list_order_payments(&a, order.id).await?;
        assert_eq!(after.order_version, before.order_version + 1);
        assert_eq!(after.payments, before.payments);
        assert_eq!(after.paid, before.paid);
        let o = prepared(&t).await?;
        let issued = c.issue_order(&a, o.id, o.version).await?;
        let event = last_id(&t, o.id).await?;
        let day = c.now();
        t.clock.advance(Duration::days(2));
        let warranty = c
            .accept_legacy_warranty_case(
                &a,
                o.id,
                issued.version,
                LegacyWarrantyCase {
                    complaint: "Снова не включается".into(),
                    at: Some(day),
                },
            )
            .await?;
        let complaint = last_id(&t, o.id).await?;
        let late = day + Duration::days(1);
        for (patch, field) in [
            (issue_date(Some(late)), "issued_at"),
            (correction(event, late), "status_date"),
        ] {
            let Err(CoreError::Validation(fields)) =
                c.update_order(&a, o.id, warranty.version, patch).await
            else {
                panic!("Выдача после гарантийного обращения")
            };
            assert_eq!(fields[0].field, field);
            assert!(fields[0].message_ru().contains("13.11.2026"));
        }
        assert_validation(
            c.update_order(&a, o.id, warranty.version, correction(complaint, day))
                .await,
            &[("status_date", "invalid")],
        );
        let chosen = day + Duration::hours(1);
        let saved = c
            .update_order(&a, o.id, warranty.version, correction(event, chosen))
            .await?;
        assert_eq!(saved.issued_at, Some(chosen));
        assert_eq!(c.order_warranty_cases(&a, o.id).await?[0].at, day);
    }
    Ok(())
}

#[tokio::test]
async fn reissue_after_undated_warranty_uses_only_later_cases() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let order = prepared(&t).await?;
        let target = status_id_by_kind(c, StatusKind::Issued).await;
        let first = c
            .change_status_with(&a, order.id, order.version, target, false)
            .await?;
        let case = |at| LegacyWarrantyCase {
            complaint: "Снова не включается".into(),
            at,
        };
        t.clock.advance(Duration::days(1));
        let warranty = c
            .accept_legacy_warranty_case(&a, order.id, first.version, case(None))
            .await?;
        t.clock.advance(Duration::days(1));
        let again = c.issue_order(&a, order.id, warranty.version).await?;
        let event = last_id(&t, order.id).await?;
        let day = c.now();
        let chosen = day - Duration::minutes(20);
        let saved = c
            .update_order(&a, order.id, again.version, correction(event, chosen))
            .await?;
        assert_eq!(saved.issued_at, Some(chosen));
        t.clock.advance(Duration::days(2));
        let next = c
            .accept_legacy_warranty_case(&a, order.id, saved.version, case(Some(day)))
            .await?;
        let later = day + Duration::days(1);
        assert_validation(
            c.update_order(&a, order.id, next.version, issue_date(Some(later)))
                .await,
            &[("issued_at", "invalid")],
        );
        let card = c
            .update_order(&a, order.id, next.version, issue_date(Some(day)))
            .await?;
        assert_eq!(
            card.status_dates,
            [StatusDatePatch {
                audit_id: event,
                at: day
            }]
        );
        let cleared = c
            .update_order(&a, order.id, card.version, issue_date(None))
            .await?;
        // Ручная дата без связи снова ограничена самым первым обращением.
        assert_validation(
            c.update_order(&a, order.id, cleared.version, issue_date(Some(day)))
                .await,
            &[("issued_at", "invalid")],
        );
    }
    Ok(())
}

async fn cancel_buyout(t: &TestCore, order: &Order) -> Result<Order, CoreError> {
    t.core
        .resolve_order_settlement(
            &admin(),
            order.id,
            order.version,
            SettlementRequest {
                kind: SettlementAction::CancelBuyout,
                expected_decision: order.settlement.as_ref().and_then(|s| s.decision_id),
                expected_paid: Money::ZERO,
                amount: None,
                reason: "Отказ от выкупа".into(),
            },
        )
        .await
}

#[tokio::test]
async fn cancelling_buyout_preserves_independent_manual_issue() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        for stamp in [true, false] {
            let order = c.create_order(&a, sample_new_order()).await?;
            let mut buyout = settlements::buyout_request(Money::ZERO, None);
            buyout.stamp_issued_at = Some(stamp);
            t.clock.advance(Duration::hours(2));
            let mut issued = c
                .issue_order_with(&a, order.id, order.version, buyout)
                .await?;
            if stamp {
                issued = c
                    .update_order(&a, order.id, issued.version, issue_date(None))
                    .await?;
            }
            // Даже точное совпадение с временем выкупа не возвращает разорванную связь.
            let manual = Some(c.now());
            let saved = c
                .update_order(&a, order.id, issued.version, issue_date(manual))
                .await?;
            let back = cancel_buyout(&t, &saved).await?;
            assert_eq!(back.issued_at, manual, "stamp_issued_at={stamp}");
        }
    }
    Ok(())
}

#[tokio::test]
async fn cancelled_buyout_keeps_its_transition_and_unlinks_issued_at() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let order = c.create_order(&a, sample_new_order()).await?;
        t.clock.advance(Duration::hours(2));
        let issued = c
            .issue_order_with(
                &a,
                order.id,
                1,
                settlements::buyout_request(Money::ZERO, None),
            )
            .await?;
        let event = last_id(&t, order.id).await?;
        t.clock.advance(Duration::hours(2));
        let cancelled = c.now();
        let back = cancel_buyout(&t, &issued).await?;
        t.clock.advance(Duration::hours(2));
        let patch = correction(event, cancelled + Duration::hours(1));
        assert_validation(
            c.update_order(&a, order.id, back.version, patch).await,
            &[("status_date", "invalid")],
        );
        let saved = c
            .update_order(
                &a,
                order.id,
                back.version,
                correction(event, order.received_at),
            )
            .await?;
        assert_eq!(saved.issued_at, None);
        assert_eq!(saved.status_id, order.status_id);
        assert_eq!(
            status_changed_at(c, order.id).await,
            Some(cancelled.to_string())
        );
    }
    Ok(())
}
