//! Финансы, документы и история первичного ремонта не меняются при повторном приёме.
#![allow(clippy::unwrap_used)]
use crate::common::{admin, cores, make_master, sample_new_order};
use mw_core::{Core, CoreError, IssueRequest, NewOrder, NewWarrantyCase, Order, OrderPatch};
use mw_domain::money::Money;

fn pay(rubles: i64) -> IssueRequest {
    IssueRequest {
        expected_paid: Some(Money::ZERO),
        payment: Some(Money::from_rubles(rubles)),
        ..Default::default()
    }
}

async fn repaired(c: &Core, o: &Order, master: i64, price: i64) -> Result<Order, CoreError> {
    c.update_order(
        &admin(),
        o.id,
        o.version,
        OrderPatch {
            final_price: Some(Some(Money::from_rubles(price))),
            master_user_id: Some(Some(master)),
            work_done: Some("Заменили дисплей".into()),
            warranty: Some("30 дней".into()),
            ..Default::default()
        },
    )
    .await
}

async fn sale(c: &Core) -> Result<Order, CoreError> {
    let master = make_master(c, "Мастер экрана").await;
    let o = c
        .create_order(
            &admin(),
            NewOrder {
                serial: "SCREEN-1".into(),
                color: "Синий".into(),
                device_password: "ПервыйПин".into(),
                internal_comment: "Только в первом заказе".into(),
                ..sample_new_order()
            },
        )
        .await?;
    let o = repaired(c, &o, master, 5000).await?;
    c.issue_order_with(&admin(), o.id, o.version, pay(5000))
        .await
}

fn complaint(source: &Order) -> NewWarrantyCase {
    let d = source.device.as_ref().unwrap();
    NewWarrantyCase {
        complaint: "  Нет изображения  ".into(),
        at: None,
        request_key: "repeat-one".into(),
        device_id: d.device_id.clone(),
        device_version: d.device_version,
        confirm_open: false,
    }
}

#[tokio::test]
async fn linked_warranty_keeps_the_first_sale() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let source = sale(c).await?;
        let original = c.list_order_payments(a, source.id).await?;
        t.clock.advance(chrono::Duration::days(7));
        let next = c
            .accept_warranty_case(a, source.id, source.version, complaint(&source))
            .await?;
        assert_ne!(
            next.id, source.id,
            "У гарантийного приёма собственный номер"
        );
        assert_eq!(next.malfunction, "Нет изображения");
        assert_eq!(next.paid, Money::ZERO);
        assert!(
            next.work_done.is_empty()
                && next.internal_comment.is_empty()
                && next.device_password.is_empty()
        );
        assert_eq!(next.device.as_ref().unwrap().warranty_state, Some(Pending));
        assert_eq!(
            next.device.as_ref().unwrap().related_order_id,
            Some(source.id)
        );
        assert_eq!(next.received_by.as_ref().unwrap().at, c.now());
        assert_eq!(next.serial, source.serial);
        assert!(next.warranty.is_empty() && next.issued_at.is_none());
        assert_eq!(
            c.accept_warranty_case(a, source.id, source.version, complaint(&source))
                .await?,
            next
        );
        assert!(
            c.issue_order_with(a, next.id, next.version, decline())
                .await
                .is_err()
        );
        let next = decide(c, &next, Rejected).await?;
        let done = c
            .issue_order_with(a, next.id, next.version, decline())
            .await?;
        assert_eq!(done.paid, Money::ZERO);
        assert_eq!(done.final_price, Some(Money::ZERO));
        assert!(c.list_order_payments(a, next.id).await?.payments.is_empty());
        assert_eq!(c.list_order_payments(a, source.id).await?, original);
        let mut after = c.get_order(a, source.id).await?;
        after.device.as_mut().unwrap().device_version =
            source.device.as_ref().unwrap().device_version;
        assert_eq!(source, after);
        let cases = c.order_warranty_cases(a, source.id).await?;
        assert_eq!(cases[0].order_id, Some(done.id));
        assert_eq!(cases[0].warranty_state, Some(Rejected));
        assert!(!cases[0].active);
        assert_eq!(c.device_history(a, source.id).await?.visits.len(), 2);
    }
    Ok(())
}

use crate::common::{actor_with, status_id_by_name};
use mw_core::{NewOrderPayment, NoRepairOutcome, WarrantyDecision, WithoutRepair};
use mw_domain::{
    permission::Permission,
    status::StatusKind,
    warranty::WarrantyState::{self, *},
};

fn decline() -> IssueRequest {
    IssueRequest {
        expected_paid: Some(Money::ZERO),
        without_repair: Some(WithoutRepair {
            outcome: NoRepairOutcome::Declined,
            reason: "Отказ от платного ремонта".into(),
            diagnostic_price: Money::ZERO,
            master_user_id: None,
        }),
        ..Default::default()
    }
}
async fn decide(c: &Core, o: &Order, state: WarrantyState) -> Result<Order, CoreError> {
    c.decide_warranty(
        &admin(),
        o.id,
        o.version,
        WarrantyDecision {
            state,
            conclusion: "  Итог осмотра  ".into(),
        },
    )
    .await
}
fn deposit(c: &Core) -> NewOrderPayment {
    NewOrderPayment {
        payment_point_id: None,
        expected_version: None,
        expected_paid: None,
        expected_decision: None,
        day: c.now().date(),
        payment_time: None,
        payment_method: None,
        amount: Money::from_rubles(100),
        received_by: String::new(),
        request_key: "deposit".into(),
    }
}

#[tokio::test]
async fn decision_guards_status_payments_and_stale_clients() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let source = sale(c).await?;
        for p in [Permission::OrdersEdit, Permission::OrdersCreate] {
            assert!(matches!(
                c.accept_warranty_case(
                    &actor_with(&[p]),
                    source.id,
                    source.version,
                    complaint(&source)
                )
                .await,
                Err(CoreError::Forbidden(_))
            ));
        }
        let mut wrong = complaint(&source);
        wrong.at = Some(c.now() - chrono::Duration::days(1));
        assert!(
            c.accept_warranty_case(a, source.id, source.version, wrong)
                .await
                .is_err()
        );
        assert!(matches!(
            c.accept_warranty_case(a, source.id, source.version - 1, complaint(&source))
                .await,
            Err(CoreError::Conflict { .. })
        ));
        let o = c
            .accept_warranty_case(a, source.id, source.version, complaint(&source))
            .await?;
        let mut other = complaint(&source);
        other.request_key = "another-desk".into();
        assert!(matches!(
            c.accept_warranty_case(a, source.id, source.version, other)
                .await,
            Err(CoreError::Conflict { .. })
        ));
        assert!(c.add_order_payment(a, o.id, deposit(c)).await.is_err());
        assert!(
            c.update_status(
                a,
                o.status_id,
                mw_core::StatusPatch {
                    kind: Some(StatusKind::Issued),
                    ..Default::default()
                }
            )
            .await
            .is_err()
        );
        let o = c
            .change_status(
                a,
                o.id,
                o.version,
                status_id_by_name(c, "Диагностика").await,
            )
            .await?;
        assert_eq!(o.device.as_ref().unwrap().warranty_state, Some(Pending));
        let o = repaired(c, &o, source.master_user_id.unwrap(), 0).await?;
        assert!(
            c.change_status(a, o.id, o.version, source.status_id)
                .await
                .is_err()
        );
        assert!(c.issue_order(a, o.id, o.version).await.is_err());
        assert!(matches!(
            c.decide_warranty(
                &actor_with(&[]),
                o.id,
                o.version,
                WarrantyDecision {
                    state: Rejected,
                    conclusion: "Итог".into()
                }
            )
            .await,
            Err(CoreError::Forbidden(_))
        ));
        assert!(
            c.decide_warranty(
                a,
                o.id,
                o.version,
                WarrantyDecision {
                    state: Rejected,
                    conclusion: "  ".into()
                }
            )
            .await
            .is_err()
        );
        let covered = decide(c, &o, Covered).await?;
        assert_eq!(decide(c, &o, Covered).await?, covered);
        assert!(matches!(
            decide(c, &o, Rejected).await,
            Err(CoreError::Conflict { .. })
        ));
        assert!(c.add_order_payment(a, o.id, deposit(c)).await.is_err());
        assert!(
            c.issue_order_with(a, o.id, covered.version, pay(1))
                .await
                .is_err()
        );
        assert!(
            repaired(c, &covered, source.master_user_id.unwrap(), 1)
                .await
                .is_err()
        );
        let issued = c.issue_order(a, o.id, covered.version).await?;
        assert!(decide(c, &issued, Rejected).await.is_err());
        assert!(c.add_order_payment(a, o.id, deposit(c)).await.is_err());
        assert_eq!(c.get_order(a, o.id).await?.paid, Money::ZERO);
    }
    Ok(())
}

#[tokio::test]
async fn rejection_extras_and_paid_diagnostics_have_only_their_own_price() -> Result<(), CoreError>
{
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let source = sale(c).await?;
        let master = source.master_user_id.unwrap();
        for (state, price) in [(Rejected, 4000), (Extras, 700), (NoFault, 300)] {
            let original = c.get_order(a, source.id).await?;
            let mut req = complaint(&original);
            req.request_key = state.as_str().replace('_', "-");
            let o = c
                .accept_warranty_case(a, source.id, source.version, req)
                .await?;
            let o = decide(c, &o, state).await?;
            let mut issue = pay(price);
            let o = if state == NoFault {
                issue.without_repair = Some(WithoutRepair {
                    outcome: NoRepairOutcome::Diagnostics,
                    reason: "Дефект не проявился".into(),
                    diagnostic_price: Money::from_rubles(price),
                    master_user_id: Some(master),
                });
                o
            } else {
                repaired(c, &o, master, price).await?
            };
            let done = c.issue_order_with(a, o.id, o.version, issue).await?;
            assert_eq!(done.final_price, Some(Money::from_rubles(price)));
            assert_eq!(done.paid, Money::from_rubles(price));
            assert_eq!(
                c.get_order(a, source.id).await?.paid,
                Money::from_rubles(5000)
            );
        }
        let totals = c.order_report(a, &Default::default()).await?.totals;
        assert_eq!(
            (
                totals.warranty_cases,
                totals.warranty_covered,
                totals.warranty_rejected,
                totals.warranty_no_fault
            ),
            (3, 1, 1, 1)
        );
        assert_eq!(totals.warranty_extras, Money::from_rubles(700));
        assert_eq!(totals.revenue, Money::from_rubles(10000));
    }
    Ok(())
}

#[tokio::test]
async fn covered_part_is_a_cost_this_month_not_a_deduction_from_last_month() -> Result<(), CoreError>
{
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let source = sale(c).await?;
        let original = c.order_report(a, &Default::default()).await?.totals;
        t.clock.advance(chrono::Duration::days(23));
        let o = c
            .accept_warranty_case(a, source.id, source.version, complaint(&source))
            .await?;
        let covered = decide(c, &o, Covered).await?;
        assert_eq!(covered.final_price, Some(Money::ZERO));
        let o = repaired(c, &covered, source.master_user_id.unwrap(), 0).await?;
        let item = c
            .create_stock_item(
                a,
                mw_core::NewStockItem {
                    name: "Модуль".into(),
                    quantity: 2,
                    price: Money::from_rubles(1200),
                    ..Default::default()
                },
            )
            .await?;
        c.add_order_part(
            a,
            o.id,
            mw_core::NewOrderPart {
                stock_item_id: item.id,
                service_point_id: None,
                quantity: 1,
                request_key: "part".into(),
            },
        )
        .await?;
        let o = c.get_order(a, o.id).await?;
        c.issue_order(a, o.id, o.version).await?;
        assert_eq!(c.get_stock_item(a, item.id).await?.quantity, 1);
        assert!(c.list_order_parts(a, source.id).await?.parts.is_empty());
        assert_eq!(
            c.order_report(
                a,
                &mw_core::ReportFilter {
                    to: Some(source.received_at.date()),
                    ..Default::default()
                }
            )
            .await?
            .totals,
            original
        );
        let filter = mw_core::ReportFilter {
            from: Some(c.now().date()),
            to: Some(c.now().date()),
            ..Default::default()
        };
        let result = c.order_report(a, &filter).await?;
        let details = c.order_report_details(a, &filter).await?;
        assert_eq!(details.rows[0].master_percent, Some(50));
        assert_eq!(details.rows[0].master_pay, Money::ZERO);
        assert_eq!(result.totals.profit, Money::from_rubles(-1200));
        assert_eq!(result.totals.revenue, Money::ZERO);
        assert_eq!(result.totals.master_pay, Money::ZERO);
        assert_eq!(result.totals.warranty_cases, 1);
        assert_eq!(result.totals.warranty_covered, 1);
        assert_eq!(result.totals.warranty_costs, Money::from_rubles(1200));
    }
    Ok(())
}

#[tokio::test]
async fn one_intake_wins_and_dates_cannot_cross_the_source_issue() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let source = sale(c).await?;
        t.clock.advance(chrono::Duration::days(7));
        let req = complaint(&source);
        let mut b = req.clone();
        b.request_key = "second-desk".into();
        let (one, two) = tokio::join!(
            c.accept_warranty_case(a, source.id, source.version, req),
            c.accept_warranty_case(a, source.id, source.version, b)
        );
        let next = match (one, two) {
            (Ok(order), Err(CoreError::Conflict { .. }))
            | (Err(CoreError::Conflict { .. }), Ok(order)) => order,
            other => panic!("Ожидался один заказ и один конфликт, получено {other:?}"),
        };
        let early = source.received_at - chrono::Duration::days(1);
        assert!(
            c.update_order(
                a,
                next.id,
                next.version,
                OrderPatch {
                    received_at: Some(early),
                    ..Default::default()
                }
            )
            .await
            .is_err()
        );
        t.clock.advance(chrono::Duration::days(2));
        assert!(
            c.update_order(
                a,
                source.id,
                source.version,
                OrderPatch {
                    issued_at: Some(Some(c.now())),
                    ..Default::default()
                }
            )
            .await
            .is_err()
        );
        assert_eq!(c.device_history(a, source.id).await?.visits.len(), 2);
    }
    Ok(())
}

#[tokio::test]
async fn full_intake_can_select_an_older_sale_from_another_client_but_not_charge_while_pending()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let source = sale(c).await?;
        let link = source.device.as_ref().unwrap();
        let mut next = NewOrder {
            request_key: Some("second".into()),
            device: Some(mw_core::DeviceSelection {
                device_id: link.device_id.clone(),
                device_version: link.device_version,
                related_order_id: None,
                related_version: None,
                confirm_open: false,
                warranty: false,
            }),
            ..sample_new_order()
        };
        let middle = c.create_order(a, next.clone()).await?;
        let middle = repaired(c, &middle, source.master_user_id.unwrap(), 1000).await?;
        c.issue_order_with(a, middle.id, middle.version, pay(1000))
            .await?;
        let select = next.device.as_mut().unwrap();
        select.related_order_id = Some(source.id);
        select.related_version = Some(source.version);
        select.device_version = c
            .get_order(a, source.id)
            .await?
            .device
            .unwrap()
            .device_version;
        select.warranty = true;
        next.malfunction = "Жалоба нового владельца".into();
        next.request_key = Some("third".into());
        next.prepayment = Money::from_rubles(10);
        assert!(c.create_order(a, next.clone()).await.is_err());
        next.prepayment = Money::ZERO;
        let child = c.create_order(a, next).await?;
        let row = child.device.as_ref().unwrap();
        assert_eq!(
            (row.related_order_id, row.warranty_state),
            (Some(source.id), Some(Pending))
        );
        assert!(c.order_warranty_cases(a, source.id).await?.is_empty());
        let history = c.device_history(a, source.id).await?;
        assert_eq!(history.visits.len(), 3);
        assert!(history.visits[0].details.is_none());
        assert!(
            c.change_device(
                a,
                source.id,
                source.version,
                mw_core::DeviceChange {
                    device_id: row.device_id.clone(),
                    device_version: row.device_version,
                    action: mw_core::DeviceAction::Detach
                }
            )
            .await
            .is_err()
        );
    }
    Ok(())
}

#[tokio::test]
async fn warranty_extras_need_a_positive_total_after_discount() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let source = sale(c).await?;
        let child = c
            .accept_warranty_case(a, source.id, source.version, complaint(&source))
            .await?;
        let child = decide(c, &child, Extras).await?;
        let child = repaired(c, &child, source.master_user_id.unwrap(), 700).await?;
        let discounted = c
            .update_order(
                a,
                child.id,
                child.version,
                OrderPatch {
                    discount: Some(Money::from_rubles(700)),
                    ..Default::default()
                },
            )
            .await?;
        assert!(
            matches!(c.issue_order(a,discounted.id,discounted.version).await,Err(CoreError::Validation(fields)) if fields.iter().any(|f| f.field=="warranty_state"))
        );
        assert!(c.get_order(a, child.id).await?.issued_at.is_none());
    }
    Ok(())
}

#[tokio::test]
async fn warranty_on_an_earlier_repair_uses_the_current_identification() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let source = sale(c).await?;
        let original = source.device.as_ref().unwrap();
        t.clock.advance(chrono::Duration::days(1));
        let next = c
            .create_order(
                a,
                NewOrder {
                    client: mw_core::ClientRef::Existing(source.client_id),
                    device: Some(mw_core::DeviceSelection {
                        device_id: original.device_id.clone(),
                        device_version: original.device_version,
                        confirm_open: false,
                        related_order_id: None,
                        related_version: None,
                        warranty: false,
                    }),
                    serial: "001234567890123".into(),
                    serial_kind: Some(mw_core::SerialKind::Sn),
                    color: "Чёрный".into(),
                    ..sample_new_order()
                },
            )
            .await?;
        let next = repaired(c, &next, source.master_user_id.unwrap(), 400).await?;
        c.issue_order_with(a, next.id, next.version, pay(400))
            .await?;
        let older = c.get_order(a, source.id).await?;
        let again = c
            .accept_warranty_case(a, source.id, source.version, complaint(&older))
            .await?;
        assert_eq!(again.serial, "001234567890123");
        assert_eq!(again.serial_kind, Some(mw_core::SerialKind::Sn));
        assert_eq!(again.color, "Чёрный");
        assert_eq!(again.device.unwrap().related_order_id, Some(source.id));
        assert_eq!(c.get_order(a, source.id).await?.serial, "SCREEN-1");
    }
    Ok(())
}

#[tokio::test]
async fn transferred_warranty_keeps_the_first_payment_and_finishes_in_the_copy()
-> Result<(), CoreError> {
    for t in cores().await {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("мастерская");
        std::fs::create_dir(&data).unwrap();
        let copy = root.path().join("копия");
        let c = t.core.with_attachments_dir(data);
        let a = &admin();
        let sale = sale(&c).await?;
        let initial = c.list_order_payments(a, sale.id).await?;
        t.clock.advance(chrono::Duration::days(7));
        let next = c
            .accept_warranty_case(a, sale.id, sale.version, complaint(&sale))
            .await?;
        let before = c.device_history(a, next.id).await?;
        c.export_workshop(a, &copy).await?;
        let db = mw_db::connect(&mw_db::sqlite_url(&copy.join("mywork.db"))).await?;
        let restored = Core::open(db.clone(), t.clock.clone(), "UTC").await?;
        assert_eq!(restored.device_history(a, sale.id).await?, before);
        assert_eq!(restored.list_order_payments(a, sale.id).await?, initial);
        assert_eq!(
            restored.list_order_payments(a, next.id).await?.paid,
            Money::ZERO
        );
        let next = decide(&restored, &next, Rejected).await?;
        let next = repaired(&restored, &next, sale.master_user_id.unwrap(), 4000).await?;
        let done = restored
            .issue_order_with(a, next.id, next.version, pay(4000))
            .await?;
        assert_eq!(done.paid, Money::from_rubles(4000));
        assert_eq!(restored.list_order_payments(a, sale.id).await?, initial);
        let receipts = restored.receipts_report(a, None, None, None).await?;
        assert_eq!(receipts.totals.total, Money::from_rubles(9000));
        let newest = restored
            .accept_warranty_case(
                a,
                done.id,
                done.version,
                NewWarrantyCase {
                    request_key: "third-in-copy".into(),
                    ..complaint(&done)
                },
            )
            .await?;
        assert_eq!(restored.device_history(a, newest.id).await?.visits.len(), 3);
        assert_eq!(c.device_history(a, sale.id).await?, before);
        drop(restored);
        db.close().await?;
    }
    Ok(())
}

#[tokio::test]
async fn undo_return_of_no_fault_restores_only_the_unmodified_issue() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let source = sale(c).await?;
        let child = c
            .accept_warranty_case(a, source.id, source.version, complaint(&source))
            .await?;
        let checked = decide(c, &child, NoFault).await?;
        let issued = c
            .issue_order_with(
                a,
                child.id,
                checked.version,
                IssueRequest {
                    without_repair: Some(WithoutRepair {
                        outcome: NoRepairOutcome::Diagnostics,
                        reason: "Изображение не пропадает".into(),
                        diagnostic_price: Money::from_rubles(500),
                        master_user_id: source.master_user_id,
                    }),
                    ..pay(500)
                },
            )
            .await?;
        let mut paid = c.list_order_payments(a, child.id).await?.payments;
        assert_eq!(paid.len(), 1);
        assert_eq!(paid[0].stage, mw_domain::payment::PaymentStage::AtIssue);
        let open_status = status_id_by_name(c, "Диагностика").await;
        let open = c
            .change_status(a, child.id, issued.version, open_status)
            .await?;
        // По общему правилу все уже внесённые деньги при возврате остаются предоплатой.
        paid[0].stage = mw_domain::payment::PaymentStage::BeforeIssue;
        assert_eq!(c.list_order_payments(a, child.id).await?.payments, paid);
        assert!(c.issue_order(a, child.id, open.version).await.is_err());
        let again = c
            .change_status_with(a, child.id, open.version, issued.status_id, false)
            .await?;
        assert_eq!(again.issued_at, issued.issued_at);
        // У восстановления своя запись журнала. Все условия расчёта должны совпадать.
        let mut previous = issued.settlement.unwrap();
        let restored = again.settlement.unwrap();
        assert!(restored.decision_id > previous.decision_id);
        previous.decision_id = restored.decision_id;
        assert_eq!(restored, previous);
        let totals = c.order_report(a, &Default::default()).await?.totals;
        assert_eq!(totals.warranty_no_fault, 1);
        assert_eq!(totals.revenue, Money::from_rubles(5500));
        assert_eq!(
            c.receipts_report(a, None, None, None).await?.totals.total,
            Money::from_rubles(5500)
        );
        assert_eq!(again.work_done, issued.work_done);
        assert_eq!(c.list_order_payments(a, child.id).await?.payments, paid);
        let back = c
            .change_status(a, child.id, again.version, open_status)
            .await?;
        let modified = c
            .update_order(
                a,
                child.id,
                back.version,
                OrderPatch {
                    work_done: Some("Другой результат".into()),
                    ..Default::default()
                },
            )
            .await?;
        assert!(
            c.change_status_with(a, child.id, modified.version, issued.status_id, false)
                .await
                .is_err()
        );
    }
    Ok(())
}

#[tokio::test]
async fn issued_extras_cannot_lose_the_price_after_discount_or_correction() -> Result<(), CoreError>
{
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let original = sale(c).await?;
        let order = c
            .accept_warranty_case(a, original.id, original.version, complaint(&original))
            .await?;
        let checked = decide(c, &order, Extras).await?;
        let repair = repaired(c, &checked, original.master_user_id.unwrap(), 700).await?;
        let done = c
            .issue_order_with(a, repair.id, repair.version, pay(700))
            .await?;
        for patch in [
            OrderPatch {
                discount: Some(Money::from_rubles(700)),
                ..Default::default()
            },
            OrderPatch {
                final_price: Some(Some(Money::ZERO)),
                ..Default::default()
            },
            OrderPatch {
                final_price: Some(None),
                ..Default::default()
            },
        ] {
            assert!(
                matches!(
                    c.update_order(a, done.id, done.version, patch).await,
                    Err(CoreError::Validation(_))
                ),
                "{}",
                t.label
            );
            assert_eq!(c.get_order(a, done.id).await?, done);
        }
        assert_eq!(
            c.order_report(a, &Default::default())
                .await?
                .totals
                .warranty_extras,
            Money::from_rubles(700)
        );
    }
    Ok(())
}

#[tokio::test]
async fn covered_then_rejected_clears_system_price() -> Result<(), CoreError> {
    use mw_domain::issue::IssueRequirement;
    use serde_json::json;

    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let source = sale(c).await?;
        c.update_settings(
            a,
            mw_core::SettingsPatch {
                issue_required: Some(vec![IssueRequirement::FinalPrice]),
                ..Default::default()
            },
        )
        .await?;
        let case = c
            .accept_warranty_case(a, source.id, source.version, complaint(&source))
            .await?;
        assert_eq!(case.final_price, None);
        let covered = decide(c, &case, Covered).await?;
        assert_eq!(covered.final_price, Some(Money::ZERO));
        let set = crate::common::last_audit(c, case.id).await;
        let rejected = decide(c, &covered, Rejected).await?;
        assert_eq!(rejected.final_price, None);
        let cleared = crate::common::last_audit(c, case.id).await;
        crate::common::assert_validation(
            c.issue_order(a, case.id, rejected.version).await,
            &[("final_price", "required_for_issue")],
        );
        assert_eq!(set.action, "order.warranty_decision");
        assert!(set.summary.contains("Базовая цена"));
        assert_eq!(
            set.details.unwrap()["changes"]["final_price"],
            json!([null, 0])
        );
        assert!(cleared.summary.contains("Базовая цена снята"));
        assert_eq!(
            cleared.details.unwrap()["changes"]["final_price"],
            json!([0, null])
        );
    }
    Ok(())
}

use mw_core::{CashCommand, CashFilter, CashOperation, WarrantyRefund};
use mw_domain::payment::PaymentMethod::{Card, Cash};

fn payout(key: &str, expected: WarrantyRefund, amount: i64) -> CashCommand {
    CashCommand {
        request_key: key.into(),
        operation: CashOperation::WarrantyRefund {
            expected,
            point_id: 0,
            method: Cash,
            amount: Money::from_rubles(amount),
            note: "Повторилась неисправность".into(),
        },
    }
}

#[tokio::test]
async fn warranty_refund_covers_both_payments_and_reverses_the_waiver() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let master = make_master(c, "Мастер гарантии").await;
        let order = c.create_order(a, sample_new_order()).await?;
        let order = repaired(c, &order, master, 5000).await?;
        c.add_order_payment(
            a,
            order.id,
            NewOrderPayment {
                payment_method: Some(Card),
                ..deposit(c)
            },
        )
        .await?;
        let source = c
            .issue_order_with(
                a,
                order.id,
                order.version,
                IssueRequest {
                    expected_paid: Some(Money::from_rubles(100)),
                    payment_method: Some(Cash),
                    ..pay(4900)
                },
            )
            .await?;
        let next = c
            .accept_warranty_case(a, source.id, source.version, complaint(&source))
            .await?;
        assert!(c.warranty_refund(a, next.id).await.is_err());
        let next = decide(c, &next, Covered).await?;
        let old = c.warranty_refund(a, next.id).await?;
        let done = c
            .issue_order_with(a, next.id, next.version, decline())
            .await?;
        assert!(
            c.post_cash(a, payout("stale-case", old, 5000))
                .await
                .is_err()
        );
        let preview = c.warranty_refund(a, done.id).await?;
        assert_eq!(preview.order_id, source.id);
        assert_eq!(preview.payments.len(), 2);
        let cmd = payout("full-refund", preview.clone(), 5000);
        let id = c.post_cash(a, cmd.clone()).await?;
        assert_eq!(id, c.post_cash(a, cmd).await?);
        assert!(
            c.post_cash(a, payout("another-key", preview, 5000))
                .await
                .is_err()
        );
        assert_eq!(c.get_order(a, done.id).await?.paid, Money::ZERO);
        let after = c.get_order(a, source.id).await?;
        assert_eq!(after.final_price, source.final_price);
        assert_eq!(after.issued_at, source.issued_at);
        assert_eq!((after.paid, after.prepayment), (Money::ZERO, Money::ZERO));
        let s = after.settlement.unwrap();
        assert_eq!(s.waiver, Money::from_rubles(5000));
        let totals = s.totals(
            after.final_price,
            after.urgency_fee,
            after.discount,
            after.paid,
        )?;
        assert_eq!(totals.service_revenue, Some(Money::ZERO));
        assert_eq!(totals.debt, Money::ZERO);
        assert!(!totals.needs_review);
        let report = c.order_report(a, &Default::default()).await?.totals;
        assert_eq!((report.revenue, report.waiver), (Money::ZERO, s.waiver));
        // «Поступления» показывают валовые оплаты. Выплату отражает касса.
        assert_eq!(
            c.receipts_report(a, None, None, None).await?.totals.total,
            source.paid
        );
        let debts = c.debt_report(a).await?;
        assert!(debts.review.is_empty() && debts.total == Money::ZERO);
        assert!(
            c.order_history(a, done.id, Default::default())
                .await?
                .items
                .iter()
                .any(|e| e.action == "order.warranty_refund"
                    && e.summary.contains(&format!("№ {}", source.id)))
        );
        let book = c.cash_book(a, &CashFilter::default()).await?;
        assert_eq!(book.totals.expense, Money::from_rubles(5000));
        assert_eq!(book.totals.closing, Money::ZERO);
        let refunds: Vec<_> = book
            .items
            .iter()
            .filter(|row| row.warranty_order_id == Some(done.id))
            .collect();
        assert_eq!(refunds.len(), 2);
        let by_warranty = CashFilter {
            search: Some(format!("№ {}", done.id)),
            ..Default::default()
        };
        assert_eq!(c.cash_book(a, &by_warranty).await?.items.len(), 2);
        let cashier = actor_with(&[
            Permission::CashView,
            Permission::CashManage,
            Permission::Cash,
        ]);
        assert!(
            !c.cash_book(&cashier, &CashFilter::default())
                .await?
                .items
                .iter()
                .any(|row| row.warranty_order_id.is_some() && row.can_reverse)
        );
        for row in refunds {
            let undo = CashCommand {
                request_key: format!("undo-{}", row.id),
                operation: CashOperation::Reverse {
                    entry_id: row.id,
                    note: "Ошибка".into(),
                },
            };
            assert!(c.post_cash(&cashier, undo.clone()).await.is_err());
            c.post_cash(a, undo).await?;
        }
        let restored = c.get_order(a, source.id).await?;
        assert_eq!(restored.paid, source.paid);
        assert_eq!(restored.settlement.unwrap().waiver, Money::ZERO);
        assert_eq!(
            c.order_report(a, &Default::default()).await?.totals.revenue,
            source.paid
        );
        assert_eq!(
            c.receipts_report(a, None, None, None).await?.totals.total,
            source.paid
        );
    }
    Ok(())
}

#[tokio::test]
async fn warranty_refund_checks_source_permissions_and_remaining_balance() -> Result<(), CoreError>
{
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let master = make_master(c, "Мастер ремонта").await;
        let order = c.create_order(a, sample_new_order()).await?;
        let order = repaired(c, &order, master, 5000).await?;
        let source = c
            .issue_order_with(
                a,
                order.id,
                order.version,
                IssueRequest {
                    payment_method: Some(Card),
                    ..pay(5000)
                },
            )
            .await?;
        let next = c
            .accept_warranty_case(a, source.id, source.version, complaint(&source))
            .await?;
        let next = decide(c, &next, Covered).await?;
        let preview = c.warranty_refund(a, next.id).await?;
        for missing in [
            Permission::CashView,
            Permission::CashManage,
            Permission::Cash,
            Permission::OrdersEdit,
        ] {
            let rights: Vec<_> = [
                Permission::CashView,
                Permission::CashManage,
                Permission::Cash,
                Permission::OrdersEdit,
            ]
            .into_iter()
            .filter(|p| *p != missing)
            .collect();
            let actor = actor_with(&rights);
            assert!(c.warranty_refund(&actor, next.id).await.is_err());
            assert!(
                c.post_cash(&actor, payout("forbidden", preview.clone(), 2000))
                    .await
                    .is_err()
            );
        }
        let mut wrong = preview.clone();
        wrong.order_id = order.id + 1;
        assert!(c.post_cash(a, payout("wrong", wrong, 2000)).await.is_err());
        assert!(
            c.post_cash(a, payout("overpaid", preview.clone(), 5001))
                .await
                .is_err()
        );
        let (one, two) = tokio::join!(
            c.post_cash(a, payout("partial-one", preview.clone(), 2000)),
            c.post_cash(a, payout("partial-two", preview.clone(), 2000))
        );
        assert_ne!(one.is_ok(), two.is_ok(), "{one:?} / {two:?}");
        let after = c.get_order(a, order.id).await?;
        assert_eq!(after.paid, Money::from_rubles(3000));
        assert_eq!(after.settlement.unwrap().waiver, Money::from_rubles(2000));
        let current = c.warranty_refund(a, next.id).await?;
        assert_eq!(current.paid, Money::from_rubles(3000));
        c.post_cash(a, payout("manual", current.clone(), 3001))
            .await
            .unwrap_err();
        c.post_cash(
            a,
            CashCommand {
                request_key: "from-book".into(),
                operation: CashOperation::Refund {
                    entry_id: current.payments[0].entry_id,
                    point_id: 0,
                    method: Card,
                    amount: Money::from_rubles(1),
                    expected: current.paid,
                    note: "Через кассу".into(),
                },
            },
        )
        .await?;
        assert!(
            c.post_cash(a, payout("stale-payment", current, 1000))
                .await
                .is_err()
        );
        assert_eq!(
            c.get_order(a, order.id).await?.paid,
            Money::from_rubles(2999)
        );
    }
    Ok(())
}

#[tokio::test]
async fn warranty_refund_uses_payment_time_after_debt_is_paid() -> Result<(), CoreError> {
    use chrono::NaiveTime;
    use mw_core::{IssueDecision, IssueSettlement};

    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let master = make_master(c, "Мастер ремонта").await;
        let order = c.create_order(a, sample_new_order()).await?;
        let order = repaired(c, &order, master, 5000).await?;
        let source = c
            .issue_order_with(
                a,
                order.id,
                order.version,
                IssueRequest {
                    settlement: Some(IssueSettlement {
                        kind: IssueDecision::Collectible,
                        reason: None,
                    }),
                    payment_method: Some(Cash),
                    ..pay(1000)
                },
            )
            .await?;
        let case = c
            .accept_warranty_case(a, source.id, source.version, complaint(&source))
            .await?;
        let case = decide(c, &case, Covered).await?;
        assert!(c.warranty_refund(a, case.id).await.is_err());
        t.clock.advance(chrono::Duration::hours(7));
        for (key, method, hour) in [("afternoon", Card, 15), ("morning", Cash, 10)] {
            c.add_order_payment(
                a,
                source.id,
                NewOrderPayment {
                    payment_method: Some(method),
                    payment_time: NaiveTime::from_hms_opt(hour, 0, 0),
                    amount: Money::from_rubles(2000),
                    request_key: key.into(),
                    ..deposit(c)
                },
            )
            .await?;
        }
        let preview = c.warranty_refund(a, case.id).await?;
        assert_eq!(preview.payments[0].method, Card);
        assert_eq!(preview.payments[2].available, Money::from_rubles(1000));
        c.post_cash(a, payout("paid-late", preview, 500)).await?;
        let after = c.warranty_refund(a, case.id).await?;
        assert_eq!(after.payments[0].available, Money::from_rubles(1500));
        assert_eq!(c.debt_report(a).await?.total, Money::ZERO);
    }
    Ok(())
}
