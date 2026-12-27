//! Склад и касса — одна операция даже при потере ответа или параллельных запросах.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common::{actor_with, admin, cores, count_audit};
use mw_core::{
    CashCommand, CashFilter, Core, CoreError, NewStockItem, NewStockRack, StockCellRef, StockItem,
    StockOperationCommand, StockPut, StockRackPatch, StockTransfer,
};
use mw_domain::money::Money;
use mw_domain::permission::Permission::{Cash, CashManage, CashView, StockEdit, StockView};
use serde_json::{Value, json};

fn rub(n: i64) -> Money {
    Money::from_rubles(n)
}

async fn part(c: &Core, quantity: i64) -> Result<StockItem, CoreError> {
    c.create_stock_item(
        &admin(),
        NewStockItem {
            name: "Плата М7".into(),
            price: rub(1500),
            quantity,
            ..Default::default()
        },
    )
    .await
}

fn cmd(key: &str, version: i64, operation: Value) -> StockOperationCommand {
    serde_json::from_value(json!({
        "request_key":key, "version":version, "note":"Поставщик", "operation":operation
    }))
    .unwrap()
}
fn lot(point: i64, quantity: i64) -> Value {
    json!({"point_id":point, "quantity":quantity, "unit_price":rub(1500)})
}
fn payment(amount: i64) -> Value {
    json!({"amount":rub(amount), "method":"card"})
}
fn refund(point: i64) -> Value {
    json!({"kind":"supplier_refund","lot":lot(point,1),"payment":payment(1200)})
}

#[tokio::test]
async fn simultaneous_supplier_refunds_are_one_income_not_an_order_payment() -> Result<(), CoreError>
{
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let i = part(c, 1).await?;
        let command = cmd("refund", i.version, refund(0));
        let (first, second) = tokio::join!(
            c.post_stock_operation(a, i.id, command.clone()),
            c.post_stock_operation(a, i.id, command.clone())
        );
        let after = first?;
        assert_eq!(second?, after);
        assert_eq!((after.version, after.quantity), (i.version + 1, 0));
        assert_eq!(count_audit(c, "stock.operation").await, 1);
        assert_eq!(count_audit(c, "cash.recorded").await, 1);
        let cash = c.cash_book(a, &CashFilter::default()).await?;
        assert_eq!(cash.totals.income, rub(1200));
        assert_eq!(cash.items.len(), 1);
        let line = &cash.items[0];
        assert_eq!(line.point_id, 0);
        assert_eq!(line.category, "Возврат от поставщика");
        assert_eq!(line.order_id, None);
        assert!(!line.can_reverse);
        assert!(line.note.contains(&format!("Арт. {}", i.id)));
        assert!(line.note.contains("Поставщик"));
        assert!(
            line.contact.is_empty(),
            "Примечание само по себе не имя контрагента"
        );
        assert_eq!(
            c.receipts_report(a, None, None, None).await?.totals.total,
            Money::ZERO
        );
        let cancel: CashCommand = serde_json::from_value(json!({
            "request_key":"cash-cancel","operation":{"kind":"reverse","entry_id":line.id,"note":"Ошибка"}
        })).unwrap();
        assert!(matches!(
            c.post_cash(a, cancel).await,
            Err(CoreError::Validation(_))
        ));
        let mut modified = command;
        modified.note = "Другой".into();
        assert!(matches!(
            c.post_stock_operation(a, i.id, modified).await,
            Err(CoreError::Validation(_))
        ));
        assert_eq!(
            c.cash_book(a, &CashFilter::default()).await?.totals.closing,
            rub(1200)
        );
    }
    Ok(())
}

#[tokio::test]
async fn renamed_rack_cannot_change_the_confirmed_writeoff_cell() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let mut i = part(c, 2).await?;
        let other = part(c, 1).await?;
        for code in ["A", "B"] {
            let rack = c
                .create_stock_rack(
                    a,
                    NewStockRack {
                        code: code.into(),
                        shelves: 1,
                        cells_per_shelf: 1,
                        ..Default::default()
                    },
                )
                .await?;
            i = c
                .put_stock(
                    a,
                    i.id,
                    StockPut {
                        version: i.version,
                        place: StockCellRef {
                            rack_id: rack.id,
                            shelf: 1,
                            cell: 1,
                        },
                        service_point_id: Some(0),
                        quantity: 1,
                    },
                )
                .await?;
        }
        assert_eq!(i.places[0].code, "A");
        let rack_id = i.places[0].rack_id;
        let confirmed = cmd("return-before-rename", i.version, refund(0));
        c.update_stock_rack(
            a,
            rack_id,
            StockRackPatch {
                code: Some("C".into()),
                ..Default::default()
            },
        )
        .await?;
        assert!(
            matches!(
                c.post_stock_operation(a, i.id, confirmed).await,
                Err(CoreError::Conflict { .. })
            ),
            "После смены порядка нельзя снять деталь из B вместо A"
        );
        let fresh = c.get_stock_item(a, i.id).await?;
        assert_eq!((fresh.version, fresh.quantity), (i.version + 1, 2));
        assert_eq!(fresh.places[0].code, "B");
        assert_eq!(fresh.places[1].code, "C");
        assert_eq!(c.get_stock_item(a, other.id).await?.version, other.version);
        assert_eq!(c.cash_book(a, &CashFilter::default()).await?.total, 0);
        assert_eq!(c.stock_report(a, &Default::default()).await?.total, 0);
        let after = c
            .post_stock_operation(a, i.id, cmd("new-preview", fresh.version, refund(0)))
            .await?;
        assert_eq!(after.places.len(), 1);
        assert_eq!(after.places[0].code, "C");
        assert_eq!(c.cash_book(a, &CashFilter::default()).await?.total, 1);
    }
    Ok(())
}

#[tokio::test]
async fn writeoff_consumes_only_this_point_and_keeps_cash_untouched() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let x = c.create_service_point(a, "Север").await?.id;
        let rack = c
            .create_stock_rack(
                a,
                NewStockRack {
                    code: "F".into(),
                    shelves: 1,
                    cells_per_shelf: 2,
                    service_point_id: Some(x),
                    ..Default::default()
                },
            )
            .await?;
        let i = part(c, 5).await?;
        let i = c
            .transfer_stock(
                a,
                i.id,
                StockTransfer {
                    version: i.version,
                    from: 0,
                    to: x,
                    quantity: 3,
                },
            )
            .await?;
        let i = c
            .put_stock(
                a,
                i.id,
                StockPut {
                    version: i.version,
                    place: StockCellRef {
                        rack_id: rack.id,
                        shelf: 1,
                        cell: 2,
                    },
                    quantity: 2,
                    service_point_id: Some(x),
                },
            )
            .await?;
        let clerk = &actor_with(&[StockView, StockEdit]);
        let i = c
            .post_stock_operation(
                clerk,
                i.id,
                cmd(
                    "damaged",
                    i.version,
                    json!({"kind":"damage","lot":lot(x,2)}),
                ),
            )
            .await?;
        assert_eq!((i.quantity, i.unplaced, i.places[0].quantity), (3, 2, 1));
        assert!(
            i.balances
                .iter()
                .any(|b| b.service_point_id.is_none() && b.quantity == 2)
        );
        let i = c
            .post_stock_operation(
                clerk,
                i.id,
                cmd(
                    "lost",
                    i.version,
                    json!({"kind":"loss","lot":{"point_id":0,"quantity":1,"unit_price":0}}),
                ),
            )
            .await?;
        assert_eq!(i.quantity, 2);
        assert_eq!(i.price, rub(1500));
        let history: Vec<_> = c
            .stock_item_history(
                a,
                i.id,
                mw_core::PageRequest {
                    limit: 50,
                    offset: 0,
                },
            )
            .await?
            .items
            .into_iter()
            .map(|e| e.summary)
            .collect();
        assert!(
            history
                .iter()
                .any(|s| s.contains("Брак") && s.contains("F-2"))
        );
        assert!(history.iter().any(|s| s.contains("Утеря")));
        assert!(c.cash_book(a, &Default::default()).await?.items.is_empty());
    }
    Ok(())
}

#[tokio::test]
async fn purchase_and_refund_need_cash_permissions_and_current_version() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let p = c.create_service_point(a, "Центр").await?.id;
        let i = part(c, 1).await?;
        let buy = cmd(
            "purchase",
            i.version,
            json!({"kind":"purchase","lot":lot(p,2),"payment":payment(2750)}),
        );
        for permissions in [
            &[StockView, StockEdit, CashView, Cash][..],
            &[StockView, StockEdit, CashManage],
            &[StockView, CashManage, CashView],
            &[StockEdit, CashManage, CashView],
        ] {
            assert!(matches!(
                c.post_stock_operation(&actor_with(permissions), i.id, buy.clone())
                    .await,
                Err(CoreError::Forbidden(_))
            ));
        }
        let buyer = &actor_with(&[StockView, StockEdit, CashView, CashManage]);
        let stale = i.version;
        let i = c.post_stock_operation(buyer, i.id, buy.clone()).await?;
        assert_eq!(i.quantity, 3);
        assert_eq!(i.price, rub(1500));
        assert_eq!(
            i.balances
                .iter()
                .find(|b| b.service_point_id == Some(p))
                .unwrap()
                .unplaced,
            2
        );
        let ret = cmd("back", i.version, refund(p));
        assert!(matches!(
            c.post_stock_operation(buyer, i.id, ret.clone()).await,
            Err(CoreError::Forbidden(Cash))
        ));
        assert!(matches!(
            c.post_stock_operation(a, i.id, cmd("stale", stale, refund(p)))
                .await,
            Err(CoreError::Conflict { .. })
        ));
        let receiver = &actor_with(&[StockView, StockEdit, CashView, Cash]);
        let i = c.post_stock_operation(receiver, i.id, ret).await?;
        assert_eq!(i.quantity, 2);
        assert_eq!(c.post_stock_operation(buyer, i.id, buy).await?, i);
        let book = c
            .cash_book(
                a,
                &CashFilter {
                    point_id: Some(p),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(
            (book.totals.expense, book.totals.income, book.totals.closing),
            (rub(2750), rub(1200), rub(-1550))
        );
        assert_eq!(book.items.len(), 2);
        assert!(book.items.iter().all(|l| !l.can_reverse && l.point_id == p));
        assert_eq!(book.items[1].category, "Закупка запчастей");
    }
    Ok(())
}

#[tokio::test]
async fn rejected_operation_does_not_consume_items_or_keys() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let i = part(c, 1).await?;
        for bad in [
            json!({"kind":"damage","lot":lot(0,0)}),
            json!({"kind":"damage","lot":lot(0,-2)}),
            json!({"kind":"loss","lot":lot(0,2)}),
            json!({"kind":"damage","lot":{"point_id":0,"quantity":1,"unit_price":-1}}),
            json!({"kind":"purchase","lot":lot(0,1_000_000),"payment":payment(10)}),
            json!({"kind":"purchase","lot":lot(-1,2),"payment":payment(10)}),
            json!({"kind":"supplier_refund","lot":lot(0,1),"payment":payment(0)}),
            json!({"kind":"supplier_refund","lot":lot(0,1),"payment":payment(1_000_000_000)}),
            refund(1005),
        ] {
            assert!(
                matches!(
                    c.post_stock_operation(a, i.id, cmd("retry", i.version, bad.clone()))
                        .await,
                    Err(CoreError::Validation(_))
                ),
                "{bad}"
            );
        }
        assert_eq!(i, c.get_stock_item(a, i.id).await?);
        assert_eq!(count_audit(c, "stock.operation").await, 0);
        assert_eq!(count_audit(c, "cash.recorded").await, 0);
        assert!(c.cash_book(a, &Default::default()).await?.items.is_empty());
        assert_eq!(
            c.post_stock_operation(a, i.id, cmd("retry", i.version, refund(0)))
                .await?
                .quantity,
            0
        );
    }
    Ok(())
}

fn pending(point: i64) -> Value {
    json!({"kind":"supplier_return","lot":lot(point,1)})
}
fn reverse(id: i64) -> Value {
    json!({"kind":"reverse","operation_id":id})
}
fn settle(id: i64) -> Value {
    json!({"kind":"refund","return_id":id,"payment":payment(1200)})
}

#[tokio::test]
async fn settlement_uses_original_cost_on_the_day_money_arrived() -> Result<(), CoreError> {
    use mw_core::{StockItemPatch, StockReportFilter};
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let i = part(c, 1).await?;
        let i = c
            .post_stock_operation(a, i.id, cmd("open", i.version, pending(0)))
            .await?;
        assert_eq!(i.quantity, 0);
        assert!(matches!(
            c.delete_stock_item(a, i.id, i.version).await,
            Err(CoreError::Validation(_))
        ));
        let r = c.stock_returns(a, i.id).await?.remove(0);
        assert_eq!((r.point_id, r.quantity, r.unit_price), (0, 1, rub(1500)));
        let yesterday = c.now().date();
        t.clock.advance(chrono::Duration::days(1));
        let today = StockReportFilter {
            from: Some(c.now().date()),
            ..Default::default()
        };
        let report = c.stock_report(a, &today).await?;
        assert_eq!(report.total, 0);
        assert_eq!(report.open_returns, vec![r.clone()]);
        assert_eq!(report.totals.losses, Some(Money::ZERO));
        assert!(c.cash_book(a, &Default::default()).await?.items.is_empty());
        let i = c
            .update_stock_item(
                a,
                i.id,
                i.version,
                StockItemPatch {
                    price: Some(rub(9000)),
                    name: Some("Плата М7-2".into()),
                    ..Default::default()
                },
            )
            .await?;
        let denied = actor_with(&[StockView, StockEdit, CashView]);
        assert!(matches!(
            c.post_stock_operation(&denied, i.id, cmd("money", i.version, settle(r.id)))
                .await,
            Err(CoreError::Forbidden(Cash))
        ));
        let other = part(c, 2).await?;
        assert!(
            c.post_stock_operation(a, other.id, cmd("wrong", other.version, settle(r.id)))
                .await
                .is_err()
        );
        let (x, y) = tokio::join!(
            c.post_stock_operation(a, i.id, cmd("money", i.version, settle(r.id))),
            c.post_stock_operation(a, i.id, cmd("money2", i.version, settle(r.id)))
        );
        assert!(x.is_ok() ^ y.is_ok());
        let i = x.or(y)?;
        assert_eq!(i.quantity, 0);
        assert!(
            c.post_stock_operation(a, i.id, cmd("again", i.version, settle(r.id)))
                .await
                .is_err()
        );
        assert!(
            c.post_stock_operation(a, i.id, cmd("wrong-order", i.version, reverse(r.id)))
                .await
                .is_err()
        );
        assert!(c.stock_returns(a, i.id).await?.is_empty());
        let old = c
            .stock_report(
                a,
                &StockReportFilter {
                    to: Some(yesterday),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(old.items[0].item_name, "Плата М7");
        assert_eq!(old.totals.removed, 1);
        assert_eq!(old.totals.losses, Some(Money::ZERO));
        assert!(!old.items[0].can_reverse);
        let report = c.stock_report(a, &today).await?;
        assert!(report.open_returns.is_empty());
        assert_eq!(
            (
                report.totals.removed,
                report.totals.losses,
                report.totals.refunds
            ),
            (0, Some(rub(300)), Some(rub(1200)))
        );
        let resolution = &report.items[0];
        assert_eq!(resolution.settles_id, Some(r.id));
        assert!(resolution.can_reverse);
        assert_eq!(resolution.unit_price, rub(1500));
        assert_eq!(resolution.version, i.version);
        assert_eq!(
            c.cash_book(a, &Default::default()).await?.totals.income,
            rub(1200)
        );
        let undo = cmd("undo", i.version, reverse(resolution.id));
        let limited = actor_with(&[
            StockView,
            StockEdit,
            Cash,
            CashView,
            mw_domain::permission::Permission::ReportsView,
        ]);
        assert!(matches!(
            c.post_stock_operation(&limited, i.id, undo.clone()).await,
            Err(CoreError::Forbidden(CashManage))
        ));
        let i = c.post_stock_operation(a, i.id, undo.clone()).await?;
        assert_eq!(i.quantity, 0);
        assert_eq!(c.stock_returns(a, i.id).await?, vec![r.clone()]);
        assert_eq!(c.post_stock_operation(a, i.id, undo).await?, i);
        let report = c.stock_report(a, &today).await?;
        assert_eq!(
            (report.totals.losses, report.totals.refunds),
            (Some(Money::ZERO), Some(Money::ZERO))
        );
        assert!(report.items.iter().all(|line| !line.can_reverse));
        let cash = c.cash_book(a, &Default::default()).await?;
        assert_eq!((cash.total, cash.totals.closing), (2, Money::ZERO));
        assert_eq!(cash.items[0].related_id, Some(cash.items[1].id));
        let i = c
            .post_stock_operation(
                a,
                i.id,
                cmd(
                    "replace",
                    i.version,
                    json!({"kind":"replacement","return_id":r.id}),
                ),
            )
            .await?;
        assert_eq!((i.quantity, i.unplaced, i.price), (1, 1, rub(9000)));
        assert!(c.stock_returns(a, i.id).await?.is_empty());
        assert_eq!(c.stock_report(a, &today).await?.totals.received, 1);
        assert_eq!(c.cash_book(a, &Default::default()).await?.total, 2);
    }
    Ok(())
}

#[tokio::test]
async fn rejected_claims_and_writeoffs_are_distinct_from_purchases_and_recounts()
-> Result<(), CoreError> {
    use mw_core::StockReportFilter;
    use mw_domain::permission::Permission::ReportsView;
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let point = c.create_service_point(a, "Центр").await?.id;
        let i = part(c, 4).await?;
        let i = c
            .post_stock_operation(
                a,
                i.id,
                cmd(
                    "buy",
                    i.version,
                    json!({"kind":"purchase","lot":lot(point,1),"payment":payment(1600)}),
                ),
            )
            .await?;
        let i = c
            .post_stock_operation(a, i.id, cmd("return", i.version, pending(point)))
            .await?;
        let open = c.stock_returns(a, i.id).await?.remove(0);
        let i = c
            .post_stock_operation(
                a,
                i.id,
                cmd(
                    "refusal",
                    i.version,
                    json!({"kind":"refusal","return_id":open.id}),
                ),
            )
            .await?;
        let i = c
            .post_stock_operation(
                a,
                i.id,
                cmd("defect", i.version, json!({"kind":"damage","lot":lot(0,1)})),
            )
            .await?;
        let i = c
            .post_stock_operation(
                a,
                i.id,
                cmd(
                    "loss",
                    i.version,
                    json!({"kind":"loss","lot":{"point_id":0,"quantity":1,"unit_price":15789}}),
                ),
            )
            .await?;
        let i = c
            .post_stock_operation(
                a,
                i.id,
                cmd(
                    "over",
                    i.version,
                    json!({"kind":"supplier_refund","lot":lot(0,1),"payment":payment(1700)}),
                ),
            )
            .await?;
        c.save_stock_balance(
            a,
            i.id,
            mw_core::StockBalanceUpdate {
                version: i.version,
                service_point_id: 0,
                quantity: 3,
                restock_threshold: None,
            },
        )
        .await?;
        let restricted = &actor_with(&[ReportsView, StockView]);
        let by_point = |p| StockReportFilter {
            point_id: Some(p),
            ..Default::default()
        };
        let branch = c.stock_report(restricted, &by_point(point)).await?;
        assert_eq!(branch.total, 3);
        assert_eq!((branch.totals.received, branch.totals.removed), (1, 1));
        assert_eq!(
            (branch.totals.purchases, branch.totals.losses),
            (Some(rub(1600)), Some(rub(1500)))
        );
        assert!(branch.open_returns.is_empty());
        let no_point = c.stock_report(restricted, &by_point(0)).await?;
        assert_eq!(no_point.total, 3);
        assert_eq!(no_point.totals.losses, Some(Money::from_kopecks(165789)));
        assert_eq!(no_point.totals.refunds, Some(rub(1700)));
        let page = c
            .stock_report(
                a,
                &StockReportFilter {
                    limit: Some(1),
                    offset: Some(1),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(
            (page.total, page.items.len(), page.totals.losses),
            (6, 1, Some(Money::from_kopecks(315789)))
        );
        assert_eq!(page.items[0].id, no_point.items[1].id);
        for p in [StockView, ReportsView] {
            assert!(matches!(
                c.stock_report(&actor_with(&[p]), &by_point(0)).await,
                Err(CoreError::Forbidden(_))
            ));
        }
        assert!(c.stock_report(a, &by_point(-1)).await.is_err());
        assert!(matches!(
            c.stock_returns(&actor_with(&[CashView]), i.id).await,
            Err(CoreError::Forbidden(StockView))
        ));
        assert_eq!(c.cash_book(a, &Default::default()).await?.total, 2);
    }
    Ok(())
}

#[tokio::test]
async fn large_losses_keep_the_ledger_and_reversal_accessible() -> Result<(), CoreError> {
    use mw_domain::stock::{MAX_STOCK_PRICE, MAX_STOCK_QUANTITY};
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        for n in 0..10 {
            let item = part(c, MAX_STOCK_QUANTITY).await?;
            let op = json!({"kind":"loss","lot":{
                "point_id":0, "quantity":MAX_STOCK_QUANTITY, "unit_price":MAX_STOCK_PRICE
            }});
            c.post_stock_operation(a, item.id, cmd(&format!("large-{n}"), item.version, op))
                .await?;
        }
        let report = c.stock_report(a, &Default::default()).await?;
        assert_eq!((report.total, report.totals.removed), (10, 10_000_000));
        let totals = serde_json::to_value(&report.totals).unwrap();
        assert_eq!(totals.get("losses"), Some(&Value::Null));
        assert_eq!(totals["purchases"], 0);
        let bad = &report.items[0];
        assert!(bad.can_reverse);
        c.post_stock_operation(
            a,
            bad.stock_item_id,
            cmd("undo-large", bad.version, reverse(bad.id)),
        )
        .await?;
        let corrected = c.stock_report(a, &Default::default()).await?;
        assert_eq!(corrected.total, 11);
        assert_eq!(
            serde_json::to_value(&corrected.totals).unwrap()["losses"],
            9_000_000_000_000_000i64
        );
    }
    Ok(())
}

#[tokio::test]
async fn undo_requires_an_active_item_point_and_enough_loose_stock() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let p = c.create_service_point(a, "Центр").await?.id;
        let i = part(c, 0).await?;
        let i = c
            .post_stock_operation(
                a,
                i.id,
                cmd(
                    "purchase",
                    i.version,
                    json!({"kind":"purchase","lot":lot(p,2),"payment":payment(2980)}),
                ),
            )
            .await?;
        let id = c.stock_report(a, &Default::default()).await?.items[0].id;
        let i = c
            .transfer_stock(
                a,
                i.id,
                StockTransfer {
                    version: i.version,
                    from: p,
                    to: 0,
                    quantity: 1,
                },
            )
            .await?;
        assert!(
            c.post_stock_operation(a, i.id, cmd("undo", i.version, reverse(id)))
                .await
                .is_err()
        );
        let i = c
            .transfer_stock(
                a,
                i.id,
                StockTransfer {
                    version: i.version,
                    from: 0,
                    to: p,
                    quantity: 1,
                },
            )
            .await?;
        c.update_service_point(
            a,
            p,
            mw_core::ServicePointPatch {
                archived: Some(true),
                ..Default::default()
            },
        )
        .await?;
        assert!(
            c.post_stock_operation(a, i.id, cmd("undo", i.version, reverse(id)))
                .await
                .is_err()
        );
        c.update_service_point(
            a,
            p,
            mw_core::ServicePointPatch {
                archived: Some(false),
                ..Default::default()
            },
        )
        .await?;
        c.delete_stock_item(a, i.id, i.version).await?;
        let row = c
            .stock_report(a, &Default::default())
            .await?
            .items
            .remove(0);
        assert!(row.deleted && !row.can_reverse);
        assert!(
            c.post_stock_operation(a, i.id, cmd("undo", row.version, reverse(id)))
                .await
                .is_err()
        );
        let i = c.restore_stock_item(a, i.id, row.version).await?;
        let mut missing = cmd("undo", i.version, reverse(id));
        missing.note = " ".into();
        assert!(c.post_stock_operation(a, i.id, missing).await.is_err());
        assert_eq!(
            c.cash_book(a, &Default::default()).await?.totals.closing,
            rub(-2980)
        );
        let i = c
            .post_stock_operation(a, i.id, cmd("undo", i.version, reverse(id)))
            .await?;
        assert_eq!(i.quantity, 0);
        let book = c.cash_book(a, &Default::default()).await?;
        assert_eq!(book.totals.closing, Money::ZERO);
        assert_eq!(book.total, 2);
        let report = c.stock_report(a, &Default::default()).await?;
        assert_eq!(
            (
                report.totals.received,
                report.totals.removed,
                report.totals.purchases
            ),
            (0, 0, Some(Money::ZERO))
        );
        for row in report.items {
            assert!(!row.can_reverse);
            assert!(
                c.post_stock_operation(a, i.id, cmd("repeat", i.version, reverse(row.id)))
                    .await
                    .is_err()
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn return_cannot_overfill_stock_and_cancelling_open_restores_unplaced_units()
-> Result<(), CoreError> {
    use mw_core::StockBalanceUpdate;
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let i = part(c, 1).await?;
        let i = c
            .post_stock_operation(a, i.id, cmd("open", i.version, pending(0)))
            .await?;
        let r = c.stock_returns(a, i.id).await?.remove(0);
        let set = |version, quantity| StockBalanceUpdate {
            version,
            quantity,
            service_point_id: 0,
            restock_threshold: None,
        };
        let i = c
            .save_stock_balance(a, i.id, set(i.version, 1_000_000))
            .await?;
        assert!(
            c.post_stock_operation(
                a,
                i.id,
                cmd(
                    "over",
                    i.version,
                    json!({"kind":"replacement","return_id":r.id})
                )
            )
            .await
            .is_err()
        );
        assert!(
            c.post_stock_operation(a, i.id, cmd("undo", i.version, reverse(r.id)))
                .await
                .is_err()
        );
        let i = c.save_stock_balance(a, i.id, set(i.version, 0)).await?;
        let i = c
            .post_stock_operation(a, i.id, cmd("undo", i.version, reverse(r.id)))
            .await?;
        assert_eq!((i.quantity, i.unplaced), (1, 1));
        assert!(c.stock_returns(a, i.id).await?.is_empty());
        assert!(
            c.post_stock_operation(a, i.id, cmd("late", i.version, settle(r.id)))
                .await
                .is_err()
        );
        assert_eq!(
            c.stock_report(a, &Default::default()).await?.totals.removed,
            0
        );
    }
    Ok(())
}

async fn seed_purchases(c: &Core, n: usize, amount: Money) -> Result<(), CoreError> {
    use mw_db::entity::stock_operation;
    use sea_orm::{EntityTrait, Set};
    let item = part(c, 1).await?;
    for start in (0..n).step_by(200) {
        stock_operation::Entity::insert_many((start..n.min(start + 200)).map(|i| {
            stock_operation::ActiveModel {
                created_at: Set(c.now()),
                stock_item_id: Set(item.id),
                item_name: Set(item.name.clone()),
                point_id: Set(0),
                point: Set(String::new()),
                kind: Set("purchase".into()),
                quantity: Set(1),
                unit_price: Set(amount.kopecks()),
                delta: Set(1),
                cash: Set(-amount.kopecks()),
                loss: Set(0),
                employee: Set(String::new()),
                note: Set(String::new()),
                request_key: Set(format!("purchase-{i}")),
                request_data: Set(String::new()),
                ..Default::default()
            }
        }))
        .exec(c.db())
        .await?;
    }
    Ok(())
}

#[tokio::test]
async fn stock_report_totals_overflow_keeps_rows() -> Result<(), CoreError> {
    for t in cores().await {
        seed_purchases(&t.core, 2, Money::from_kopecks(i64::MAX / 2 + 1)).await?;
        let report = t.core.stock_report(&admin(), &Default::default()).await?;
        assert_eq!((report.total, report.items.len()), (2, 2));
        assert_eq!(report.totals.purchases, None);
        assert_eq!(report.totals.losses, Some(Money::ZERO));
        assert_eq!(report.totals.received, 2);
    }
    Ok(())
}

#[tokio::test]
async fn stock_report_reads_totals_in_large_chunks() -> Result<(), CoreError> {
    let mut measured = Vec::new();
    for t in cores().await {
        seed_purchases(&t.core, 3000, rub(1)).await?;
        let (reader, log) = crate::common::logged_core(&t).await;
        log.take();
        let report = reader.stock_report(&admin(), &Default::default()).await?;
        assert_eq!((report.total, report.items.len()), (3000, 50));
        assert_eq!(report.totals.purchases, Some(rub(3000)));
        let n = log
            .take()
            .into_iter()
            .filter(|q| {
                q.sql.contains("FROM \"stock_operations\"")
                    && q.sql.contains(" ORDER BY ")
                    && q.sql.contains(" LIMIT ")
            })
            .count();
        eprintln!("{}: {n} запросов на страницу складского отчёта", t.label);
        measured.push(n);
    }
    assert!(
        measured.iter().all(|&n| (2..=3).contains(&n)),
        "{measured:?}"
    );
    Ok(())
}

#[tokio::test]
async fn deleted_item_refuses_new_operations() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let i = part(c, 1).await?;
        c.delete_stock_item(a, i.id, i.version).await?;
        let command = cmd("new-refund", i.version, refund(0));
        crate::common::assert_validation(
            c.post_stock_operation(a, i.id, command).await,
            &[("id", "deleted")],
        );
    }
    Ok(())
}
