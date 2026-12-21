//! Выгрузки заказов и клиентов в Excel: строки и порядок как в списках, колонки, права.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;

use std::io::Cursor;

use calamine::{Data, Reader, Xlsx, open_workbook_from_rs};
use common::*;
use mw_core::{
    ClientFilter, ContactsFormat, CoreError, NewClient, OrderFilter, OrderPatch, OrderSort,
};
use mw_domain::money::Money;
use mw_domain::permission::Permission;

fn rub(r: i64) -> Money {
    Money::from_rubles(r)
}

fn sheet(bytes: Vec<u8>, name: &str) -> Vec<Vec<String>> {
    let mut book: Xlsx<Cursor<Vec<u8>>> = open_workbook_from_rs(Cursor::new(bytes)).unwrap();
    book.worksheet_range(name)
        .unwrap()
        .rows()
        .map(|r| {
            r.iter()
                .map(|c| match c {
                    Data::Empty => String::new(),
                    Data::String(s) => s.clone(),
                    Data::Float(f) => f.to_string(),
                    Data::Int(i) => i.to_string(),
                    other => other.to_string(),
                })
                .collect()
        })
        .collect()
}

#[tokio::test]
async fn international_phone_exports_keep_full_and_local_numbers_separate() -> Result<(), CoreError>
{
    for t in cores().await {
        let client = t
            .core
            .create_client(
                &admin(),
                NewClient {
                    full_name: "Иван".into(),
                    phones: vec![
                        country_phone("12025550143", "US"),
                        country_phone("0202555014", "none"),
                    ],
                    ..Default::default()
                },
            )
            .await?;
        make_order_for(&t, client.id).await;
        let filter = ClientFilter::default();
        for format in [ContactsFormat::Csv, ContactsFormat::Vcard] {
            let contacts = text(
                t.core
                    .export_contacts(&admin(), &filter, None, format)
                    .await?,
            );
            assert!(contacts.contains("+12025550143"), "{contacts}");
            assert!(contacts.contains("0202555014") && !contacts.contains("+70202555014"));
            assert!(!contacts.contains("внутренняя"));
        }
        let clients = sheet(
            t.core.export_clients_xlsx(&admin(), &filter).await?.bytes,
            "Клиенты",
        );
        assert_eq!(clients[1][2], "+1 202 555-0143, 0202555014");
        let orders = sheet(
            t.core
                .export_orders_xlsx(&admin(), &OrderFilter::default(), OrderSort::default())
                .await?
                .bytes,
            "Заказы",
        );
        assert!(orders[1].iter().any(|text| text == "+1 202 555-0143"));
    }
    Ok(())
}

#[tokio::test]
async fn handoff_export_includes_only_distinct_orders_of_the_selected_person()
-> Result<(), CoreError> {
    for t in cores().await {
        let id = make_master(&t.core, "Анна").await;
        let employee = mw_core::Actor::for_tests(
            Some(id),
            "Анна",
            mw_domain::permission::PermissionSet::all(),
        );
        let order = t.core.create_order(&employee, sample_new_order()).await?;
        t.core.create_order(&admin(), sample_new_order()).await?;
        t.core
            .update_settings(
                &admin(),
                mw_core::SettingsPatch {
                    issue_required: Some(vec![]),
                    ..Default::default()
                },
            )
            .await?;
        t.core
            .issue_order(&employee, order.id, order.version)
            .await?;
        let filter = OrderFilter {
            handoff: Some(mw_core::HandoffSelection {
                actor: mw_core::HandoffActor::User(id),
                filter: Default::default(),
                side: None,
            }),
            ..Default::default()
        };
        let file = t
            .core
            .export_orders_xlsx(&admin(), &filter, OrderSort::default())
            .await?;
        let rows = sheet(file.bytes, "Заказы");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1][0], order.id.to_string());
    }
    Ok(())
}

const ORDER_COLUMNS: [&str; 34] = [
    "№ заказа",
    "Принят",
    "Статус",
    "Выдан",
    "Точка",
    "Клиент",
    "Телефон",
    "Тип устройства",
    "Бренд",
    "Модель",
    "Серийный номер",
    "Неисправность",
    "Выполненные работы",
    "Мастер",
    "Оценка от",
    "Оценка до",
    "Итог",
    "Скидка",
    "За срочность",
    "Предоплата",
    "Расходы",
    "Запчасти",
    "К оплате",
    "Оплачено",
    "Остаток",
    "Гарантия",
    "Штрихкод",
    "Уступка",
    "Согласовано к выплате за выкуп",
    "Стоимость услуг",
    "Приёмщик",
    "Выдал",
    "Отметки",
    "Себестоимость",
];

#[tokio::test]
async fn orders_export_follows_the_list_filter() -> Result<(), CoreError> {
    for t in cores().await {
        let brand = "Выгрузка-Бренд";
        let mut made = Vec::new();
        for i in 0..3 {
            let o = create_order_with(&t, |n| {
                n.brand = brand.into();
                n.need_parts = true;
                n.internal_comment = "Не выгружать комментарий".into();
                n.prepayment = if i != 2 { rub(300) } else { Money::ZERO };
            })
            .await;
            let patch = OrderPatch {
                device_password: (i == 0).then(|| "1234".to_owned()),
                device_pattern: (i == 0).then(|| "1235".to_owned()),
                final_price: (i != 2).then_some(Some(rub(1000))),
                discount: (i != 2).then_some(rub(100)),
                urgency_rule: Some(mw_domain::money::PriceAdjustment::Amount(rub(50))),
                serial: Some(format!("SN-{i}")),
                ..Default::default()
            };
            made.push(
                t.core
                    .update_order(&admin(), o.id, o.version, patch)
                    .await?,
            );
        }
        // Чужой заказ с другим брендом в выгрузку не входит.
        t.core.create_order(&admin(), sample_new_order()).await?;

        let filter = OrderFilter {
            brand: Some(brand.into()),
            ..Default::default()
        };
        let sort = OrderSort::default();
        let listed = t.core.list_orders(&admin(), &filter, sort, 50, 0).await?;
        let file = t.core.export_orders_xlsx(&admin(), &filter, sort).await?;
        assert_eq!(file.ascii_name, "orders.xlsx");
        assert!(file.name.starts_with("Заказы ") && file.name.ends_with(".xlsx"));
        let rows = sheet(file.bytes, "Заказы");
        assert_eq!(rows[0], ORDER_COLUMNS, "{}", t.label);
        assert_eq!(rows.len(), 4, "{}", t.label);
        let exported: Vec<String> = rows[1..].iter().map(|r| r[0].clone()).collect();
        let expected: Vec<String> = listed.items.iter().map(|i| i.id.to_string()).collect();
        assert_eq!(exported, expected, "{}", t.label);

        for row in &rows[1..] {
            let id: i64 = row[0].parse().unwrap();
            let col = |name: &str| {
                let at = ORDER_COLUMNS.iter().position(|c| *c == name).unwrap();
                row[at].clone()
            };
            assert_eq!(col("Бренд"), brand);
            assert_eq!(col("Телефон"), "+7 921 123-45-67");
            assert_eq!(col("Гарантия"), "30 дней");
            assert_eq!(col("Отметки"), "Заказать запчасть");
            assert_eq!(col("Себестоимость"), "0");
            assert!(!row.iter().any(|s| s.contains("Не выгружать комментарий")));
            if id == made[2].id {
                assert_eq!(col("К оплате"), "", "без итога — пусто");
                assert_eq!(col("Остаток"), "", "без итога — пусто");
                assert_eq!(col("Оплачено"), "0");
                assert_eq!(col("Итог"), "");
            } else {
                assert_eq!(col("Итог"), "1000");
                assert_eq!(col("Предоплата"), "300");
                assert_eq!(col("За срочность"), "50");
                assert_eq!(col("К оплате"), "650");
                assert_eq!(col("Оплачено"), "300");
                assert_eq!(col("Остаток"), "650");
            }
        }
        assert!(
            !rows
                .iter()
                .flatten()
                .any(|c| c.contains("1234") || c.contains("1235")),
            "пароль и графический ключ не выгружаются"
        );
        assert!(
            !rows[0]
                .iter()
                .any(|c| c.contains("Пароль") || c.contains("Графический")),
        );
    }
    Ok(())
}

#[tokio::test]
async fn clients_export_follows_the_search() -> Result<(), CoreError> {
    for t in cores().await {
        t.core
            .create_client(
                &admin(),
                NewClient {
                    full_name: "Выгрузкин Уникум".into(),
                    phones: phones(&["+7 921 123-45-67", "89217654321"]),
                    address: "ул. Тестовая".into(),
                    source: "Сайт".into(),
                    blacklisted: true,
                    note: "=заметка".into(),
                },
            )
            .await?;
        make_client(&t, "Другой Человек", &["+7 900 000-00-01"]).await;
        let filter = ClientFilter {
            query: "уникум".into(),
            ..Default::default()
        };
        let file = t.core.export_clients_xlsx(&admin(), &filter).await?;
        assert_eq!(file.ascii_name, "clients.xlsx");
        assert!(file.name.starts_with("Клиенты ") && file.name.ends_with(".xlsx"));
        let rows = sheet(file.bytes, "Клиенты");
        assert_eq!(
            rows[0],
            [
                "№ клиента",
                "ФИО",
                "Телефоны",
                "Адрес",
                "Откуда узнал",
                "Чёрный список",
                "Заказов",
                "Примечание",
                "Добавлен"
            ],
            "{}",
            t.label
        );
        assert_eq!(rows.len(), 2, "{}", t.label);
        assert_eq!(rows[1][1], "Выгрузкин Уникум");
        assert_eq!(rows[1][2], "+7 921 123-45-67, +7 921 765-43-21");
        assert_eq!(rows[1][3], "ул. Тестовая");
        assert_eq!(rows[1][4], "Сайт");
        assert_eq!(rows[1][5], "да");
        assert_eq!(rows[1][6], "0");
        assert_eq!(rows[1][7], "=заметка");

        // Без поиска — все клиенты в порядке списка.
        let all = ClientFilter::default();
        let listed = t.core.list_clients(&admin(), &all, 50, 0).await?;
        let rows = sheet(
            t.core.export_clients_xlsx(&admin(), &all).await?.bytes,
            "Клиенты",
        );
        let exported: Vec<String> = rows[1..].iter().map(|r| r[0].clone()).collect();
        let expected: Vec<String> = listed.items.iter().map(|i| i.id.to_string()).collect();
        assert_eq!(exported, expected, "{}", t.label);
    }
    Ok(())
}

#[tokio::test]
async fn exports_need_data_export() -> Result<(), CoreError> {
    for t in cores().await {
        let no_export = actor_with(&[Permission::ClientsView, Permission::OrdersEdit]);
        assert!(matches!(
            t.core
                .export_orders_xlsx(&no_export, &OrderFilter::default(), OrderSort::default())
                .await,
            Err(CoreError::Forbidden(Permission::DataExport))
        ));
        assert!(matches!(
            t.core
                .export_clients_xlsx(&no_export, &ClientFilter::default())
                .await,
            Err(CoreError::Forbidden(Permission::DataExport))
        ));
        let no_clients = actor_with(&[Permission::DataExport]);
        assert!(matches!(
            t.core
                .export_clients_xlsx(&no_clients, &ClientFilter::default())
                .await,
            Err(CoreError::Forbidden(Permission::ClientsView))
        ));
        t.core
            .export_orders_xlsx(&no_clients, &OrderFilter::default(), OrderSort::default())
            .await?;
    }
    Ok(())
}

fn text(file: mw_core::ExportFile) -> String {
    String::from_utf8(file.bytes).unwrap()
}

#[tokio::test]
async fn a_phone_goes_to_the_first_client_only() -> Result<(), CoreError> {
    for t in cores().await {
        make_client(&t, "Альфа Телефонов", &["8 (921) 111-22-33", "12"]).await;
        make_client(&t, "Бета Телефонов", &["+7 921 111 22 33"]).await;
        make_client(&t, "Гамма Телефонов", &["+7 921 111 22 33", "123-45-67"]).await;
        let filter = ClientFilter {
            query: "телефонов".into(),
            sort: mw_core::ClientSort {
                field: mw_core::ClientSortField::Name,
                descending: false,
            },
            ..Default::default()
        };
        let file = t
            .core
            .export_contacts(&admin(), &filter, None, ContactsFormat::Csv)
            .await?;
        assert_eq!(file.ascii_name, "contacts.csv");
        assert_eq!(file.content_type, "text/csv; charset=utf-8");
        assert!(file.name.starts_with("Контакты ") && file.name.ends_with(".csv"));
        let csv = text(file);
        assert!(
            csv.contains("Альфа Телефонов,Альфа Телефонов,* myContacts,Mobile,+79211112233\r\n")
        );
        assert!(!csv.contains("Бета"), "{}: {csv}", t.label);
        assert!(csv.contains("Гамма Телефонов,Гамма Телефонов,* myContacts,Mobile,1234567\r\n"));
        assert_eq!(csv.matches("+79211112233").count(), 1);

        let card = text(
            t.core
                .export_contacts(&admin(), &filter, None, ContactsFormat::Vcard)
                .await?,
        );
        assert!(card.starts_with("BEGIN:VCARD\r\n"));
        assert_eq!(card.matches("BEGIN:VCARD").count(), 2);
    }
    Ok(())
}

#[tokio::test]
async fn contacts_since_a_day() -> Result<(), CoreError> {
    for t in cores().await {
        make_client(&t, "Вчерашний Контакт", &["+7 900 000-00-11"]).await;
        t.clock.advance(chrono::Duration::days(1));
        make_client(&t, "Сегодняшний Контакт", &["+7 900 000-00-22"]).await;
        let today = t.core.now().date();
        let csv = text(
            t.core
                .export_contacts(
                    &admin(),
                    &ClientFilter::default(),
                    Some(today),
                    ContactsFormat::Csv,
                )
                .await?,
        );
        assert!(csv.contains("Сегодняшний"), "{}", t.label);
        assert!(!csv.contains("Вчерашний"), "{}", t.label);
        let all = text(
            t.core
                .export_contacts(
                    &admin(),
                    &ClientFilter::default(),
                    None,
                    ContactsFormat::Csv,
                )
                .await?,
        );
        assert!(all.contains("Вчерашний") && all.contains("Сегодняшний"));
    }
    Ok(())
}

#[tokio::test]
async fn no_contacts_is_an_error() -> Result<(), CoreError> {
    for t in cores().await {
        make_client(&t, "Без Телефона", &[]).await;
        make_client(&t, "Короткий Номер", &["12"]).await;
        for format in [ContactsFormat::Csv, ContactsFormat::Vcard] {
            assert_validation(
                t.core
                    .export_contacts(&admin(), &ClientFilter::default(), None, format)
                    .await,
                &[("rows", "nothing_to_export")],
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn contacts_need_data_export() -> Result<(), CoreError> {
    for t in cores().await {
        let no_export = actor_with(&[Permission::ClientsView]);
        assert!(matches!(
            t.core
                .export_contacts(
                    &no_export,
                    &ClientFilter::default(),
                    None,
                    ContactsFormat::Csv
                )
                .await,
            Err(CoreError::Forbidden(Permission::DataExport))
        ));
        let no_clients = actor_with(&[Permission::DataExport]);
        assert!(matches!(
            t.core
                .export_contacts(
                    &no_clients,
                    &ClientFilter::default(),
                    None,
                    ContactsFormat::Vcard
                )
                .await,
            Err(CoreError::Forbidden(Permission::ClientsView))
        ));
    }
    Ok(())
}

#[tokio::test]
async fn orders_export_uses_verified_balance_and_preserves_service_price() -> Result<(), CoreError>
{
    for t in cores().await {
        let c = &t.core;
        c.import_bundle(&admin(), sample_bundle(), mw_core::ImportMode::IntoEmpty)
            .await?;
        let col = |name: &str| ORDER_COLUMNS.iter().position(|v| *v == name).unwrap();
        // Остаток этого заказа между суммами до и после доплаты по сверке.
        let other = c.create_order(&admin(), sample_new_order()).await?;
        c.update_order(
            &admin(),
            other.id,
            other.version,
            OrderPatch {
                final_price: Some(Some(rub(650))),
                ..Default::default()
            },
        )
        .await?;
        for expected in ["—", "800", "500"] {
            if expected == "800" {
                settlements::verify_history(c).await?;
            }
            if expected == "500" {
                settlements::pay_after_verification(c).await?;
            }
            let sort = OrderSort {
                field: mw_core::OrderSortField::Remaining,
                descending: true,
            };
            let file = c
                .export_orders_xlsx(&admin(), &OrderFilter::default(), sort)
                .await?;
            let rows = sheet(file.bytes, "Заказы");
            let first = if expected == "800" { 5 } else { other.id };
            assert_eq!(rows[1][0], first.to_string());
            let page = c
                .list_orders(&admin(), &OrderFilter::default(), sort, 1, 0)
                .await?;
            assert_eq!(page.items[0].id, first);
            let row = rows.iter().find(|r| r[0] == "5").unwrap();
            assert_eq!(row[col("Остаток")], expected);
            assert_eq!(row[col("Стоимость услуг")], "1500");
            assert_eq!(
                row[col("Оплачено")],
                if expected == "500" { "800" } else { "500" }
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn filtered_expenses_export_uses_part_snapshots_and_sorts_before_paging()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let part = c
            .create_stock_item(
                &admin(),
                mw_core::NewStockItem {
                    name: "Экран".into(),
                    quantity: 4,
                    price: rub(600),
                    ..Default::default()
                },
            )
            .await?;
        let mut selected = Vec::new();
        for n in 0..5 {
            let o = c.create_order(&admin(), sample_new_order()).await?;
            match n {
                0 | 1 => {
                    selected.push(o.id);
                    c.add_order_part(
                        &admin(),
                        o.id,
                        mw_core::NewOrderPart {
                            stock_item_id: part.id,
                            service_point_id: None,
                            quantity: 2 - n,
                            request_key: format!("part-{n}"),
                        },
                    )
                    .await?;
                }
                _ => {
                    let patch = match n {
                        2 => OrderPatch {
                            extra_costs: Some(rub(1)),
                            ..Default::default()
                        },
                        3 => OrderPatch {
                            work_done: Some("Диагностика".into()),
                            ..Default::default()
                        },
                        _ => OrderPatch {
                            master_user_id: Some(Some(make_master(c, "Специалист").await)),
                            ..Default::default()
                        },
                    };
                    c.update_order(&admin(), o.id, o.version, patch).await?;
                }
            };
        }
        let filter = OrderFilter {
            zero_expenses: true,
            without_work: true,
            without_master: true,
            ..Default::default()
        };
        let sort = OrderSort {
            field: mw_core::OrderSortField::Costs,
            descending: true,
        };
        let page = c.list_orders(&admin(), &filter, sort, 1, 1).await?;
        assert_eq!(page.total, 2);
        assert_eq!(page.items[0].id, selected[1]);
        let rows = sheet(
            c.export_orders_xlsx(&admin(), &filter, sort).await?.bytes,
            "Заказы",
        );
        assert_eq!(rows.len(), 3);
        for (row, (id, price)) in rows[1..]
            .iter()
            .zip(selected.into_iter().zip(["1200", "600"]))
        {
            let read =
                |name: &str| row[ORDER_COLUMNS.iter().position(|v| *v == name).unwrap()].as_str();
            assert_eq!(read("№ заказа"), id.to_string());
            assert_eq!(read("Расходы"), "0");
            assert_eq!(read("Запчасти"), price);
            assert_eq!(read("Себестоимость"), price);
        }
    }
    Ok(())
}
