//! Распределение дохода влияет только на отчёт.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common::*;
use chrono::{Duration, NaiveDate};
use mw_core::{
    CashCommand, Core, CoreError, FinanceChange, FinanceHistory, OrderPatch, ReportFilter,
};
use mw_domain::{money::Money, permission::Permission};
use serde_json::{Value, json};

fn rub(v: i64) -> Money {
    Money::from_rubles(v)
}
fn day(n: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, n).unwrap()
}
fn period(start: u32, end: u32) -> ReportFilter {
    ReportFilter {
        from: Some(day(start)),
        to: Some(day(end)),
        ..Default::default()
    }
}

fn rule(n: u32, a: u16, b: u16) -> Value {
    json!({"start":day(n),"mode":"shares","categories":["Расходники","Прочие расходы"],"participants":[
 {"name":"Первый","bps":a},{"name":"Второй","bps":b}]})
}
fn reserve(n: u32, point: i64) -> Value {
    json!({"day":day(n),"point_id":point,"name":"На аренду","amount":rub(1000)})
}
fn change(version: i64, rules: Vec<Value>, reserves: Vec<Value>) -> FinanceChange {
    serde_json::from_value(json!({"history":{"version":version,"rules":rules,"reserves":reserves},"confirm_past":false})).unwrap()
}
async fn issue(c: &Core, master: i64, point: Option<i64>) -> Result<(), CoreError> {
    let mut draft = sample_new_order();
    draft.master_user_id = Some(master);
    draft.service_point_id = point;
    let o = c.create_order(&admin(), draft).await?;
    let o = c
        .update_order(
            &admin(),
            o.id,
            o.version,
            OrderPatch {
                final_price: Some(Some(rub(10000))),
                extra_costs: Some(rub(3000)),
                work_done: Some("Ремонт".into()),
                ..Default::default()
            },
        )
        .await?;
    settlements::issue_on_credit(c, &admin(), o.id, o.version).await?;
    Ok(())
}
async fn operation(c: &Core, key: &str, op: Value) -> Result<i64, CoreError> {
    let cmd: CashCommand =
        serde_json::from_value(json!({"request_key":key,"operation":op})).unwrap();
    c.post_cash(&admin(), cmd).await
}
async fn spend(c: &Core, key: &str, category: &str, point: i64) -> Result<i64, CoreError> {
    operation(c,key,json!({"kind":"expense","point_id":point,"day":day(11),"amount":rub(500),"method":"cash","category":category,"contact":"","note":""})).await
}

#[tokio::test]
async fn preview_and_save_never_charge_orders_twice() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let f = period(11, 11);
        let master = make_master(c, "Мастер").await;
        issue(c, master, None).await?;
        for (key, category) in [
            ("supply", "Расходники"),
            ("buyout", "Прочие расходы"),
            ("parts", "Закупка запчастей"),
            ("salary", "Зарплата"),
        ] {
            spend(c, key, category, 0).await?;
        }
        let initial = c.order_report(&a, &f).await?;
        assert_eq!(initial.totals.workshop, rub(3500));
        let ordinary = initial.finance.as_ref().unwrap();
        assert_eq!(ordinary.workshop, rub(3500));
        assert_eq!(ordinary.history, Some(FinanceHistory::default()));
        for category in ["Зарплата", "Закупка запчастей"] {
            assert!(!ordinary.categories.iter().any(|name| name == category));
        }
        let cmd = change(0, vec![rule(11, 4000, 6000)], vec![reserve(11, 0)]);
        let preview = c.preview_order_finance(&a, &f, cmd.clone()).await?;
        let calc = preview.finance.unwrap();
        assert_eq!(calc.expenses, rub(2000));
        assert_eq!(calc.paid, rub(5000));
        assert_eq!(calc.workshop, Money::ZERO);
        assert_eq!(
            calc.periods[0]
                .payouts
                .iter()
                .map(|p| p.amount)
                .collect::<Vec<_>>(),
            [rub(2000), rub(3000)]
        );
        assert_eq!(c.order_report(&a, &f).await?, initial);
        let before = c.cash_book(&a, &Default::default()).await?.totals;
        let history = c.save_order_finance(&a, cmd.clone()).await?;
        assert_eq!(history.version, 1);
        assert_eq!(c.save_order_finance(&a, cmd).await?, history);
        assert_eq!(count_audit(c, "order_finance.changed").await, 1);
        let saved = c.order_report(&a, &f).await?;
        assert_eq!(saved.totals, initial.totals);
        assert_eq!(saved.finance.unwrap().periods, calc.periods);
        assert_eq!(c.cash_book(&a, &Default::default()).await?.totals, before);
        let updated = change(1, vec![rule(11, 4000, 3000)], vec![reserve(11, 0)]);
        c.save_order_finance(&a, updated).await?;
        assert_eq!(
            c.order_report(&a, &f).await?.finance.unwrap().workshop,
            rub(1500)
        );
        assert!(matches!(
            c.save_order_finance(&a, change(1, vec![], vec![])).await,
            Err(CoreError::Conflict { .. })
        ));
    }
    Ok(())
}

#[tokio::test]
async fn history_uses_local_dates_and_a_reserve_only_once() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let master = make_master(c, "Мастер").await;
        let p = c.create_service_point(&a, "Центр").await?.id;
        issue(c, master, Some(p)).await?;
        let expense = spend(c, "expense", "Расходники", p).await?;
        spend(c, "shared", "Прочие расходы", 0).await?;
        t.clock.advance(Duration::days(1));
        operation(
            c,
            "reverse",
            json!({"kind":"reverse","entry_id":expense,"note":"Исправление"}),
        )
        .await?;
        issue(c, master, Some(p)).await?;
        let mut cmd = change(
            0,
            vec![rule(11, 4000, 6000), rule(12, 2000, 3000)],
            vec![reserve(11, p)],
        );
        assert!(matches!(
            c.save_order_finance(&a, cmd.clone()).await,
            Err(CoreError::Validation(_))
        ));
        cmd.confirm_past = true;
        c.save_order_finance(&a, cmd).await?;
        let mut f = period(11, 12);
        let all = c.order_report(&a, &f).await?.finance.unwrap();
        assert_eq!(all.periods.len(), 2);
        assert_eq!(all.expenses, rub(1500));
        assert_eq!(all.periods[0].payouts[0].amount, rub(2200));
        assert_eq!(all.periods[1].payouts[0].amount, rub(1400));
        assert_eq!(all.workshop, rub(3500));
        f.service_point_id = Some(p);
        let point = c.order_report(&a, &f).await?.finance.unwrap();
        assert_eq!(point.expenses, rub(1000));
        assert_eq!(point.periods[0].payouts[0].amount, rub(2400));
        let mut other = change(1, vec![rule(11, 4000, 6000), rule(12, 2000, 3000)], vec![]);
        assert!(matches!(
            c.save_order_finance(&a, other.clone()).await,
            Err(CoreError::Validation(_))
        ));
        other.confirm_past = true;
        c.save_order_finance(&a, other).await?;
        assert_eq!(
            c.order_report(&a, &period(11, 11))
                .await?
                .finance
                .unwrap()
                .expenses,
            rub(500)
        );
    }
    Ok(())
}

#[tokio::test]
async fn master_without_display_name_has_a_recipient_in_the_report_and_excel()
-> Result<(), CoreError> {
    use calamine::{DataType, Reader, Xlsx, open_workbook_from_rs};
    use std::io::Cursor;

    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let login = "master-ivan";
        let master = c
            .create_user(
                &a,
                mw_core::NewUser {
                    login: login.into(),
                    display_name: String::new(),
                    role_id: role_id_by_name(c, "Мастер").await,
                    password: String::new(),
                    can_sign_in: false,
                    is_master: true,
                },
            )
            .await?
            .id;
        issue(c, master, None).await?;
        let report = c.order_report(&a, &period(11, 11)).await?;
        assert_eq!(report.finance.unwrap().periods[0].payouts[0].name, login);
        assert_eq!(report.groups[0].label, login);
        let empty = ReportFilter {
            master_user_id: Some(master),
            ..period(12, 12)
        };
        let value = |bytes, label: &str| {
            let mut book: Xlsx<Cursor<Vec<u8>>> =
                open_workbook_from_rs(Cursor::new(bytes)).unwrap();
            let sums = book.worksheet_range("Итоги").unwrap();
            sums.rows().find(|r| r[0] == label).unwrap()[1].clone()
        };
        let paid = c.order_report_xlsx(&a, &period(11, 11)).await?;
        assert_eq!(
            value(paid.bytes, "master-ivan · 50 %").as_f64(),
            Some(3500.0)
        );
        let filtered = c.order_report_xlsx(&a, &empty).await?;
        assert_eq!(value(filtered.bytes, "Мастер").get_string(), Some(login));
    }
    Ok(())
}

#[tokio::test]
async fn regular_costs_only_reduce_workshop_and_slices_are_independent() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let master = make_master(c, "Смена").await;
        issue(c, master, None).await?;
        spend(c, "supply", "Расходники", 0).await?;
        let standard =
            json!({"start":day(11),"mode":"orders","categories":["Расходники"],"participants":[]});
        let update = change(0, vec![standard.clone()], vec![reserve(11, 0)]);
        let report = c.preview_order_finance(&a, &period(11, 11), update).await?;
        let finance = report.finance.unwrap();
        assert_eq!(report.totals.workshop, rub(3500));
        assert_eq!(finance.expenses, rub(1500));
        assert_eq!(finance.paid, report.totals.master_pay);
        assert_eq!(finance.workshop, rub(2000));
        let two_days = change(
            0,
            vec![standard, rule(12, 4000, 3000)],
            vec![reserve(11, 0)],
        );
        t.clock.advance(Duration::days(1));
        issue(c, master, None).await?;
        let mixed = c
            .preview_order_finance(&a, &period(11, 12), two_days)
            .await?
            .finance
            .unwrap();
        assert_eq!(mixed.periods.len(), 2);
        assert_eq!(mixed.paid, rub(3500 + 4900));
        assert_eq!(mixed.workshop, rub(2000 + 2100));
        let mut large = reserve(11, 0);
        large["amount"] = json!(rub(7500));
        let schedule = change(
            0,
            vec![rule(11, 4000, 6000), rule(12, 6000, 4000)],
            vec![large.clone()],
        );
        let calc = c
            .preview_order_finance(&a, &period(11, 12), schedule)
            .await?
            .finance
            .unwrap();
        assert_eq!(calc.paid, rub(7000));
        assert_eq!(calc.workshop, rub(-1000));
        let repeated = change(
            0,
            vec![rule(11, 4000, 6000), rule(12, 4000, 6000)],
            vec![large],
        );
        let same = c
            .preview_order_finance(&a, &period(11, 12), repeated)
            .await?
            .finance
            .unwrap();
        assert_eq!(same.periods.len(), 1);
        assert_eq!(same.paid, rub(6000));
        assert_eq!(same.workshop, Money::ZERO);
    }
    Ok(())
}

#[tokio::test]
async fn open_range_does_not_apply_future_rules_or_show_empty_past() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let master = make_master(c, "Смена").await;
        issue(c, master, None).await?;
        let update = change(
            0,
            vec![
                rule(1, 1000, 2000),
                rule(2, 3000, 4000),
                rule(11, 4000, 6000),
                rule(12, 3000, 4000),
                rule(13, 2000, 3000),
            ],
            vec![],
        );
        let result = c
            .preview_order_finance(&a, &ReportFilter::default(), update)
            .await?
            .finance
            .unwrap();
        assert_eq!(result.periods.len(), 1, "{}", t.label);
        assert_eq!(result.periods[0].from, Some(day(11)));
        assert_eq!(result.paid, rub(7000));
    }
    Ok(())
}

#[tokio::test]
async fn inputs_and_permissions_protect_the_whole_workshop() -> Result<(), CoreError> {
    use Permission::{CashView, ReportsView, SettingsManage};
    for t in cores().await {
        let c = &t.core;
        let f = period(11, 11);
        let a = admin();
        let limited = actor_with(&[ReportsView]);
        let viewer = actor_with(&[ReportsView, CashView]);
        let cmd = change(0, vec![rule(11, 5000, 5000)], vec![reserve(11, 0)]);
        assert!(c.order_report(&limited, &f).await?.finance.is_none());
        assert!(
            c.order_report(&viewer, &f)
                .await?
                .finance
                .unwrap()
                .history
                .is_none()
        );
        for (missing, granted) in [
            (ReportsView, [CashView, SettingsManage]),
            (CashView, [ReportsView, SettingsManage]),
            (SettingsManage, [ReportsView, CashView]),
        ] {
            let who = actor_with(&granted);
            assert!(matches!(
                c.save_order_finance(&who, cmd.clone()).await,
                Err(CoreError::Forbidden(actual)) if actual == missing
            ));
            assert!(matches!(
                c.preview_order_finance(&who, &f, cmd.clone()).await,
                Err(CoreError::Forbidden(actual)) if actual == missing
            ));
        }
        for query in [
            ReportFilter {
                master_user_id: Some(1),
                ..f.clone()
            },
            ReportFilter {
                brand: Some("Пример".into()),
                ..f.clone()
            },
            ReportFilter {
                device_type: Some("Телефон".into()),
                ..f.clone()
            },
            ReportFilter {
                source: Some("Сайт".into()),
                ..f.clone()
            },
        ] {
            assert!(c.order_report(&a, &query).await?.finance.is_none());
        }
        let mut duplicate = rule(11, 5000, 3000);
        duplicate["participants"][1]["name"] = json!(" ПЕРВЫЙ ");
        let mut payroll = rule(11, 5000, 3000);
        payroll["categories"] = json!(["ЗАРПЛАТА"]);
        for rules in [
            vec![duplicate],
            vec![rule(11, 6000, 4001)],
            vec![payroll],
            vec![rule(11, 2000, 5000), rule(11, 4000, 6000)],
        ] {
            assert!(matches!(
                c.save_order_finance(&a, change(0, rules, vec![])).await,
                Err(CoreError::Validation(_))
            ));
        }
        c.save_order_finance(&a, cmd).await?;
        let loss = c.order_report(&a, &f).await?.finance.unwrap();
        assert_eq!(loss.workshop, rub(-1000));
        assert_eq!(loss.paid, Money::ZERO);
    }
    Ok(())
}
