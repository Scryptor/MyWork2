//! Excel-файл отчёта по заказам: листы, значения, права; книга читается `calamine` из памяти.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;

use std::io::Cursor;

use calamine::{Data, Reader, Xlsx, open_workbook_from_rs};
use chrono::NaiveDate;
use common::*;
use mw_core::{
    ClientRef, CoreError, NewClient, NewOrder, NewOrderPart, NewStockItem, OrderPatch,
    ReportFilter, ReportGroupBy, SettingsPatch,
};
use mw_domain::money::Money;
use mw_domain::permission::Permission;

fn rub(r: i64) -> Money {
    Money::from_rubles(r)
}

fn filter(brand: &str) -> ReportFilter {
    ReportFilter {
        brand: Some(brand.into()),
        ..Default::default()
    }
}

fn open(bytes: Vec<u8>) -> Xlsx<Cursor<Vec<u8>>> {
    open_workbook_from_rs(Cursor::new(bytes)).unwrap()
}

/// Число из ячейки: Excel не различает целые и дробные.
fn num(cell: &Data) -> f64 {
    match cell {
        Data::Int(i) => *i as f64,
        Data::Float(f) => *f,
        other => panic!("не число: {other:?}"),
    }
}

fn text(cell: &Data) -> String {
    match cell {
        Data::String(s) => s.clone(),
        Data::Empty => String::new(),
        other => other.to_string(),
    }
}

/// Данные как в `report_sums_issued_orders`: А (мастер, запчасти, выдан первым) и Б (без ремонта).
async fn seed(t: &TestCore, brand: &str) -> Result<(), CoreError> {
    t.core
        .update_settings(
            &admin(),
            SettingsPatch {
                issue_required: Some(vec![]),
                ..Default::default()
            },
        )
        .await?;
    let anton = make_master(&t.core, "Антон").await;
    let item = t
        .core
        .create_stock_item(
            &admin(),
            NewStockItem {
                name: "Дисплей".into(),
                quantity: 10,
                price: rub(50),
                ..Default::default()
            },
        )
        .await?;
    let a = t
        .core
        .create_order(
            &admin(),
            NewOrder {
                brand: brand.into(),
                master_user_id: Some(anton),
                ..sample_new_order()
            },
        )
        .await?;
    t.core
        .add_order_part(
            &admin(),
            a.id,
            NewOrderPart {
                stock_item_id: item.id,
                service_point_id: None,
                quantity: 2,
                request_key: "xlsx-a".into(),
            },
        )
        .await?;
    let a = t.core.get_order(&admin(), a.id).await?;
    let a = t
        .core
        .update_order(
            &admin(),
            a.id,
            a.version,
            OrderPatch {
                final_price: Some(Some(rub(950))),
                urgency_rule: Some(mw_domain::money::PriceAdjustment::Amount(rub(50))),
                discount: Some(rub(100)),
                extra_costs: Some(rub(200)),
                work_done: Some("Замена дисплея".into()),
                ..Default::default()
            },
        )
        .await?;
    settlements::issue_on_credit(&t.core, &admin(), a.id, a.version).await?;

    let b = t
        .core
        .create_order(
            &admin(),
            NewOrder {
                client: ClientRef::New(NewClient {
                    full_name: "=Клиент Б".into(),
                    phones: phones(&["+7 921 123-45-67", "+7 921 000-00-00"]),
                    ..Default::default()
                }),
                device_type: "Телефон".into(),
                model: "Модель".into(),
                brand: brand.into(),
                malfunction: "Не включается".into(),
                ..Default::default()
            },
        )
        .await?;
    let b = t
        .core
        .update_order(
            &admin(),
            b.id,
            b.version,
            OrderPatch {
                final_price: Some(Some(rub(500))),
                work_done: Some("Без ремонта".into()),
                ..Default::default()
            },
        )
        .await?;
    settlements::issue_on_credit(&t.core, &admin(), b.id, b.version).await?;
    Ok(())
}

#[tokio::test]
async fn report_workbook_has_three_sheets() -> Result<(), CoreError> {
    for t in cores().await {
        let brand = "Книга-Бренд";
        seed(&t, brand).await?;
        let file = t.core.order_report_xlsx(&admin(), &filter(brand)).await?;
        assert_eq!(
            file.name, "Отчёт по заказам за всё время.xlsx",
            "{}",
            t.label
        );
        assert_eq!(file.ascii_name, "report.xlsx");
        assert!(file.bytes.starts_with(b"PK"));
        let mut book = open(file.bytes);
        assert_eq!(
            book.sheet_names(),
            ["Итоги", "По мастерам", "Заказы"],
            "{}",
            t.label
        );

        let sums = book.worksheet_range("Итоги").unwrap();
        let rows: Vec<(String, Data)> = sums.rows().map(|r| (text(&r[0]), r[1].clone())).collect();
        let value = |name: &str| rows.iter().find(|(k, _)| k == name).unwrap().1.clone();
        let money = |name: &str| num(&value(name));
        assert_eq!(rows[0].0, "Показатель");
        assert_eq!(value("Период"), Data::String("За всё время".into()));
        assert_eq!(value("Бренд"), Data::String(brand.into()));
        assert_eq!(money("Выручка"), 1400.0, "{}", t.label);
        assert_eq!(money("Заказов"), 2.0);
        assert_eq!(money("Из них без ремонта"), 1.0);
        assert_eq!(money("Скидки"), 100.0);
        assert_eq!(money("Затраты"), 300.0);
        assert_eq!(money("Прибыль"), 1100.0);
        assert_eq!(money("Мастерской до общих расходов"), 800.0);
        assert_eq!(money("Оплата мастерам"), 300.0);
        assert_eq!(value("Процент мастера"), Data::String("50 %".into()));

        let by_master = book.worksheet_range("По мастерам").unwrap();
        let head: Vec<String> = by_master.rows().next().unwrap().iter().map(text).collect();
        assert_eq!(
            head,
            [
                "Мастер",
                "Заказов",
                "Без ремонта",
                "Выручка",
                "Затраты",
                "Прибыль",
                "Оплата мастеру",
                "Уступки",
                "Согласовано к выплате за выкуп",
                "Мастерской до общих расходов"
            ]
        );
        let total = by_master.rows().next_back().unwrap();
        assert_eq!(text(&total[0]), "Итого");
        assert_eq!(num(&total[1]), 2.0, "{}", t.label);
        assert_eq!(num(&total[3]), 1400.0);
        let labels: Vec<String> = by_master.rows().skip(1).map(|r| text(&r[0])).collect();
        assert_eq!(labels.len(), 3, "{labels:?}");
        assert!(labels.contains(&"Антон".to_owned()) && labels.contains(&"Без мастера".to_owned()));

        let orders = book.worksheet_range("Заказы").unwrap();
        let head: Vec<String> = orders.rows().next().unwrap().iter().map(text).collect();
        assert_eq!(head.len(), 28);
        assert_eq!(head[27], "Мастерской до общих расходов");
        assert_eq!(num(&total[9]), 800.0);
        assert_eq!(head[26], "Процент мастера");
        assert_eq!(head[24], "Исходный заказ");
        assert_eq!(head[25], "Обращение");
        assert_eq!(money("Затраты по гарантии"), 0.0);
        assert_eq!(head[0], "№ заказа");
        assert_eq!(head[3], "Дней в сервисе");
        assert_eq!(head[20], "Без ремонта");
        for h in &head {
            assert!(!h.contains("Пароль") && !h.contains("ключ"), "{h}");
        }
        let col = |name: &str| head.iter().position(|h| h == name).unwrap();
        let body: Vec<_> = orders.rows().skip(1).collect();
        assert_eq!(body.len(), 2, "{}", t.label);
        assert_eq!(text(&body[0][col("Мастер")]), "Антон");
        assert_eq!(text(&body[0][col("Без ремонта")]), "");
        assert_eq!(text(&body[0][col("Выполненные работы")]), "Замена дисплея");
        assert_eq!(num(&body[0][col("Итог")]), 950.0);
        assert_eq!(num(&body[0][col("За срочность")]), 50.0);
        assert_eq!(num(&body[0][col("Скидка")]), 100.0);
        assert_eq!(num(&body[0][col("Затраты")]), 300.0);
        assert_eq!(num(&body[0][col("Прибыль")]), 600.0);
        assert_eq!(num(&body[0][27]), 300.0);
        assert_eq!(num(&body[0][col("Оплата мастеру")]), 300.0);
        assert_eq!(text(&body[0][col("Процент мастера")]), "50 %");
        assert_eq!(body[1][col("Процент мастера")], Data::Empty);
        assert_eq!(num(&body[1][col("Оплата мастеру")]), 0.0);
        assert_eq!(body[1][col("Без ремонта")], Data::String("да".into()));
        // Текст «=…» остаётся текстом, а не формулой; телефон — основной.
        assert_eq!(text(&body[1][col("Клиент")]), "=Клиент Б");
        let digits: String = text(&body[1][col("Телефон")])
            .chars()
            .filter(char::is_ascii_digit)
            .collect();
        assert_eq!(digits, "79211234567");
        // Даты — настоящие даты Excel; в сервисе — 0 дней (приняты и выданы по часам теста).
        assert!(matches!(body[1][col("Принят")], Data::DateTime(_)));
        assert!(matches!(body[1][col("Выдан")], Data::DateTime(_)));
        assert_eq!(num(&body[1][col("Дней в сервисе")]), 0.0);
        assert!(num(&body[0][col("№ заказа")]) < num(&body[1][col("№ заказа")]));
    }
    Ok(())
}

#[tokio::test]
async fn financial_rows_require_cash_view_and_match_the_report() -> Result<(), CoreError> {
    for t in cores().await {
        seed(&t, "Экспорт").await?;
        let point = t.core.create_service_point(&admin(), "Центр").await?.id;
        let update=serde_json::from_value(serde_json::json!({"history":{"version":0,
        "rules":[{"start":"2026-11-11","mode":"shares","categories":[],"participants":[{"name":"Участник","bps":4000}]}],
        "reserves":[
            {"name":"Аренда","amount":6000,"day":"2026-11-11","point_id":0},
            {"name":"Аренда","amount":4000,"day":"2026-11-11","point_id":point}
        ]}})).unwrap();
        t.core.save_order_finance(&admin(), update).await?;
        let day = NaiveDate::from_ymd_opt(2026, 11, 11);
        let filter = ReportFilter {
            from: day,
            to: day,
            ..Default::default()
        };
        let mut book = open(t.core.order_report_xlsx(&admin(), &filter).await?.bytes);
        let sums = book.worksheet_range("Итоги").unwrap();
        let amount = |label: &str| num(&sums.rows().find(|r| text(&r[0]) == label).unwrap()[1]);
        assert_eq!(amount("Резерв · 11.11.2026 · Аренда · Общая касса"), 60.0);
        assert_eq!(amount("Резерв · 11.11.2026 · Аренда · Центр"), 40.0);
        assert_eq!(amount("Общие расходы и резервы"), 100.0);
        assert_eq!(amount("К распределению"), 1000.0);
        assert_eq!(amount("Участник · 40 %"), 400.0);
        assert_eq!(amount("Начислено по расчёту"), 400.0);
        assert_eq!(amount("Остаётся мастерской"), 600.0);
        let viewer = actor_with(&[Permission::ReportsView, Permission::DataExport]);
        let mut public = open(t.core.order_report_xlsx(&viewer, &filter).await?.bytes);
        let rows = public.worksheet_range("Итоги").unwrap();
        assert!(!rows.rows().any(|r| text(&r[0]).contains("Участник")
            || text(&r[0]).contains("Аренда")
            || text(&r[0]) == "Остаётся мастерской"));
    }
    Ok(())
}

#[tokio::test]
async fn period_and_group_name_the_file_and_sheets() -> Result<(), CoreError> {
    for t in cores().await {
        let f = ReportFilter {
            from: NaiveDate::from_ymd_opt(2026, 11, 1),
            to: NaiveDate::from_ymd_opt(2026, 11, 30),
            group_by: ReportGroupBy::Brand,
            ..Default::default()
        };
        let file = t.core.order_report_xlsx(&admin(), &f).await?;
        assert_eq!(
            file.name, "Отчёт по заказам 01.11.2026\u{2013}30.11.2026.xlsx",
            "{}",
            t.label
        );
        let mut book = open(file.bytes);
        assert_eq!(book.sheet_names(), ["Итоги", "По брендам", "Заказы"]);
        let sums = book.worksheet_range("Итоги").unwrap();
        let period = sums.rows().find(|r| text(&r[0]) == "Период").unwrap();
        assert_eq!(text(&period[1]), "01.11.2026\u{2013}30.11.2026");
        let rate = sums
            .rows()
            .find(|r| text(&r[0]) == "Процент мастера")
            .unwrap();
        assert_eq!(text(&rate[1]), "—");
        // Пустой отчёт: в «Заказах» только шапка, в разрезе — только «Итого».
        assert_eq!(book.worksheet_range("Заказы").unwrap().rows().count(), 1);
        assert_eq!(
            book.worksheet_range("По брендам").unwrap().rows().count(),
            2
        );
    }
    Ok(())
}

#[tokio::test]
async fn filter_label_marks_archived_point_without_orders() -> Result<(), CoreError> {
    for t in cores().await {
        let point = t.core.create_service_point(&admin(), "Запад").await?;
        t.core
            .update_service_point(
                &admin(),
                point.id,
                mw_core::ServicePointPatch {
                    archived: Some(true),
                    ..Default::default()
                },
            )
            .await?;
        let day = NaiveDate::from_ymd_opt(2026, 12, 1);
        let f = ReportFilter {
            service_point_id: Some(point.id),
            from: day,
            to: day,
            ..Default::default()
        };
        let file = t.core.order_report_xlsx(&admin(), &f).await?;
        let mut book = open(file.bytes);
        let sums = book.worksheet_range("Итоги").unwrap();
        let label = sums.rows().find(|r| text(&r[0]) == "Точка").unwrap();
        assert_eq!(text(&label[1]), "Запад (в архиве)", "{}", t.label);
        assert_eq!(file.name, "Отчёт по заказам 01.12.2026.xlsx", "{}", t.label);
        let period = sums.rows().find(|r| text(&r[0]) == "Период").unwrap();
        assert_eq!(text(&period[1]), "01.12.2026");
    }
    Ok(())
}

#[tokio::test]
async fn report_xlsx_needs_reports_view_and_data_export() -> Result<(), CoreError> {
    for t in cores().await {
        let f = ReportFilter::default();
        for (perms, missing) in [
            (vec![Permission::StockView], Permission::ReportsView),
            (vec![Permission::ReportsView], Permission::DataExport),
            (vec![Permission::DataExport], Permission::ReportsView),
        ] {
            let res = t.core.order_report_xlsx(&actor_with(&perms), &f).await;
            assert!(
                matches!(&res, Err(CoreError::Forbidden(p)) if *p == missing),
                "{}: {perms:?}: {res:?}",
                t.label
            );
        }
        t.core
            .order_report_xlsx(
                &actor_with(&[Permission::ReportsView, Permission::DataExport]),
                &f,
            )
            .await?;
        let reversed = ReportFilter {
            from: NaiveDate::from_ymd_opt(2026, 3, 12),
            to: NaiveDate::from_ymd_opt(2026, 3, 11),
            ..Default::default()
        };
        assert_validation(
            t.core.order_report_xlsx(&admin(), &reversed).await,
            &[("to", "period_reversed")],
        );
    }
    Ok(())
}

/// Выданный без даты выдачи («Не ставить») виден в «всё время»: в итогах и листе «Заказы» (пустые
/// «Выдан» и «Дней в сервисе»), но не на шкале времени; при закрытой границе его нет.
#[tokio::test]
async fn issued_without_issue_date_is_in_all_time_report() -> Result<(), CoreError> {
    for t in cores().await {
        let brand = "Без-Даты";
        seed(&t, brand).await?;
        let o = t
            .core
            .create_order(
                &admin(),
                NewOrder {
                    brand: brand.into(),
                    ..sample_new_order()
                },
            )
            .await?;
        let o = t
            .core
            .update_order(
                &admin(),
                o.id,
                o.version,
                OrderPatch {
                    final_price: Some(Some(rub(70))),
                    ..Default::default()
                },
            )
            .await?;
        let issued = status_id_by_kind(&t.core, mw_domain::status::StatusKind::Issued).await;
        let o = t
            .core
            .issue_order_with(
                &admin(),
                o.id,
                o.version,
                mw_core::IssueRequest {
                    status_id: Some(issued),
                    stamp_issued_at: Some(false),
                    expected_paid: Some(Money::ZERO),
                    settlement: Some(mw_core::IssueSettlement {
                        kind: mw_core::IssueDecision::Collectible,
                        reason: None,
                    }),
                    ..Default::default()
                },
            )
            .await?;
        assert!(o.issued_at.is_none(), "{}", t.label);

        let f = filter(brand);
        let report = t.core.order_report(&admin(), &f).await?;
        assert_eq!(report.totals.orders, 3, "{}", t.label);
        assert_eq!(report.totals.revenue, rub(1470), "{}", t.label);
        let in_groups: u64 = report.groups.iter().map(|g| g.totals.orders).sum();
        assert_eq!(in_groups, 3, "{}", t.label);
        let on_timeline: u64 = report.timeline.iter().map(|p| p.totals.orders).sum();
        assert_eq!(on_timeline, 2, "{}", t.label);

        let file = t.core.order_report_xlsx(&admin(), &f).await?;
        let mut book = open(file.bytes);
        let orders = book.worksheet_range("Заказы").unwrap();
        let head: Vec<String> = orders.rows().next().unwrap().iter().map(text).collect();
        let col = |name: &str| head.iter().position(|h| h == name).unwrap();
        let body: Vec<_> = orders.rows().skip(1).collect();
        assert_eq!(body.len(), 3, "{}", t.label);
        let row = body
            .iter()
            .find(|r| num(&r[col("№ заказа")]) == o.id as f64)
            .unwrap();
        assert_eq!(text(&row[col("Выдан")]), "");
        assert_eq!(text(&row[col("Дней в сервисе")]), "");

        // Закрытая граница: дата неизвестна, заказ не входит.
        let bounded = ReportFilter {
            from: NaiveDate::from_ymd_opt(2000, 1, 1),
            to: NaiveDate::from_ymd_opt(2100, 1, 1),
            ..f
        };
        let report = t.core.order_report(&admin(), &bounded).await?;
        assert_eq!(report.totals.orders, 2, "{}", t.label);
        let file = t.core.order_report_xlsx(&admin(), &bounded).await?;
        let mut book = open(file.bytes);
        assert_eq!(book.worksheet_range("Заказы").unwrap().rows().count(), 3);
    }
    Ok(())
}

#[tokio::test]
async fn report_separates_waiver_and_buyout_from_revenue() -> Result<(), CoreError> {
    for t in cores().await {
        settlements::waive_balance(&t.core).await?;
        settlements::buyout(&t.core, rub(800)).await?;
        let file = t
            .core
            .order_report_xlsx(&admin(), &ReportFilter::default())
            .await?;
        let mut book = open(file.bytes);
        let summary = book.worksheet_range("Итоги").unwrap();
        let value = |label: &str| num(&summary.rows().find(|r| text(&r[0]) == label).unwrap()[1]);
        assert_eq!(value("Выручка"), 2300.0);
        assert_eq!(value("Оплата мастерам"), 1150.0);
        assert_eq!(value("Уступки"), 2000.0);
        assert_eq!(value("Согласовано к выплате за выкуп"), 4000.0);
        let orders = book.worksheet_range("Заказы").unwrap();
        let mut rows = orders.rows();
        let header = rows.next().unwrap();
        let col = |label: &str| header.iter().position(|v| text(v) == label).unwrap();
        let waiver = rows.next().unwrap();
        assert_eq!(num(&waiver[col("Выручка")]), 1500.0);
        assert_eq!(num(&waiver[col("Уступка")]), 2000.0);
        let buyout = rows.next().unwrap();
        assert_eq!(num(&buyout[col("Выручка")]), 800.0);
        assert_eq!(num(&buyout[col("Согласовано к выплате за выкуп")]), 4000.0);
    }
    Ok(())
}

#[tokio::test]
async fn workbook_sums_rounded_pay_and_shows_personal_zero() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let master = make_master(c, "Антон").await;
        for percent in [None, None, Some(45), Some(0)] {
            if let Some(percent) = percent {
                t.clock.advance(chrono::Duration::seconds(1));
                c.change_master_rate(
                    &admin(),
                    Some(master),
                    mw_core::MasterRateChange {
                        version: c.master_rates(&admin(), Some(master)).await?.version,
                        effective_at: None,
                        percent: Some(percent),
                        delete: false,
                        confirm_past: false,
                    },
                )
                .await?;
            }
            let order = c.create_order(&admin(), sample_new_order()).await?;
            c.issue_order_with(
                &admin(),
                order.id,
                order.version,
                settlements::buyout_request(Money::from_kopecks(1001), Some(master)),
            )
            .await?;
        }
        let filter = ReportFilter {
            from: Some(c.now().date()),
            to: Some(c.now().date()),
            ..Default::default()
        };
        let report = c.order_report(&admin(), &filter).await?;
        let expected = Money::from_kopecks(1452);
        assert_eq!(report.totals.master_pay, expected);
        assert_eq!(report.groups[0].totals.master_pay, expected);
        assert_eq!(report.timeline[0].totals.master_pay, expected);
        let file = c.order_report_xlsx(&admin(), &filter).await?;
        let mut book = open(file.bytes);
        let summary = book.worksheet_range("Итоги").unwrap();
        let value = |label: &str| &summary.rows().find(|r| text(&r[0]) == label).unwrap()[1];
        assert_eq!(text(value("Процент мастера")), "Разные ставки");
        assert_eq!(num(value("Оплата мастерам")), 14.52);
        let orders = book.worksheet_range("Заказы").unwrap();
        let mut rows = orders.rows();
        let header = rows.next().unwrap();
        let col = |label: &str| header.iter().position(|v| text(v) == label).unwrap();
        let styles = book.worksheet_style("Заказы").unwrap();
        for (index, (second, rate, pay)) in [
            (0, "50 %", 5.01),
            (0, "50 %", 5.01),
            (1, "45 %", 4.50),
            (2, "0 %", 0.0),
        ]
        .into_iter()
        .enumerate()
        {
            let row = rows.next().unwrap();
            let Data::DateTime(issued) = row[col("Выдан")] else {
                panic!("Выдача должна быть датой Excel")
            };
            assert_eq!(issued.to_ymd_hms_milli(), (2026, 11, 11, 9, 0, second, 0));
            for (name, format) in [
                ("Принят", "dd.mm.yyyy hh:mm"),
                ("Выдан", "dd.mm.yyyy hh:mm:ss"),
            ] {
                let style = styles.get(((index + 1) as u32, col(name) as u32)).unwrap();
                assert_eq!(style.number_format.as_ref().unwrap().format_code, format);
            }
            assert_eq!(text(&row[col("Процент мастера")]), rate);
            assert_eq!(num(&row[col("Оплата мастеру")]), pay);
        }
    }
    Ok(())
}
