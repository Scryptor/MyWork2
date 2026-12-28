use crate::common::{self, *};
use chrono::NaiveDateTime;
use mw_core::{
    CoreError, IssuedFilter, NewOrderPayment, OrderFilter, OrderSort, OrderSortField, Page,
};
use mw_domain::money::Money;
use mw_domain::permission::Permission;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

fn order_query(query: &str) -> OrderFilter {
    OrderFilter {
        query: query.into(),
        ..Default::default()
    }
}

#[tokio::test]
async fn international_phone_list_uses_full_code_and_main_country() -> Result<(), CoreError> {
    for t in cores().await {
        let ru = make_client(&t, "Россия", &["82025550143"]).await;
        make_order_for(&t, ru.id).await;
        let us = t
            .core
            .create_client(
                &admin(),
                mw_core::NewClient {
                    full_name: "Иван".into(),
                    phones: vec![
                        country_phone("12025550143", "US"),
                        country_phone("375290000000", "BY"),
                    ],
                    ..Default::default()
                },
            )
            .await?;
        let expected = make_order_for(&t, us.id).await;
        for q in ["+1 (202) 555-0143", "+375 29 000"] {
            let page = t
                .core
                .list_orders(&admin(), &order_query(q), OrderSort::default(), 10, 0)
                .await?;
            assert_eq!(page.total, 1, "{q}");
            assert_eq!(page.items[0].id, expected.id);
            assert_eq!(page.items[0].client_phone, "12025550143");
            assert_eq!(
                serde_json::to_value(&page.items[0]).unwrap()["client_phone_country"],
                "US"
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn partner_order_exact_matches_precede_partial_matches_before_paging() -> Result<(), CoreError>
{
    for t in cores().await {
        t.core.set_next_order_number(&admin(), 1220).await?;
        let own = t.core.create_order(&admin(), sample_new_order()).await?;
        assert_eq!(own.id, 1220);
        let service = |name: &str| {
            mw_core::ClientRef::New(mw_core::NewClient {
                full_name: name.into(),
                ..Default::default()
            })
        };
        let orbit = create_order_with(&t, |n| {
            n.client = service("СЦ Орбита");
            n.partner_order_number = Some("1220".into());
        })
        .await;
        let beacon = create_order_with(&t, |n| {
            n.client = service("СЦ Маяк");
            n.partner_order_number = Some("1220".into());
        })
        .await;
        let mut partial = Vec::new();
        for i in 0..6 {
            partial.push(
                create_order_with(&t, |n| n.serial = format!("SERIAL-1220-{i}"))
                    .await
                    .id,
            );
        }
        let query = order_query("1220");
        let page = t
            .core
            .list_orders(&admin(), &query, OrderSort::default(), 5, 0)
            .await?;
        assert_eq!(page.total, 9);
        let dynamic = t
            .core
            .list_orders(
                &admin(),
                &query,
                OrderSort {
                    field: OrderSortField::Profit,
                    descending: true,
                },
                3,
                0,
            )
            .await?;
        assert_eq!(ids(dynamic.items), [own.id, beacon.id, orbit.id]);
        assert_eq!(page.items[1].partner_order_number.as_deref(), Some("1220"));
        assert_eq!(
            ids(page.items),
            [own.id, beacon.id, orbit.id, partial[5], partial[4]]
        );
        let more = t
            .core
            .list_orders(&admin(), &query, OrderSort::default(), 5, 5)
            .await?;
        assert_eq!(
            ids(more.items),
            [partial[3], partial[2], partial[1], partial[0]]
        );
        let asc = OrderSort {
            field: OrderSortField::Id,
            descending: false,
        };
        let page = t
            .core
            .list_orders(&admin(), &order_query("№ 1220"), asc, 5, 0)
            .await?;
        assert_eq!(
            ids(page.items),
            [own.id, orbit.id, beacon.id, partial[0], partial[1]]
        );
        assert_eq!(list_ids(&t, order_query("Орбита 1220")).await, [orbit.id]);
        assert_eq!(
            list_ids(
                &t,
                OrderFilter {
                    client_id: Some(beacon.client_id),
                    ..query
                }
            )
            .await,
            [beacon.id]
        );
        t.core
            .update_order(
                &admin(),
                own.id,
                own.version,
                mw_core::OrderPatch {
                    partner_order_number: Some(Some("1220".into())),
                    ..Default::default()
                },
            )
            .await?;
        let rows = list_ids(&t, order_query("1220")).await;
        assert_eq!(rows.len(), 9);
        assert_eq!(&rows[..3], &[own.id, beacon.id, orbit.id]);
    }
    Ok(())
}

#[tokio::test]
async fn partner_order_compound_query_keeps_exact_number_in_first_five() -> Result<(), CoreError> {
    for t in cores().await {
        let exact = create_order_with(&t, |n| {
            n.client = mw_core::ClientRef::New(mw_core::NewClient {
                full_name: "СЦ Орбита".into(),
                ..Default::default()
            });
            n.partner_order_number = Some("1220".into());
        })
        .await;
        let same_number = create_order_with(&t, |n| {
            n.client = mw_core::ClientRef::Existing(exact.client_id);
            n.partner_order_number = Some(exact.id.to_string());
        })
        .await;
        let with_client = list_ids(&t, order_query(&format!("Орбита {}", exact.id))).await;
        assert_eq!(with_client, [exact.id, same_number.id]);
        for i in 0..6 {
            create_order_with(&t, |n| {
                n.client = mw_core::ClientRef::Existing(exact.client_id);
                n.serial = format!("IMEI-1220-{i}");
            })
            .await;
        }
        for query in ["Орбита 1220", "Орбита № 1220", "1220 Орбита"] {
            let page = t
                .core
                .list_orders(&admin(), &order_query(query), OrderSort::default(), 5, 0)
                .await?;
            assert_eq!(page.total, 7, "{query}");
            assert_eq!(page.items[0].id, exact.id, "{query}");
        }
        let whole =
            create_order_with(&t, |n| n.partner_order_number = Some("Орбита-1220".into())).await;
        let asc = OrderSort {
            field: OrderSortField::Id,
            descending: false,
        };
        let page = t
            .core
            .list_orders(&admin(), &order_query("Орбита 1220"), asc, 2, 0)
            .await?;
        assert_eq!(ids(page.items), [whole.id, exact.id]);
    }
    Ok(())
}

#[tokio::test]
async fn partner_order_number_preserves_format_and_updates_search() -> Result<(), CoreError> {
    for t in cores().await {
        let o =
            create_order_with(&t, |n| n.partner_order_number = Some(" СЦ-007/26 ".into())).await;
        for text in ["сц00726", "сЦ-007/26", "СЦ 00726", "007/26", "№СЦ-007/26"] {
            assert_eq!(list_ids(&t, order_query(text)).await, [o.id], "{text}");
        }
        assert!(list_ids(&t, order_query("сц726")).await.is_empty());
        let edited = t
            .core
            .update_order(
                &admin(),
                o.id,
                o.version,
                mw_core::OrderPatch {
                    partner_order_number: Some(Some("ТО-11%_24".into())),
                    ..Default::default()
                },
            )
            .await?;
        assert!(list_ids(&t, order_query("сц00726")).await.is_empty());
        assert_eq!(list_ids(&t, order_query("то11%_24")).await, [o.id]);
        assert!(list_ids(&t, order_query("то11_24")).await.is_empty());
        t.core
            .update_order(
                &admin(),
                o.id,
                edited.version,
                mw_core::OrderPatch {
                    partner_order_number: Some(None),
                    ..Default::default()
                },
            )
            .await?;
        assert!(list_ids(&t, order_query("то11%_24")).await.is_empty());
    }
    Ok(())
}

#[tokio::test]
async fn partner_order_ranks_full_number_before_phone_suffix() -> Result<(), CoreError> {
    for t in cores().await {
        let exact = create_order_with(&t, |n| {
            n.partner_order_number = Some("0001234567890".into())
        })
        .await;
        let other = create_order_with(&t, |n| {
            n.partner_order_number = Some("9901234567890".into())
        })
        .await;
        let serial = create_order_with(&t, |n| n.serial = "01234567890".into()).await;
        assert_eq!(
            list_ids(&t, order_query("0001234567890")).await,
            [exact.id, serial.id, other.id]
        );
        assert_eq!(
            list_ids(&t, order_query("Пётр 0001234567890")).await,
            [exact.id, serial.id, other.id]
        );
        assert_eq!(
            list_ids(&t, order_query("9901234567890")).await,
            [other.id, serial.id, exact.id]
        );
    }
    Ok(())
}

#[tokio::test]
async fn search_filters_sorting_paging_barcode_and_numbering() -> Result<(), CoreError> {
    for t in cores().await {
        let Seed {
            a,
            b,
            c,
            d,
            a_barcode,
        } = seed_orders(&t).await;
        let q = |s: &str| OrderFilter {
            query: s.into(),
            ..Default::default()
        };
        assert_eq!(list_ids(&t, q("петр a52")).await, vec![a]);
        assert_eq!(list_ids(&t, q("ИВАНОВ")).await, vec![a]);
        assert_eq!(list_ids(&t, q("8 921 123-45-67")).await, vec![a]);
        assert_eq!(list_ids(&t, q("a52 ким")).await, Vec::<i64>::new()); // слова соединяются через И
        assert_eq!(list_ids(&t, q("%")).await, Vec::<i64>::new());
        assert!(list_ids(&t, q(&a.to_string())).await.contains(&a)); // номер ищется как подстрока, совпасть могут и другие
        assert_eq!(list_ids(&t, q("")).await, vec![c, b, a]); // по дате приёма, новые сверху; D скрыт
        let f = |issued| OrderFilter {
            issued,
            ..Default::default()
        };
        assert_eq!(list_ids(&t, f(IssuedFilter::InService)).await, vec![b, a]);
        assert_eq!(list_ids(&t, f(IssuedFilter::Issued)).await, vec![c]);
        assert_eq!(
            list_ids(
                &t,
                OrderFilter {
                    need_call: Some(true),
                    ..Default::default()
                }
            )
            .await,
            vec![b]
        );
        assert_eq!(
            list_ids(
                &t,
                OrderFilter {
                    overdue_diagnostics: true,
                    ..Default::default()
                }
            )
            .await,
            vec![a]
        );
        let by_name = t
            .core
            .list_orders(
                &admin(),
                &OrderFilter::default(),
                OrderSort {
                    field: OrderSortField::ClientName,
                    descending: false,
                },
                50,
                0,
            )
            .await?;
        assert_eq!(ids(by_name.items), vec![b, c, a]); // анна, олег, петр
        let page = t
            .core
            .list_orders(
                &admin(),
                &OrderFilter::default(),
                OrderSort::default(),
                1,
                1,
            )
            .await?;
        assert_eq!((ids(page.items), page.total), (vec![b], 3));
        assert!(matches!(
            t.core
                .list_orders(
                    &actor_with(&[]),
                    &OrderFilter {
                        include_deleted: true,
                        ..Default::default()
                    },
                    OrderSort::default(),
                    50,
                    0
                )
                .await,
            Err(CoreError::Forbidden(Permission::OrdersDelete))
        ));
        // штрихкод: сканер EAN-13 с ведущим нулём и старые дубли
        assert_eq!(
            ids(t
                .core
                .find_orders_by_barcode(&admin(), &format!("0{}\r\n", a_barcode))
                .await?),
            vec![a]
        );
        set_barcode_directly(&t, b, "123456789012").await;
        set_barcode_directly(&t, c, "123456789012").await;
        assert_eq!(
            t.core
                .find_orders_by_barcode(&admin(), "123456789012")
                .await?
                .len(),
            2
        );
        // следующий номер заказа
        assert_validation(
            t.core.set_next_order_number(&admin(), d).await,
            &[("next", "out_of_range")],
        );
        // верхняя граница: штрихкод покрывает номера до 9_999_999_999
        assert_validation(
            t.core.set_next_order_number(&admin(), 10_000_000_000).await,
            &[("next", "out_of_range")],
        );
        assert_eq!(count_audit(&t.core, "orders.next_number_set").await, 0);
        t.core.set_next_order_number(&admin(), d + 100).await?;
        assert_eq!(
            t.core.create_order(&admin(), sample_new_order()).await?.id,
            d + 100
        );
    }
    Ok(())
}

#[tokio::test]
async fn every_sort_field_is_deterministic_and_deleted_are_opt_in() -> Result<(), CoreError> {
    for t in cores().await {
        let Seed { a, b, c, d, .. } = seed_orders(&t).await;
        let sorted = |field, descending| {
            let t = &t;
            async move {
                let p: Page<_> = t
                    .core
                    .list_orders(
                        &admin(),
                        &OrderFilter::default(),
                        OrderSort { field, descending },
                        50,
                        0,
                    )
                    .await
                    .unwrap();
                ids(p.items)
            }
        };
        use OrderSortField::*;
        assert_eq!(sorted(Id, false).await, vec![a, b, c]);
        assert_eq!(sorted(Id, true).await, vec![c, b, a]);
        assert_eq!(sorted(ReceivedAt, false).await, vec![a, b, c]);
        // выдан только C; пустые даты в конце при любом направлении
        assert_eq!(sorted(IssuedAt, false).await, vec![c, b, a]);
        assert_eq!(sorted(IssuedAt, true).await, vec![c, b, a]);
        assert_eq!(sorted(Brand, false).await, vec![b, a, c]); // Apple, Samsung, Xiaomi
        assert_eq!(sorted(Model, false).await, vec![a, b, c]); // A52, MacBook, Note 10
        assert_eq!(sorted(DeviceType, false).await, vec![b, c, a]); // Ноутбук, Телефон(c), Телефон(a): id DESC
        assert_eq!(sorted(Master, false).await, vec![b, a, c]); // "", "", "Мастер"
        assert_eq!(sorted(Status, false).await, vec![a, b, c]); // Диагностика, Готов, Выдан
        assert_eq!(sorted(FinalPrice, false).await, vec![c, b, a]); // цена только у C; пустые в конце
        assert_eq!(sorted(FinalPrice, true).await, vec![c, b, a]);
        let with_deleted = OrderFilter {
            include_deleted: true,
            ..Default::default()
        };
        let all = t
            .core
            .list_orders(&admin(), &with_deleted, OrderSort::default(), 50, 0)
            .await?;
        assert_eq!(ids(all.items), vec![d, c, b, a]);
        assert_eq!(all.total, 4);
        assert!(matches!(
            t.core
                .list_orders(
                    &admin(),
                    &OrderFilter::default(),
                    OrderSort::default(),
                    0,
                    0
                )
                .await,
            Err(CoreError::Validation(_))
        ));
        assert!(matches!(
            t.core.set_next_order_number(&actor_with(&[]), 10_000).await,
            Err(CoreError::Forbidden(Permission::SettingsManage))
        ));
        assert_eq!(count_audit(&t.core, "orders.next_number_set").await, 0);
    }
    Ok(())
}

#[tokio::test]
async fn nameless_client_keeps_raw_empty_name() -> Result<(), CoreError> {
    for t in cores().await {
        let o = t
            .core
            .create_order(
                &admin(),
                mw_core::NewOrder {
                    client: mw_core::ClientRef::New(mw_core::NewClient {
                        phones: common::phones(&["+7 900 111-22-33"]),
                        ..Default::default()
                    }),
                    ..sample_new_order()
                },
            )
            .await?;
        let items = t
            .core
            .list_orders(
                &admin(),
                &OrderFilter::default(),
                OrderSort::default(),
                50,
                0,
            )
            .await?
            .items;
        let item = items.iter().find(|i| i.id == o.id).unwrap();
        assert_eq!(item.client_name, "");
        assert!(!item.client_phone.is_empty());
    }
    Ok(())
}

#[tokio::test]
async fn huge_offset_is_validation_error_not_panic() {
    for t in cores().await {
        for offset in [u64::MAX, i64::MAX as u64 + 1] {
            assert_validation(
                t.core
                    .list_orders(
                        &admin(),
                        &OrderFilter::default(),
                        OrderSort::default(),
                        50,
                        offset,
                    )
                    .await,
                &[("offset", "out_of_range")],
            );
        }
    }
}

#[tokio::test]
async fn filters_and_sorting_ignore_case() -> Result<(), CoreError> {
    for t in cores().await {
        // Два пользователя с одним именем в разном регистре и третий.
        let (anton_lower, anton, yozhikov) = (
            make_master(&t.core, "антон").await,
            make_master(&t.core, "Антон").await,
            make_master(&t.core, "Ёжиков").await,
        );
        let a = create_order_with(&t, |n| {
            n.brand = "samsung".into();
            n.master_user_id = Some(anton_lower);
        })
        .await
        .id;
        let b = create_order_with(&t, |n| {
            n.brand = "Samsung".into();
            n.master_user_id = Some(anton);
        })
        .await
        .id;
        let c = create_order_with(&t, |n| {
            n.brand = "Apple".into();
            n.master_user_id = Some(yozhikov);
            n.device_type = "ТЕЛЕФОН".into();
        })
        .await
        .id;
        let f = |brand: &str| OrderFilter {
            brand: Some(brand.into()),
            ..Default::default()
        };
        assert_eq!(
            sorted(list_ids(&t, f("SAMSUNG")).await),
            sorted(vec![a, b]),
            "{}",
            t.label
        );
        let by_master = OrderFilter {
            master: Some("АНТОН".into()),
            ..Default::default()
        };
        assert_eq!(sorted(list_ids(&t, by_master).await), sorted(vec![a, b]));
        let by_type = OrderFilter {
            device_type: Some("телефон".into()),
            ..Default::default()
        };
        assert_eq!(sorted(list_ids(&t, by_type).await), sorted(vec![a, b, c]));
        let asc = list_sorted(&t, OrderSortField::Brand, false).await;
        assert_eq!(asc, vec![c, b, a], "{}", t.label); // apple < samsung; внутри ключа id убыв.
    }
    Ok(())
}

#[tokio::test]
async fn stale_ready_uses_the_last_status_change_or_receipt() -> Result<(), CoreError> {
    for t in cores().await {
        let ready = status_id_by_name(&t.core, "Готов").await;
        let day = chrono::Duration::days(1);
        let start = t.core.now_utc();
        // A: принят 60 дней назад, «Готов» сегодня.
        t.clock.set(start - day * 60);
        let a = create_order_with(&t, |_| {}).await.id;
        let b = create_order_with(&t, |_| {}).await.id;
        let c = create_order_with(&t, |_| {}).await.id;
        t.clock.set(start - day * 31);
        t.core.change_status(&admin(), b, 1, ready).await?;
        t.clock.set(start);
        t.core.change_status(&admin(), a, 1, ready).await?;
        // C: «Готов» без истории, принят 40 дней назад.
        t.core.change_status(&admin(), c, 1, ready).await?;
        set_order_keys_directly(&t, c, None, "").await;
        mw_db::entity::order::Entity::update_many()
            .col_expr(
                mw_db::entity::order::Column::ReceivedAt,
                sea_orm::sea_query::Expr::value((start - day * 40).naive_utc()),
            )
            .filter(mw_db::entity::order::Column::Id.eq(c))
            .exec(t.core.db())
            .await
            .unwrap();
        let stale = OrderFilter {
            stale_ready: true,
            ..Default::default()
        };
        assert_eq!(
            sorted(list_ids(&t, stale).await),
            sorted(vec![b, c]),
            "{}",
            t.label
        );
    }
    Ok(())
}

#[tokio::test]
async fn received_and_issued_periods_are_inclusive() -> Result<(), CoreError> {
    for t in cores().await {
        let Seed { a, b, c, .. } = seed_orders(&t).await;
        let received = |from: Option<NaiveDateTime>, to: Option<NaiveDateTime>| OrderFilter {
            received_from: from,
            received_to: to,
            ..Default::default()
        };
        let d = |day: u32, h: u32| {
            chrono::NaiveDate::from_ymd_opt(2026, 11, day)
                .unwrap()
                .and_hms_opt(h, 0, 0)
                .unwrap()
        };
        // A принят 06.11 09:00; границы включительно.
        assert_eq!(
            list_ids(&t, received(Some(d(6, 9)), Some(d(6, 9)))).await,
            vec![a],
            "{}",
            t.label
        );
        assert_eq!(
            sorted(list_ids(&t, received(Some(d(10, 9)), None)).await),
            sorted(vec![b, c])
        );
        assert_eq!(
            list_ids(&t, received(None, Some(d(6, 8)))).await,
            Vec::<i64>::new()
        );
        // C выдан 11.11 08:00.
        let issued = |from: Option<NaiveDateTime>, to: Option<NaiveDateTime>| OrderFilter {
            issued_from: from,
            issued_to: to,
            ..Default::default()
        };
        assert_eq!(
            list_ids(&t, issued(Some(d(11, 8)), Some(d(11, 8)))).await,
            vec![c]
        );
        assert_eq!(
            list_ids(&t, issued(Some(d(11, 9)), None)).await,
            Vec::<i64>::new()
        );
    }
    Ok(())
}

#[tokio::test]
async fn list_items_carry_the_discount() -> Result<(), CoreError> {
    use mw_core::OrderPatch;
    use mw_domain::money::Money;
    for t in cores().await {
        let o = t.core.create_order(&admin(), sample_new_order()).await?;
        t.core
            .update_order(
                &admin(),
                o.id,
                o.version,
                OrderPatch {
                    discount: Some(Money::from_rubles(200)),
                    ..Default::default()
                },
            )
            .await?;
        let filter = OrderFilter {
            client_id: Some(o.client_id),
            ..Default::default()
        };
        let items = t
            .core
            .list_orders(&admin(), &filter, OrderSort::default(), 50, 0)
            .await?
            .items;
        let item = items.iter().find(|i| i.id == o.id).unwrap();
        assert_eq!(item.discount, Money::from_kopecks(20_000), "{}", t.label);
    }
    Ok(())
}

#[tokio::test]
async fn list_rows_carry_the_paid_sum() -> Result<(), CoreError> {
    for t in cores().await {
        let a = create_order_with(&t, |n| n.prepayment = Money::from_rubles(500)).await;
        let b = create_order_with(&t, |_| {}).await;
        t.core
            .add_order_payment(
                &admin(),
                a.id,
                NewOrderPayment {
                    payment_point_id: None,
                    expected_version: None,
                    expected_paid: None,
                    expected_decision: None,
                    payment_method: None,
                    payment_time: None,
                    day: t.core.now().date(),
                    amount: Money::from_rubles(700),
                    received_by: String::new(),
                    request_key: "paid-sum".into(),
                },
            )
            .await?;
        let listed = t
            .core
            .list_orders(
                &admin(),
                &OrderFilter::default(),
                OrderSort::default(),
                50,
                0,
            )
            .await?;
        let of = |id: i64| listed.items.iter().find(|i| i.id == id).unwrap();
        assert_eq!(of(a.id).paid, Money::from_rubles(1200), "{}", t.label);
        assert_eq!(of(a.id).prepayment, Money::from_rubles(1200), "{}", t.label);
        assert_eq!(of(b.id).paid, Money::ZERO, "{}", t.label);
        let found = t.core.find_orders_by_barcode(&admin(), &a.barcode).await?;
        assert_eq!(found.len(), 1, "{}", t.label);
        assert_eq!(found[0].paid, Money::from_rubles(1200), "{}", t.label);
    }
    Ok(())
}

#[tokio::test]
async fn extended_columns_keep_zero_expenses_and_parts_separate() -> Result<(), CoreError> {
    use mw_core::{NewOrderPart, NewStockItem, OrderPatch};
    for t in cores().await {
        let o = create_order_with(&t, |n| {
            n.color = "Синий".into();
            n.device_condition = "Царапина".into();
            n.completeness = "Чехол".into();
            n.internal_comment = "Срочная доставка".into();
        })
        .await;
        let item = t
            .core
            .create_stock_item(
                &admin(),
                NewStockItem {
                    name: "Модуль".into(),
                    quantity: 2,
                    price: Money::from_rubles(600),
                    ..Default::default()
                },
            )
            .await?;
        let parts = t
            .core
            .add_order_part(
                &admin(),
                o.id,
                NewOrderPart {
                    stock_item_id: item.id,
                    service_point_id: None,
                    quantity: 2,
                    request_key: "list-parts".into(),
                },
            )
            .await?;
        let other = t.core.create_order(&admin(), sample_new_order()).await?;
        t.core
            .update_order(
                &admin(),
                other.id,
                other.version,
                OrderPatch {
                    extra_costs: Some(Money::from_rubles(300)),
                    work_done: Some("Заменён разъём".into()),
                    ..Default::default()
                },
            )
            .await?;
        let filter = OrderFilter {
            zero_expenses: true,
            without_work: true,
            without_master: true,
            ..Default::default()
        };
        let rows = t
            .core
            .list_orders(&admin(), &filter, OrderSort::default(), 10, 0)
            .await?;
        assert_eq!(rows.total, 1);
        assert_eq!(rows.items[0].id, o.id);
        let d = &rows.items[0].details;
        assert_eq!(d.extra_costs, Money::ZERO);
        assert_eq!(d.parts_cost, Money::from_rubles(1200));
        assert_eq!(d.costs, d.parts_cost);
        assert_eq!(d.profit, None);
        assert_eq!(d.master_pay, None);
        assert_eq!(d.color, "Синий");
        assert_eq!(d.device_condition, "Царапина");
        assert_eq!(d.completeness, "Чехол");
        assert_eq!(list_ids(&t, order_query("СРОЧНАЯ доставка")).await, [o.id]);
        assert_eq!(
            list_ids(&t, order_query("заменен разъем")).await,
            [other.id]
        );
        assert_eq!(
            list_sorted(&t, OrderSortField::Costs, false).await,
            [other.id, o.id]
        );
        assert_eq!(
            list_sorted(&t, OrderSortField::ExtraCosts, false).await,
            [o.id, other.id]
        );
        t.core
            .return_order_part(&admin(), o.id, parts.parts[0].id)
            .await?;
        assert_eq!(
            list_sorted(&t, OrderSortField::Costs, false).await,
            [o.id, other.id]
        );
    }
    Ok(())
}

#[tokio::test]
async fn extended_columns_sort_totals_and_payment_dates_before_paging() -> Result<(), CoreError> {
    use mw_domain::payment::PaymentMethod;
    for t in cores().await {
        let mut order_ids = Vec::new();
        for (price, discount) in [(1000, 300), (900, 0)] {
            let o = t.core.create_order(&admin(), sample_new_order()).await?;
            t.core
                .update_order(
                    &admin(),
                    o.id,
                    o.version,
                    mw_core::OrderPatch {
                        final_price: Some(Some(Money::from_rubles(price))),
                        discount: Some(Money::from_rubles(discount)),
                        ..Default::default()
                    },
                )
                .await?;
            order_ids.push(o.id);
        }
        let a = order_ids[0];
        let b = order_ids[1];
        let c = create_order_with(&t, |n| n.estimate_from = Some(Money::from_rubles(800))).await;
        let no_price = t.core.create_order(&admin(), sample_new_order()).await?;
        for (descending, expected) in [
            (false, [a, c.id, b, no_price.id]),
            (true, [b, c.id, a, no_price.id]),
        ] {
            for (offset, id) in expected.into_iter().enumerate() {
                let items = t
                    .core
                    .list_orders(
                        &admin(),
                        &OrderFilter::default(),
                        OrderSort {
                            field: OrderSortField::Amount,
                            descending,
                        },
                        1,
                        offset as u64,
                    )
                    .await?;
                assert_eq!(ids(items.items), [id]);
            }
        }
        t.clock.advance(chrono::Duration::days(3));
        let pay = |days, hour, method, key: &str| NewOrderPayment {
            payment_point_id: None,
            expected_version: None,
            expected_paid: None,
            expected_decision: None,
            payment_method: Some(method),
            payment_time: chrono::NaiveTime::from_hms_opt(hour, 0, 0),
            day: t.core.now().date() - chrono::Duration::days(days),
            amount: Money::from_rubles(200),
            received_by: String::new(),
            request_key: key.into(),
        };
        let latest = t
            .core
            .add_order_payment(&admin(), b, pay(1, 12, PaymentMethod::Card, "later"))
            .await?;
        t.core
            .add_order_payment(&admin(), b, pay(1, 10, PaymentMethod::Cash, "earlier"))
            .await?;
        t.core
            .add_order_payment(&admin(), b, pay(2, 15, PaymentMethod::Transfer, "old"))
            .await?;
        let page = t
            .core
            .list_orders(
                &admin(),
                &OrderFilter::default(),
                OrderSort {
                    field: OrderSortField::Paid,
                    descending: true,
                },
                1,
                0,
            )
            .await?;
        let row = &page.items[0];
        assert_eq!(row.id, b);
        let d = &row.details;
        assert_eq!(
            d.prepaid_on,
            Some(t.core.now().date() - chrono::Duration::days(1))
        );
        assert_eq!(d.last_payment_on, d.prepaid_on);
        assert_eq!(d.payment_method, Some(PaymentMethod::Card));
        assert_eq!(
            list_sorted(&t, OrderSortField::Remaining, false).await,
            [b, a, no_price.id, c.id]
        );
        t.core
            .add_order_payment(&admin(), a, pay(0, 8, PaymentMethod::Cash, "today"))
            .await?;
        for field in [OrderSortField::PrepaidOn, OrderSortField::LastPaymentOn] {
            assert_eq!(
                list_sorted(&t, field, false).await,
                [b, a, no_price.id, c.id]
            );
            assert_eq!(
                list_sorted(&t, field, true).await,
                [a, b, no_price.id, c.id]
            );
        }
        assert_eq!(
            list_sorted(&t, OrderSortField::PaymentMethod, false).await,
            [b, a, no_price.id, c.id]
        );
        assert_eq!(
            list_sorted(&t, OrderSortField::PaymentMethod, true).await,
            [a, b, no_price.id, c.id]
        );
        t.core
            .remove_order_payment(&admin(), b, latest.payments[0].id)
            .await?;
        let row = t
            .core
            .list_orders(
                &admin(),
                &OrderFilter::default(),
                OrderSort {
                    field: OrderSortField::Prepayment,
                    descending: true,
                },
                1,
                0,
            )
            .await?;
        assert_eq!(
            row.items[0].details.payment_method,
            Some(PaymentMethod::Cash)
        );
    }
    Ok(())
}

#[tokio::test]
async fn extended_columns_agree_with_reports_and_preserve_private_totals() -> Result<(), CoreError>
{
    for t in cores().await {
        let Seed { a, b, c, .. } = seed_orders(&t).await;
        t.clock.advance(chrono::Duration::days(2));
        let page = t
            .core
            .list_orders(
                &admin(),
                &OrderFilter::default(),
                OrderSort {
                    field: OrderSortField::Profit,
                    descending: false,
                },
                50,
                0,
            )
            .await?;
        let report = t
            .core
            .order_report_details(
                &admin(),
                &mw_core::ReportFilter {
                    from: Some(t.core.now().date() - chrono::Duration::days(5)),
                    to: Some(t.core.now().date()),
                    ..Default::default()
                },
            )
            .await?;
        let issued = &page.items[0];
        assert_eq!(issued.id, c);
        let d = &issued.details;
        assert_eq!(d.profit, Some(report.rows[0].profit));
        assert_eq!(d.master_pay, Some(report.rows[0].master_pay));
        assert_eq!(d.repair_days, Some(0));
        assert_eq!(d.status_days, 2);
        assert_eq!(
            page.items
                .iter()
                .find(|r| r.id == a)
                .unwrap()
                .details
                .repair_days,
            Some(7)
        );
        assert_eq!(
            list_ids(
                &t,
                OrderFilter {
                    without_master: true,
                    ..Default::default()
                }
            )
            .await,
            [b, a]
        );
        let limited = t
            .core
            .list_orders(
                &actor_with(&[]),
                &OrderFilter::default(),
                OrderSort::default(),
                50,
                0,
            )
            .await?;
        let d = &limited.items.iter().find(|r| r.id == c).unwrap().details;
        assert_eq!((d.profit, d.master_pay), (None, None));
        for key in [
            "id",
            "received_at",
            "issued_at",
            "client_name",
            "device",
            "device_type",
            "brand",
            "model",
            "status",
            "master",
            "final_price",
            "amount",
            "malfunction",
            "receiver",
            "issuer",
            "flags",
            "phone",
            "serial",
            "point",
            "prepayment",
            "paid",
            "remaining",
            "barcode",
            "color",
            "device_condition",
            "completeness",
            "client_address",
            "client_source",
            "work_done",
            "internal_comment",
            "warranty",
            "estimate",
            "discount",
            "urgency_fee",
            "need_parts",
            "extra_costs",
            "parts_cost",
            "costs",
            "profit",
            "master_pay",
            "prepaid_on",
            "last_payment_on",
            "payment_method",
            "storage",
            "pickup_point",
            "repair_days",
            "status_days",
            "partner_order_number",
            "client_part",
            "warranty_state",
            "updated_at",
        ] {
            let field = serde_json::from_value(serde_json::json!(key)).unwrap();
            let result = list_sorted(&t, field, false).await;
            assert_eq!(sorted(result), [a, b, c], "{key}");
        }
    }
    Ok(())
}

#[tokio::test]
async fn columns_respect_waivers_rates_and_prepaid_days() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let waived = settlements::waive_balance(c).await?;
        let ordinary =
            create_order_with(&t, |n| n.estimate_to = Some(Money::from_rubles(1600))).await;
        assert_eq!(
            list_sorted(&t, OrderSortField::Amount, false).await,
            [waived.id, ordinary.id]
        );
        let before = c.find_orders_by_barcode(&admin(), &waived.barcode).await?;
        let row = &before[0];
        assert_eq!(row.details.profit, Some(Money::from_rubles(1500)));
        assert_eq!(row.prepayment, Money::from_rubles(500));
        assert_eq!(row.paid, Money::from_rubles(1500));
        assert_eq!(row.details.prepaid_on, Some(waived.received_at.date()));
        let mut changes = c.subscribe_order_updates(&admin());
        let change = mw_core::MasterRateChange {
            version: 0,
            percent: Some(40),
            effective_at: Some(waived.issued_at.unwrap()),
            confirm_past: true,
            delete: false,
        };
        c.change_master_rate(&admin(), waived.master_user_id, change.clone())
            .await?;
        assert!(changes.has_changed().unwrap());
        changes.borrow_and_update();
        let now = c.find_orders_by_barcode(&admin(), &waived.barcode).await?;
        assert_eq!(now[0].details.master_pay, Some(Money::from_rubles(600)));
        c.change_master_rate(&admin(), waived.master_user_id, change)
            .await?;
        assert!(!changes.has_changed().unwrap());
        c.update_settings(
            &admin(),
            mw_core::SettingsPatch {
                master_percent: Some(41),
                ..Default::default()
            },
        )
        .await?;
        assert!(changes.has_changed().unwrap());
    }
    Ok(())
}

#[tokio::test]
async fn legacy_placeholders_are_not_assigned_technicians_or_work() -> Result<(), CoreError> {
    for t in cores().await {
        let mut bundle = sample_bundle();
        let old = bundle.orders.iter_mut().find(|o| o.id == 10).unwrap();
        old.master = "---".into();
        old.work_done = "   ".into();
        let paid = bundle.orders.iter_mut().find(|o| o.id == 5).unwrap();
        paid.work_done = "Ремонт".into();
        paid.master = "—".into();
        let issued = paid.issued_at.unwrap();
        t.core
            .import_bundle(&admin(), bundle, mw_core::ImportMode::IntoEmpty)
            .await?;
        assert_eq!(
            list_ids(
                &t,
                OrderFilter {
                    without_master: true,
                    ..Default::default()
                }
            )
            .await,
            [10, 5]
        );
        assert_eq!(
            list_ids(
                &t,
                OrderFilter {
                    without_work: true,
                    ..Default::default()
                }
            )
            .await,
            [10]
        );
        // Отчёт по старым выдачам может считать непустую подпись мастера
        // даже без привязки к сотруднику. Список не пересчитывает такие начисления.
        let report = t
            .core
            .order_report_details(
                &admin(),
                &mw_core::ReportFilter {
                    from: Some(issued.date()),
                    to: Some(issued.date()),
                    ..Default::default()
                },
            )
            .await?;
        let rows = t
            .core
            .find_orders_by_barcode(&admin(), "123456789012")
            .await?;
        assert_eq!(rows[0].details.master_pay, Some(report.rows[0].master_pay));
    }
    Ok(())
}

#[tokio::test]
async fn imported_status_days_use_the_issue_when_the_history_ends_earlier() -> Result<(), CoreError>
{
    for t in cores().await {
        let mut bundle = sample_bundle();
        let five = bundle.orders.iter().find(|row| row.id == 5).unwrap();
        let when = five.issued_at.unwrap();
        let ten = bundle.orders.iter_mut().find(|row| row.id == 10).unwrap();
        ten.status = "Выдан".into();
        ten.issued_at = Some(ten.received_at + chrono::Duration::days(4));
        let ten_issue = ten.issued_at.unwrap();
        t.core
            .import_bundle(&admin(), bundle, mw_core::ImportMode::IntoEmpty)
            .await?;
        for (index, (id, at)) in [(5, when), (10, ten_issue)].into_iter().enumerate() {
            let page = t
                .core
                .list_orders(
                    &admin(),
                    &OrderFilter::default(),
                    OrderSort {
                        field: OrderSortField::StatusDays,
                        descending: true,
                    },
                    1,
                    index as u64,
                )
                .await?;
            let row = &page.items[0];
            assert_eq!(row.id, id);
            assert_eq!(
                row.details.status_days,
                (t.core.now().date() - at.date()).num_days(),
                "{}: № {id}",
                t.label
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn search_finds_spaced_number_inside_field() {
    for t in cores().await {
        let o = create_order_with(&t, |n| {
            n.serial = "SN 1234 5678 конец".into();
            n.internal_comment = "Звонить 8 921 765-43-21 вечером 12.34.56".into();
        })
        .await;
        for q in ["1234 5678", "8 921 765-43-21", "12.34.56", "8 921 123"] {
            assert_eq!(
                list_ids(&t, order_query(q)).await,
                [o.id],
                "{} {q}",
                t.label
            );
        }
    }
}
