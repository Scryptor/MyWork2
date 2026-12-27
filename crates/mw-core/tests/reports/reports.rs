//! Отчёт по выданным заказам: какие заказы входят, формулы, границы периода, разрезы, шкала времени.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common::*;
use chrono::{NaiveDate, NaiveDateTime};
use mw_core::{
    ClientRef, CoreError, NewClient, NewOrder, NewOrderPart, NewStockItem, OrderPatch,
    ReportFilter, ReportGroupBy, ReportStep, ReportTotals, ServicePointPatch, SettingsPatch,
};
use mw_db::entity::order;
use mw_domain::money::Money;
use mw_domain::permission::Permission;
use mw_domain::search::normalize_search;
use mw_domain::status::StatusKind;
use sea_orm::{ActiveModelTrait, Set};

fn day(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
    day(y, m, d).and_hms_opt(h, min, 0).unwrap()
}

fn rub(r: i64) -> Money {
    Money::from_rubles(r)
}

/// Заказ для отчёта; что не названо — пусто или ноль.
#[derive(Default)]
struct Spec<'a> {
    brand: &'a str,
    device_type: &'a str,
    source: &'a str,
    master_user_id: Option<i64>,
    service_point_id: Option<i64>,
    work_done: &'a str,
    price: i64,
    discount: i64,
    extra_costs: i64,
    /// Не выдавать.
    keep_open: bool,
    /// День и время выдачи вместо «сейчас» часов теста.
    issued_at: Option<NaiveDateTime>,
}

/// Снимает требования к выдаче, чтобы выдавать заказы без мастера и без работ.
async fn relax_issue(t: &TestCore) {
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

/// Создаёт заказ (у каждого свой клиент), при необходимости выдаёт; возвращает номер и версию.
async fn make(t: &TestCore, s: Spec<'_>) -> (i64, i64) {
    let o = t
        .core
        .create_order(
            &admin(),
            NewOrder {
                client: ClientRef::New(NewClient {
                    full_name: "Клиент".into(),
                    phones: phones(&["+7 921 123-45-67"]),
                    source: s.source.into(),
                    ..Default::default()
                }),
                device_type: if s.device_type.is_empty() {
                    "Телефон".into()
                } else {
                    s.device_type.into()
                },
                model: "Модель".into(),
                brand: s.brand.into(),
                master_user_id: s.master_user_id,
                service_point_id: s.service_point_id,
                malfunction: "Не включается".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let mut o = t
        .core
        .update_order(
            &admin(),
            o.id,
            o.version,
            OrderPatch {
                work_done: Some(s.work_done.into()),
                final_price: Some(Some(rub(s.price))),
                discount: Some(rub(s.discount)),
                extra_costs: Some(rub(s.extra_costs)),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    if !s.keep_open {
        o = settlements::issue_on_credit(&t.core, &admin(), o.id, o.version)
            .await
            .unwrap();
        if let Some(when) = s.issued_at {
            o = t
                .core
                .update_order(
                    &admin(),
                    o.id,
                    o.version,
                    OrderPatch {
                        received_at: Some(when),
                        issued_at: Some(Some(when)),
                        ..Default::default()
                    },
                )
                .await
                .unwrap();
        }
    }
    (o.id, o.version)
}

fn brand_filter(brand: &str) -> ReportFilter {
    ReportFilter {
        brand: Some(brand.into()),
        ..Default::default()
    }
}

#[tokio::test]
async fn master_rates_at_issue() -> Result<(), CoreError> {
    for t in cores().await {
        relax_issue(&t).await;
        let master = make_master(&t.core, "Антон").await;
        for (second, percent) in [(0, 40), (10_800, 45)] {
            t.clock.advance(chrono::Duration::seconds(second));
            t.core
                .update_settings(
                    &admin(),
                    SettingsPatch {
                        master_percent: Some(percent),
                        ..Default::default()
                    },
                )
                .await?;
        }
        let noon = at(2026, 11, 11, 12, 0);
        for issued_at in [noon - chrono::Duration::seconds(1), noon] {
            make(
                &t,
                Spec {
                    brand: "Ставки",
                    price: 1000,
                    master_user_id: Some(master),
                    issued_at: Some(issued_at),
                    ..Default::default()
                },
            )
            .await;
        }
        let totals = t
            .core
            .order_report(&admin(), &ReportFilter::default())
            .await?
            .totals;
        assert_eq!(totals.master_pay, rub(850));
        let filter = ReportFilter {
            from: Some(noon.date()),
            to: Some(noon.date()),
            ..brand_filter("Ставки")
        };
        let details = t.core.order_report_details(&admin(), &filter).await?;
        assert_eq!(details.totals, totals);
        assert_eq!(details.rows[0].master_percent, Some(40));
        assert_eq!(details.rows[0].master_pay, rub(400));
        assert_eq!(details.rows[0].workshop, rub(600));
        assert_eq!(details.totals.workshop, rub(1150));
        assert_eq!(details.rows[1].master_percent, Some(45));
        assert_eq!(details.rows[1].master_pay, rub(450));

        // Перенос выдачи первого заказа на одну секунду меняет и его ставку.
        let first = t.core.get_order(&admin(), details.rows[0].id).await?;
        t.core
            .update_order(
                &admin(),
                first.id,
                first.version,
                OrderPatch {
                    issued_at: Some(Some(noon)),
                    ..Default::default()
                },
            )
            .await?;
        let report = t.core.order_report(&admin(), &filter).await?;
        assert_eq!(report.totals.master_pay, rub(900));
        assert_eq!(report.master_percents, [45]);
    }
    Ok(())
}

#[tokio::test]
async fn personal_rates_at_issue_respect_zero_return_and_old_orders() -> Result<(), CoreError> {
    for mut t in cores().await {
        set_setting_directly(&t.core, "master_percent", serde_json::json!(37)).await;
        t.core = mw_core::Core::open(t.core.db().clone(), t.clock.clone(), "UTC").await?;
        relax_issue(&t).await;
        let master = make_master(&t.core, "Антон").await;
        let second = make_master(&t.core, "Борис").await;
        let now = t.core.now();
        let issue = |brand, id| Spec {
            brand,
            master_user_id: Some(id),
            price: 1000,
            ..Default::default()
        };
        make(&t, issue("Раньше", master)).await;
        assert_eq!(
            t.core
                .order_report(&admin(), &brand_filter("Раньше"))
                .await?
                .totals
                .master_pay,
            rub(370)
        );
        for (target, version, seconds, percent) in [
            (Some(master), 0, 3, None),
            (Some(master), 1, 1, Some(60)),
            (Some(master), 2, 2, Some(0)),
            (None, 0, 1, Some(42)),
            (None, 1, 4, Some(47)),
        ] {
            t.core
                .change_master_rate(
                    &admin(),
                    target,
                    mw_core::MasterRateChange {
                        version,
                        effective_at: Some(now + chrono::Duration::seconds(seconds)),
                        percent,
                        delete: false,
                        confirm_past: false,
                    },
                )
                .await?;
        }
        t.clock.advance(chrono::Duration::seconds(1));
        make(&t, issue("Личная", master)).await;
        make(&t, issue("Второй", second)).await;
        let (id, _) = make(&t, issue("Текст", master)).await;
        set_master_text(&t, id, "Антон").await;
        let (id, version) = make(
            &t,
            Spec {
                keep_open: true,
                ..issue("Без даты", master)
            },
        )
        .await;
        t.core
            .issue_order_with(
                &admin(),
                id,
                version,
                mw_core::IssueRequest {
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
        for brand in ["Ноль", "Возврат", "После"] {
            t.clock.advance(chrono::Duration::seconds(1));
            make(&t, issue(brand, master)).await;
        }
        let report = t
            .core
            .order_report(&admin(), &ReportFilter::default())
            .await?;
        assert_eq!(report.master_percents, [0, 37, 42, 47, 60]);
        let list = t
            .core
            .list_orders(
                &admin(),
                &mw_core::OrderFilter::default(),
                mw_core::OrderSort {
                    field: mw_core::OrderSortField::MasterPay,
                    descending: true,
                },
                50,
                0,
            )
            .await?;
        assert_eq!(list.items[0].brand, "Личная");
        assert_eq!(list.items.last().unwrap().brand, "Ноль");
        assert!(
            list_ids(
                &t,
                mw_core::OrderFilter {
                    without_master: true,
                    ..Default::default()
                }
            )
            .await
            .is_empty(),
            "В том числе назначен мастер без номера пользователя"
        );
        let zero = t.core.order_report(&admin(), &brand_filter("Ноль")).await?;
        assert_eq!(zero.master_percent, 0);
        for (brand, pay) in [
            ("Раньше", 370),
            ("Личная", 600),
            ("Второй", 420),
            ("Текст", 420),
            ("Без даты", 370),
            ("Ноль", 0),
            ("Возврат", 420),
            ("После", 470),
        ] {
            let totals = t
                .core
                .order_report(&admin(), &brand_filter(brand))
                .await?
                .totals;
            assert_eq!(totals.orders, 1);
            assert_eq!(totals.master_pay, rub(pay), "{}: {brand}", t.label);
            let d = &list
                .items
                .iter()
                .find(|row| row.brand == brand)
                .unwrap()
                .details;
            assert_eq!(
                d.master_pay,
                Some(totals.master_pay),
                "{}: {brand}",
                t.label
            );
            if brand == "Без даты" {
                assert_eq!(d.repair_days, None);
            }
        }
    }
    Ok(())
}

#[tokio::test]
async fn report_sums_issued_orders() -> Result<(), CoreError> {
    for t in cores().await {
        relax_issue(&t).await;
        let anton = make_master(&t.core, "Антон").await;
        let brand = "Сумма-Бренд";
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
        // Оплата поставщику в кассе не должна повторно увеличивать затраты ремонта.
        let purchase = serde_json::from_value(serde_json::json!({
            "version": item.version, "request_key": "buy-screens", "note": "",
            "operation": {
                "kind": "purchase",
                "lot": {"point_id": 0, "quantity": 2, "unit_price": 5000},
                "payment": {"method": "cash", "amount": 10000}
            }
        }))
        .unwrap();
        t.core
            .post_stock_operation(&admin(), item.id, purchase)
            .await?;
        // А: запчасти ставятся до выдачи.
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
                    request_key: "report-a".into(),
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
                    final_price: Some(Some(rub(1000))),
                    discount: Some(rub(100)),
                    extra_costs: Some(rub(200)),
                    work_done: Some("Замена дисплея".into()),
                    ..Default::default()
                },
            )
            .await?;
        settlements::issue_on_credit(&t.core, &admin(), a.id, a.version).await?;
        // Б: без ремонта и без мастера.
        make(
            &t,
            Spec {
                brand,
                work_done: "Без ремонта",
                price: 500,
                ..Default::default()
            },
        )
        .await;
        // В: не выдан.
        make(
            &t,
            Spec {
                brand,
                price: 700,
                keep_open: true,
                ..Default::default()
            },
        )
        .await;

        let report = t.core.order_report(&admin(), &brand_filter(brand)).await?;
        let stock = t.core.stock_report(&admin(), &Default::default()).await?;
        assert_eq!(
            (stock.total, stock.totals.purchases, stock.totals.losses),
            (1, Some(rub(100)), Some(Money::ZERO))
        );
        assert_eq!(
            report.totals,
            ReportTotals {
                orders: 2,
                without_repair: 1,
                revenue: rub(1400),
                discounts: rub(100),
                waiver: Money::ZERO,
                buyout: Money::ZERO,
                costs: rub(300),
                profit: rub(1100),
                master_pay: rub(300),
                workshop: rub(800),
                ..Default::default()
            },
            "{}",
            t.label
        );
        assert_eq!(report.master_percent, 50);
        for group in &report.groups {
            assert_eq!(
                group.totals.profit.checked_sub(group.totals.master_pay),
                Some(group.totals.workshop)
            );
        }
        assert_eq!(
            report.groups.iter().map(|g| g.totals.orders).sum::<u64>(),
            2
        );
    }
    Ok(())
}

#[tokio::test]
async fn reopened_and_deleted_orders_leave_the_report() -> Result<(), CoreError> {
    for t in cores().await {
        relax_issue(&t).await;
        let brand = "Возврат-Бренд";
        let spec = || Spec {
            brand,
            price: 100,
            ..Default::default()
        };
        let (reopened, v1) = make(&t, spec()).await;
        let (deleted, v2) = make(&t, spec()).await;
        make(&t, spec()).await;
        let total = |t: &TestCore| {
            let core = t.core.clone();
            async move {
                core.order_report(&admin(), &brand_filter(brand))
                    .await
                    .unwrap()
                    .totals
                    .orders
            }
        };
        assert_eq!(total(&t).await, 3, "{}", t.label);

        let open = status_id_by_kind(&t.core, StatusKind::Open).await;
        t.core.change_status(&admin(), reopened, v1, open).await?;
        assert_eq!(total(&t).await, 2, "{}", t.label);

        t.core.delete_order(&admin(), deleted, v2).await?;
        assert_eq!(total(&t).await, 1, "{}", t.label);
    }
    Ok(())
}

#[tokio::test]
async fn period_bounds_are_inclusive_days() -> Result<(), CoreError> {
    for t in cores().await {
        relax_issue(&t).await;
        let brand = "Период-Бренд";
        for when in [at(2026, 3, 10, 23, 59), at(2026, 3, 11, 0, 0)] {
            make(
                &t,
                Spec {
                    brand,
                    price: 100,
                    issued_at: Some(when),
                    ..Default::default()
                },
            )
            .await;
        }
        let count = |from, to| {
            let core = t.core.clone();
            async move {
                core.order_report(
                    &admin(),
                    &ReportFilter {
                        from,
                        to,
                        ..brand_filter(brand)
                    },
                )
                .await
                .unwrap()
                .totals
                .orders
            }
        };
        let (d10, d11) = (Some(day(2026, 3, 10)), Some(day(2026, 3, 11)));
        assert_eq!(count(d10, d10).await, 1, "{}", t.label);
        assert_eq!(count(d11, None).await, 1);
        assert_eq!(count(None, None).await, 2);
        assert_eq!(count(None, d10).await, 1);
        assert_validation(
            t.core
                .order_report(
                    &admin(),
                    &ReportFilter {
                        from: Some(day(2026, 3, 12)),
                        to: d11,
                        ..Default::default()
                    },
                )
                .await,
            &[("to", "period_reversed")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn sources_group_without_case() -> Result<(), CoreError> {
    for t in cores().await {
        relax_issue(&t).await;
        let brand = "Источник-Бренд";
        for source in ["Авито", "Авито", "авито ", "АВИТО", "Сарафан", ""]
        {
            make(
                &t,
                Spec {
                    brand,
                    source,
                    price: 100,
                    ..Default::default()
                },
            )
            .await;
        }
        let report = t
            .core
            .order_report(
                &admin(),
                &ReportFilter {
                    group_by: ReportGroupBy::Source,
                    ..brand_filter(brand)
                },
            )
            .await?;
        let got: Vec<(&str, u64)> = report
            .groups
            .iter()
            .map(|g| (g.label.as_str(), g.totals.orders))
            .collect();
        assert_eq!(
            got,
            [("Авито", 4), ("Сарафан", 1), ("Не указан", 1)],
            "{}",
            t.label
        );
        assert_eq!(report.groups[0].key, "авито");
        assert_eq!(report.groups[2].key, "");

        let filtered = t
            .core
            .order_report(
                &admin(),
                &ReportFilter {
                    source: Some(" АВИТО ".into()),
                    ..brand_filter(brand)
                },
            )
            .await?;
        assert_eq!(filtered.totals.orders, 4);
    }
    Ok(())
}

/// Меняет мастера заказа текстом, без пользователя (как у старых заказов).
async fn set_master_text(t: &TestCore, order_id: i64, text: &str) {
    order::ActiveModel {
        id: Set(order_id),
        master: Set(text.to_owned()),
        master_key: Set(normalize_search(text)),
        master_user_id: Set(None),
        ..Default::default()
    }
    .update(t.core.db())
    .await
    .unwrap();
}

/// Стирает тип устройства в обход `Core` (как у старых заказов без типа).
async fn blank_device_type(t: &TestCore, order_id: i64) {
    order::ActiveModel {
        id: Set(order_id),
        device_type: Set(String::new()),
        device_type_key: Set(String::new()),
        ..Default::default()
    }
    .update(t.core.db())
    .await
    .unwrap();
}

#[tokio::test]
async fn groups_by_master_point_type_and_brand() -> Result<(), CoreError> {
    for t in cores().await {
        relax_issue(&t).await;
        let anton = make_master(&t.core, "Антон").await;
        let point_a = t.core.create_service_point(&admin(), "Точка А").await?.id;
        let point_b = t.core.create_service_point(&admin(), "Точка Б").await?.id;
        // Выручка по убыванию: первый заказ — самый дорогой.
        let (first, _) = make(
            &t,
            Spec {
                brand: "Zeta",
                device_type: "",
                master_user_id: Some(anton),
                service_point_id: Some(point_b),
                price: 3000,
                ..Default::default()
            },
        )
        .await;
        let (second, _) = make(
            &t,
            Spec {
                brand: "zeta",
                device_type: "Ноутбук",
                master_user_id: Some(anton),
                service_point_id: Some(point_a),
                price: 2000,
                ..Default::default()
            },
        )
        .await;
        make(
            &t,
            Spec {
                brand: "Alpha",
                device_type: "ноутбук",
                price: 1000,
                ..Default::default()
            },
        )
        .await;
        set_master_text(&t, second, "Иван Петров").await;
        blank_device_type(&t, first).await;
        t.core
            .update_service_point(
                &admin(),
                point_b,
                ServicePointPatch {
                    archived: Some(true),
                    ..Default::default()
                },
            )
            .await?;

        let groups = |group_by| {
            let core = t.core.clone();
            async move {
                core.order_report(
                    &admin(),
                    &ReportFilter {
                        group_by,
                        ..Default::default()
                    },
                )
                .await
                .unwrap()
                .groups
                .into_iter()
                .map(|g| (g.key, g.label, g.totals.revenue))
                .collect::<Vec<_>>()
            }
        };
        let s = |k: &str, l: &str, r: i64| (k.to_owned(), l.to_owned(), rub(r));

        assert_eq!(
            groups(ReportGroupBy::Master).await,
            [
                s(&format!("user:{anton}"), "Антон", 3000),
                s("name:иван петров", "Иван Петров", 2000),
                s("", "Без мастера", 1000),
            ],
            "{}",
            t.label
        );
        assert_eq!(
            groups(ReportGroupBy::ServicePoint).await,
            [
                s(&point_b.to_string(), "Точка Б (в архиве)", 3000),
                s(&point_a.to_string(), "Точка А", 2000),
                s("", "Без точки", 1000),
            ]
        );
        // Тип: «ноутбук» и «Ноутбук» — один ключ, написание с одинаковой частотой — меньшее.
        assert_eq!(
            groups(ReportGroupBy::DeviceType).await,
            [s("ноутбук", "Ноутбук", 3000), s("", "Не указан", 3000),]
        );
        assert_eq!(
            groups(ReportGroupBy::Brand).await,
            [s("zeta", "Zeta", 5000), s("alpha", "Alpha", 1000)]
        );
    }
    Ok(())
}

#[tokio::test]
async fn timeline_steps_by_day_or_month() -> Result<(), CoreError> {
    for t in cores().await {
        relax_issue(&t).await;
        let brand = "Шкала-Бренд";
        for when in [at(2026, 1, 15, 10, 0), at(2026, 3, 10, 10, 0)] {
            make(
                &t,
                Spec {
                    brand,
                    price: 100,
                    issued_at: Some(when),
                    ..Default::default()
                },
            )
            .await;
        }
        let report = |from, to| {
            let core = t.core.clone();
            async move {
                core.order_report(
                    &admin(),
                    &ReportFilter {
                        from,
                        to,
                        ..brand_filter(brand)
                    },
                )
                .await
                .unwrap()
            }
        };

        let march = report(Some(day(2026, 3, 1)), Some(day(2026, 3, 31))).await;
        assert_eq!(march.step, ReportStep::Day, "{}", t.label);
        assert_eq!(march.timeline.len(), 31);
        assert_eq!(march.timeline[0].start, day(2026, 3, 1));
        assert_eq!(march.timeline[0].totals, ReportTotals::default());
        assert_eq!(march.timeline[9].start, day(2026, 3, 10));
        assert_eq!(march.timeline[9].totals.orders, 1);
        assert_eq!(march.timeline[9].totals.revenue, rub(100));

        let year = report(Some(day(2026, 1, 1)), Some(day(2026, 12, 31))).await;
        assert_eq!(year.step, ReportStep::Month);
        assert_eq!(year.timeline.len(), 12);
        assert!(
            year.timeline
                .iter()
                .enumerate()
                .all(|(i, p)| { p.start == day(2026, u32::try_from(i).unwrap() + 1, 1) })
        );
        assert_eq!(year.timeline[0].totals.orders, 1);
        assert_eq!(year.timeline[2].totals.orders, 1);

        let all = report(None, None).await;
        assert_eq!(all.step, ReportStep::Month);
        assert_eq!(
            all.timeline
                .iter()
                .map(|p| (p.start, p.totals.orders))
                .collect::<Vec<_>>(),
            [
                (day(2026, 1, 1), 1),
                (day(2026, 2, 1), 0),
                (day(2026, 3, 1), 1)
            ]
        );

        // Граница задана с одной стороны: другая берётся из данных; до 62 дней — по дням.
        let tail = report(Some(day(2026, 3, 1)), None).await;
        assert_eq!(tail.step, ReportStep::Day);
        assert_eq!(tail.timeline.len(), 10);

        let none = t
            .core
            .order_report(&admin(), &brand_filter("Нет такого"))
            .await?;
        assert!(none.timeline.is_empty());
        assert_eq!(none.totals, ReportTotals::default());
    }
    Ok(())
}

#[tokio::test]
async fn report_details_describe_the_issued_order() -> Result<(), CoreError> {
    for t in cores().await {
        relax_issue(&t).await;
        let master = make_master(&t.core, "Антон").await;
        let issued = at(2026, 3, 10, 23, 59);
        let brand = "Расшифровка";
        let (id, _) = make(
            &t,
            Spec {
                brand,
                master_user_id: Some(master),
                work_done: "Замена дисплея",
                price: 2000,
                discount: 150,
                extra_costs: 600,
                issued_at: Some(issued),
                ..Default::default()
            },
        )
        .await;
        let filter = ReportFilter {
            from: Some(issued.date()),
            to: Some(issued.date()),
            ..brand_filter(brand)
        };
        let details = t
            .core
            .order_report_details(&actor_with(&[Permission::ReportsView]), &filter)
            .await?;
        assert_eq!(details.totals.orders, 1, "{}", t.label);
        assert_eq!(details.rows.len(), 1);
        let row = &details.rows[0];
        assert_eq!(row.id, id);
        assert_eq!(row.device, "Телефон Расшифровка Модель");
        assert_eq!(row.client_name, "Клиент");
        assert_eq!(row.issued_at, Some(issued));
        assert_eq!(row.master, "Антон");
        assert_eq!(row.work_done, "Замена дисплея");
        assert_eq!(row.discount, rub(150));
        assert_eq!(row.revenue, rub(1850));
        assert_eq!(row.costs, rub(600));
        assert_eq!(row.profit, rub(1250));
    }
    Ok(())
}

#[tokio::test]
async fn report_needs_reports_view() -> Result<(), CoreError> {
    for t in cores().await {
        let res = t
            .core
            .order_report(
                &actor_with(&[Permission::OrdersEdit]),
                &ReportFilter::default(),
            )
            .await;
        assert!(
            matches!(res, Err(CoreError::Forbidden(Permission::ReportsView))),
            "{}: {res:?}",
            t.label
        );
        t.core
            .order_report(
                &actor_with(&[Permission::ReportsView]),
                &ReportFilter::default(),
            )
            .await?;
    }
    Ok(())
}

#[test]
fn group_by_defaults_to_master_when_absent() {
    let f: ReportFilter = serde_json::from_str(r#"{"brand":"x"}"#).unwrap();
    assert_eq!(f.group_by, ReportGroupBy::Master);
    assert_eq!(f.brand.as_deref(), Some("x"));
}

#[tokio::test]
async fn timeline_is_capped_at_600_points() -> Result<(), CoreError> {
    for t in cores().await {
        relax_issue(&t).await;
        let brand = "Предел-Бренд";
        for when in [
            at(1968, 1, 15, 10, 0),
            at(2026, 3, 10, 10, 0),
            at(2026, 4, 10, 10, 0),
        ] {
            make(
                &t,
                Spec {
                    brand,
                    price: 100,
                    issued_at: Some(when),
                    ..Default::default()
                },
            )
            .await;
        }
        let report = |from, to| {
            let core = t.core.clone();
            async move {
                core.order_report(
                    &admin(),
                    &ReportFilter {
                        from: Some(from),
                        to: Some(to),
                        ..brand_filter(brand)
                    },
                )
                .await
                .unwrap()
            }
        };

        // 700 месяцев, выдачи по всему периоду: последние 600, последний — апрель 2026.
        let long = report(day(1968, 1, 1), day(2026, 4, 30)).await;
        assert_eq!(long.step, ReportStep::Month, "{}", t.label);
        assert_eq!(long.timeline.len(), 600);
        assert_eq!(long.timeline[0].start, day(1976, 5, 1));
        assert_eq!(long.timeline[599].start, day(2026, 4, 1));
        assert_eq!(long.timeline[599].totals.orders, 1);
        // Итоги отчёта — по всем заказам периода, а не только по видимым точкам.
        assert_eq!(long.totals.orders, 3);

        // Годы 1–9999: сужение до месяцев с выдачами не помогает (1968–2026), берутся последние 600.
        let huge = report(day(1, 1, 1), day(9999, 12, 31)).await;
        assert_eq!(huge.totals.orders, 3, "{}", t.label);
        assert_eq!(huge.step, ReportStep::Month);
        assert_eq!(huge.timeline.len(), 600);
        assert_eq!(huge.timeline[599].start, day(2026, 4, 1));

        // Выдачи только в двух месяцах 2026: шкала сужается до них.
        let two = "Два-Месяца-Бренд";
        for when in [at(2026, 3, 10, 10, 0), at(2026, 4, 10, 10, 0)] {
            make(
                &t,
                Spec {
                    brand: two,
                    price: 100,
                    issued_at: Some(when),
                    ..Default::default()
                },
            )
            .await;
        }
        let narrow = t
            .core
            .order_report(
                &admin(),
                &ReportFilter {
                    from: Some(day(1, 1, 1)),
                    to: Some(day(9999, 12, 31)),
                    ..brand_filter(two)
                },
            )
            .await?;
        assert_eq!(narrow.step, ReportStep::Month);
        assert_eq!(
            narrow.timeline.iter().map(|p| p.start).collect::<Vec<_>>(),
            [day(2026, 3, 1), day(2026, 4, 1)]
        );
    }
    Ok(())
}

#[tokio::test]
async fn debts_are_positive_balances_of_issued_orders_grouped_by_client_id() -> Result<(), CoreError>
{
    for t in cores().await {
        relax_issue(&t).await;
        let core = &t.core;
        let who = admin();
        assert!(matches!(
            core.debt_report(&actor_with(&[])).await,
            Err(CoreError::Forbidden(Permission::ReportsView))
        ));
        let reader = actor_with(&[Permission::ReportsView]);
        assert!(core.debt_report(&reader).await?.clients.is_empty());

        let mut ids = Vec::new();
        let mut client = sample_new_order().client;
        for (i, price) in [1000, 500, 300, 100, 40, 35, 18].into_iter().enumerate() {
            let o = core
                .create_order(
                    &who,
                    NewOrder {
                        client,
                        prepayment: if i == 0 { rub(200) } else { Money::ZERO },
                        request_key: Some(uuid::Uuid::new_v4().to_string()),
                        ..sample_new_order()
                    },
                )
                .await?;
            client = if i == 5 {
                sample_new_order().client
            } else {
                ClientRef::Existing(o.client_id)
            };
            let o = core
                .update_order(
                    &who,
                    o.id,
                    o.version,
                    OrderPatch {
                        final_price: Some(Some(rub(price))),
                        discount: Some(if i == 0 { rub(100) } else { Money::ZERO }),
                        ..Default::default()
                    },
                )
                .await?;
            ids.push(o.id);
            if i == 3 {
                continue;
            }
            let o = settlements::issue_on_credit(core, &who, o.id, o.version).await?;
            if i == 4 {
                core.delete_order(&who, o.id, o.version).await?;
            }
            if i == 5 {
                let open = status_id_by_kind(core, StatusKind::Open).await;
                core.change_status(&who, o.id, o.version, open).await?;
            }
        }
        let decision = core
            .get_order(&who, ids[0])
            .await?
            .settlement
            .unwrap()
            .decision_id;
        let over = core
            .get_order(&who, ids[2])
            .await?
            .settlement
            .unwrap()
            .decision_id;
        let payment = |amount, key: &str, paid, decision| mw_core::NewOrderPayment {
            payment_point_id: None,
            expected_version: None,
            expected_paid: Some(rub(paid)),
            expected_decision: Some(decision),
            payment_method: None,
            payment_time: None,
            day: core.now().date(),
            amount: rub(amount),
            request_key: key.to_owned(),
            received_by: String::new(),
        };
        core.add_order_payment(&who, ids[0], payment(250, "part", 200, decision))
            .await?;
        core.add_order_payment(&who, ids[2], payment(350, "over", 0, over))
            .await?;
        let report = core.debt_report(&reader).await?;
        assert_eq!(report.total, rub(968), "{}", t.label);
        assert_eq!(report.clients.len(), 2);
        let first = &report.clients[0];
        let second = &report.clients[1];
        assert_eq!(first.client_name, second.client_name);
        assert_ne!(first.client_id, second.client_id);
        assert_eq!(first.total, rub(950));
        assert_eq!(
            first
                .orders
                .iter()
                .map(|o| (o.id, o.remaining))
                .collect::<Vec<_>>(),
            [(ids[0], rub(450)), (ids[1], rub(500))]
        );
        assert_eq!(second.total, rub(18));
        assert_eq!(first.orders[0].issued_at, Some(core.now()));
        core.add_order_payment(&who, ids[0], payment(450, "rest", 450, decision))
            .await?;
        let report = core.debt_report(&reader).await?;
        assert_eq!(report.total, rub(518));
        assert_eq!(report.clients[0].orders.len(), 1);
    }
    Ok(())
}

#[tokio::test]
async fn price_rules_follow_price_but_snapshot_the_client_at_intake() -> Result<(), CoreError> {
    use serde_json::json;
    for t in cores().await {
        relax_issue(&t).await;
        let core = &t.core;
        let a = admin();
        let seed = core.create_order(&a, sample_new_order()).await?;
        let patch = |v| serde_json::from_value(v).unwrap();
        let rule = json!({"percent_bps": 1250});
        let c = core
            .update_client(
                &a,
                seed.client_id,
                1,
                serde_json::from_value(json!({"discount_rule": rule})).unwrap(),
            )
            .await?;
        assert!(
            audit_json(core, "client.updated")
                .await
                .contains("персональная скидка")
        );
        let stale = core
            .update_client(
                &a,
                c.id,
                1,
                serde_json::from_value(json!({"discount_rule": rule})).unwrap(),
            )
            .await?;
        assert_eq!(stale.version, c.version);
        assert_eq!(count_audit(core, "client.updated").await, 1);
        let new = || NewOrder {
            client: ClientRef::Existing(c.id),
            prepayment: rub(100),
            request_key: Some(uuid::Uuid::new_v4().to_string()),
            ..sample_new_order()
        };
        let o = core.create_order(&a, new()).await?;
        assert_eq!(
            o.discount_rule,
            mw_domain::money::PriceAdjustment::PercentBps(1250)
        );
        assert_eq!(o.discount, Money::ZERO);
        core.update_client(
            &a,
            c.id,
            c.version,
            serde_json::from_value(json!({"discount_rule":{"amount":5000}})).unwrap(),
        )
        .await?;
        assert_eq!(core.create_order(&a, new()).await?.discount, rub(50));
        let changed = core
            .update_order(
                &a,
                o.id,
                o.version,
                patch(json!({"final_price":100004,"urgency_rule":{"percent_bps":2000}})),
            )
            .await?;
        assert_eq!(changed.discount.kopecks(), 12501);
        assert_eq!(changed.urgency_fee.kopecks(), 20001);
        let same = core
            .update_order(&a, o.id, 1, patch(json!({"discount_rule":rule})))
            .await?;
        assert_eq!(same.version, changed.version);
        for invalid in [
            json!({"discount_rule":{"percent_bps":10001}}),
            json!({"urgency_rule":{"amount":-1}}),
            json!({"discount":1,"discount_rule":rule}),
        ] {
            assert!(matches!(
                core.update_order(&a, o.id, same.version, patch(invalid))
                    .await,
                Err(CoreError::Validation(_))
            ));
        }
        let revised = core
            .update_order(&a, o.id, same.version, patch(json!({"final_price":200000})))
            .await?;
        assert_eq!(revised.discount, rub(250));
        settlements::issue_on_credit(core, &a, o.id, revised.version).await?;
        assert_eq!(core.debt_report(&a).await?.total, rub(2050));
        let totals = core
            .order_report(&a, &ReportFilter::default())
            .await?
            .totals;
        assert_eq!((totals.revenue, totals.profit), (rub(2150), rub(2150)));
        let other = core.create_order(&a, new()).await?;
        let reset = core
            .update_order(
                &a,
                other.id,
                other.version,
                patch(json!({"discount":0,"urgency_rule":{"amount":6000},"final_price":50000})),
            )
            .await?;
        assert_eq!(reset.discount, Money::ZERO);
        assert_eq!(reset.urgency_fee, rub(60));
        assert_eq!(core.create_order(&a, new()).await?.discount, rub(50));
    }
    Ok(())
}

#[tokio::test]
async fn buyout_is_not_customer_revenue() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        for (price, agreed) in [(0, 4000), (800, 8000)] {
            settlements::buyout(c, rub(price)).await?;
            let report = c.order_report(&admin(), &Default::default()).await?;
            let totals = &report.totals;
            assert_eq!(totals.buyout, rub(agreed));
            assert_eq!(totals.revenue, rub(price));
            assert_eq!(totals.profit, rub(price));
            assert_eq!(totals.master_pay, rub(price / 2));
            assert_eq!(
                c.receipts_report(&admin(), None, None, None)
                    .await?
                    .totals
                    .total,
                rub(price)
            );
            assert_eq!(c.debt_report(&admin()).await?.total, Money::ZERO);
            assert_eq!(
                c.handoff_report(&admin(), &Default::default())
                    .await?
                    .issued,
                0
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn waiver_reduces_revenue_and_master_pay() -> Result<(), CoreError> {
    for t in cores().await {
        settlements::waive_balance(&t.core).await?;
        let report = t.core.order_report(&admin(), &Default::default()).await?;
        assert_eq!(report.totals.waiver, rub(2000));
        assert_eq!(report.totals.discounts, rub(100));
        assert_eq!(report.totals.revenue, rub(1500));
        assert_eq!(report.totals.profit, rub(1500));
        assert_eq!(report.totals.master_pay, rub(750));
        assert_eq!(report.groups[0].totals, report.totals);
        assert_eq!(report.timeline[0].totals, report.totals);
    }
    Ok(())
}

#[tokio::test]
async fn buyout_keeps_existing_costs_and_parts_without_charging_the_master() -> Result<(), CoreError>
{
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let master = make_master(c, "Специалист").await;
        let item = c
            .create_stock_item(
                &a,
                NewStockItem {
                    name: "Шлейф".into(),
                    quantity: 5,
                    price: rub(50),
                    ..Default::default()
                },
            )
            .await?;
        let (id, _) = make(
            &t,
            Spec {
                brand: "Тестовый бренд",
                master_user_id: Some(master),
                price: 3000,
                discount: 100,
                extra_costs: 200,
                keep_open: true,
                ..Default::default()
            },
        )
        .await;
        let parts = c
            .add_order_part(
                &a,
                id,
                NewOrderPart {
                    stock_item_id: item.id,
                    service_point_id: None,
                    quantity: 2,
                    request_key: "buyout-parts".into(),
                },
            )
            .await?;
        let version = c.get_order(&a, id).await?.version;
        let request = settlements::buyout_request(Money::ZERO, Some(master));
        for _ in 0..2 {
            let order = c.issue_order_with(&a, id, version, request.clone()).await?;
            assert_eq!(order.master_user_id, Some(master));
            let report = c.order_report(&a, &Default::default()).await?;
            assert_eq!(report.totals.revenue, Money::ZERO);
            assert_eq!(report.totals.costs, rub(300));
            assert_eq!(report.totals.profit, rub(-300));
            assert_eq!(report.totals.master_pay, Money::ZERO);
            assert!(report.master_percents.is_empty());
            assert_eq!(report.totals.buyout, rub(4000));
            assert_eq!(c.list_order_parts(&a, id).await?, parts);
            assert_eq!(c.get_stock_item(&a, item.id).await?.quantity, 3);
        }
    }
    Ok(())
}

#[tokio::test]
async fn fixed_fee_without_price_still_counts_as_revenue_but_not_debt() -> Result<(), CoreError> {
    for t in cores().await {
        relax_issue(&t).await;
        let c = &t.core;
        let a = admin();
        let o = c
            .create_order(&a, crate::common::sample_new_order())
            .await?;
        let priced = c
            .update_order(
                &a,
                o.id,
                o.version,
                mw_core::OrderPatch {
                    urgency_rule: Some(mw_domain::money::PriceAdjustment::Amount(
                        Money::from_rubles(300),
                    )),
                    ..Default::default()
                },
            )
            .await?;
        c.issue_order(&a, o.id, priced.version).await?;
        let report = c.order_report(&a, &Default::default()).await?;
        assert_eq!(report.totals.revenue, Money::from_rubles(300));
        assert_eq!(c.debt_report(&a).await?.total, Money::ZERO);
    }
    Ok(())
}

fn debt_payment(id: i64, amount: Money) -> mw_db::entity::order_payment::ActiveModel {
    let now = at(2026, 11, 11, 10, 0);
    mw_db::entity::order_payment::ActiveModel {
        order_id: Set(id),
        day: Set(now.date()),
        amount: Set(amount.kopecks()),
        received_by: Set(String::new()),
        stage: Set("after_issue".into()),
        added_by_name: Set(String::new()),
        added_at: Set(now),
        legacy: Set(false),
        ..Default::default()
    }
}

#[tokio::test]
async fn debt_report_sums_several_payments() -> Result<(), CoreError> {
    for t in cores().await {
        relax_issue(&t).await;
        let (debt, _) = make(
            &t,
            Spec {
                brand: "Марка",
                price: 600,
                ..Default::default()
            },
        )
        .await;
        let ids = copy_orders(&t, debt, 3).await;
        for (id, amounts) in [
            (debt, &[100, 200, 50][..]),
            (ids[0], &[400, 200]),
            (ids[1], &[700]),
        ] {
            for &amount in amounts {
                debt_payment(id, rub(amount)).insert(t.core.db()).await?;
            }
        }
        order::ActiveModel {
            id: Set(ids[2]),
            settlement_kind: Set("review".into()),
            ..Default::default()
        }
        .update(t.core.db())
        .await?;
        let report = t.core.debt_report(&admin()).await?;
        assert_eq!(report.total, rub(250), "{}", t.label);
        assert_eq!(report.clients.len(), 1);
        let client = &report.clients[0];
        assert_eq!(client.client_name, "Клиент");
        assert_eq!(client.orders.len(), 1);
        assert_eq!(
            (client.orders[0].id, client.orders[0].remaining),
            (debt, rub(250))
        );
        assert_eq!(report.review.len(), 1);
        assert_eq!(report.review[0].id, ids[2]);
        assert_eq!(report.review[0].client_name, "Клиент");
    }
    Ok(())
}

#[tokio::test]
async fn debt_report_reads_one_balance_per_order() -> Result<(), CoreError> {
    use sea_orm::EntityTrait;
    let mut measured = Vec::new();
    for t in cores().await {
        relax_issue(&t).await;
        let (id, _) = make(
            &t,
            Spec {
                brand: "Марка",
                price: 600,
                ..Default::default()
            },
        )
        .await;
        let ids = copy_orders(&t, id, 1009).await;
        for chunk in ids[..1000].chunks(100) {
            mw_db::entity::order_payment::Entity::insert_many(
                chunk
                    .iter()
                    .flat_map(|&id| [100, 200, 300].map(|r| debt_payment(id, rub(r)))),
            )
            .exec(t.core.db())
            .await?;
        }
        let (reader, log) = logged_core(&t).await;
        log.take();
        let report = reader.debt_report(&admin()).await?;
        assert_eq!(report.total, rub(6000), "{}", t.label);
        assert_eq!(report.clients[0].orders.len(), 10);
        let n = log.rows(t.core.db()).await;
        eprintln!("{}: {n} строк для 1010 заказов", t.label);
        measured.push(n);
    }
    assert!(measured.iter().all(|&n| n <= 1515), "{measured:?}");
    Ok(())
}

#[tokio::test]
async fn order_report_does_not_read_client_texts() -> Result<(), CoreError> {
    let mut measured = Vec::new();
    for t in cores().await {
        relax_issue(&t).await;
        make(
            &t,
            Spec {
                brand: "Марка",
                price: 600,
                ..Default::default()
            },
        )
        .await;
        let (reader, log) = logged_core(&t).await;
        log.take();
        let report = reader
            .order_report(&admin(), &ReportFilter::default())
            .await?;
        assert_eq!(report.totals.orders, 1);
        let sql = log
            .take()
            .into_iter()
            .find(|q| q.sql.contains("FROM \"orders\""))
            .unwrap()
            .sql;
        let extra = ["malfunction", "full_name", "phone"]
            .into_iter()
            .filter(|name| sql.contains(name))
            .collect::<Vec<_>>();
        eprintln!("{}: лишние поля {extra:?}", t.label);
        measured.push(extra);
    }
    assert!(measured.iter().all(Vec::is_empty), "{measured:?}");
    Ok(())
}
