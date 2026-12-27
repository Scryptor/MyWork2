//! Явная выдача, сверка старого долга и повторные операции кассира.
#![allow(clippy::unwrap_used)]
use crate::common::{actor_with, admin, cores, sample_bundle, status_id_by_kind};
use mw_core::{
    CoreError, ImportMode, IssueDecision, IssueRequest, IssueSettlement, NewOrderPayment,
    OrderPatch, SettlementAction, SettlementRequest,
};
use mw_domain::{
    money::Money, permission::Permission, settlement::SettlementKind, status::StatusKind,
};

fn rub(v: i64) -> Money {
    Money::from_rubles(v)
}

#[tokio::test]
async fn manual_history_is_not_a_receipt() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let cashier = actor_with(&[Permission::Cash]);
        let mut bundle = sample_bundle();
        bundle.orders[0].final_price = Some(rub(5000));
        bundle.orders[0].prepayment = Money::ZERO;
        c.import_bundle(&a, bundle, ImportMode::IntoEmpty).await?;
        let o = c.get_order(&a, 5).await?;
        let request = SettlementRequest {
            kind: SettlementAction::VerifyHistory,
            amount: Some(rub(800)),
            expected_paid: Money::ZERO,
            expected_decision: None,
            reason: "Сверено по записи".into(),
        };
        assert!(matches!(
            c.resolve_order_settlement(
                &actor_with(&[Permission::OrdersEdit]),
                5,
                o.version,
                request.clone()
            )
            .await,
            Err(CoreError::Forbidden(_))
        ));
        for amount in [-1, 5001] {
            assert!(matches!(
                c.resolve_order_settlement(
                    &cashier,
                    5,
                    o.version,
                    SettlementRequest {
                        amount: Some(rub(amount)),
                        ..request.clone()
                    }
                )
                .await,
                Err(CoreError::Validation(_))
            ));
        }
        let updated = c
            .resolve_order_settlement(&cashier, 5, o.version, request.clone())
            .await?;
        assert_eq!(updated.final_price, Some(rub(5000)));
        let decision = updated.settlement.as_ref().unwrap().decision_id;
        assert_eq!(
            c.resolve_order_settlement(&cashier, 5, o.version, request.clone())
                .await?
                .version,
            updated.version
        );
        assert_eq!(c.debt_report(&a).await?.total, rub(800));
        assert_eq!(c.list_order_payments(&a, 5).await?.paid, Money::ZERO);
        let pay = |key: &str, n, before| NewOrderPayment {
            payment_point_id: None,
            expected_version: None,
            payment_method: None,
            payment_time: None,
            day: c.now().date(),
            amount: rub(n),
            received_by: String::new(),
            request_key: key.into(),
            expected_paid: Some(rub(before)),
            expected_decision: Some(decision),
        };
        let (r, s) = tokio::join!(
            c.add_order_payment(&cashier, 5, pay("a", 300, 0)),
            c.add_order_payment(&cashier, 5, pay("b", 300, 0))
        );
        assert_ne!(r.is_ok(), s.is_ok(), "{r:?} {s:?}");
        let key = if r.is_ok() { "a" } else { "b" };
        let p = c.add_order_payment(&cashier, 5, pay(key, 300, 0)).await?;
        assert_eq!(p.paid, rub(300));
        assert_eq!(c.debt_report(&a).await?.total, rub(500));
        let paid = c
            .add_order_payment(&cashier, 5, pay("done", 500, 300))
            .await?;
        assert_eq!(c.debt_report(&a).await?.total, Money::ZERO);
        c.remove_order_payment(&cashier, 5, paid.payments[1].id)
            .await?;
        assert_eq!(c.debt_report(&a).await?.total, rub(500));
        let checked = c
            .resolve_order_settlement(
                &cashier,
                5,
                updated.version,
                SettlementRequest {
                    amount: Some(rub(450)),
                    expected_paid: rub(300),
                    expected_decision: decision,
                    ..request
                },
            )
            .await?;
        assert_eq!(c.debt_report(&a).await?.total, rub(450));
        assert!(
            c.add_order_payment(&cashier, 5, pay("stale", 100, 300))
                .await
                .is_err()
        );
        let next = c
            .add_order_payment(
                &cashier,
                5,
                NewOrderPayment {
                    expected_decision: Some(checked.settlement.unwrap().decision_id),
                    ..pay("next", 100, 300)
                },
            )
            .await?;
        assert_eq!(c.debt_report(&a).await?.total, rub(350));
        c.remove_order_payment(&cashier, 5, next.payments[1].id)
            .await?;
        assert_eq!(c.debt_report(&a).await?.total, rub(450));
        c.remove_order_payment(&cashier, 5, p.payments[0].id)
            .await?;
        let report = c.debt_report(&a).await?;
        assert_eq!(report.total, Money::ZERO);
        assert_eq!(report.review[0].id, 5);
    }
    Ok(())
}

#[tokio::test]
async fn positive_balance_requires_a_decision() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let created = c
            .create_order(&a, crate::common::sample_new_order())
            .await?;
        let o = c
            .update_order(
                &a,
                created.id,
                created.version,
                OrderPatch {
                    final_price: Some(Some(rub(3500))),
                    work_done: Some("Работа".into()),
                    master_user_id: Some(Some(crate::common::make_master(c, "Мастер").await)),
                    ..Default::default()
                },
            )
            .await?;
        let status = status_id_by_kind(c, StatusKind::Issued).await;
        assert!(c.change_status(&a, o.id, o.version, status).await.is_err());
        let req = IssueRequest {
            payment: Some(rub(1500)),
            expected_paid: Some(Money::ZERO),
            stamp_issued_at: Some(false),
            ..Default::default()
        };
        assert!(
            c.issue_order_with(&a, o.id, o.version, req.clone())
                .await
                .is_err()
        );
        assert_eq!(c.list_order_payments(&a, o.id).await?.paid, Money::ZERO);
        let debt = IssueSettlement {
            kind: IssueDecision::Collectible,
            reason: None,
        };
        let issued = c
            .issue_order_with(
                &a,
                o.id,
                o.version,
                IssueRequest {
                    settlement: Some(debt),
                    ..req
                },
            )
            .await?;
        assert_eq!(c.debt_report(&a).await?.total, rub(2000));
        let changed = c
            .update_order(
                &a,
                o.id,
                issued.version,
                OrderPatch {
                    final_price: Some(Some(rub(3800))),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(changed.settlement.unwrap().kind, SettlementKind::Review);
        assert_eq!(c.debt_report(&a).await?.review[0].id, o.id);
        let open = c
            .change_status(&a, o.id, changed.version, o.status_id)
            .await?;
        assert!(c.issue_order(&a, o.id, open.version).await.is_err());
        let waiver = IssueRequest {
            settlement: Some(IssueSettlement {
                kind: IssueDecision::Waived,
                reason: Some("Гарантия".into()),
            }),
            expected_paid: Some(rub(1500)),
            ..Default::default()
        };
        assert!(matches!(
            c.issue_order_with(
                &actor_with(&[Permission::OrdersEdit]),
                o.id,
                open.version,
                waiver.clone()
            )
            .await,
            Err(CoreError::Forbidden(_))
        ));
        let result = c.issue_order_with(&a, o.id, open.version, waiver).await?;
        assert_eq!(result.settlement.unwrap().waiver, rub(2300));
        assert_eq!(c.debt_report(&a).await?.total, Money::ZERO);
    }
    Ok(())
}

#[tokio::test]
async fn cancel_buyout_bumps_device_version() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let issued = crate::common::settlements::buyout(c, Money::ZERO).await?;
        let device = issued.device.as_ref().unwrap();
        let back = c
            .resolve_order_settlement(
                &admin(),
                issued.id,
                issued.version,
                SettlementRequest {
                    kind: SettlementAction::CancelBuyout,
                    reason: "Отказ от выкупа".into(),
                    amount: None,
                    expected_paid: Money::ZERO,
                    expected_decision: issued.settlement.as_ref().unwrap().decision_id,
                },
            )
            .await?;
        let after = back.device.as_ref().unwrap();
        assert_eq!(after.device_id, device.device_id);
        assert_eq!(
            after.device_version,
            device.device_version + 1,
            "{}",
            t.label
        );
        assert!(c.get_order(&admin(), issued.id).await?.device == back.device);
    }
    Ok(())
}

#[tokio::test]
async fn buyout_requires_closed_service_and_only_explicit_cancellation_reopens_it()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let mut new = crate::common::sample_new_order();
        new.prepayment = rub(500);
        new.request_key = Some(uuid::Uuid::new_v4().to_string());
        let o = c.create_order(&a, new).await?;
        let master = crate::common::make_master(c, "Специалист").await;
        let mut req = crate::common::settlements::buyout_request(rub(800), Some(master));
        req.expected_paid = Some(rub(500));
        assert!(
            c.issue_order_with(&a, o.id, o.version, req.clone())
                .await
                .is_err()
        );
        req.payment = Some(rub(300));
        let issued = c.issue_order_with(&a, o.id, o.version, req).await?;
        assert_eq!(issued.issued_by, None);
        assert_eq!(issued.final_price, Some(rub(800)));
        let calc = issued.settlement.unwrap();
        assert_eq!(calc.kind, SettlementKind::Buyout);
        assert!(
            c.change_status(&a, o.id, issued.version, o.status_id)
                .await
                .is_err()
        );
        let payments = c.list_order_payments(&a, o.id).await?;
        assert!(
            c.remove_order_payment(&a, o.id, payments.payments[0].id)
                .await
                .is_err()
        );
        let back = c
            .resolve_order_settlement(
                &a,
                o.id,
                issued.version,
                SettlementRequest {
                    kind: SettlementAction::CancelBuyout,
                    reason: "Отказ от выкупа".into(),
                    amount: None,
                    expected_paid: rub(800),
                    expected_decision: calc.decision_id,
                },
            )
            .await?;
        assert_eq!(back.status_id, o.status_id);
        assert_eq!(back.prepayment, rub(800));
        assert_eq!(back.final_price, o.final_price);
    }
    Ok(())
}

#[tokio::test]
async fn waiver_is_recalculated_after_removing_a_payment() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let issued = crate::common::settlements::waive_balance(c).await?;
        let payments = c.list_order_payments(&a, issued.id).await?;
        assert_eq!(payments.paid, rub(1500));
        c.remove_order_payment(&a, issued.id, payments.payments[1].id)
            .await?;
        let report = c.debt_report(&a).await?;
        assert_eq!(report.review[0].remaining, Some(rub(1000)));
        assert_eq!(report.total, Money::ZERO);
        let waiver = issued.settlement.unwrap();
        let request = SettlementRequest {
            kind: SettlementAction::Waived,
            amount: None,
            expected_paid: rub(500),
            expected_decision: waiver.decision_id,
            reason: waiver.reason,
        };
        let revised = c
            .resolve_order_settlement(&a, issued.id, issued.version, request.clone())
            .await?;
        assert_eq!(revised.settlement.unwrap().waiver, rub(3000));
        assert!(c.debt_report(&a).await?.review.is_empty());
        assert_eq!(
            c.resolve_order_settlement(&a, issued.id, issued.version, request)
                .await?
                .version,
            revised.version
        );
    }
    Ok(())
}

#[tokio::test]
async fn active_buyout_must_be_cancelled_before_deletion() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let o = crate::common::settlements::buyout(c, Money::ZERO).await?;
        assert!(matches!(
            c.delete_order(&actor_with(&[Permission::OrdersDelete]), o.id, o.version)
                .await,
            Err(CoreError::Validation(_))
        ));
    }
    Ok(())
}

#[tokio::test]
async fn changing_an_issued_status_cannot_take_a_second_issue_payment() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let o = crate::common::settlements::waive_balance(c).await?;
        let other = c
            .create_status(
                &a,
                mw_core::NewStatus {
                    name: "Выдан со склада".into(),
                    kind: StatusKind::Issued,
                    color: "gray".into(),
                },
            )
            .await?;
        let result = c
            .issue_order_with(
                &a,
                o.id,
                o.version,
                IssueRequest {
                    status_id: Some(other.id),
                    payment: Some(rub(300)),
                    ..Default::default()
                },
            )
            .await;
        assert!(matches!(result, Err(CoreError::Validation(_))));
        assert_eq!(c.list_order_payments(&a, o.id).await?.paid, rub(1500));
    }
    Ok(())
}
