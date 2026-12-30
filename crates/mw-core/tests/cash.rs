//! Связь реальных платежей, кассы, прав и истории на SQLite и PostgreSQL.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;

use chrono::Duration;
use common::{actor_with, admin, assert_validation, cores, count_audit, sample_new_order};
use mw_core::{
    CashCommand, CashFilter, CashOpeningQuery, CoreError, IssueRequest, NewOrder, NewOrderPayment,
    OrderPatch,
};
use mw_domain::money::Money;
use mw_domain::payment::PaymentMethod::{Card, Cash};
use mw_domain::permission::Permission;
use serde_json::{Value, json};

fn rub(n: i64) -> Money {
    Money::from_rubles(n)
}
fn command(key: &str, operation: Value) -> CashCommand {
    serde_json::from_value(json!({"request_key":key,"operation":operation})).unwrap()
}
fn movement(key: &str, point: i64, n: i64, expense: bool) -> CashCommand {
    command(
        key,
        json!({"kind":if expense {"expense"} else {"income"}, "point_id":point,
        "day":"2026-11-11","amount":rub(n), "method":if expense {"card"} else {"cash"},
        "category":if expense {"Закупка запчастей"} else {"Прочие поступления"},
        "contact":"Пример", "note":"Матрицы"}),
    )
}
fn at(point_id: i64) -> CashFilter {
    CashFilter {
        point_id: Some(point_id),
        ..Default::default()
    }
}

#[tokio::test]
async fn private_cash_notes_are_not_exposed_in_general_audit() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        c.post_cash(&admin(), movement("expense", 0, 200, true))
            .await?;
        let public = c
            .list_audit(
                &actor_with(&[Permission::AuditView]),
                &Default::default(),
                10,
                0,
            )
            .await?
            .items
            .remove(0);
        assert_eq!(public.summary, "Операция кассы");
        assert!(public.details.is_none());
        let private = c
            .list_audit(&admin(), &Default::default(), 10, 0)
            .await?
            .items
            .remove(0);
        assert_eq!(private.details.unwrap()["note"], json!("Матрицы"));
    }
    Ok(())
}

#[tokio::test]
async fn excel_uses_all_selected_rows_and_numeric_amounts() -> Result<(), CoreError> {
    use calamine::{Data, Reader, Xlsx, open_workbook_from_rs};
    use std::io::Cursor;
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        c.post_cash(&a, movement("one", 0, 55350, false)).await?;
        c.post_cash(&a, movement("two", 0, 8000, false)).await?;
        c.post_cash(&a, movement("three", 0, 19550, true)).await?;
        let file = c
            .cash_book_xlsx(
                &a,
                &CashFilter {
                    from: Some(c.now().date()),
                    method: Some("cash".into()),
                    limit: Some(1),
                    offset: Some(1),
                    ..at(0)
                },
            )
            .await?;
        assert!(file.name.starts_with("Касса"));
        let mut book: Xlsx<Cursor<Vec<u8>>> =
            open_workbook_from_rs(Cursor::new(file.bytes)).unwrap();
        let data = book.worksheet_range("Операции").unwrap();
        let col = data
            .rows()
            .next()
            .unwrap()
            .iter()
            .position(|v| v == &Data::String("Изменение остатка".into()))
            .unwrap();
        assert_eq!(data.height(), 3);
        assert_eq!(data[(1, col)], Data::Float(8000.0));
        assert_eq!(data[(2, col)], Data::Float(55350.0));
        let totals = book.worksheet_range("Итоги").unwrap();
        for (label, amount) in [
            ("Остаток на конец", 43800.0),
            ("Расход", 19550.0),
            ("Расход в выборке", 0.0),
            ("Изменение по выбранным строкам", 63350.0),
        ] {
            let row = totals
                .rows()
                .find(|r| r[0] == Data::String(label.into()))
                .unwrap();
            assert_eq!(row[1], Data::Float(amount), "{}: {label}", t.label);
        }
        assert!(book.worksheet_range("По способам").is_ok());
    }
    Ok(())
}

#[tokio::test]
async fn page_boundary_preserves_all_rows_and_filtered_kopecks() -> Result<(), CoreError> {
    use calamine::{Reader, Xlsx, open_workbook_from_rs};
    use std::io::Cursor;
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        // Больше размера страницы интерфейса и одной порции кассы на сервере.
        let mut ids = Vec::new();
        let day = c.now().date();
        for n in 0..515 {
            let cmd = command(
                &format!("entry-{n}"),
                json!({"kind":"income","day":day,"point_id":0,"method":"cash",
                    "amount":Money::from_kopecks(101),"category":"Продажа",
                    "contact":if n % 2 == 0 {"Покупатель"} else {"Мастерская"},"note":""}),
            );
            ids.push(c.post_cash(&a, cmd).await?);
        }
        ids.reverse();
        let filter = CashFilter {
            from: Some(day),
            to: Some(day),
            limit: Some(500),
            ..at(0)
        };
        let first = c.cash_book(&a, &filter).await?;
        let last = c
            .cash_book(
                &a,
                &CashFilter {
                    offset: Some(500),
                    ..filter.clone()
                },
            )
            .await?;
        assert_eq!(
            (first.total, first.items.len(), last.items.len()),
            (515, 500, 15)
        );
        assert_eq!(first.totals.income, Money::from_kopecks(52_015));
        assert_eq!(first.totals, last.totals);
        assert_eq!(
            first
                .items
                .iter()
                .chain(&last.items)
                .map(|row| row.id)
                .collect::<Vec<_>>(),
            ids
        );
        let selected = CashFilter {
            search: Some("пОкУпАТЕЛЬ".into()),
            limit: Some(10),
            offset: Some(250),
            ..filter
        };
        let page = c.cash_book(&a, &selected).await?;
        assert_eq!((page.total, page.items.len()), (258, 8));
        assert_eq!(page.selected.income, Money::from_kopecks(26_058));
        assert_eq!(page.totals, first.totals);
        let file = c.cash_book_xlsx(&a, &selected).await?;
        let mut excel: Xlsx<Cursor<Vec<u8>>> =
            open_workbook_from_rs(Cursor::new(file.bytes)).unwrap();
        assert_eq!(excel.worksheet_range("Операции").unwrap().height(), 259);
    }
    Ok(())
}

#[tokio::test]
async fn payments_keep_their_point() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let p = c.create_service_point(&a, "Выдача").await?.id;
        let order = c
            .create_order(
                &a,
                NewOrder {
                    prepayment: rub(100),
                    request_key: Some(uuid::Uuid::new_v4().to_string()),
                    master_user_id: Some(common::make_master(c, "Мастер ремонта").await),
                    payment_method: Some(Cash),
                    ..sample_new_order()
                },
            )
            .await?;
        let new = c
            .update_order(
                &a,
                order.id,
                order.version,
                OrderPatch {
                    service_point_id: Some(Some(p)),
                    work_done: Some("Замена экрана".into()),
                    final_price: Some(Some(rub(1000))),
                    ..Default::default()
                },
            )
            .await?;
        let issued = c
            .issue_order_with(
                &a,
                new.id,
                new.version,
                IssueRequest {
                    payment: Some(rub(900)),
                    expected_paid: Some(rub(100)),
                    payment_method: Some(Card),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(c.cash_book(&a, &at(0)).await?.totals.income, rub(100));
        assert_eq!(c.cash_book(&a, &at(p)).await?.totals.income, rub(900));
        let input = NewOrderPayment {
            day: c.now().date(),
            payment_point_id: Some(0),
            payment_method: Some(Cash),
            payment_time: None,
            amount: rub(30),
            received_by: "Приёмщик".into(),
            request_key: "one".into(),
            expected_version: None,
            expected_paid: None,
            expected_decision: None,
        };
        let row = c.add_order_payment(&a, new.id, input.clone()).await?;
        c.add_order_payment(&a, new.id, input.clone()).await?;
        assert!(
            c.add_order_payment(
                &a,
                new.id,
                NewOrderPayment {
                    payment_point_id: Some(p),
                    ..input
                }
            )
            .await
            .is_err()
        );
        let before = c.cash_book(&a, &at(0)).await?;
        assert_eq!(before.total, 2);
        assert_eq!(before.totals.closing, rub(130));
        c.remove_order_payment(&a, issued.id, row.payments.last().unwrap().id)
            .await?;
        c.delete_order(&a, issued.id, issued.version).await?;
        let book = c.cash_book(&a, &CashFilter::default()).await?;
        assert_eq!(book.total, 4);
        assert_eq!(book.items.len(), 4, "{}", t.label);
        assert_eq!(book.totals.income, rub(1030));
        assert_eq!(book.totals.adjustment, rub(-30));
        assert_eq!(book.totals.closing, rub(1000));
        assert!(book.items.iter().all(|e| e.order_id == Some(issued.id)));
    }
    Ok(())
}

#[tokio::test]
async fn manual_operations_and_transfers() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let p = c.create_service_point(&a, "Запад").await?.id;
        let cashier = actor_with(&[Permission::CashView, Permission::Cash]);
        let expense = movement("parts", p, 19550, true);
        assert!(matches!(
            c.cash_book(&actor_with(&[Permission::Cash]), &at(p)).await,
            Err(CoreError::Forbidden(Permission::CashView))
        ));
        assert!(matches!(
            c.post_cash(&cashier, expense.clone()).await,
            Err(CoreError::Forbidden(Permission::CashManage))
        ));
        c.post_cash(&cashier, movement("first", p, 55350, false))
            .await?;
        c.post_cash(&cashier, movement("second", p, 8000, false))
            .await?;
        let (one, two) = tokio::join!(c.post_cash(&a, expense.clone()), c.post_cash(&a, expense));
        assert_eq!(one?, two?);
        assert!(
            c.post_cash(&a, movement("parts", p, 100, true))
                .await
                .is_err()
        );
        let book = c.cash_book(&a, &at(p)).await?;
        assert_eq!(book.total, 3);
        assert_eq!(book.totals.closing, rub(43800));
        assert_eq!(book.totals.expense, rub(19550));
        assert_eq!(
            book.by_method
                .iter()
                .find(|r| r.key == "cash")
                .unwrap()
                .totals
                .closing,
            rub(63350)
        );
        let transfer = c
            .post_cash(
                &a,
                command(
                    "move",
                    json!({"kind":"transfer","day":"2026-11-11",
            "point_id":p,"target_point_id":0,"method":"cash","amount":rub(5000),"note":"В центр"}),
                ),
            )
            .await?;
        let net = c.cash_book(&a, &CashFilter::default()).await?;
        assert_eq!(net.totals, book.totals);
        assert_eq!(net.by_point.len(), 2);
        assert_eq!(c.cash_book(&a, &at(p)).await?.totals.closing, rub(38800));
        assert_eq!(c.cash_book(&a, &at(0)).await?.totals.transfer, rub(5000));
        let reason = json!({"kind":"reverse","entry_id":transfer,"note":"Ошиблись точкой"});
        c.post_cash(&a, command("cancel", reason.clone())).await?;
        assert!(c.post_cash(&a, command("cancel2", reason)).await.is_err());
        assert_eq!(c.cash_book(&a, &at(0)).await?.totals.closing, rub(0));
        let reversed = c
            .cash_book(&a, &CashFilter::default())
            .await?
            .items
            .remove(0);
        assert_eq!(reversed.related_id, Some(transfer));
        assert_eq!((reversed.point_id, reversed.target_point_id), (0, Some(p)));
        assert_eq!(reversed.amount, rub(-5000));
        t.clock.advance(Duration::days(1));
        let day = c.now().date();
        let next = CashFilter {
            from: Some(day),
            to: Some(day),
            ..at(p)
        };
        let balance = json!({"kind":"opening","point_id":p,"day":day,"method":"cash","expected":rub(63350),"counted":rub(64000),"note":"Пересчитали"});
        c.post_cash(&a, command("carry", balance.clone())).await?;
        assert!(c.post_cash(&a, command("stale", balance)).await.is_err());
        let current = c.cash_book(&a, &next).await?;
        assert_eq!(current.totals.opening, rub(44450));
        assert_eq!(current.totals.closing, rub(44450));
        assert_eq!(current.totals.income, rub(0));
        let limited = c
            .cash_book(
                &a,
                &CashFilter {
                    category: Some("Прочие поступления".into()),
                    limit: Some(1),
                    ..at(p)
                },
            )
            .await?;
        assert_eq!(limited.items.len(), 1);
        assert_eq!(limited.total, 2);
        assert_eq!(limited.selected.income, rub(63350));
        assert_eq!(limited.totals.closing, rub(44450));
    }
    Ok(())
}

#[tokio::test]
async fn invalid_commands_leave_no_journal_or_movement() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let before = c.list_audit(&a, &Default::default(), 1, 0).await?.total;
        for (field, bad) in [
            ("amount", movement("zero", 0, 0, false)),
            ("point_id", movement("missing", 888, 200, true)),
            (
                "day",
                command(
                    "date",
                    json!({"kind":"expense","point_id":0,"day":"2026-11-12","amount":rub(40),"method":"cash","category":"Доставка","contact":"","note":""}),
                ),
            ),
            (
                "category",
                command(
                    "wrong",
                    json!({"kind":"income","point_id":0,"day":"2026-11-11","amount":rub(40),"method":"cash","category":"Доставка","contact":"","note":""}),
                ),
            ),
            (
                "target_point_id",
                command(
                    "same",
                    json!({"kind":"transfer","point_id":0,"target_point_id":0,"day":"2026-11-11","amount":rub(1),"method":"cash","note":""}),
                ),
            ),
        ] {
            assert_validation(c.post_cash(&a, bad).await, &[(field, "invalid")]);
        }
        let result = c
            .create_order(
                &a,
                NewOrder {
                    prepayment: rub(100),
                    request_key: Some(uuid::Uuid::new_v4().to_string()),
                    payment_point_id: Some(888),
                    ..sample_new_order()
                },
            )
            .await;
        assert_validation(result, &[("payment_point_id", "invalid")]);
        assert_eq!(c.cash_book(&a, &CashFilter::default()).await?.total, 0);
        assert_eq!(
            c.list_audit(&a, &Default::default(), 1, 0).await?.total,
            before
        );
        assert_eq!(c.about_totals(&a).await?, (0, 0));
    }
    Ok(())
}

fn refund(key: &str, entry: i64, n: i64, remaining: i64) -> CashCommand {
    command(
        key,
        json!({"kind":"refund","entry_id":entry,"method":"card","point_id":0,
        "amount":rub(n),"expected":rub(remaining),"note":"Клиент отказался от части работ"}),
    )
}

#[tokio::test]
async fn partial_refund_and_reversal() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let o = c
            .create_order(
                &a,
                NewOrder {
                    prepayment: rub(1000),
                    request_key: Some(uuid::Uuid::new_v4().to_string()),
                    payment_method: Some(Cash),
                    ..sample_new_order()
                },
            )
            .await?;
        let source = c.cash_book(&a, &at(0)).await?.items.remove(0);
        assert_eq!(source.refundable, rub(1000));
        t.clock.advance(Duration::days(1));
        let manager = actor_with(&[Permission::CashView, Permission::CashManage]);
        let request = refund("refund", source.id, 300, 1000);
        assert!(matches!(
            c.post_cash(&manager, request.clone()).await,
            Err(CoreError::Forbidden(Permission::Cash))
        ));
        assert!(
            c.post_cash(&a, refund("too-much", source.id, 1100, 1000))
                .await
                .is_err()
        );
        let id = c.post_cash(&a, request.clone()).await?;
        assert_eq!(c.post_cash(&a, request).await?, id);
        assert!(
            c.post_cash(&a, refund("stale", source.id, 100, 1000))
                .await
                .is_err()
        );
        let p = c.list_order_payments(&a, o.id).await?;
        assert_eq!(p.paid, rub(700));
        assert_eq!(p.prepayment, rub(700));
        assert_eq!(p.payments[1].reversal_of, Some(p.payments[0].id));
        assert_eq!(c.get_order(&a, o.id).await?.prepayment, rub(700));
        for row in &p.payments {
            assert!(c.remove_order_payment(&a, o.id, row.id).await.is_err());
        }
        let current = c
            .cash_book(
                &a,
                &CashFilter {
                    from: Some(c.now().date()),
                    ..at(0)
                },
            )
            .await?;
        assert_eq!(current.totals.opening, rub(1000));
        assert_eq!(current.totals.expense, rub(300));
        assert_eq!(current.items[0].amount, rub(-300));
        assert!(current.items[0].can_reverse);
        let all = c.cash_book(&a, &at(0)).await?;
        assert_eq!(all.items[1].refundable, rub(700));
        assert_eq!(
            c.receipts_report(&a, None, None, None).await?.totals.total,
            rub(1000)
        );
        let undo = |key| {
            command(
                key,
                json!({"kind":"reverse","entry_id":id,"note":"Деньги остались в кассе"}),
            )
        };
        assert!(matches!(
            c.post_cash(&manager, undo("reverse")).await,
            Err(CoreError::Forbidden(Permission::Cash))
        ));
        c.post_cash(&a, undo("reverse")).await?;
        assert!(matches!(
            c.post_cash(&manager, undo("reverse")).await,
            Err(CoreError::Forbidden(Permission::Cash))
        ));
        assert!(c.post_cash(&a, undo("reverse2")).await.is_err());
        let p = c.list_order_payments(&a, o.id).await?;
        assert_eq!(p.paid, rub(1000));
        assert_eq!(p.prepayment, rub(1000));
        assert_eq!(c.receipts_report(&a, None, None, None).await?.days.len(), 1);
        let all = c.cash_book(&a, &at(0)).await?;
        assert!(!all.items[1].can_reverse);
        assert_eq!(all.items[2].refundable, rub(1000));
        assert_eq!(all.totals.closing, rub(1000));
        let (r, s) = tokio::join!(
            c.post_cash(&a, refund("left", source.id, 900, 1000)),
            c.post_cash(&a, refund("right", source.id, 900, 1000))
        );
        assert_ne!(r.is_ok(), s.is_ok());
        assert_eq!(c.get_order(&a, o.id).await?.paid, rub(100));
        c.post_cash(&a, refund("last", source.id, 100, 100)).await?;
        assert_eq!(c.get_order(&a, o.id).await?.paid, Money::ZERO);
        let data = tempfile::tempdir().unwrap();
        mw_core::health::verify(c.db(), data.path()).await?;
        assert!(
            c.post_cash(&a, refund("extra", source.id, 1, 0))
                .await
                .is_err()
        );
    }
    Ok(())
}

#[tokio::test]
async fn refund_respects_settlement_and_reissue() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let master = common::make_master(c, "Мастер смены").await;
        for debt in [false, true] {
            let o = c
                .create_order(
                    &a,
                    NewOrder {
                        master_user_id: Some(master),
                        ..sample_new_order()
                    },
                )
                .await?;
            let o = c
                .update_order(
                    &a,
                    o.id,
                    o.version,
                    OrderPatch {
                        work_done: Some("Диагностика".into()),
                        final_price: Some(Some(rub(if debt { 1500 } else { 1000 }))),
                        ..Default::default()
                    },
                )
                .await?;
            let issued = c
                .issue_order_with(
                    &a,
                    o.id,
                    o.version,
                    IssueRequest {
                        payment: Some(rub(1000)),
                        payment_method: Some(Cash),
                        expected_paid: Some(rub(0)),
                        settlement: debt.then_some(mw_core::IssueSettlement {
                            kind: mw_core::IssueDecision::Collectible,
                            reason: None,
                        }),
                        ..Default::default()
                    },
                )
                .await?;
            let entry = c.cash_book(&a, &at(0)).await?.items[0].id;
            c.post_cash(&a, refund(&format!("issue-{entry}"), entry, 300, 1000))
                .await?;
            let after = c.get_order(&a, o.id).await?;
            let totals = after.settlement.as_ref().unwrap().totals(
                after.final_price,
                after.urgency_fee,
                after.discount,
                after.paid,
            )?;
            assert_eq!(after.paid, rub(700));
            assert_eq!(after.prepayment, Money::ZERO);
            assert_eq!(totals.needs_review, !debt);
            assert_eq!(
                c.debt_report(&a).await?.total,
                rub(if debt { 800 } else { 0 })
            );
            let ready = common::status_id_by_name(c, "Готов").await;
            let back = c.change_status(&a, o.id, issued.version, ready).await?;
            assert_eq!(back.prepayment, rub(700));
            let again = c
                .issue_order_with(
                    &a,
                    o.id,
                    back.version,
                    IssueRequest {
                        payment: Some(rub(if debt { 800 } else { 300 })),
                        payment_method: Some(Cash),
                        expected_paid: Some(rub(700)),
                        ..Default::default()
                    },
                )
                .await?;
            assert_eq!(again.final_price, Some(again.paid));
            c.delete_order(&a, o.id, again.version).await?;
            assert!(
                c.post_cash(&a, refund(&format!("removed-{entry}"), entry, 1, 700))
                    .await
                    .is_err()
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn payment_with_no_method_cannot_be_refunded_as_cash() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let order = c
            .create_order(
                &a,
                NewOrder {
                    prepayment: rub(500),
                    request_key: Some(uuid::Uuid::new_v4().to_string()),
                    payment_method: None,
                    ..sample_new_order()
                },
            )
            .await?;
        let row = c.cash_book(&a, &at(0)).await?.items.remove(0);
        assert_eq!(row.method, None);
        assert_eq!(row.refundable, Money::ZERO);
        assert!(
            c.post_cash(&a, refund("unknown", row.id, 100, 500))
                .await
                .is_err()
        );
        assert_eq!(c.get_order(&a, order.id).await?.paid, rub(500));
    }
    Ok(())
}

#[tokio::test]
async fn old_unverified_payment_requires_review() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        c.import_bundle(&a, common::sample_bundle(), mw_core::ImportMode::IntoEmpty)
            .await?;
        let book = c.cash_book(&a, &CashFilter::default()).await?;
        let old = book.items.iter().find(|r| r.order_id == Some(5)).unwrap();
        assert!(book.estimated && old.estimated);
        assert_eq!(old.refundable, Money::ZERO);
        assert!(
            c.post_cash(&a, refund("old", old.id, 10, 500))
                .await
                .is_err()
        );
        assert_eq!(c.cash_book(&a, &CashFilter::default()).await?, book);
    }
    Ok(())
}

#[tokio::test]
async fn empty_january_explains_the_opening_in_stable_read_only_pages() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let viewer = actor_with(&[Permission::CashView]);
        let order = c
            .create_order(
                &a,
                NewOrder {
                    prepayment: rub(10_000),
                    request_key: Some("first-payment".into()),
                    ..sample_new_order()
                },
            )
            .await?;
        let income = c.post_cash(&a, movement("income", 0, 3_000, false)).await?;
        let expense = c.post_cash(&a, movement("expense", 0, 400, true)).await?;
        // Сверка при открытии смены не двигает деньги и не занимает место на странице.
        let shift = command(
            "shift",
            json!({"kind":"open_shift","point_id":0,"counted":rub(3_000),"note":""}),
        );
        c.post_cash(&a, shift).await?;
        let day = "2027-01-01".parse().unwrap();
        let book = c
            .cash_book(
                &viewer,
                &CashFilter {
                    from: Some(day),
                    to: Some("2027-01-31".parse().unwrap()),
                    ..at(0)
                },
            )
            .await?;
        assert_eq!((book.total, book.totals.opening), (0, rub(12_600)));
        let mut query = CashOpeningQuery {
            day,
            point_id: Some(0),
            limit: Some(2),
            offset: None,
        };
        assert!(matches!(
            c.cash_opening(&actor_with(&[Permission::Cash]), &query)
                .await,
            Err(CoreError::Forbidden(Permission::CashView))
        ));
        let first = c.cash_opening(&viewer, &query).await?;
        query.offset = Some(2);
        let second = c.cash_opening(&viewer, &query).await?;
        for page in [&first, &second] {
            assert_eq!((page.total, page.amount), (3, book.totals.opening));
            assert!(
                page.items
                    .iter()
                    .all(|l| !l.can_reverse && l.refundable == Money::ZERO)
            );
        }
        assert_eq!(
            first
                .items
                .iter()
                .map(|l| (l.id, l.amount))
                .collect::<Vec<_>>(),
            [(expense, rub(-400)), (income, rub(3_000))]
        );
        assert_eq!(second.items.len(), 1);
        let payment = &second.items[0];
        assert_eq!(
            (payment.order_id, payment.method, payment.amount),
            (Some(order.id), None, rub(10_000))
        );
        query.offset = Some(3);
        let end = c.cash_opening(&viewer, &query).await?;
        assert!(end.items.is_empty());
        assert_eq!((end.total, end.amount), (3, rub(12_600)));
    }
    Ok(())
}

#[tokio::test]
async fn opening_scopes_transfers_reversals_and_first_day_reconciliation() -> Result<(), CoreError>
{
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let p = c.create_service_point(&a, "Центр").await?.id;
        let transfer = c
            .post_cash(
                &a,
                command(
                    "transfer",
                    json!({
                        "kind":"transfer","day":c.now().date(),"point_id":p,"target_point_id":0,
                        "method":"cash","amount":12_345,"note":"На запчасти"
                    }),
                ),
            )
            .await?;
        let income = c.post_cash(&a, movement("income", p, 500, false)).await?;
        let reversal = c
            .post_cash(
                &a,
                command(
                    "cancel",
                    json!({
                        "kind":"reverse","entry_id":income,"note":"Ошибочный приход"
                    }),
                ),
            )
            .await?;
        t.clock.advance(Duration::days(1));
        let day = c.now().date();
        let adjustment = c
            .post_cash(
                &a,
                command(
                    "count",
                    json!({
                        "kind":"opening","day":day,"point_id":0,"method":"cash",
                        "expected":12_345,"counted":12_346,"note":"Пересчитали"
                    }),
                ),
            )
            .await?;
        c.create_order(
            &a,
            NewOrder {
                prepayment: rub(100),
                request_key: Some("today".into()),
                ..sample_new_order()
            },
        )
        .await?;
        for (point_id, amount, rows) in [
            (
                None,
                1,
                vec![(adjustment, 1), (reversal, -50_000), (income, 50_000)],
            ),
            (
                Some(p),
                -12_345,
                vec![(reversal, -50_000), (income, 50_000), (transfer, -12_345)],
            ),
            (Some(0), 12_346, vec![(adjustment, 1), (transfer, 12_345)]),
        ] {
            let book = c
                .cash_book(
                    &a,
                    &CashFilter {
                        from: Some(day),
                        point_id,
                        search: Some("нет совпадений".into()),
                        ..Default::default()
                    },
                )
                .await?;
            let detail = c
                .cash_opening(
                    &a,
                    &CashOpeningQuery {
                        day,
                        point_id,
                        limit: None,
                        offset: None,
                    },
                )
                .await?;
            assert_eq!(detail.amount, Money::from_kopecks(amount));
            assert_eq!(detail.amount, book.totals.opening);
            assert_eq!(detail.total, rows.len() as u64);
            assert_eq!(
                detail
                    .items
                    .iter()
                    .map(|l| (l.id, l.amount.kopecks()))
                    .collect::<Vec<_>>(),
                rows
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn carried_balances_separate_network_methods_and_both_sides_of_transfers()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let p = c.create_service_point(&a, "Центр").await?.id;
        c.post_cash(&a, movement("first", p, 900, false)).await?;
        c.post_cash(&a, movement("second", p, 350, false)).await?;
        c.post_cash(&a, movement("third", 0, 100, true)).await?;
        c.create_order(
            &a,
            NewOrder {
                prepayment: rub(75),
                request_key: Some(uuid::Uuid::new_v4().to_string()),
                ..sample_new_order()
            },
        )
        .await?;
        let day = c.now().date();
        let parts = command(
            "send",
            json!({"kind":"transfer","day":day,"point_id":p,"target_point_id":0,
            "method":"cash","amount":rub(250),"note":"На запчасти"}),
        );
        c.post_cash(&a, parts).await?;
        t.clock.advance(Duration::days(1));
        let next = c.now().date();
        let period = CashFilter {
            from: Some(next),
            ..Default::default()
        };
        let book = c.cash_book(&a, &period).await?;
        assert_eq!(book.total, 0);
        assert!(book.by_employee.is_empty() && book.by_category.is_empty());
        assert_eq!(book.totals.opening, rub(1225));
        assert_eq!(book.totals.closing, rub(1225));
        assert_eq!(book.selected, Default::default());
        for (group, key, value) in [
            (&book.by_method, "unknown", 75),
            (&book.by_method, "card", -100),
            (&book.by_method, "cash", 1250),
            (&book.by_point, "0", 225),
            (&book.by_point, &p.to_string(), 1000),
        ] {
            let item = group.iter().find(|r| r.key == key).unwrap();
            assert_eq!(item.totals.opening, rub(value));
            assert_eq!(item.totals.opening, item.totals.closing);
        }
        let count = command(
            "recount",
            json!({"kind":"opening","day":next,"point_id":0,"method":"cash",
            "expected":rub(250),"counted":rub(225),"note":""}),
        );
        c.post_cash(&a, count).await?;
        let here = c
            .cash_book(
                &a,
                &CashFilter {
                    from: Some(next),
                    ..at(0)
                },
            )
            .await?;
        assert_eq!(here.total, 1);
        assert_eq!(here.totals.opening, rub(200));
        assert_eq!(here.totals.adjustment, Money::ZERO);
        assert_eq!(here.by_point.len(), 1);
        assert_eq!(c.cash_book(&a, &period).await?.totals.opening, rub(1200));
    }
    Ok(())
}

#[tokio::test]
async fn shift_counts_only_cash() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let p = c.create_service_point(&a, "Касса 2").await?.id;
        let cashier = actor_with(&[Permission::CashView, Permission::Cash]);
        let open = |key, point| {
            command(
                key,
                json!({"kind":"open_shift","point_id":point,"counted":rub(5000),"note":""}),
            )
        };
        assert!(matches!(
            c.post_cash(&actor_with(&[Permission::CashView]), open("no-right", 0))
                .await,
            Err(CoreError::Forbidden(Permission::Cash))
        ));
        assert_eq!(c.cash_book(&a, &at(0)).await?.total, 0);
        assert_eq!(count_audit(c, "cash.recorded").await, 0);
        let (left, right) = tokio::join!(
            c.post_cash(&cashier, open("open", 0)),
            c.post_cash(&cashier, open("duplicate", 0))
        );
        assert_ne!(left.is_ok(), right.is_ok());
        let id = left.or(right)?;
        c.post_cash(&a, open("other", p)).await?;
        c.post_cash(&a,command("carry",json!({"kind":"opening","point_id":0,"day":c.now().date(),"method":"cash","expected":rub(0),"counted":rub(5000),"note":""}))).await?;
        c.post_cash(&a, movement("card", 0, 200, true)).await?;
        let shift = c.cash_book(&a, &at(0)).await?.shift.unwrap();
        assert_eq!(shift.expected, rub(5000));
        assert_eq!(shift.opening, rub(5000));
        assert_eq!(shift.entry_id, id);
        t.clock.advance(Duration::days(1));
        c.post_cash(&a, movement("later", 0, 250, false)).await?;
        let move_id=c.post_cash(&a,command("move",json!({"kind":"transfer","day":c.now().date(),"method":"cash","amount":rub(1000),"point_id":0,"target_point_id":p,"note":""}))).await?;
        assert_eq!(
            c.cash_book(&a, &at(p)).await?.shift.unwrap().expected,
            rub(6000)
        );
        assert_eq!(
            c.cash_book(&a, &at(0)).await?.shift.unwrap().expected,
            rub(4250)
        );
        let close = |key, expected| {
            command(
                key,
                json!({"kind":"close_shift","entry_id":id,"expected":rub(expected),"counted":rub(4200),"note":"Проверить разницу"}),
            )
        };
        assert!(c.post_cash(&cashier, close("stale", 5000)).await.is_err());
        let closed = c.post_cash(&cashier, close("end", 4250)).await?;
        assert_eq!(c.post_cash(&cashier, close("end", 4250)).await?, closed);
        assert!(c.post_cash(&cashier, close("again", 4250)).await.is_err());
        c.post_cash(
            &a,
            command(
                "cancel-move",
                json!({"kind":"reverse","entry_id":move_id,"note":"Ошибка передачи"}),
            ),
        )
        .await?;
        assert_eq!(
            c.cash_book(&a, &at(p)).await?.shift.unwrap().expected,
            rub(5000)
        );
        let after = c.cash_book(&a, &at(0)).await?;
        assert!(after.shift.is_none());
        let row = after.items.iter().find(|r| r.id == closed).unwrap();
        assert_eq!(row.counted, Some(rub(4200)));
        assert_eq!(row.expected, Some(rub(4250)));
        assert_eq!(row.amount, Money::ZERO);
        assert_eq!(after.totals.closing, rub(5050));
        c.post_cash(&a, open("second", 0)).await?;
        assert!(c.post_cash(&cashier, close("old", 4250)).await.is_err());
        assert!(
            c.cash_book(&a, &CashFilter::default())
                .await?
                .shift
                .is_none()
        );
    }
    Ok(())
}

#[tokio::test]
async fn opening_separately_reconciles_payments_without_a_method() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        c.import_bundle(&a, common::sample_bundle(), mw_core::ImportMode::IntoEmpty)
            .await?;
        let original = c.cash_book(&a, &at(0)).await?.items.remove(0);
        assert!(original.estimated);
        assert_eq!(original.amount, rub(500));
        assert_eq!(original.method, None);
        let today = c.now().date();
        let reconcile = |key, method: Value, counted, expected| {
            command(
                key,
                json!({
                    "kind":"opening","point_id":0,"day":today,"method":method,
                    "counted":rub(counted),"expected":rub(expected),"note":"Пересчёт"
                }),
            )
        };
        let missing = json!({"request_key":"missing","operation":{
            "kind":"opening","point_id":0,"day":today,"expected":rub(500),"counted":0,"note":""
        }});
        assert!(serde_json::from_value::<CashCommand>(missing).is_err());
        let unknown = reconcile("unknown", Value::Null, 0, 500);
        c.post_cash(&a, unknown.clone()).await?;
        c.post_cash(&a, unknown).await?;
        assert!(
            c.post_cash(&a, reconcile("stale", Value::Null, 0, 500))
                .await
                .is_err()
        );
        c.post_cash(&a, reconcile("cash", json!("cash"), 500, 0))
            .await?;
        let book = c
            .cash_book(
                &a,
                &CashFilter {
                    from: Some(today),
                    ..at(0)
                },
            )
            .await?;
        assert_eq!(book.total, 2);
        assert_eq!(book.totals.opening, rub(500));
        assert_eq!(book.totals.closing, rub(500));
        assert_eq!(book.totals.income, Money::ZERO);
        assert_eq!(book.totals.expense, Money::ZERO);
        assert_eq!(
            book.by_method
                .iter()
                .find(|r| r.key == "unknown")
                .unwrap()
                .totals
                .closing,
            Money::ZERO
        );
        let all = c.cash_book(&a, &at(0)).await?;
        assert_eq!(all.totals.income, rub(500));
        assert_eq!(all.totals.closing, rub(500));
        assert_eq!(all.items.last(), Some(&original));
        assert_eq!(
            c.get_order(&a, original.order_id.unwrap()).await?.paid,
            rub(500)
        );
    }
    Ok(())
}

#[tokio::test]
async fn archived_default_payment_point_needs_an_active_replacement() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let p = c.create_service_point(&a, "Закрытая мастерская").await?.id;
        let order = c
            .create_order(
                &a,
                NewOrder {
                    prepayment: rub(100),
                    request_key: Some(uuid::Uuid::new_v4().to_string()),
                    payment_method: Some(Cash),
                    service_point_id: Some(p),
                    ..sample_new_order()
                },
            )
            .await?;
        c.update_service_point(
            &a,
            p,
            mw_core::ServicePointPatch {
                archived: Some(true),
                ..Default::default()
            },
        )
        .await?;
        let mut pay = NewOrderPayment {
            day: c.now().date(),
            payment_point_id: None,
            payment_method: Some(Cash),
            payment_time: None,
            amount: rub(50),
            received_by: String::new(),
            request_key: "archived".into(),
            expected_version: None,
            expected_paid: None,
            expected_decision: None,
        };
        for point in [None, Some(p)] {
            pay.payment_point_id = point;
            let response = c.add_order_payment(&a, order.id, pay.clone()).await;
            assert!(
                matches!(response,Err(CoreError::Validation(ref errors)) if errors[0].field=="payment_point_id"),
                "{response:?}"
            );
        }
        assert_eq!(c.get_order(&a, order.id).await?.paid, rub(100));
        pay.payment_point_id = Some(0);
        c.add_order_payment(&a, order.id, pay).await?;
        assert_eq!(c.cash_book(&a, &at(0)).await?.totals.income, rub(50));
        assert_eq!(c.cash_book(&a, &at(p)).await?.totals.income, rub(100));
    }
    Ok(())
}

#[tokio::test]
async fn cash_book_page_does_not_scan_the_period() -> Result<(), CoreError> {
    use mw_db::entity::cash_entry;
    use sea_orm::{EntityTrait, IntoActiveModel, NotSet, Set};
    let mut measurements = Vec::new();
    for t in cores().await {
        let c = &t.core;
        let p = c.create_service_point(&admin(), "Центр").await?.id;
        let q = c.create_service_point(&admin(), "Север").await?.id;
        c.post_cash(&admin(), movement("income", p, 25, false))
            .await?;
        c.post_cash(&admin(), movement("expense", q, 12, true))
            .await?;
        let seed = cash_entry::Entity::find().all(c.db()).await?;
        let (reader, log) = common::logged_core(&t).await;
        log.take();
        let mut counts = Vec::new();
        let mut start = seed.len();
        for end in [30usize, 3000] {
            while start < end {
                let next = (start + 200).min(end);
                cash_entry::Entity::insert_many((start..next).map(|i| {
                    let mut row = seed[i % seed.len()].clone().into_active_model();
                    row.id = NotSet;
                    row.request_key = Set(None);
                    row.request_data = Set(None);
                    row
                }))
                .exec(c.db())
                .await?;
                start = next;
            }
            let book = reader
                .cash_book(
                    &admin(),
                    &CashFilter {
                        limit: Some(50),
                        ..Default::default()
                    },
                )
                .await?;
            assert_eq!(book.total, end as u64);
            assert_eq!(book.items.len(), end.min(50));
            assert_eq!(book.totals.closing, rub(13 * (end as i64 / 2)));
            let rows = log.rows(c.db()).await;
            let count = log
                .take()
                .iter()
                .filter(|s| s.sql.starts_with("SELECT"))
                .count();
            eprintln!("{} касса, {end}: {count} SELECT, строк {rows}", t.label);
            assert!(rows <= 60, "{} {rows}", t.label);
            counts.push(count);
        }
        measurements.push((t.label, counts));
    }
    for (backend, counts) in &measurements {
        assert_eq!(counts[0], counts[1], "{backend} {measurements:?}");
    }
    Ok(())
}

#[tokio::test]
async fn cash_book_sql_totals_match_full_scan() -> Result<(), CoreError> {
    use mw_core::{CashGroup, CashTotals};
    use mw_db::entity::cash_entry;
    use mw_domain::cash::CashKind;
    use sea_orm::{EntityTrait, Set};

    fn totals(opening: i64, income: i64, expense: i64, transfer: i64) -> CashTotals {
        CashTotals {
            opening: rub(opening),
            income: rub(income),
            expense: rub(expense),
            transfer: rub(transfer),
            adjustment: Money::ZERO,
            closing: rub(opening + income - expense + transfer),
        }
    }
    fn check_groups(groups: &[CashGroup], expected: &[(&str, bool, CashTotals)]) {
        assert_eq!(
            groups.len(),
            expected.iter().filter(|(_, show, _)| *show).count()
        );
        for (key, show, values) in expected {
            let group = groups.iter().find(|g| g.key == *key);
            assert_eq!(
                group.map(|g| &g.totals),
                show.then_some(values),
                "группа {key}"
            );
        }
    }

    for t in cores().await {
        let c = &t.core;
        let p = c.create_service_point(&admin(), "Центр").await?.id;
        let now = c.now();
        let today = now.date();
        let yesterday = today - Duration::days(1);
        // Два прихода одной группы, перемещение между кассами и две сверки.
        let rows = [
            (yesterday, "opening", p, None, Some("cash"), 100, "", ""),
            (today, "opening", p, None, Some("cash"), 10, "", ""),
            (
                today,
                "income",
                p,
                None,
                Some("cash"),
                30,
                "Продажи",
                "Алёна",
            ),
            (
                today,
                "income",
                p,
                None,
                Some("cash"),
                20,
                "Продажи",
                "Алёна",
            ),
            (
                today,
                "expense",
                p,
                None,
                Some("card"),
                -5,
                "Запчасти",
                "Борис",
            ),
            (
                today,
                "transfer",
                p,
                Some(0),
                Some("cash"),
                -12,
                "Резерв",
                "Борис",
            ),
            (
                today,
                "refund",
                0,
                None,
                Some("card"),
                -7,
                "Продажи",
                "Алёна",
            ),
            (today, "payment", 0, None, None, 40, "", ""),
        ];
        cash_entry::Entity::insert_many(rows.into_iter().map(
            |(day, kind, point, target, method, amount, category, employee)| {
                cash_entry::ActiveModel {
                    day: Set(day),
                    kind: Set(kind.into()),
                    point_id: Set(point),
                    target_point_id: Set(target),
                    method: Set(method.map(str::to_owned)),
                    amount: Set(rub(amount).kopecks()),
                    category: Set(category.into()),
                    employee: Set(employee.into()),
                    created_at: Set(now),
                    estimated: Set(method.is_none()),
                    note: Set("Запись".into()),
                    ..Default::default()
                }
            },
        ))
        .exec(c.db())
        .await?;

        for scope in [None, Some(p), Some(0)] {
            let here = scope != Some(0);
            let other = scope != Some(p);
            let x = i64::from(here);
            let y = i64::from(other);
            let sent = 12 * (y - x);
            let income = 50 * x + 40 * y;
            let expense = 5 * x + 7 * y;
            let filters = [
                (
                    CashFilter::default(),
                    4 * x + 1 + 2 * y,
                    totals(10 * x, income, expense, sent),
                ),
                (
                    CashFilter {
                        kind: Some(CashKind::Transfer),
                        ..Default::default()
                    },
                    1,
                    totals(0, 0, 0, sent),
                ),
                (
                    CashFilter {
                        method: Some("unknown".into()),
                        ..Default::default()
                    },
                    y,
                    totals(0, 40 * y, 0, 0),
                ),
                (
                    CashFilter {
                        method: Some("cash".into()),
                        ..Default::default()
                    },
                    3 * x + 1,
                    totals(10 * x, 50 * x, 0, sent),
                ),
                (
                    CashFilter {
                        category: Some("Продажи".into()),
                        ..Default::default()
                    },
                    2 * x + y,
                    totals(0, 50 * x, 7 * y, 0),
                ),
                (
                    CashFilter {
                        employee: Some("Борис".into()),
                        ..Default::default()
                    },
                    x + 1,
                    totals(0, 0, 5 * x, sent),
                ),
                (
                    CashFilter {
                        employee: Some(String::new()),
                        ..Default::default()
                    },
                    x + y,
                    totals(10 * x, 40 * y, 0, 0),
                ),
            ];
            for (filter, count, selected) in filters {
                let f = CashFilter {
                    from: Some(today),
                    to: Some(today),
                    point_id: scope,
                    ..filter
                };
                let book = c.cash_book(&admin(), &f).await?;
                // С поиском по общей заметке считаем по строкам и получаем то же самое.
                let scanned = c
                    .cash_book(
                        &admin(),
                        &CashFilter {
                            search: Some("запись".into()),
                            ..f
                        },
                    )
                    .await?;
                assert_eq!(book, scanned);
                assert_eq!(book.totals, totals(110 * x, income, expense, sent));
                assert_eq!(book.selected, selected);
                assert_eq!(
                    (book.total, book.items.len()),
                    (count as u64, count as usize)
                );
                assert_eq!(book.estimated, other);
                check_groups(
                    &book.by_point,
                    &[
                        (&p.to_string(), here, totals(110, 50, 5, -12)),
                        ("0", other, totals(0, 40, 7, 12)),
                    ],
                );
                check_groups(
                    &book.by_method,
                    &[
                        ("cash", true, totals(110 * x, 50 * x, 0, sent)),
                        ("card", true, totals(0, 0, expense, 0)),
                        ("unknown", other, totals(0, 40, 0, 0)),
                    ],
                );
                check_groups(
                    &book.by_category,
                    &[
                        ("Продажи", true, totals(0, 50 * x, 7 * y, 0)),
                        ("Запчасти", here, totals(0, 0, 5, 0)),
                        ("Резерв", true, totals(0, 0, 0, sent)),
                        ("", other, totals(0, 40, 0, 0)),
                    ],
                );
                check_groups(
                    &book.by_employee,
                    &[
                        ("Алёна", true, totals(0, 50 * x, 7 * y, 0)),
                        ("Борис", true, totals(0, 0, 5 * x, sent)),
                        ("", other, totals(0, 40, 0, 0)),
                    ],
                );
            }
        }
    }
    Ok(())
}

#[tokio::test]
async fn revoked_cash_permission_is_rechecked_under_the_write_lock() -> Result<(), CoreError> {
    use mw_core::{Actor, NewRole, RolePatch};
    use mw_domain::permission::PermissionSet;
    for t in cores().await {
        let c = &t.core;
        let role = c
            .create_role(
                &admin(),
                NewRole {
                    name: "Кассир".into(),
                    permissions: PermissionSet::from_codes(["cash_view", "cash_manage"]),
                },
            )
            .await?;
        let id = common::insert_user_row(c, "operator", role.id, true).await;
        let stale = Actor::for_tests(Some(id), "Кассир", role.permissions.clone());
        let expense = movement("existing", 0, 200, true);
        c.post_cash(&stale, expense.clone()).await?;
        c.update_role(
            &admin(),
            role.id,
            role.version,
            RolePatch {
                permissions: Some(PermissionSet::from_codes(["cash_view"])),
                ..Default::default()
            },
        )
        .await?;
        for cmd in [expense, movement("new", 0, 100, true)] {
            assert!(
                matches!(
                    c.post_cash(&stale, cmd).await,
                    Err(CoreError::Forbidden(Permission::CashManage))
                ),
                "{}",
                t.label
            );
        }
        assert_eq!(c.cash_book(&admin(), &at(0)).await?.items.len(), 1);
    }
    Ok(())
}

#[tokio::test]
async fn transfer_to_archived_target_point_reports_target_field() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let p = c.create_service_point(&a, "Архив").await?.id;
        c.update_service_point(
            &a,
            p,
            mw_core::ServicePointPatch {
                archived: Some(true),
                ..Default::default()
            },
        )
        .await?;
        for (from, to, field, message) in [
            (
                0,
                p,
                "target_point_id",
                "Выберите действующую точку назначения",
            ),
            (p, 0, "point_id", "Выберите действующую точку"),
        ] {
            let transfer = command(
                "transfer",
                json!({
                    "kind":"transfer","day":"2026-11-11","point_id":from,"target_point_id":to,
                    "method":"cash","amount":rub(10),"note":""
                }),
            );
            let Err(CoreError::Validation(errors)) = c.post_cash(&a, transfer).await else {
                panic!("Архивная точка недоступна для перемещения")
            };
            assert_eq!(errors[0].field, field, "{}", t.label);
            assert_eq!(errors[0].message.as_deref(), Some(message));
        }
    }
    Ok(())
}

fn legacy_choice(point: &mw_core::LegacyCashPoint, exclude: bool) -> mw_core::LegacyCashDecision {
    mw_core::LegacyCashDecision {
        point_id: point.point_id,
        revision: point.revision.clone(),
        exclude,
    }
}

#[tokio::test]
async fn legacy_cash_excludes_only_imported_advances_once() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let query = mw_core::LegacyCashQuery::default();
        assert!(c.legacy_cash_review(&a, &query).await?.points.is_empty());
        let mut b = common::sample_bundle();
        b.orders[0].prepayment = rub(105_100);
        b.orders[0].final_price = Some(rub(112_000));
        // У другого аванса есть признак legacy, но нет строки Catalog из MyWork 2.
        b.orders[2].prepayment = rub(45);
        c.import_bundle(&a, b, mw_core::ImportMode::IntoEmpty)
            .await?;
        let imported = c.now().date();
        t.clock.advance(Duration::days(3));
        c.post_cash(&a, movement("new", 0, 123, false)).await?;
        let before = c.cash_book(&a, &at(0)).await?;
        assert_eq!(before.totals.closing, rub(105_223));
        let review = c.legacy_cash_review(&a, &query).await?;
        assert_eq!(review.day, Some(imported));
        assert_eq!(review.total, 1);
        assert_eq!(review.items[0].order_id, 5);
        let p = &review.points[0];
        assert_eq!(
            (p.amount, p.unknown, p.after),
            (rub(105_100), rub(105_100), Money::ZERO)
        );
        assert!(p.pending && p.can_exclude && !p.reviewed);
        let choice = legacy_choice(p, true);
        for right in [Permission::CashView, Permission::CashManage] {
            let actor = actor_with(&[right]);
            assert!(matches!(
                c.legacy_cash_review(&actor, &query).await,
                Err(CoreError::Forbidden(_))
            ));
            assert!(matches!(
                c.resolve_legacy_cash(&actor, choice.clone()).await,
                Err(CoreError::Forbidden(_))
            ));
        }
        assert_eq!(c.cash_book(&a, &at(0)).await?, before);
        let (left, right) = tokio::join!(
            c.resolve_legacy_cash(&a, choice.clone()),
            c.resolve_legacy_cash(&a, choice)
        );
        assert_ne!(left.is_ok(), right.is_ok());
        let now = c.legacy_cash_review(&a, &query).await?;
        assert!(now.points[0].reviewed && !now.points[0].pending);
        assert!(
            c.resolve_legacy_cash(&a, legacy_choice(&now.points[0], true))
                .await
                .is_err()
        );
        let book = c.cash_book(&a, &at(0)).await?;
        assert_eq!(book.total, before.total + 1);
        assert_eq!(book.totals.closing, rub(123));
        assert_eq!(book.totals.income, before.totals.income);
        assert_eq!(book.totals.expense, Money::ZERO);
        let adjust = book
            .items
            .iter()
            .find(|row| row.amount == rub(-105_100))
            .unwrap();
        assert_eq!(adjust.day, imported);
        assert_eq!(c.get_order(&a, 5).await?.paid, rub(105_100));
    }
    Ok(())
}

#[tokio::test]
async fn legacy_cash_handles_manual_counts_and_stale_decisions() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        c.import_bundle(&a, common::sample_bundle(), mw_core::ImportMode::IntoEmpty)
            .await?;
        let query = mw_core::LegacyCashQuery::default();
        let old = c.legacy_cash_review(&a, &query).await?;
        let change = |key, expected, counted| {
            command(
                key,
                json!({
                    "kind":"opening","point_id":0,"day":c.now().date(),"method":null,
                    "counted":rub(counted),"expected":rub(expected),"note":"Пересчёт"
                }),
            )
        };
        c.post_cash(&a, change("partial", 500, 250)).await?;
        let partial = c.legacy_cash_review(&a, &query).await?;
        let p = &partial.points[0];
        assert!(p.pending && !p.can_exclude);
        assert_eq!((p.unknown, p.after), (rub(250), rub(250)));
        for command in [
            legacy_choice(p, true),
            legacy_choice(&old.points[0], false),
            legacy_choice(&old.points[0], true),
        ] {
            assert!(c.resolve_legacy_cash(&a, command).await.is_err());
        }
        assert_eq!(c.legacy_cash_review(&a, &query).await?, partial);
        c.post_cash(&a, change("verified", 250, 0)).await?;
        assert!(!c.legacy_cash_review(&a, &query).await?.points[0].pending);
        assert_eq!(c.cash_book(&a, &at(0)).await?.totals.closing, Money::ZERO);
    }
    Ok(())
}

#[tokio::test]
async fn legacy_cash_uses_only_live_imported_orders_and_independent_points() -> Result<(), CoreError>
{
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let mut b = common::sample_bundle();
        b.orders[2].prepayment = rub(801);
        b.legacy_rows.push(mw_core::ImportedLegacyRow {
            source: "CATALOG".into(),
            source_key: "10".into(),
            target: Some(mw_core::LegacyTarget::Order(10)),
            raw: json!({}),
        });
        c.import_bundle(&a, b, mw_core::ImportMode::IntoEmpty)
            .await?;
        let mut query = mw_core::LegacyCashQuery {
            limit: Some(1),
            ..Default::default()
        };
        let first = c.legacy_cash_review(&a, &query).await?;
        assert_eq!(
            (first.total, first.points.len(), first.items.len()),
            (2, 2, 1)
        );
        let point = first.points.iter().find(|p| p.point_id != 0).unwrap();
        c.update_service_point(
            &a,
            point.point_id,
            mw_core::ServicePointPatch {
                archived: Some(true),
                ..Default::default()
            },
        )
        .await?;
        query.offset = Some(1);
        let other = c.legacy_cash_review(&a, &query).await?;
        assert_ne!(other.items[0].order_id, first.items[0].order_id);
        let p = other.points.iter().find(|p| p.point_id != 0).unwrap();
        assert!(p.point.contains("в архиве"));
        assert_eq!(p.amount, rub(801));
        query.offset = None;
        query.point_id = Some(p.point_id);
        let one = c.legacy_cash_review(&a, &query).await?;
        assert_eq!((one.total, one.items[0].order_id), (1, 10));
        let before = c.cash_book(&a, &CashFilter::default()).await?;
        let result = c.resolve_legacy_cash(&a, legacy_choice(p, false)).await?;
        assert_eq!(result.points.iter().filter(|p| p.pending).count(), 1);
        assert!(result.points.iter().any(|p| p.point_id == 0 && p.pending));
        assert_eq!(c.cash_book(&a, &CashFilter::default()).await?, before);
        let payment = c.list_order_payments(&a, 5).await?.payments[0].id;
        c.remove_order_payment(&a, 5, payment).await?;
        let remaining = c.legacy_cash_review(&a, &Default::default()).await?;
        assert_eq!(remaining.total, 1);
        assert!(remaining.points.iter().all(|p| p.reviewed && !p.pending));
    }
    Ok(())
}

#[tokio::test]
async fn legacy_cash_choice_during_import_preserves_the_order() -> Result<(), CoreError> {
    for include in [true, false] {
        for t in cores().await {
            let c = &t.core;
            let a = admin();
            let mut b = common::sample_bundle();
            b.include_prepayments_in_cash = Some(include);
            c.import_bundle(&a, b, mw_core::ImportMode::IntoEmpty)
                .await?;
            let review = c.legacy_cash_review(&a, &Default::default()).await?;
            assert_eq!(review.total, 1);
            assert!(review.points[0].reviewed && !review.points[0].pending);
            assert_eq!(c.get_order(&a, 5).await?.prepayment, rub(500));
            let balance = c.cash_book(&a, &at(0)).await?.totals.closing;
            assert_eq!(balance, if include { rub(500) } else { Money::ZERO });
            // Отмена ошибочного аванса после исключения не должна увести кассу в минус.
            let payment = c.list_order_payments(&a, 5).await?.payments[0].id;
            c.remove_order_payment(&a, 5, payment).await?;
            assert_eq!(c.cash_book(&a, &at(0)).await?.totals.closing, Money::ZERO);
        }
    }
    Ok(())
}

#[tokio::test]
async fn legacy_cash_keeps_later_payments_without_method_and_checks_pages() -> Result<(), CoreError>
{
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        c.import_bundle(&a, common::sample_bundle(), mw_core::ImportMode::IntoEmpty)
            .await?;
        let review = c.legacy_cash_review(&a, &Default::default()).await?;
        let old = legacy_choice(&review.points[0], true);
        c.add_order_payment(
            &a,
            5,
            NewOrderPayment {
                day: c.now().date(),
                payment_point_id: Some(0),
                payment_method: None,
                payment_time: None,
                amount: Money::from_kopecks(1001),
                received_by: String::new(),
                request_key: "later".into(),
                expected_version: None,
                expected_paid: None,
                expected_decision: None,
            },
        )
        .await?;
        assert!(c.resolve_legacy_cash(&a, old).await.is_err());
        let review = c.legacy_cash_review(&a, &Default::default()).await?;
        let p = &review.points[0];
        assert_eq!(
            (p.amount, p.unknown, p.after),
            (
                rub(500),
                Money::from_kopecks(51001),
                Money::from_kopecks(1001)
            )
        );
        c.resolve_legacy_cash(&a, legacy_choice(p, true)).await?;
        assert_eq!(
            c.cash_book(&a, &at(0)).await?.totals.closing,
            Money::from_kopecks(1001)
        );
        for (point_id, limit, offset) in [(-1, 1, 0), (0, 0, 0), (0, 501, 0), (0, 1, u64::MAX)] {
            let q = mw_core::LegacyCashQuery {
                point_id: Some(point_id),
                limit: Some(limit),
                offset: Some(offset),
            };
            assert!(matches!(
                c.legacy_cash_review(&a, &q).await,
                Err(CoreError::Validation(_))
            ));
        }
    }
    Ok(())
}

#[tokio::test]
async fn legacy_cash_exclusion_protects_against_an_older_opening_form() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let mut b = common::sample_bundle();
        // В день переноса пришёл ещё один аванс. Он не входит в остаток на начало дня.
        b.orders[2].service_point = None;
        b.orders[2].prepayment = rub(160);
        b.orders[2].prepaid_at = Some(c.now());
        b.legacy_rows.push(mw_core::ImportedLegacyRow {
            source: "Catalog".into(),
            source_key: "10".into(),
            target: Some(mw_core::LegacyTarget::Order(10)),
            raw: json!({}),
        });
        c.import_bundle(&a, b, mw_core::ImportMode::IntoEmpty)
            .await?;
        let today = c.now().date();
        let q = CashFilter {
            from: Some(today),
            ..at(0)
        };
        assert_eq!(c.cash_book(&a, &q).await?.totals.opening, rub(500));
        let review = c.legacy_cash_review(&a, &Default::default()).await?;
        c.resolve_legacy_cash(&a, legacy_choice(&review.points[0], true))
            .await?;
        for day in [today, today.pred_opt().unwrap()] {
            let stale = command(
                "stale-manual",
                json!({"kind":"opening","point_id":0,"day":day,"method":null,
                "counted":0,"expected":rub(500),"note":""}),
            );
            assert!(c.post_cash(&a, stale).await.is_err());
        }
        let book = c.cash_book(&a, &q).await?;
        assert_eq!(
            (
                book.totals.opening,
                book.totals.income,
                book.totals.adjustment,
                book.totals.closing
            ),
            (Money::ZERO, rub(160), rub(-160), Money::ZERO)
        );
        let opening = c
            .cash_opening(
                &a,
                &CashOpeningQuery {
                    day: today,
                    point_id: Some(0),
                    offset: None,
                    limit: None,
                },
            )
            .await?;
        assert_eq!(opening.amount, Money::ZERO);
        assert_eq!(opening.total, 2);
        let filtered = c
            .cash_book(
                &a,
                &CashFilter {
                    search: Some("предоплаты".into()),
                    ..q
                },
            )
            .await?;
        assert_eq!(filtered.selected.opening, rub(-500));
    }
    Ok(())
}

#[tokio::test]
async fn legacy_cash_manual_count_protects_the_balance_when_the_advance_is_removed()
-> Result<(), CoreError> {
    for (new_payment, remove_first) in [(0, false), (100, false), (100, true)] {
        for t in cores().await {
            let c = &t.core;
            let a = admin();
            c.import_bundle(&a, common::sample_bundle(), mw_core::ImportMode::IntoEmpty)
                .await?;
            let payment = c.list_order_payments(&a, 5).await?.payments[0].id;
            if new_payment > 0 {
                c.add_order_payment(
                    &a,
                    5,
                    NewOrderPayment {
                        day: c.now().date(),
                        payment_point_id: Some(0),
                        payment_method: None,
                        payment_time: None,
                        amount: rub(new_payment),
                        received_by: String::new(),
                        request_key: "later".into(),
                        expected_version: None,
                        expected_paid: None,
                        expected_decision: None,
                    },
                )
                .await?;
                t.clock.advance(Duration::days(1));
            }
            let count = command(
                "already-counted",
                json!({"kind":"opening","point_id":0,"day":c.now().date(),"method":null,
                    "counted":rub(new_payment),"expected":rub(500+new_payment),"note":""}),
            );
            if remove_first {
                c.remove_order_payment(&a, 5, payment).await?;
                assert!(c.post_cash(&a, count).await.is_err());
            } else {
                c.post_cash(&a, count).await?;
                c.remove_order_payment(&a, 5, payment).await?;
            }
            assert_eq!(
                c.cash_book(&a, &at(0)).await?.totals.closing,
                rub(new_payment)
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn legacy_cash_confirmation_changes_revision_even_when_only_manual_review_is_allowed()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        c.import_bundle(&a, common::sample_bundle(), mw_core::ImportMode::IntoEmpty)
            .await?;
        let count = command(
            "count-cash",
            json!({"kind":"opening","point_id":0,"day":c.now().date(),"method":"cash",
                "counted":rub(1000),"expected":0,"note":""}),
        );
        c.post_cash(&a, count).await?;
        let review = c.legacy_cash_review(&a, &Default::default()).await?;
        let p = &review.points[0];
        assert!(!p.can_exclude && p.pending);
        let result = c.resolve_legacy_cash(&a, legacy_choice(p, false)).await?;
        assert_ne!(p.revision, result.points[0].revision);
        assert_eq!(c.cash_book(&a, &at(0)).await?.totals.closing, rub(1500));
    }
    Ok(())
}

#[tokio::test]
async fn legacy_cash_does_not_hide_past_payments_behind_future_dates() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let mut b = common::sample_bundle();
        b.orders[2].service_point = None;
        b.orders[2].prepayment = rub(160);
        b.orders[2].prepaid_at = Some(c.now() + Duration::days(30));
        b.legacy_rows.push(mw_core::ImportedLegacyRow {
            source: "Catalog".into(),
            source_key: "10".into(),
            target: Some(mw_core::LegacyTarget::Order(10)),
            raw: json!({}),
        });
        c.import_bundle(&a, b, mw_core::ImportMode::IntoEmpty)
            .await?;
        let review = c.legacy_cash_review(&a, &Default::default()).await?;
        assert!(review.points[0].pending);
        assert_eq!((review.total, review.points[0].amount), (1, rub(500)));
        assert_eq!(review.items[0].order_id, 5);
        c.resolve_legacy_cash(&a, legacy_choice(&review.points[0], true))
            .await?;
        t.clock.advance(Duration::days(31));
        // Аванс с ошибочной датой не был вычтен при сверке.
        let payment = c.list_order_payments(&a, 10).await?.payments[0].id;
        c.remove_order_payment(&a, 10, payment).await?;
        assert_eq!(c.cash_book(&a, &at(0)).await?.totals.closing, Money::ZERO);
    }
    Ok(())
}

#[tokio::test]
async fn legacy_cash_import_choice_requires_cash_rights_before_writing() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        for right in [Permission::CashManage, Permission::CashView] {
            let importer =
                actor_with(&[Permission::SettingsManage, Permission::UsersManage, right]);
            let mut b = common::sample_bundle();
            b.include_prepayments_in_cash = Some(false);
            assert!(matches!(
                c.import_bundle(&importer, b, mw_core::ImportMode::IntoEmpty)
                    .await,
                Err(CoreError::Forbidden(_))
            ));
            assert!(c.import_target_state().await?.is_empty());
        }
    }
    Ok(())
}
