//! Платежи по заказу: список, приём, удаление, журнал, версия заказа, повтор запроса, права.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common::{
    TestCore, actor_with, admin, assert_validation, cores, count_audit, insert_user_row,
    last_audit, role_id_by_name, sample_new_order, status_id_by_kind, status_id_by_name,
};
use chrono::{Duration, NaiveDate};
use mw_core::{
    Actor, CoreError, IssueRequest, LegacyWarrantyCase, NewOrder, NewOrderPayment, NewStatus,
    Order, OrderPatch, OrderPayments, SettingsPatch,
};
use mw_db::entity::order_payment;
use mw_domain::money::Money;
use mw_domain::payment::{MAX_PAYMENT, PaymentStage};
use mw_domain::permission::{Permission, PermissionSet};
use mw_domain::status::StatusKind;
use sea_orm::{EntityTrait, PaginatorTrait};

/// Пользователь «Петрова» с полными правами; запись в журнал ссылается на настоящего пользователя.
async fn cashier(t: &TestCore) -> Actor {
    let id = insert_user_row(
        &t.core,
        "petrova",
        role_id_by_name(&t.core, "Приёмщик").await,
        true,
    )
    .await;
    Actor::for_tests(Some(id), "Петрова", PermissionSet::all())
}

fn day(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn pay(day: NaiveDate, rubles: i64, by: &str, key: &str) -> NewOrderPayment {
    NewOrderPayment {
        payment_point_id: None,
        expected_version: None,
        expected_paid: None,
        expected_decision: None,
        payment_method: None,
        payment_time: None,
        day,
        amount: Money::from_rubles(rubles),
        received_by: by.into(),
        request_key: key.into(),
    }
}

async fn order(t: &TestCore) -> Order {
    t.core
        .create_order(&admin(), sample_new_order())
        .await
        .unwrap()
}

async fn rows(t: &TestCore) -> u64 {
    order_payment::Entity::find()
        .count(t.core.db())
        .await
        .unwrap()
}

#[tokio::test]
async fn payment_is_listed_with_sums_and_journal() -> Result<(), CoreError> {
    for t in cores().await {
        let o = order(&t).await;
        let cashier = cashier(&t).await;
        let r = t
            .core
            .add_order_payment(
                &cashier,
                o.id,
                pay(day(2026, 11, 11), 1500, "Иванов", "k-1"),
            )
            .await?;
        assert_eq!(r.payments.len(), 1, "{}", t.label);
        let p = &r.payments[0];
        assert_eq!(p.received_by, "Иванов");
        assert_eq!(p.stage, PaymentStage::BeforeIssue);
        assert_eq!(p.added_by_name, "Петрова");
        assert_eq!(p.added_at, t.core.now());
        assert!(!p.legacy);
        assert_eq!(r.paid, Money::from_rubles(1500));
        assert_eq!(r.prepayment, Money::from_rubles(1500));
        assert_eq!(
            t.core.get_order(&admin(), o.id).await?.prepayment,
            Money::from_rubles(1500)
        );
        let a = last_audit(&t.core, o.id).await;
        assert_eq!(a.action, "order.payment_added");
        assert_eq!(
            a.summary,
            "Принята оплата 1\u{a0}500\u{a0}₽ (11.11.2026) · Иванов"
        );
        assert_eq!(a.details.unwrap()["amount"], 150_000);
        assert_eq!(t.core.list_order_payments(&admin(), o.id).await?, r);
    }
    Ok(())
}

#[tokio::test]
async fn payment_leaves_the_order_version() -> Result<(), CoreError> {
    for t in cores().await {
        let o = order(&t).await;
        let cashier = cashier(&t).await;
        t.clock.advance(Duration::hours(1));
        let r = t
            .core
            .add_order_payment(&cashier, o.id, pay(day(2026, 11, 11), 500, "", "k-1"))
            .await?;
        let after_add = t.core.get_order(&admin(), o.id).await?;
        assert_eq!(
            (after_add.version, after_add.updated_at),
            (o.version, o.updated_at),
            "{}",
            t.label
        );
        t.core
            .remove_order_payment(&cashier, o.id, r.payments[0].id)
            .await?;
        let after_remove = t.core.get_order(&admin(), o.id).await?;
        assert_eq!(
            (after_remove.version, after_remove.updated_at),
            (o.version, o.updated_at)
        );
        t.core
            .update_order(
                &admin(),
                o.id,
                o.version,
                OrderPatch {
                    work_done: Some("Заменён экран".into()),
                    ..Default::default()
                },
            )
            .await?;
    }
    Ok(())
}

#[tokio::test]
async fn payments_come_by_day_then_id() -> Result<(), CoreError> {
    for t in cores().await {
        let o = order(&t).await;
        let cashier = cashier(&t).await;
        t.clock.advance(Duration::days(2));
        for (d, key) in [(13, "a"), (12, "b"), (12, "c")] {
            t.core
                .add_order_payment(&cashier, o.id, pay(day(2026, 11, d), 100, key, key))
                .await?;
        }
        let r = t.core.list_order_payments(&admin(), o.id).await?;
        let got: Vec<(NaiveDate, &str)> = r
            .payments
            .iter()
            .map(|p| (p.day, p.received_by.as_str()))
            .collect();
        assert_eq!(
            got,
            vec![
                (day(2026, 11, 12), "b"),
                (day(2026, 11, 12), "c"),
                (day(2026, 11, 13), "a")
            ],
            "{}",
            t.label
        );
        assert!(r.payments[0].id < r.payments[1].id);
    }
    Ok(())
}

#[tokio::test]
async fn day_must_be_between_intake_and_today() -> Result<(), CoreError> {
    for t in cores().await {
        let o = order(&t).await;
        let cashier = cashier(&t).await;
        let before = count_audit(&t.core, "order.payment_added").await;
        for d in [day(2026, 11, 10), day(2026, 11, 12)] {
            assert_validation(
                t.core
                    .add_order_payment(&cashier, o.id, pay(d, 100, "", "k-1"))
                    .await,
                &[("day", "payment_day")],
            );
        }
        assert_eq!(rows(&t).await, 0, "{}", t.label);
        assert_eq!(count_audit(&t.core, "order.payment_added").await, before);
    }
    Ok(())
}

#[tokio::test]
async fn amount_received_by_and_key_are_checked() -> Result<(), CoreError> {
    for t in cores().await {
        let o = order(&t).await;
        let cashier = cashier(&t).await;
        let d = day(2026, 11, 11);
        for kopecks in [0, -1, MAX_PAYMENT.kopecks() + 1] {
            let mut p = pay(d, 1, "", "k-1");
            p.amount = Money::from_kopecks(kopecks);
            assert_validation(
                t.core.add_order_payment(&cashier, o.id, p).await,
                &[("amount", "out_of_range")],
            );
        }
        let mut max = pay(d, 1, "", "k-max");
        max.amount = MAX_PAYMENT;
        t.core.add_order_payment(&cashier, o.id, max).await?;
        assert_validation(
            t.core
                .add_order_payment(&cashier, o.id, pay(d, 1, &"я".repeat(101), "k-2"))
                .await,
            &[("received_by", "too_long")],
        );
        t.core
            .add_order_payment(&cashier, o.id, pay(d, 1, &"я".repeat(100), "k-3"))
            .await?;
        let r = t
            .core
            .add_order_payment(&cashier, o.id, pay(d, 1, " Иванов ", "k-4"))
            .await?;
        assert!(r.payments.iter().any(|p| p.received_by == "Иванов"));
        for key in ["", "a b"] {
            assert_validation(
                t.core
                    .add_order_payment(&cashier, o.id, pay(d, 1, "", key))
                    .await,
                &[("request_key", "invalid")],
            );
        }
        assert_eq!(rows(&t).await, 3, "{}", t.label);
    }
    Ok(())
}

#[tokio::test]
async fn same_request_key_adds_once() -> Result<(), CoreError> {
    for t in cores().await {
        let o = order(&t).await;
        let cashier = cashier(&t).await;
        let d = day(2026, 11, 11);
        let first = t
            .core
            .add_order_payment(&cashier, o.id, pay(d, 300, "Иванов", "same"))
            .await?;
        let again = t
            .core
            .add_order_payment(&cashier, o.id, pay(d, 300, "Иванов", "same"))
            .await?;
        assert_eq!(first, again, "{}", t.label);
        assert_eq!(rows(&t).await, 1);
        assert_eq!(count_audit(&t.core, "order.payment_added").await, 1);
        assert_validation(
            t.core
                .add_order_payment(&cashier, o.id, pay(d, 400, "Иванов", "same"))
                .await,
            &[("request_key", "duplicate")],
        );
        let other_id = insert_user_row(
            &t.core,
            "drugoy",
            role_id_by_name(&t.core, "Приёмщик").await,
            true,
        )
        .await;
        let other = Actor::for_tests(Some(other_id), "Другой", PermissionSet::all());
        assert_validation(
            t.core
                .add_order_payment(&other, o.id, pay(d, 300, "Иванов", "same"))
                .await,
            &[("request_key", "duplicate")],
        );
        assert_eq!(rows(&t).await, 1);
    }
    Ok(())
}

#[tokio::test]
async fn retry_after_correcting_the_intake_date_keeps_the_payment() -> Result<(), CoreError> {
    use mw_db::entity::order;
    use sea_orm::{ActiveModelTrait, Set};
    for t in cores().await {
        let o = order(&t).await;
        let cashier = cashier(&t).await;
        let payment = pay(o.received_at.date(), 300, "Иванов", "retry");
        let taken = t
            .core
            .add_order_payment(&cashier, o.id, payment.clone())
            .await?;
        t.clock.advance(Duration::days(1));
        let invalid = t
            .core
            .update_order(
                &admin(),
                o.id,
                o.version,
                OrderPatch {
                    received_at: Some(t.core.now()),
                    ..Default::default()
                },
            )
            .await;
        assert_validation(invalid, &[("received_at", "invalid")]);
        // Раньше дату приёма можно было перенести за день платежа.
        // Воспроизводим старую запись для проверки повтора с прежним ключом.
        order::ActiveModel {
            id: Set(o.id),
            received_at: Set(t.core.now()),
            version: Set(o.version + 1),
            ..Default::default()
        }
        .update(t.core.db())
        .await?;

        let retried = t.core.add_order_payment(&cashier, o.id, payment).await?;
        assert_eq!(
            retried,
            mw_core::OrderPayments {
                order_version: o.version + 1,
                ..taken
            },
            "{}",
            t.label
        );
        assert_eq!(count_audit(&t.core, "order.payment_added").await, 1);
    }
    Ok(())
}

#[tokio::test]
async fn removing_recounts_and_journals() -> Result<(), CoreError> {
    for t in cores().await {
        let o = order(&t).await;
        let cashier = cashier(&t).await;
        let other = order(&t).await;
        let d = day(2026, 11, 11);
        let first = t
            .core
            .add_order_payment(&cashier, o.id, pay(d, 500, "", "a"))
            .await?;
        t.core
            .add_order_payment(&cashier, o.id, pay(d, 700, "", "b"))
            .await?;
        let foreign = t
            .core
            .add_order_payment(&cashier, other.id, pay(d, 10, "", "c"))
            .await?;
        let id = first.payments[0].id;
        let r = t.core.remove_order_payment(&cashier, o.id, id).await?;
        assert_eq!(r.paid, Money::from_rubles(700), "{}", t.label);
        assert_eq!(r.prepayment, Money::from_rubles(700));
        assert_eq!(
            t.core.get_order(&admin(), o.id).await?.prepayment,
            Money::from_rubles(700)
        );
        let a = last_audit(&t.core, o.id).await;
        assert_eq!(a.action, "order.payment_removed");
        assert_eq!(a.summary, "Удалён платёж 500\u{a0}₽ (11.11.2026)");
        assert!(matches!(
            t.core.remove_order_payment(&cashier, o.id, id).await,
            Err(CoreError::NotFound { .. })
        ));
        assert!(matches!(
            t.core
                .remove_order_payment(&cashier, o.id, foreign.payments[0].id)
                .await,
            Err(CoreError::NotFound { .. })
        ));
    }
    Ok(())
}

#[tokio::test]
async fn a_payment_of_an_issued_order_comes_after_issue() -> Result<(), CoreError> {
    for t in cores().await {
        t.core
            .update_settings(
                &admin(),
                SettingsPatch {
                    issue_required: Some(vec![]),
                    ..Default::default()
                },
            )
            .await?;
        let o = order(&t).await;
        let cashier = cashier(&t).await;
        t.core.issue_order(&admin(), o.id, o.version).await?;
        let r = t
            .core
            .add_order_payment(&cashier, o.id, pay(day(2026, 11, 11), 300, "", "k"))
            .await?;
        assert_eq!(r.payments[0].stage, PaymentStage::AfterIssue, "{}", t.label);
        assert_eq!(r.paid, Money::from_rubles(300));
        assert_eq!(r.prepayment, Money::ZERO);
    }
    Ok(())
}

#[tokio::test]
async fn deleted_order_payments_are_read_only() -> Result<(), CoreError> {
    for t in cores().await {
        let o = order(&t).await;
        let cashier = cashier(&t).await;
        let d = day(2026, 11, 11);
        let r = t
            .core
            .add_order_payment(&cashier, o.id, pay(d, 100, "", "a"))
            .await?;
        t.core.delete_order(&admin(), o.id, o.version).await?;
        assert_eq!(
            t.core.list_order_payments(&admin(), o.id).await?,
            mw_core::OrderPayments {
                order_version: o.version + 1,
                ..r.clone()
            }
        );
        assert_validation(
            t.core
                .add_order_payment(&cashier, o.id, pay(d, 100, "", "b"))
                .await,
            &[("id", "deleted")],
        );
        assert_validation(
            t.core
                .remove_order_payment(&cashier, o.id, r.payments[0].id)
                .await,
            &[("id", "deleted")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn rights() -> Result<(), CoreError> {
    for t in cores().await {
        let o = order(&t).await;
        let cashier = cashier(&t).await;
        let d = day(2026, 11, 11);
        let created = actor_with(&[Permission::OrdersCreate]);
        let r = t
            .core
            .add_order_payment(&cashier, o.id, pay(d, 100, "", "a"))
            .await?;
        assert!(matches!(
            t.core
                .add_order_payment(&created, o.id, pay(d, 100, "", "b"))
                .await,
            Err(CoreError::Forbidden(Permission::Cash))
        ));
        assert!(matches!(
            t.core
                .remove_order_payment(&created, o.id, r.payments[0].id)
                .await,
            Err(CoreError::Forbidden(Permission::Cash))
        ));
        assert_eq!(
            t.core
                .list_order_payments(&actor_with(&[]), o.id)
                .await?
                .payments
                .len(),
            1
        );
        assert!(matches!(
            t.core.list_order_payments(&admin(), 999_999).await,
            Err(CoreError::NotFound { .. })
        ));
    }
    Ok(())
}

#[tokio::test]
async fn open_mode_leaves_received_by_empty() -> Result<(), CoreError> {
    for t in cores().await {
        let created = t
            .core
            .create_order(
                &Actor::unrestricted("Без входа"),
                NewOrder {
                    prepayment: Money::from_rubles(100),
                    request_key: Some(uuid::Uuid::new_v4().to_string()),
                    ..sample_new_order()
                },
            )
            .await?;
        let o = t.core.list_order_payments(&admin(), created.id).await?;
        assert_eq!(o.payments.len(), 1, "{}", t.label);
        assert_eq!(o.payments[0].received_by, "");
        assert_eq!(o.payments[0].added_by_name, "Без входа");
    }
    Ok(())
}

/// Выключает «Обязательно при выдаче».
async fn issuable(t: &TestCore) {
    t.core
        .update_settings(
            &admin(),
            SettingsPatch {
                issue_required: Some(vec![]),
                ..Default::default()
            },
        )
        .await
        .unwrap();
}

/// Заказ с предоплатой 500 и итогом 3 500.
async fn priced(t: &TestCore) -> Order {
    let created = t
        .core
        .create_order(
            &admin(),
            NewOrder {
                prepayment: Money::from_rubles(500),
                request_key: Some(uuid::Uuid::new_v4().to_string()),
                ..sample_new_order()
            },
        )
        .await
        .unwrap();
    t.core
        .update_order(
            &admin(),
            created.id,
            created.version,
            OrderPatch {
                final_price: Some(Some(Money::from_rubles(3500))),
                ..Default::default()
            },
        )
        .await
        .unwrap()
}

fn with_payment(rubles: i64) -> IssueRequest {
    IssueRequest {
        payment: Some(Money::from_rubles(rubles)),
        ..Default::default()
    }
}

async fn bought(t: &TestCore) -> i64 {
    t.core
        .create_status(
            &admin(),
            NewStatus {
                name: "Куплен".into(),
                kind: StatusKind::Issued,
                color: "gray".into(),
            },
        )
        .await
        .unwrap()
        .id
}

#[tokio::test]
async fn issue_with_payment_writes_one_at_issue_payment() -> Result<(), CoreError> {
    for t in cores().await {
        issuable(&t).await;
        let o = priced(&t).await;
        let before = count_audit(&t.core, "order.payment_added").await;
        let issued = t
            .core
            .issue_order_with(&admin(), o.id, o.version, with_payment(3000))
            .await?;
        let r = t.core.list_order_payments(&admin(), o.id).await?;
        assert_eq!(r.payments.len(), 2, "{}", t.label);
        assert_eq!(r.payments[0].amount, Money::from_rubles(500));
        assert_eq!(r.payments[0].stage, PaymentStage::BeforeIssue);
        assert_eq!(r.payments[1].amount, Money::from_rubles(3000));
        assert_eq!(r.payments[1].stage, PaymentStage::AtIssue);
        assert_eq!(r.payments[1].day, day(2026, 11, 11));
        assert_eq!(r.paid, Money::from_rubles(3500));
        assert_eq!(r.prepayment, Money::from_rubles(500));
        assert_eq!(issued.prepayment, Money::from_rubles(500));
        let a = last_audit(&t.core, o.id).await;
        assert_eq!(a.action, "order.status_changed", "{}", t.label);
        assert!(
            a.summary.ends_with("; принята оплата 3\u{a0}000\u{a0}₽"),
            "{}",
            a.summary
        );
        assert_eq!(a.details.unwrap()["payment"]["amount"], 300_000);
        assert_eq!(count_audit(&t.core, "order.payment_added").await, before);
    }
    Ok(())
}

#[tokio::test]
async fn issue_without_a_new_payment_rechecks_the_paid_balance() -> Result<(), CoreError> {
    for t in cores().await {
        issuable(&t).await;
        let o = priced(&t).await;
        let paid = t
            .core
            .add_order_payment(
                &admin(),
                o.id,
                pay(day(2026, 11, 11), 3000, "Иванов", "full"),
            )
            .await?;
        assert_eq!(paid.paid, Money::from_rubles(3500));
        let after = t
            .core
            .remove_order_payment(&admin(), o.id, paid.payments[1].id)
            .await?;
        let issue = async |expected| {
            t.core
                .issue_order_marked(
                    &admin(),
                    o.id,
                    o.version,
                    IssueRequest {
                        settlement: Some(mw_core::IssueSettlement {
                            kind: mw_core::IssueDecision::Collectible,
                            reason: None,
                        }),
                        expected_paid: Some(expected),
                        ..Default::default()
                    },
                )
                .await
        };
        assert_validation(issue(paid.paid).await, &[("payment", "paid_changed")]);
        let unchanged = t.core.get_order(&admin(), o.id).await?;
        assert_eq!(unchanged.version, o.version);
        assert_eq!(unchanged.issued_at, None);
        let (issued, replayed) = issue(after.paid).await?;
        assert!(!replayed);
        assert!(issued.issued_at.is_some());
        // Повтор в том же статусе по-прежнему не требует актуальной суммы и версии.
        assert_eq!(issue(paid.paid).await?, (issued, true));
    }
    Ok(())
}

#[tokio::test]
async fn issue_refuses_a_wrong_payment_or_status() -> Result<(), CoreError> {
    for t in cores().await {
        issuable(&t).await;
        let o = priced(&t).await;
        assert_validation(
            t.core
                .issue_order_with(&admin(), o.id, o.version, with_payment(0))
                .await,
            &[("payment", "out_of_range")],
        );
        let in_work = status_id_by_kind(&t.core, StatusKind::Ready).await;
        assert_validation(
            t.core
                .issue_order_with(
                    &admin(),
                    o.id,
                    o.version,
                    IssueRequest {
                        status_id: Some(in_work),
                        payment: Some(Money::from_rubles(10)),
                        ..Default::default()
                    },
                )
                .await,
            &[("status_id", "invalid")],
        );
        let now = t.core.get_order(&admin(), o.id).await?;
        assert_eq!(now.version, o.version, "{}", t.label);
        assert_eq!(now.status_id, o.status_id);
        assert_eq!(rows_of(&t, o.id).await, 1);
    }
    Ok(())
}

async fn rows_of(t: &TestCore, id: i64) -> u64 {
    t.core
        .list_order_payments(&admin(), id)
        .await
        .unwrap()
        .payments
        .len() as u64
}

#[tokio::test]
async fn issue_to_a_picked_issued_status() -> Result<(), CoreError> {
    for t in cores().await {
        issuable(&t).await;
        let bought = bought(&t).await;
        let o = priced(&t).await;
        let issued = t
            .core
            .issue_order_with(
                &admin(),
                o.id,
                o.version,
                IssueRequest {
                    status_id: Some(bought),
                    payment: Some(Money::from_rubles(3000)),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(issued.status_id, bought, "{}", t.label);
        let r = t.core.list_order_payments(&admin(), o.id).await?;
        assert_eq!(r.payments[1].stage, PaymentStage::AtIssue);
    }
    Ok(())
}

#[tokio::test]
async fn repeated_issue_takes_no_second_payment() -> Result<(), CoreError> {
    for t in cores().await {
        issuable(&t).await;
        let o = priced(&t).await;
        let (first, replayed) = t
            .core
            .issue_order_marked(&admin(), o.id, o.version, with_payment(3000))
            .await?;
        assert!(!replayed, "{}", t.label);
        let (again, replayed) = t
            .core
            .issue_order_marked(&admin(), o.id, o.version, with_payment(1500))
            .await?;
        assert!(replayed, "{}", t.label);
        assert_eq!(again, first, "{}", t.label);
        assert_eq!(
            again.status_id,
            status_id_by_kind(&t.core, StatusKind::Issued).await
        );
        let r = t.core.list_order_payments(&admin(), o.id).await?;
        assert_eq!(r.payments.len(), 2, "{}", t.label);
        assert_eq!(r.paid, Money::from_rubles(3500));
    }
    Ok(())
}

fn assert_before_issue(result: &OrderPayments, amounts: &[Money], label: &str) {
    assert_eq!(
        result.payments.iter().map(|p| p.amount).collect::<Vec<_>>(),
        amounts,
        "{label}"
    );
    for payment in &result.payments {
        assert_eq!(payment.stage, PaymentStage::BeforeIssue, "{label}");
    }
}

#[tokio::test]
async fn reissue_after_return_to_work_counts_every_payment() -> Result<(), CoreError> {
    for t in cores().await {
        issuable(&t).await;
        let o = priced(&t).await;
        let issued = t
            .core
            .issue_order_with(&admin(), o.id, o.version, with_payment(3000))
            .await?;
        let ready = status_id_by_name(&t.core, "Готов").await;
        let back = t
            .core
            .change_status(&admin(), o.id, issued.version, ready)
            .await?;
        let r = t.core.list_order_payments(&admin(), o.id).await?;
        assert_before_issue(&r, &[500, 3000].map(Money::from_rubles), t.label);
        assert_eq!(r.prepayment, Money::from_rubles(3500));
        assert_eq!(back.prepayment, Money::from_rubles(3500));
        let again = t
            .core
            .issue_order_with(&admin(), o.id, back.version, IssueRequest::default())
            .await?;
        let due = again.final_price.unwrap().kopecks()
            - again.prepayment.kopecks()
            - again.discount.kopecks();
        assert_eq!(due, 0, "{}", t.label);

        // Тот же перевод через приём по гарантии.
        let warranty = t
            .core
            .accept_legacy_warranty_case(
                &admin(),
                o.id,
                again.version,
                LegacyWarrantyCase {
                    complaint: "Снова".into(),
                    at: None,
                },
            )
            .await?;
        assert_eq!(warranty.prepayment, Money::from_rubles(3500));
    }
    Ok(())
}

#[tokio::test]
async fn warranty_case_restages_at_issue_payments() -> Result<(), CoreError> {
    for t in cores().await {
        issuable(&t).await;
        let o = priced(&t).await;
        let issued = t
            .core
            .issue_order_with(&admin(), o.id, o.version, with_payment(3000))
            .await?;
        t.core
            .accept_legacy_warranty_case(
                &admin(),
                o.id,
                issued.version,
                LegacyWarrantyCase {
                    complaint: "Снова".into(),
                    at: None,
                },
            )
            .await?;
        let r = t.core.list_order_payments(&admin(), o.id).await?;
        assert_before_issue(&r, &[500, 3000].map(Money::from_rubles), t.label);
        assert_eq!(r.prepayment, Money::from_rubles(3500));
    }
    Ok(())
}

#[tokio::test]
async fn changing_an_issued_status_kind_restages_its_orders_including_deleted()
-> Result<(), CoreError> {
    for t in cores().await {
        issuable(&t).await;
        let status_id = bought(&t).await;
        let issue = async |target| -> Result<Order, CoreError> {
            let o = priced(&t).await;
            t.core
                .issue_order_with(
                    &admin(),
                    o.id,
                    o.version,
                    IssueRequest {
                        status_id: target,
                        payment: Some(Money::from_rubles(3000)),
                        ..Default::default()
                    },
                )
                .await
        };
        let live = issue(Some(status_id)).await?;
        let deleted = issue(Some(status_id)).await?;
        for o in [&live, &deleted] {
            let paid = t
                .core
                .add_order_payment(
                    &admin(),
                    o.id,
                    pay(o.received_at.date(), 50, "", "after-issue"),
                )
                .await?;
            assert_eq!(paid.payments[2].stage, PaymentStage::AfterIssue);
        }
        let before = priced(&t).await;
        let issued = crate::common::settlements::issue_on_credit(
            &t.core,
            &admin(),
            before.id,
            before.version,
        )
        .await?;
        let unchanged = t
            .core
            .change_status(&admin(), before.id, issued.version, status_id)
            .await?;
        let before_payments = t.core.list_order_payments(&admin(), before.id).await?;
        assert_eq!(before_payments.payments.len(), 1);
        t.core
            .delete_order(&admin(), deleted.id, deleted.version)
            .await?;
        let other_status = issue(None).await?;

        t.core
            .update_status(
                &admin(),
                status_id,
                mw_core::StatusPatch {
                    kind: Some(StatusKind::Ready),
                    ..Default::default()
                },
            )
            .await?;

        assert_eq!(
            t.core
                .list_order_payments(&admin(), before.id)
                .await?
                .payments,
            before_payments.payments
        );
        let still = t.core.get_order(&admin(), before.id).await?;
        assert_eq!(still.version, unchanged.version);
        assert_eq!(still.prepayment, Money::from_rubles(500));
        assert_eq!(
            t.core.get_order(&admin(), live.id).await?.version,
            live.version
        );
        for id in [live.id, deleted.id] {
            let payments = t.core.list_order_payments(&admin(), id).await?;
            assert_eq!(payments.prepayment, Money::from_rubles(3550), "{}", t.label);
            assert_before_issue(&payments, &[500, 3000, 50].map(Money::from_rubles), t.label);
            assert_eq!(
                t.core.get_order(&admin(), id).await?.prepayment,
                payments.paid
            );
        }
        let other = t
            .core
            .list_order_payments(&admin(), other_status.id)
            .await?;
        assert_eq!(other.payments[1].stage, PaymentStage::AtIssue);
        assert_eq!(other.prepayment, Money::from_rubles(500));
    }
    Ok(())
}

#[tokio::test]
async fn restaging_needs_a_change_of_kind() -> Result<(), CoreError> {
    for t in cores().await {
        issuable(&t).await;
        let bought = bought(&t).await;
        let o = priced(&t).await;
        let issued = t
            .core
            .issue_order_with(&admin(), o.id, o.version, with_payment(3000))
            .await?;
        t.core
            .change_status(&admin(), o.id, issued.version, bought)
            .await?;
        let r = t.core.list_order_payments(&admin(), o.id).await?;
        assert_eq!(r.payments[1].stage, PaymentStage::AtIssue, "{}", t.label);
        assert_eq!(r.prepayment, Money::from_rubles(500));
    }
    Ok(())
}

#[tokio::test]
async fn issue_without_payment_keeps_the_old_summary() -> Result<(), CoreError> {
    for t in cores().await {
        issuable(&t).await;
        let o = priced(&t).await;
        crate::common::settlements::issue_on_credit(&t.core, &admin(), o.id, o.version).await?;
        let a = last_audit(&t.core, o.id).await;
        assert_eq!(a.action, "order.status_changed", "{}", t.label);
        assert!(a.summary.starts_with("Статус: «") && !a.summary.contains("оплата"));
        assert_eq!(a.summary.matches('«').count(), 2);
        assert!(a.details.unwrap().get("payment").is_none());
        assert_eq!(rows_of(&t, o.id).await, 1);
    }
    Ok(())
}

#[tokio::test]
async fn cash_permission_is_separate_from_order_editing() -> Result<(), CoreError> {
    for t in cores().await {
        issuable(&t).await;
        let editor = actor_with(&[Permission::OrdersEdit, Permission::OrdersCreate]);
        let cashier = actor_with(&[Permission::Cash]);
        let denied = t
            .core
            .create_order(
                &editor,
                NewOrder {
                    prepayment: Money::from_rubles(10),
                    request_key: Some(uuid::Uuid::new_v4().to_string()),
                    ..sample_new_order()
                },
            )
            .await;
        assert!(matches!(
            denied,
            Err(CoreError::Forbidden(Permission::Cash))
        ));
        let o = t.core.create_order(&editor, sample_new_order()).await?;
        let p = pay(o.received_at.date(), 42, "", "only-cash");
        assert!(matches!(
            t.core.add_order_payment(&editor, o.id, p.clone()).await,
            Err(CoreError::Forbidden(Permission::Cash))
        ));
        assert!(matches!(
            t.core
                .issue_order_with(&editor, o.id, o.version, with_payment(10))
                .await,
            Err(CoreError::Forbidden(Permission::Cash))
        ));
        assert!(matches!(
            t.core.issue_order(&cashier, o.id, o.version).await,
            Err(CoreError::Forbidden(Permission::OrdersEdit))
        ));
        let paid = t.core.add_order_payment(&cashier, o.id, p).await?;
        let id = paid.payments[0].id;
        assert!(matches!(
            t.core.remove_order_payment(&editor, o.id, id).await,
            Err(CoreError::Forbidden(Permission::Cash))
        ));
        t.core.remove_order_payment(&cashier, o.id, id).await?;
        crate::common::settlements::issue_on_credit(&t.core, &editor, o.id, o.version).await?;
    }
    Ok(())
}

#[tokio::test]
async fn receipts_follow_payment_day_and_preserve_missing_methods() -> Result<(), CoreError> {
    use mw_domain::payment::PaymentMethod::{Card, Cash, Transfer};
    for t in cores().await {
        issuable(&t).await;
        let core = &t.core;
        let who = admin();
        let d = core.now().date();
        let time = chrono::NaiveTime::from_hms_opt(8, 41, 0).unwrap();
        let o = core
            .create_order(
                &who,
                NewOrder {
                    prepayment: Money::from_rubles(10),
                    request_key: Some(uuid::Uuid::new_v4().to_string()),
                    payment_method: Some(Cash),
                    payment_time: Some(time),
                    ..sample_new_order()
                },
            )
            .await?;
        let req = IssueRequest {
            payment_method: Some(Card),
            payment_time: Some(time),
            expected_paid: Some(Money::from_rubles(10)),
            stamp_issued_at: Some(false),
            ..with_payment(20)
        };
        let issued = core
            .issue_order_with(&who, o.id, o.version, req.clone())
            .await?;
        assert_eq!(issued.issued_at, None);
        assert!(core.issue_order_marked(&who, o.id, o.version, req).await?.1);
        t.clock.advance(Duration::days(2));
        let yesterday = d.succ_opt().unwrap();
        let mut p = pay(yesterday, 30, "", "paid-after");
        p.payment_method = Some(Transfer);
        p.payment_time = Some(time);
        let payments = core.add_order_payment(&who, o.id, p.clone()).await?;
        assert_eq!(payments.payments.len(), 3);
        for (row, method) in payments.payments.iter().zip([Cash, Card, Transfer]) {
            assert_eq!(row.payment_method, Some(method));
            assert_eq!(row.payment_time, Some(time));
        }
        assert_eq!(payments.payments[2].added_at, core.now());
        assert_eq!(
            payments,
            core.add_order_payment(&who, o.id, p.clone()).await?
        );
        for different in [
            NewOrderPayment {
                payment_method: Some(Cash),
                ..p.clone()
            },
            NewOrderPayment {
                payment_time: None,
                ..p.clone()
            },
        ] {
            assert_validation(
                core.add_order_payment(&who, o.id, different).await,
                &[("request_key", "duplicate")],
            );
        }
        let mut future = pay(core.now().date(), 1, "", "future");
        future.payment_time = Some(chrono::NaiveTime::from_hms_opt(9, 1, 0).unwrap());
        assert_validation(
            core.add_order_payment(&who, o.id, future).await,
            &[("payment_time", "payment_time")],
        );
        core.add_order_payment(&who, o.id, pay(yesterday, 5, "", "old"))
            .await?;
        let report = core.receipts_report(&who, None, None, None).await?;
        assert_eq!(report.days.len(), 2);
        assert_eq!(report.days[0].day, d);
        assert_eq!(report.days[0].totals.cash, Money::from_rubles(10));
        assert_eq!(report.days[0].totals.card, Money::from_rubles(20));
        assert_eq!(report.days[1].totals.transfer, Money::from_rubles(30));
        assert_eq!(report.totals.unknown, Money::from_rubles(5));
        assert_eq!(report.totals.total, Money::from_rubles(65));
        let one = core
            .receipts_report(&who, Some(yesterday), Some(yesterday), None)
            .await?;
        assert_eq!(one.totals.total, Money::from_rubles(35));
        assert!(
            core.receipts_report(&who, None, None, Some(999))
                .await?
                .days
                .is_empty()
        );
        assert_validation(
            core.receipts_report(&who, Some(yesterday), Some(d), None)
                .await,
            &[("to", "period_reversed")],
        );
        assert!(matches!(
            core.receipts_report(&actor_with(&[Permission::Cash]), None, None, None)
                .await,
            Err(CoreError::Forbidden(Permission::ReportsView))
        ));
        core.delete_order(&who, o.id, issued.version).await?;
        assert!(
            core.receipts_report(&who, None, None, None)
                .await?
                .days
                .is_empty()
        );
    }
    Ok(())
}

fn without_repair(
    outcome: mw_core::NoRepairOutcome,
    fee: i64,
    master: Option<i64>,
) -> IssueRequest {
    IssueRequest {
        expected_paid: Some(Money::from_rubles(500)),
        without_repair: Some(mw_core::WithoutRepair {
            outcome,
            reason: "  Нет запчастей  ".into(),
            diagnostic_price: Money::from_rubles(fee),
            master_user_id: master,
        }),
        ..Default::default()
    }
}

#[tokio::test]
async fn without_repair_free_refusal_preserves_prepayment_and_replays() -> Result<(), CoreError> {
    use mw_domain::money::PriceAdjustment;
    for t in cores().await {
        let o = priced(&t).await;
        let o = t
            .core
            .update_order(
                &admin(),
                o.id,
                o.version,
                OrderPatch {
                    warranty: Some("90 дней".into()),
                    work_done: Some("Разборка".into()),
                    discount_rule: Some(PriceAdjustment::PercentBps(1000)),
                    urgency_rule: Some(PriceAdjustment::Amount(Money::from_rubles(100))),
                    ..Default::default()
                },
            )
            .await?;
        let req = without_repair(mw_core::NoRepairOutcome::Declined, 0, None);
        let (issued, replayed) = t
            .core
            .issue_order_marked(&admin(), o.id, o.version, req.clone())
            .await?;
        assert!(!replayed);
        assert!(issued.issued_at.is_some());
        assert_eq!(issued.master_user_id, None);
        assert_eq!(issued.final_price, Some(Money::ZERO));
        assert_eq!(issued.discount_rule, PriceAdjustment::Amount(Money::ZERO));
        assert_eq!(issued.urgency_rule, PriceAdjustment::Amount(Money::ZERO));
        assert_eq!(
            issued.work_done,
            "Без ремонта\nОтказ клиента. Нет запчастей"
        );
        assert!(mw_domain::report::is_without_repair(&issued.work_done));
        assert_eq!(issued.warranty, "Без гарантии");
        assert_eq!(issued.warranty_term.unwrap().value, 0);
        let event = last_audit(&t.core, o.id).await;
        assert_eq!(event.details.unwrap()["without_repair"], "declined");
        let sums = t.core.list_order_payments(&admin(), o.id).await?;
        assert_eq!(sums.payments.len(), 1);
        assert_eq!(sums.paid, Money::from_rubles(500));
        assert_eq!(issued.prepayment, sums.paid);
        assert_eq!(
            t.core
                .issue_order_marked(&admin(), o.id, o.version, req)
                .await?,
            (issued, true)
        );
    }
    Ok(())
}

#[tokio::test]
async fn without_repair_checks_reason_master_fee_and_actual_payments_atomically()
-> Result<(), CoreError> {
    use mw_core::NoRepairOutcome::*;
    for t in cores().await {
        let o = priced(&t).await;
        let master = crate::common::make_master(&t.core, "Мастер").await;
        let issue = async |req| {
            t.core
                .issue_order_with(&admin(), o.id, o.version, req)
                .await
        };
        for outcome in [Declined, Diagnostics, Impossible] {
            let mut req = without_repair(outcome, 0, Some(master));
            req.without_repair.as_mut().unwrap().reason = "  ".into();
            assert_validation(issue(req).await, &[("reason", "required_for_issue")]);
        }
        for (outcome, fee) in [(Declined, 1), (Diagnostics, 0), (Impossible, 0)] {
            assert_validation(
                issue(without_repair(outcome, fee, None)).await,
                &[("master", "required_for_issue")],
            );
        }
        assert_validation(
            issue(without_repair(Declined, -1, None)).await,
            &[("diagnostic_price", "out_of_range")],
        );
        let mut req = without_repair(Diagnostics, 800, Some(master));
        req.expected_paid = Some(Money::ZERO);
        assert_validation(issue(req.clone()).await, &[("payment", "paid_changed")]);
        req.expected_paid = None;
        req.payment = Some(Money::from_rubles(301));
        assert_validation(issue(req.clone()).await, &[("payment", "out_of_range")]);
        req.payment = Some(Money::from_rubles(300));
        req.payment_time = Some(chrono::NaiveTime::from_hms_opt(9, 1, 0).unwrap());
        assert_validation(
            issue(req.clone()).await,
            &[("payment_time", "payment_time")],
        );
        assert_eq!(t.core.get_order(&admin(), o.id).await?, o);
        req.payment_time = None;
        let issued = issue(req.clone()).await?;
        assert_eq!(issued.final_price, Some(Money::from_rubles(800)));
        assert_eq!(issued.master_user_id, Some(master));
        assert_eq!(
            issued.work_done,
            "Без ремонта\nТолько диагностика. Нет запчастей"
        );
        assert_eq!(issue(req).await?, issued);
        let sums = t.core.list_order_payments(&admin(), o.id).await?;
        assert_eq!(sums.payments.len(), 2);
        assert_eq!(sums.paid, Money::from_rubles(800));
        let next = priced(&t).await;
        let result = t
            .core
            .issue_order_with(
                &admin(),
                next.id,
                next.version,
                without_repair(Impossible, 0, Some(master)),
            )
            .await?;
        assert_eq!(
            result.work_done,
            "Без ремонта\nРемонт невозможен. Нет запчастей"
        );
    }
    Ok(())
}

#[tokio::test]
async fn without_repair_decline_keeps_an_unlinked_legacy_master() -> Result<(), CoreError> {
    for t in cores().await {
        let mut bundle = crate::common::sample_bundle();
        bundle
            .orders
            .iter_mut()
            .find(|o| o.id == 10)
            .unwrap()
            .master = "-".into();
        t.core
            .import_bundle(&admin(), bundle, mw_core::ImportMode::IntoEmpty)
            .await?;
        let o = t.core.get_order(&admin(), 10).await?;
        assert_eq!(o.master_user_id, None);
        assert_eq!(o.master, "-");
        let mut req = without_repair(mw_core::NoRepairOutcome::Declined, 0, None);
        req.expected_paid = Some(Money::ZERO);
        let issued = t
            .core
            .issue_order_with(&admin(), o.id, o.version, req)
            .await?;
        assert_eq!(issued.master, o.master);
        assert_eq!(issued.master_user_id, None);
    }
    Ok(())
}

#[tokio::test]
async fn without_repair_undo_return_allows_only_the_unchanged_free_decline() -> Result<(), CoreError>
{
    for t in cores().await {
        let o = priced(&t).await;
        let req = without_repair(mw_core::NoRepairOutcome::Declined, 0, None);
        let issued = t
            .core
            .issue_order_with(&admin(), o.id, o.version, req)
            .await?;
        let back = t
            .core
            .change_status(&admin(), o.id, issued.version, o.status_id)
            .await?;
        let restore = async |version| {
            t.core
                .change_status_with(&admin(), o.id, version, issued.status_id, false)
                .await
        };
        assert_validation(
            t.core.issue_order(&admin(), o.id, back.version).await,
            &[("master", "required_for_issue")],
        );
        let restored = restore(back.version).await?;
        assert_eq!(restored.issued_at, issued.issued_at);
        assert_eq!(restored.work_done, issued.work_done);
        assert_eq!(restored.prepayment, issued.prepayment);
        let back = t
            .core
            .change_status(&admin(), o.id, restored.version, o.status_id)
            .await?;
        let restored = restore(back.version).await?;
        let back = t
            .core
            .change_status(&admin(), o.id, restored.version, o.status_id)
            .await?;
        let changed = t
            .core
            .update_order(
                &admin(),
                o.id,
                back.version,
                OrderPatch {
                    final_price: Some(Some(Money::from_rubles(500))),
                    ..Default::default()
                },
            )
            .await?;
        assert_validation(
            restore(changed.version).await,
            &[("master", "required_for_issue")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn without_repair_cannot_replace_the_result_of_an_already_issued_order()
-> Result<(), CoreError> {
    for t in cores().await {
        issuable(&t).await;
        let other = bought(&t).await;
        let o = priced(&t).await;
        let issued = t
            .core
            .issue_order_with(&admin(), o.id, o.version, with_payment(3000))
            .await?;
        let mut req = without_repair(mw_core::NoRepairOutcome::Declined, 0, None);
        req.status_id = Some(other);
        req.expected_paid = Some(Money::from_rubles(3500));
        assert_validation(
            t.core
                .issue_order_with(&admin(), o.id, issued.version, req)
                .await,
            &[("status_id", "issued")],
        );
        assert_eq!(t.core.get_order(&admin(), o.id).await?, issued);
    }
    Ok(())
}

#[tokio::test]
async fn removed_payment_request_never_creates_a_second_payment() -> Result<(), CoreError> {
    for t in cores().await {
        let o = order(&t).await;
        let actor = cashier(&t).await;
        let input = pay(o.received_at.date(), 300, "Иванов", "lost-reply");
        let taken = t
            .core
            .add_order_payment(&actor, o.id, input.clone())
            .await?;
        t.core
            .remove_order_payment(&admin(), o.id, taken.payments[0].id)
            .await?;
        assert_validation(
            t.core.add_order_payment(&actor, o.id, input).await,
            &[("request_key", "duplicate")],
        );
        assert_eq!(rows(&t).await, 0, "{}", t.label);
        assert_eq!(count_audit(&t.core, "order.payment_added").await, 1);
        assert_eq!(
            t.core.list_order_payments(&actor, o.id).await?.paid,
            Money::ZERO
        );
    }
    Ok(())
}

#[tokio::test]
async fn status_kind_change_restages_payments_in_bounded_queries() -> Result<(), CoreError> {
    use sea_orm::{IntoActiveModel, NotSet, Set};
    let mut measurements = Vec::new();
    for t in cores().await {
        issuable(&t).await;
        let status_id = bought(&t).await;
        let o = priced(&t).await;
        t.core
            .issue_order_with(
                &admin(),
                o.id,
                o.version,
                IssueRequest {
                    status_id: Some(status_id),
                    ..with_payment(3000)
                },
            )
            .await?;
        let ids = crate::common::copy_orders(&t, o.id, 99).await;
        let payments = order_payment::Entity::find().all(t.core.db()).await?;
        assert_eq!(payments.len(), 2);
        order_payment::Entity::insert_many(ids.iter().flat_map(|&id| {
            payments
                .iter()
                .cloned()
                .map(move |row| order_payment::ActiveModel {
                    id: NotSet,
                    order_id: Set(id),
                    request_key: Set(None),
                    ..row.into_active_model()
                })
        }))
        .exec(t.core.db())
        .await?;

        let (core, log) = crate::common::logged_core(&t).await;
        log.take();
        core.update_status(
            &admin(),
            status_id,
            mw_core::StatusPatch {
                kind: Some(StatusKind::Ready),
                ..Default::default()
            },
        )
        .await?;
        let count = log.take().len();
        measurements.push((t.label, count));
        eprintln!(
            "{}: {count} запросов на смену вида статуса 100 заказов",
            t.label
        );
        assert_eq!(
            t.core.get_order(&admin(), ids[98]).await?.prepayment,
            Money::from_rubles(3500)
        );
    }
    assert!(
        measurements.iter().all(|(_, count)| *count <= 50),
        "{measurements:?}"
    );
    Ok(())
}
