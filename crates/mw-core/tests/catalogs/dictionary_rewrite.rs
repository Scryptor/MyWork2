//! Переименование и объединение значений справочника вместе с заказами и клиентами.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common::{
    TestCore, actor_with, admin, assert_validation, audit_details, cores, count_audit, last_audit,
    list_ids, phones, sample_new_order, setting_value, sorted,
};
use chrono::Duration;
use mw_core::{
    Core, CoreError, DictionaryMerge, DictionaryRename, NewClient, NewOrder, NewStockItem, Order,
    OrderFilter, OrderPatch, PageRequest, SettingsPatch, StockFilter,
};
use mw_db::entity::dictionary_item;
use mw_domain::dictionary::DictionaryKind;
use mw_domain::permission::Permission;
use mw_domain::warranty::WarrantyTerm;
use sea_orm::{ActiveModelTrait, NotSet, Set};
use serde_json::json;

async fn order_with(t: &TestCore, f: impl FnOnce(&mut NewOrder)) -> Order {
    let mut new = sample_new_order();
    f(&mut new);
    t.core.create_order(&admin(), new).await.unwrap()
}

async fn reload(t: &TestCore, o: &Order) -> Order {
    t.core.get_order(&admin(), o.id).await.unwrap()
}

async fn item_id(core: &Core, kind: DictionaryKind, value: &str) -> i64 {
    core.list_dictionary(kind, true)
        .await
        .unwrap()
        .iter()
        .find(|i| i.value == value)
        .unwrap_or_else(|| panic!("нет значения {value}"))
        .id
}

/// Значение в обход проверки дублей — так в базу попадают «чехол» рядом с «Чехол» из MyWork 2.
async fn insert_item_directly(t: &TestCore, kind: DictionaryKind, value: &str) -> i64 {
    dictionary_item::ActiveModel {
        id: NotSet,
        kind: Set(kind.as_str().to_owned()),
        value: Set(value.to_owned()),
        sort_order: Set(100),
        archived: Set(false),
    }
    .insert(t.core.db())
    .await
    .unwrap()
    .id
}

fn rename(value: &str, in_orders: bool) -> DictionaryRename {
    DictionaryRename {
        value: value.to_owned(),
        in_orders,
        stock_preview: None,
    }
}

fn merge(target_id: i64, source_ids: &[i64]) -> DictionaryMerge {
    DictionaryMerge {
        target_id,
        source_ids: source_ids.to_vec(),
        in_orders: true,
    }
}

#[tokio::test]
async fn rename_in_orders_edits_matching_orders_like_a_normal_edit() -> Result<(), CoreError> {
    for t in cores().await {
        let upper = order_with(&t, |o| o.brand = "Samsung".into()).await;
        let lower = order_with(&t, |o| o.brand = "samsung".into()).await;
        let apple = order_with(&t, |o| o.brand = "Apple".into()).await;
        let gone = order_with(&t, |o| o.brand = "Samsung".into()).await;
        t.core.delete_order(&admin(), gone.id, gone.version).await?;
        t.clock.advance(Duration::minutes(5));
        let id = item_id(&t.core, DictionaryKind::Brand, "Samsung").await;

        let r = t
            .core
            .rename_dictionary_item_everywhere(&admin(), id, rename(" Samsung Electronics ", true))
            .await?;
        assert_eq!(
            (r.item.id, r.item.value.as_str(), r.records_changed),
            (id, "Samsung Electronics", 2),
            "{}",
            t.label
        );
        for (before, old) in [(&upper, "Samsung"), (&lower, "samsung")] {
            let after = reload(&t, before).await;
            assert_eq!(
                (after.brand.as_str(), after.version, after.updated_at),
                ("Samsung Electronics", before.version + 1, t.core.now()),
                "{}",
                t.label
            );
            let last = last_audit(&t.core, before.id).await;
            assert_eq!(
                (last.action.as_str(), last.summary.as_str()),
                ("order.updated", "Изменено: бренд (из справочника)")
            );
            let details = last.details.unwrap();
            assert_eq!(
                details["changes"],
                json!({ "brand": [old, "Samsung Electronics"] })
            );
            assert_eq!(details.get("via"), None);
        }
        let history = t
            .core
            .order_history(&admin(), lower.id, PageRequest::default())
            .await?;
        assert!(history.items.iter().any(|e| e.action == "order.updated"
            && e.details.as_ref().unwrap()["changes"]["brand"]
                == json!(["samsung", "Samsung Electronics"])));

        let untouched = reload(&t, &apple).await;
        assert_eq!(
            (untouched.brand.as_str(), untouched.version),
            ("Apple", apple.version)
        );
        let deleted = reload(&t, &gone).await;
        assert_eq!(
            (deleted.brand.as_str(), deleted.version),
            ("Samsung", gone.version + 1),
            "удалённый заказ не трогается"
        );

        let found = list_ids(
            &t,
            OrderFilter {
                query: "electronics".into(),
                ..Default::default()
            },
        )
        .await;
        assert_eq!(
            sorted(found),
            sorted(vec![upper.id, lower.id]),
            "{}",
            t.label
        );
        let by_key = list_ids(
            &t,
            OrderFilter {
                brand: Some("SAMSUNG ELECTRONICS".into()),
                ..Default::default()
            },
        )
        .await;
        assert_eq!(sorted(by_key), sorted(vec![upper.id, lower.id]));

        // Обычная правка — без пометки справочника.
        let edited = t
            .core
            .update_order(
                &admin(),
                apple.id,
                apple.version,
                OrderPatch {
                    model: Some("iPhone".into()),
                    ..Default::default()
                },
            )
            .await?;
        let last = last_audit(&t.core, edited.id).await;
        assert_eq!(last.summary, "Изменено: модель");
        assert_eq!(last.details.unwrap().get("via"), None);

        // Панель с прежней версией получает обычный спор версий.
        let stale = t
            .core
            .update_order(
                &admin(),
                upper.id,
                upper.version,
                OrderPatch {
                    model: Some("A53".into()),
                    ..Default::default()
                },
            )
            .await;
        assert!(
            matches!(stale, Err(CoreError::Conflict { .. })),
            "{stale:?}"
        );

        assert_eq!(count_audit(&t.core, "dictionary.renamed").await, 1);
        let d = &audit_details(&t.core, "dictionary.renamed").await[0];
        assert_eq!(
            (&d["old"], &d["new"], &d["in_orders"], &d["records_changed"]),
            (
                &json!("Samsung"),
                &json!("Samsung Electronics"),
                &json!(true),
                &json!(2)
            )
        );
    }
    Ok(())
}

#[tokio::test]
async fn rename_without_in_orders_changes_only_the_dictionary() -> Result<(), CoreError> {
    for t in cores().await {
        let o = order_with(&t, |o| o.brand = "Samsung".into()).await;
        let id = item_id(&t.core, DictionaryKind::Brand, "Samsung").await;
        let r = t
            .core
            .rename_dictionary_item_everywhere(&admin(), id, rename("Samsung Electronics", false))
            .await?;
        assert_eq!(
            (r.item.value.as_str(), r.records_changed),
            ("Samsung Electronics", 0),
            "{}",
            t.label
        );
        let after = reload(&t, &o).await;
        assert_eq!(
            (after.brand.as_str(), after.version),
            ("Samsung", o.version)
        );
        assert_eq!(count_audit(&t.core, "order.updated").await, 0);
        assert_eq!(count_audit(&t.core, "dictionary.renamed").await, 1);
    }
    Ok(())
}

#[tokio::test]
async fn rename_to_the_same_value_fixes_case_and_untouched_rename_writes_nothing()
-> Result<(), CoreError> {
    for t in cores().await {
        let lower = order_with(&t, |o| o.brand = "samsung".into()).await;
        let upper = order_with(&t, |o| o.brand = "Samsung".into()).await;
        let id = item_id(&t.core, DictionaryKind::Brand, "Samsung").await;

        let r = t
            .core
            .rename_dictionary_item_everywhere(&admin(), id, rename("Samsung", false))
            .await?;
        assert_eq!(r.records_changed, 0);
        assert_eq!(count_audit(&t.core, "dictionary.renamed").await, 0);

        let r = t
            .core
            .rename_dictionary_item_everywhere(&admin(), id, rename(" Samsung ", true))
            .await?;
        assert_eq!(
            (r.item.value.as_str(), r.records_changed),
            ("Samsung", 1),
            "{}",
            t.label
        );
        let fixed = reload(&t, &lower).await;
        assert_eq!(
            (fixed.brand.as_str(), fixed.version),
            ("Samsung", lower.version + 1)
        );
        assert_eq!(reload(&t, &upper).await.version, upper.version);
        assert_eq!(count_audit(&t.core, "dictionary.renamed").await, 1);
        assert_eq!(count_audit(&t.core, "order.updated").await, 1);

        let r = t
            .core
            .rename_dictionary_item_everywhere(&admin(), id, rename("Samsung", true))
            .await?;
        assert_eq!(r.records_changed, 0);
        assert_eq!(count_audit(&t.core, "dictionary.renamed").await, 1);
        assert_eq!(count_audit(&t.core, "order.updated").await, 1);
    }
    Ok(())
}

#[tokio::test]
async fn rename_checks_the_value_like_a_plain_rename() -> Result<(), CoreError> {
    for t in cores().await {
        let o = order_with(&t, |o| o.brand = "Samsung".into()).await;
        let id = item_id(&t.core, DictionaryKind::Brand, "Samsung").await;
        assert_validation(
            t.core
                .rename_dictionary_item_everywhere(&admin(), id, rename("apple", true))
                .await,
            &[("value", "duplicate")],
        );
        assert_validation(
            t.core
                .rename_dictionary_item_everywhere(&admin(), id, rename("  ", true))
                .await,
            &[("value", "required")],
        );
        assert!(matches!(
            t.core
                .rename_dictionary_item_everywhere(&admin(), 999_999, rename("X", true))
                .await,
            Err(CoreError::NotFound { .. })
        ));
        assert_eq!(reload(&t, &o).await.version, o.version, "{}", t.label);
    }
    Ok(())
}

#[tokio::test]
async fn merge_rewrites_whole_list_elements_and_collapses_repeats() -> Result<(), CoreError> {
    for t in cores().await {
        let target = item_id(&t.core, DictionaryKind::Completeness, "Чехол").await;
        let lower = insert_item_directly(&t, DictionaryKind::Completeness, "чехол").await;
        let silicone = t
            .core
            .add_dictionary_item(&admin(), DictionaryKind::Completeness, "Чехол силиконовый")
            .await?
            .id;
        let mixed = order_with(&t, |o| o.completeness = "чехол, Зарядка, Чехол".into()).await;
        let spaced = order_with(&t, |o| o.completeness = "Кабель,чехол ,, Коробка".into()).await;
        let other = order_with(&t, |o| o.completeness = "Чехол силиконовый".into()).await;
        let clean = order_with(&t, |o| o.completeness = "Чехол, Зарядка".into()).await;

        let r = t
            .core
            .merge_dictionary_items(
                &admin(),
                DictionaryKind::Completeness,
                merge(target, &[lower]),
            )
            .await?;
        assert_eq!(
            (r.item.id, r.item.value.as_str(), r.records_changed),
            (target, "Чехол", 2),
            "{}",
            t.label
        );
        let after = reload(&t, &mixed).await;
        assert_eq!(
            (after.completeness.as_str(), after.version),
            ("Чехол, Зарядка", mixed.version + 1),
            "{}",
            t.label
        );
        assert_eq!(
            last_audit(&t.core, mixed.id).await.details.unwrap()["changes"],
            json!({ "completeness": ["чехол, Зарядка, Чехол", "Чехол, Зарядка"] })
        );
        assert_eq!(
            reload(&t, &spaced).await.completeness,
            "Кабель, Чехол, Коробка"
        );
        for o in [&other, &clean] {
            let same = reload(&t, o).await;
            assert_eq!(
                (same.completeness.as_str(), same.version),
                (o.completeness.as_str(), o.version)
            );
        }

        let ids: Vec<i64> = t
            .core
            .list_dictionary(DictionaryKind::Completeness, true)
            .await?
            .iter()
            .map(|i| i.id)
            .collect();
        assert!(ids.contains(&target) && ids.contains(&silicone));
        assert!(!ids.contains(&lower), "источник удалён");
        assert_eq!(count_audit(&t.core, "dictionary.merged").await, 1);
        let d = &audit_details(&t.core, "dictionary.merged").await[0];
        assert_eq!(
            (&d["target_id"], &d["records_changed"], &d["in_orders"]),
            (&json!(target), &json!(2), &json!(true))
        );
        assert_eq!(d["sources"], json!([{ "id": lower, "value": "чехол" }]));
    }
    Ok(())
}

#[tokio::test]
async fn merge_client_sources_edits_clients() -> Result<(), CoreError> {
    for t in cores().await {
        let target = item_id(&t.core, DictionaryKind::ClientSource, "Интернет").await;
        let lower = insert_item_directly(&t, DictionaryKind::ClientSource, "интернет").await;
        let mut clients = Vec::new();
        for (i, source) in ["интернет", "интернет", "Интернет", "Авито"]
            .into_iter()
            .enumerate()
        {
            clients.push(
                t.core
                    .create_client(
                        &admin(),
                        NewClient {
                            full_name: format!("Клиент {i}"),
                            phones: phones(&[&format!("+7 921 000-00-0{i}")]),
                            source: source.into(),
                            ..Default::default()
                        },
                    )
                    .await?,
            );
        }
        let r = t
            .core
            .merge_dictionary_items(
                &admin(),
                DictionaryKind::ClientSource,
                merge(target, &[lower]),
            )
            .await?;
        assert_eq!(
            (r.item.value.as_str(), r.records_changed),
            ("Интернет", 2),
            "{}",
            t.label
        );
        let mut got = Vec::new();
        for c in &clients {
            let now = t.core.get_client(&admin(), c.id).await?;
            assert_eq!(now.phones, c.phones, "телефоны не меняются");
            got.push((now.source.unwrap(), now.version));
        }
        assert_eq!(
            got,
            [
                ("Интернет".to_owned(), 2),
                ("Интернет".to_owned(), 2),
                ("Интернет".to_owned(), 1),
                ("Авито".to_owned(), 1),
            ],
            "{}",
            t.label
        );
        assert_eq!(
            audit_details(&t.core, "client.updated").await,
            [
                json!({ "source": "Интернет" }),
                json!({ "source": "Интернет" })
            ]
        );
        let usage = t
            .core
            .dictionary_usage(&admin(), DictionaryKind::ClientSource)
            .await?;
        assert!(usage.iter().any(|u| u.id == target && u.count == 3));
    }
    Ok(())
}

#[tokio::test]
async fn rename_recomputes_brand_key_and_keeps_warranty_term() -> Result<(), CoreError> {
    for t in cores().await {
        let zte = t
            .core
            .add_dictionary_item(&admin(), DictionaryKind::Brand, "Zte")
            .await?
            .id;
        let o = order_with(&t, |o| {
            o.brand = "zte".into();
            o.warranty = "14 дней".into();
        })
        .await;
        let other = order_with(&t, |o| o.warranty = "30 дней".into()).await;
        let r = t
            .core
            .rename_dictionary_item_everywhere(&admin(), zte, rename("Nubia", true))
            .await?;
        assert_eq!(r.records_changed, 1, "{}", t.label);
        let brand = |name: &str| OrderFilter {
            brand: Some(name.into()),
            ..Default::default()
        };
        assert_eq!(
            list_ids(&t, brand("NUBIA")).await,
            vec![o.id],
            "{}",
            t.label
        );
        assert!(list_ids(&t, brand("zte")).await.is_empty());

        // Тот же срок другими словами: текст в заказах меняется, срок — нет.
        let w = item_id(&t.core, DictionaryKind::Warranty, "14 дней").await;
        let r = t
            .core
            .rename_dictionary_item_everywhere(&admin(), w, rename("2 недели", true))
            .await?;
        assert_eq!(r.records_changed, 1);
        let after = reload(&t, &o).await;
        assert_eq!(
            (after.warranty.as_str(), after.warranty_term, after.version),
            ("2 недели", Some(WarrantyTerm::days(14)), o.version + 2),
            "{}",
            t.label
        );
        let last = last_audit(&t.core, o.id).await;
        assert_eq!(last.summary, "Изменено: гарантия (из справочника)");
        assert_eq!(
            last.details.unwrap()["changes"],
            json!({ "warranty": ["14 дней", "2 недели"] })
        );
        let same = reload(&t, &other).await;
        assert_eq!(
            (same.warranty_term, same.version),
            (Some(WarrantyTerm::days(30)), other.version)
        );
    }
    Ok(())
}

/// Поле заказа, в котором хранится значение справочника этого вида.
fn order_field(o: &Order, kind: DictionaryKind) -> &str {
    match kind {
        DictionaryKind::DeviceType => &o.device_type,
        DictionaryKind::Brand => &o.brand,
        DictionaryKind::Color => &o.color,
        DictionaryKind::ClientPart => o.client_part.as_deref().unwrap_or_default(),
        DictionaryKind::Completeness => &o.completeness,
        DictionaryKind::Condition => &o.device_condition,
        DictionaryKind::Malfunction => &o.malfunction,
        DictionaryKind::WorkDone => &o.work_done,
        DictionaryKind::Warranty => &o.warranty,
        DictionaryKind::CashIncome
        | DictionaryKind::CashExpense
        | DictionaryKind::Master
        | DictionaryKind::ClientSource
        | DictionaryKind::PartType => {
            unreachable!()
        }
    }
}

/// Справочник «Мастера» заказы не меняет: мастер заказа — пользователь.
const ORDER_KINDS: [DictionaryKind; 9] = [
    DictionaryKind::DeviceType,
    DictionaryKind::Brand,
    DictionaryKind::Color,
    DictionaryKind::ClientPart,
    DictionaryKind::Completeness,
    DictionaryKind::Condition,
    DictionaryKind::Malfunction,
    DictionaryKind::WorkDone,
    DictionaryKind::Warranty,
];

/// Каждый вид меняет своё поле заказа и только его.
#[tokio::test]
async fn every_order_kind_rewrites_its_own_field() -> Result<(), CoreError> {
    for t in cores().await {
        let created = t.core.create_order(&admin(), sample_new_order()).await?;
        let old = |k: DictionaryKind| format!("old-{}", k.as_str());
        let mut o = t
            .core
            .update_order(
                &admin(),
                created.id,
                created.version,
                OrderPatch {
                    device_type: Some(old(DictionaryKind::DeviceType)),
                    brand: Some(old(DictionaryKind::Brand)),
                    color: Some(old(DictionaryKind::Color)),
                    client_part: Some(Some(old(DictionaryKind::ClientPart))),
                    completeness: Some(old(DictionaryKind::Completeness)),
                    device_condition: Some(old(DictionaryKind::Condition)),
                    malfunction: Some(old(DictionaryKind::Malfunction)),
                    work_done: Some(old(DictionaryKind::WorkDone)),
                    warranty: Some(old(DictionaryKind::Warranty)),
                    ..Default::default()
                },
            )
            .await?;
        for kind in ORDER_KINDS {
            let id = t
                .core
                .add_dictionary_item(&admin(), kind, &old(kind).to_uppercase())
                .await?
                .id;
            let new = format!("new-{}", kind.as_str());
            let r = t
                .core
                .rename_dictionary_item_everywhere(&admin(), id, rename(&new, true))
                .await?;
            assert_eq!(r.records_changed, 1, "{}: {kind:?}", t.label);
            let after = reload(&t, &o).await;
            for k in ORDER_KINDS {
                let expected = if k == kind {
                    new.clone()
                } else {
                    order_field(&o, k).to_owned()
                };
                assert_eq!(
                    order_field(&after, k),
                    expected,
                    "{}: {kind:?} → {k:?}",
                    t.label
                );
            }
            assert_eq!(after.version, o.version + 1);
            o = after;
        }
    }
    Ok(())
}

#[tokio::test]
async fn merge_rejects_bad_requests_and_both_need_settings_manage() -> Result<(), CoreError> {
    for t in cores().await {
        let k = DictionaryKind::Completeness;
        let target = item_id(&t.core, k, "Чехол").await;
        let charger = item_id(&t.core, k, "Зарядка").await;
        let apple = item_id(&t.core, DictionaryKind::Brand, "Apple").await;
        let bad = |target_id: i64, source_ids: &[i64]| merge(target_id, source_ids);
        assert_validation(
            t.core
                .merge_dictionary_items(&admin(), k, bad(target, &[]))
                .await,
            &[("source_ids", "required")],
        );
        assert_validation(
            t.core
                .merge_dictionary_items(&admin(), k, bad(target, &[charger, target]))
                .await,
            &[("source_ids", "invalid")],
        );
        assert_validation(
            t.core
                .merge_dictionary_items(&admin(), k, bad(target, &[apple]))
                .await,
            &[("source_ids", "invalid")],
        );
        assert_validation(
            t.core
                .merge_dictionary_items(&admin(), k, bad(apple, &[charger]))
                .await,
            &[("target_id", "invalid")],
        );
        assert_validation(
            t.core
                .merge_dictionary_items(&admin(), k, bad(999_999, &[charger]))
                .await,
            &[("target_id", "invalid")],
        );

        let clerk = actor_with(&[
            Permission::OrdersCreate,
            Permission::OrdersEdit,
            Permission::ClientsEdit,
        ]);
        assert!(matches!(
            t.core
                .merge_dictionary_items(&clerk, k, bad(target, &[charger]))
                .await,
            Err(CoreError::Forbidden(Permission::SettingsManage))
        ));
        assert!(matches!(
            t.core
                .rename_dictionary_item_everywhere(&clerk, target, rename("Чехлы", true))
                .await,
            Err(CoreError::Forbidden(Permission::SettingsManage))
        ));
        assert!(
            t.core
                .list_dictionary(k, true)
                .await?
                .iter()
                .any(|i| i.id == charger)
        );
        assert_eq!(
            count_audit(&t.core, "dictionary.merged").await,
            0,
            "{}",
            t.label
        );
    }
    Ok(())
}

/// Гарантия заказа — текст и выведенный из него срок: замена в заказах не меняет срок уже
/// принятых (и выданных) заказов. Тот же срок другими словами — можно, другой срок — отказ.
#[tokio::test]
async fn warranty_in_orders_keeps_the_term_or_is_refused() -> Result<(), CoreError> {
    for t in cores().await {
        let thirty = item_id(&t.core, DictionaryKind::Warranty, "30 дней").await;
        let o = order_with(&t, |o| o.warranty = "30 дней".into()).await;

        assert_validation(
            t.core
                .rename_dictionary_item_everywhere(&admin(), thirty, rename("60 дней", true))
                .await,
            &[("value", "changes_term")],
        );
        let same = reload(&t, &o).await;
        assert_eq!(
            (same.warranty.as_str(), same.warranty_term, same.version),
            ("30 дней", Some(WarrantyTerm::days(30)), o.version),
            "{}",
            t.label
        );
        assert_eq!(
            item_id(&t.core, DictionaryKind::Warranty, "30 дней").await,
            thirty,
            "отказ откатывает и сам справочник"
        );
        assert_eq!(count_audit(&t.core, "dictionary.renamed").await, 0);

        // Тот же срок: текст меняется в заказах, срок остаётся.
        let r = t
            .core
            .rename_dictionary_item_everywhere(&admin(), thirty, rename("30 дн.", true))
            .await?;
        assert_eq!(r.records_changed, 1, "{}", t.label);
        let after = reload(&t, &o).await;
        assert_eq!(
            (after.warranty.as_str(), after.warranty_term),
            ("30 дн.", Some(WarrantyTerm::days(30)))
        );

        // Только справочник: заказы не трогаются, срок у них прежний.
        let r = t
            .core
            .rename_dictionary_item_everywhere(&admin(), thirty, rename("60 дней", false))
            .await?;
        assert_eq!((r.item.value.as_str(), r.records_changed), ("60 дней", 0));
        let kept = reload(&t, &after).await;
        assert_eq!(
            (kept.warranty.as_str(), kept.warranty_term, kept.version),
            ("30 дн.", Some(WarrantyTerm::days(30)), after.version)
        );

        // Объединение — так же: источник с другим сроком в заказах не заменяется.
        let year = item_id(&t.core, DictionaryKind::Warranty, "1 год").await;
        let months = t
            .core
            .add_dictionary_item(&admin(), DictionaryKind::Warranty, "12 мес.")
            .await?
            .id;
        let six = item_id(&t.core, DictionaryKind::Warranty, "6 месяцев").await;
        let by_months = order_with(&t, |o| o.warranty = "12 мес.".into()).await;
        let by_six = order_with(&t, |o| o.warranty = "6 месяцев".into()).await;
        assert_validation(
            t.core
                .merge_dictionary_items(
                    &admin(),
                    DictionaryKind::Warranty,
                    merge(year, &[months, six]),
                )
                .await,
            &[("target_id", "changes_term")],
        );
        assert_eq!(reload(&t, &by_six).await.version, by_six.version);
        assert_eq!(reload(&t, &by_months).await.version, by_months.version);
        let r = t
            .core
            .merge_dictionary_items(&admin(), DictionaryKind::Warranty, merge(year, &[months]))
            .await?;
        assert_eq!(r.records_changed, 1, "{}", t.label);
        let merged = reload(&t, &by_months).await;
        assert_eq!(
            (merged.warranty.as_str(), merged.warranty_term),
            ("1 год", Some(WarrantyTerm::months(12)))
        );
    }
    Ok(())
}

/// Гарантия по умолчанию следует за значением справочника — при переименовании (в т. ч. простом) и
/// объединении, с заменой в заказах или без неё; кэш `Core` обновляется сразу. Мастер по умолчанию
/// — пользователь: за справочником он не следует.
#[tokio::test]
async fn defaults_follow_rename_and_merge() -> Result<(), CoreError> {
    for t in cores().await {
        // Гарантия по умолчанию («30 дней» из умолчаний).
        let thirty = item_id(&t.core, DictionaryKind::Warranty, "30 дней").await;
        t.core
            .rename_dictionary_item_everywhere(&admin(), thirty, rename("30 дн.", true))
            .await?;
        assert_eq!(t.core.settings().default_warranty, "30 дн.", "{}", t.label);
        assert_eq!(
            setting_value(&t.core, "default_warranty").await,
            json!("30 дн.")
        );

        // Отказ (другой срок в заказах) не меняет и настройку.
        order_with(&t, |o| o.warranty = "30 дн.".into()).await;
        assert_validation(
            t.core
                .rename_dictionary_item_everywhere(&admin(), thirty, rename("60 дней", true))
                .await,
            &[("value", "changes_term")],
        );
        assert_eq!(t.core.settings().default_warranty, "30 дн.");
        assert_eq!(
            setting_value(&t.core, "default_warranty").await,
            json!("30 дн.")
        );

        let half = t
            .core
            .add_dictionary_item(&admin(), DictionaryKind::Warranty, "Полгода")
            .await?
            .id;
        let other = t
            .core
            .add_dictionary_item(&admin(), DictionaryKind::Warranty, "Квартал")
            .await?
            .id;
        t.core
            .update_settings(
                &admin(),
                SettingsPatch {
                    default_warranty: Some("полгода".into()),
                    ..Default::default()
                },
            )
            .await?;
        let before = count_audit(&t.core, "settings.updated").await;
        // Другое значение — настройка не трогается.
        t.core
            .rename_dictionary_item_everywhere(&admin(), other, rename("Три месяца", false))
            .await?;
        assert_eq!(t.core.settings().default_warranty, "полгода", "{}", t.label);
        assert_eq!(count_audit(&t.core, "settings.updated").await, before);
        t.core
            .rename_dictionary_item_everywhere(&admin(), half, rename("6 мес.", false))
            .await?;
        assert_eq!(t.core.settings().default_warranty, "6 мес.", "{}", t.label);
        let d = audit_details(&t.core, "settings.updated").await;
        assert_eq!(d.last().unwrap(), &json!({ "default_warranty": "6 мес." }));
        // Простое переименование (PATCH) — тоже.
        t.core
            .update_dictionary_item(&admin(), half, crate::common::vpatch("Шесть месяцев"))
            .await?;
        assert_eq!(t.core.settings().default_warranty, "Шесть месяцев");
        // Объединение без замены в заказах: настройка получает значение цели.
        let year = t
            .core
            .add_dictionary_item(&admin(), DictionaryKind::Warranty, "Год")
            .await?
            .id;
        t.core
            .merge_dictionary_items(
                &admin(),
                DictionaryKind::Warranty,
                DictionaryMerge {
                    target_id: year,
                    source_ids: vec![half],
                    in_orders: false,
                },
            )
            .await?;
        assert_eq!(t.core.settings().default_warranty, "Год", "{}", t.label);
    }
    Ok(())
}

#[tokio::test]
async fn merge_without_in_orders_deletes_sources_and_leaves_orders() -> Result<(), CoreError> {
    for t in cores().await {
        let target = item_id(&t.core, DictionaryKind::Brand, "Samsung").await;
        let lower = insert_item_directly(&t, DictionaryKind::Brand, "samsung").await;
        let o = order_with(&t, |o| o.brand = "samsung".into()).await;
        let r = t
            .core
            .merge_dictionary_items(
                &admin(),
                DictionaryKind::Brand,
                DictionaryMerge {
                    target_id: target,
                    source_ids: vec![lower],
                    in_orders: false,
                },
            )
            .await?;
        assert_eq!((r.item.id, r.records_changed), (target, 0), "{}", t.label);
        let same = reload(&t, &o).await;
        assert_eq!((same.brand.as_str(), same.version), ("samsung", o.version));
        assert_eq!(count_audit(&t.core, "order.updated").await, 0);
        let ids: Vec<i64> = t
            .core
            .list_dictionary(DictionaryKind::Brand, true)
            .await?
            .iter()
            .map(|i| i.id)
            .collect();
        assert!(ids.contains(&target) && !ids.contains(&lower));
        let d = &audit_details(&t.core, "dictionary.merged").await[0];
        assert_eq!(
            (&d["in_orders"], &d["records_changed"]),
            (&json!(false), &json!(0))
        );
    }
    Ok(())
}

#[tokio::test]
async fn merge_with_an_unknown_source_is_refused() -> Result<(), CoreError> {
    for t in cores().await {
        let k = DictionaryKind::Completeness;
        let target = item_id(&t.core, k, "Чехол").await;
        let charger = item_id(&t.core, k, "Зарядка").await;
        assert_validation(
            t.core
                .merge_dictionary_items(&admin(), k, merge(target, &[charger, 999_999]))
                .await,
            &[("source_ids", "invalid")],
        );
        assert!(
            t.core
                .list_dictionary(k, true)
                .await?
                .iter()
                .any(|i| i.id == charger),
            "{}",
            t.label
        );
        assert_eq!(count_audit(&t.core, "dictionary.merged").await, 0);
    }
    Ok(())
}

/// В полях-списках запятая разделяет значения: значение списка с запятой при переименовании
/// разрезало бы элементы в заказах. Проверяется только новое значение.
#[tokio::test]
async fn list_values_refuse_a_comma_on_add_and_rename() -> Result<(), CoreError> {
    for t in cores().await {
        for kind in [
            DictionaryKind::Completeness,
            DictionaryKind::Condition,
            DictionaryKind::Malfunction,
            DictionaryKind::WorkDone,
        ] {
            assert_validation(
                t.core
                    .add_dictionary_item(&admin(), kind, "Чехол, зарядка")
                    .await,
                &[("value", "comma")],
            );
        }
        let k = DictionaryKind::Completeness;
        let cover = item_id(&t.core, k, "Чехол").await;
        assert_validation(
            t.core
                .update_dictionary_item(&admin(), cover, crate::common::vpatch("Чехол,стекло"))
                .await,
            &[("value", "comma")],
        );
        assert_validation(
            t.core
                .rename_dictionary_item_everywhere(&admin(), cover, rename("Чехол, стекло", true))
                .await,
            &[("value", "comma")],
        );
        // Не списки: запятая допустима.
        t.core
            .add_dictionary_item(&admin(), DictionaryKind::Brand, "Acme, Inc.")
            .await?;
        // Старое значение с запятой (из MyWork 2) не мешает: архивируется, переименовывается
        // без запятой и вливается.
        let legacy = insert_item_directly(&t, k, "Сумка, ремень").await;
        t.core
            .update_dictionary_item(
                &admin(),
                legacy,
                mw_core::DictionaryItemPatch {
                    archived: Some(true),
                    ..Default::default()
                },
            )
            .await?;
        t.core
            .update_dictionary_item(&admin(), legacy, crate::common::vpatch("Сумка"))
            .await?;
        let other = insert_item_directly(&t, k, "Сумка, плёнка").await;
        t.core
            .merge_dictionary_items(&admin(), k, merge(legacy, &[other]))
            .await?;
        assert_eq!(
            count_audit(&t.core, "dictionary.merged").await,
            1,
            "{}",
            t.label
        );
    }
    Ok(())
}

#[tokio::test]
async fn same_value_rename_aligns_spelling_in_lists_and_in_clients() -> Result<(), CoreError> {
    for t in cores().await {
        // Список: «чехол» и «ЗАРЯДКА» приводятся к справочнику, чужие элементы и порядок остаются.
        let w = order_with(&t, |o| o.completeness = "зарядка,  ЧЕХОЛ , кабель".into()).await;
        let id = item_id(&t.core, DictionaryKind::Completeness, "Чехол").await;
        let r = t
            .core
            .rename_dictionary_item_everywhere(&admin(), id, rename("Чехол", true))
            .await?;
        assert_eq!(r.records_changed, 1, "{}", t.label);
        let after = reload(&t, &w).await;
        assert_eq!(
            (after.completeness.as_str(), after.version),
            ("зарядка, Чехол, кабель", w.version + 1),
            "{}",
            t.label
        );

        // Клиенты («Откуда узнали»): один пробел внутри значения — тоже расхождение лишь написания.
        let source = item_id(&t.core, DictionaryKind::ClientSource, "Авито").await;
        let client = t
            .core
            .create_client(
                &admin(),
                NewClient {
                    full_name: "Клиент Авито".into(),
                    phones: phones(&["+7 921 000-00-09"]),
                    source: "авито".into(),
                    ..Default::default()
                },
            )
            .await?;
        let r = t
            .core
            .rename_dictionary_item_everywhere(&admin(), source, rename("Авито", true))
            .await?;
        assert_eq!(r.records_changed, 1, "{}", t.label);
        let after = t.core.get_client(&admin(), client.id).await?;
        assert_eq!(after.source.as_deref(), Some("Авито"), "{}", t.label);
        assert_eq!(after.version, client.version + 1);
    }
    Ok(())
}

#[tokio::test]
async fn multiline_usage_and_rewrite_respect_punctuation_and_layout() -> Result<(), CoreError> {
    for t in cores().await {
        let kind = DictionaryKind::Malfunction;
        let noise = t
            .core
            .add_dictionary_item(&admin(), kind, "Шумит")
            .await?
            .id;
        let order = order_with(&t, |o| {
            o.malfunction = "ШУМИТ.\r\n\r\nСкрипит,  Нет звука\nГудит., Цена 100 руб.".into();
        })
        .await;
        let usage = t.core.dictionary_usage(&admin(), kind).await?;
        assert!(
            usage.iter().any(|u| u.id == noise && u.count == 1),
            "{usage:?}"
        );
        let r = t
            .core
            .rename_dictionary_item_everywhere(&admin(), noise, rename("Гудит", true))
            .await?;
        assert_eq!(r.records_changed, 1);
        assert_eq!(
            reload(&t, &order).await.malfunction,
            "Гудит.\r\n\r\nСкрипит,  Нет звука\nЦена 100 руб."
        );

        let dotted = t
            .core
            .add_dictionary_item(&admin(), kind, "Гудит.")
            .await?
            .id;
        let usage = t.core.dictionary_usage(&admin(), kind).await?;
        assert!(usage.iter().any(|u| u.id == dotted && u.count == 1));
        assert!(!usage.iter().any(|u| u.id == noise));
        let r = t
            .core
            .rename_dictionary_item_everywhere(&admin(), noise, rename("Свистит", true))
            .await?;
        assert_eq!(r.records_changed, 0);

        let kind = DictionaryKind::WorkDone;
        let target = item_id(&t.core, kind, "Чистка").await;
        let source = item_id(&t.core, kind, "Диагностика").await;
        let order = reload(&t, &order).await;
        t.core
            .update_order(
                &admin(),
                order.id,
                order.version,
                OrderPatch {
                    work_done: Some("Диагностика.\nЧистка, Прошивка\r\nОстальное...".into()),
                    ..Default::default()
                },
            )
            .await?;
        let usage = t.core.dictionary_usage(&admin(), kind).await?;
        for id in [target, source] {
            assert!(usage.iter().any(|u| u.id == id && u.count == 1));
        }
        let r = t
            .core
            .merge_dictionary_items(&admin(), kind, merge(target, &[source]))
            .await?;
        assert_eq!(r.records_changed, 1);
        assert_eq!(
            reload(&t, &order).await.work_done,
            "Чистка.\nПрошивка\r\nОстальное..."
        );
    }
    Ok(())
}

#[tokio::test]
async fn multiline_labels_refuse_embedded_line_breaks() -> Result<(), CoreError> {
    for t in cores().await {
        for kind in [DictionaryKind::Malfunction, DictionaryKind::WorkDone] {
            assert_validation(
                t.core
                    .add_dictionary_item(&admin(), kind, "Шумит\nСвистит")
                    .await,
                &[("value", "line_break")],
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn multiline_rename_to_new_dotted_label_collapses_both_orders() -> Result<(), CoreError> {
    for t in cores().await {
        let source = t
            .core
            .add_dictionary_item(&admin(), DictionaryKind::Malfunction, "Шумит")
            .await?;
        let first = order_with(&t, |o| o.malfunction = "гудит.\nШумит".into()).await;
        let last = order_with(&t, |o| o.malfunction = "Шумит\nгудит.".into()).await;
        let r = t
            .core
            .rename_dictionary_item_everywhere(&admin(), source.id, rename("Гудит.", true))
            .await?;
        assert_eq!(r.records_changed, 2);
        assert_eq!(reload(&t, &first).await.malfunction, "гудит.");
        assert_eq!(reload(&t, &last).await.malfunction, "Гудит.");
    }
    Ok(())
}

#[tokio::test]
async fn multiline_legacy_label_remains_a_single_comma_delimited_item() -> Result<(), CoreError> {
    for t in cores().await {
        let kind = DictionaryKind::WorkDone;
        let legacy = insert_item_directly(&t, kind, "Чистка\nПрошивка").await;
        let clean = item_id(&t.core, kind, "Чистка").await;
        let flash = item_id(&t.core, kind, "Прошивка").await;
        let order = order_with(&t, |_| {}).await;
        t.core
            .update_order(
                &admin(),
                order.id,
                order.version,
                OrderPatch {
                    work_done: Some(
                        "Другое, чистка\r\nпрошивка, Диагностика\nЗамена дисплея".into(),
                    ),
                    ..Default::default()
                },
            )
            .await?;
        let usage = t.core.dictionary_usage(&admin(), kind).await?;
        assert!(
            usage.iter().any(|u| u.id == legacy && u.count == 1),
            "{usage:?}"
        );
        assert!(
            !usage.iter().any(|u| [clean, flash].contains(&u.id)),
            "{usage:?}"
        );
        let renamed = t
            .core
            .rename_dictionary_item_everywhere(&admin(), legacy, rename("Обслуживание", true))
            .await?;
        assert_eq!(renamed.records_changed, 1);
        assert_eq!(
            reload(&t, &order).await.work_done,
            "Другое, Обслуживание, Диагностика\nЗамена дисплея"
        );
    }
    Ok(())
}

#[tokio::test]
async fn part_type_rename_everywhere_rewrites_stock_items() -> Result<(), CoreError> {
    for t in cores().await {
        let make = async |part_type: &str| {
            t.core
                .create_stock_item(
                    &admin(),
                    NewStockItem {
                        part_type: part_type.into(),
                        model: "A52".into(),
                        ..Default::default()
                    },
                )
                .await
                .unwrap()
        };
        let upper = make("Дисплей").await;
        let lower = make("дисплей").await;
        let other = make("Аккумулятор").await;
        let gone = make("Дисплей").await;
        t.core
            .delete_stock_item(&admin(), gone.id, gone.version)
            .await?;
        // Заказ с тем же текстом в типе устройства тип запчасти не трогает.
        let order = order_with(&t, |o| o.device_type = "Дисплей".into()).await;

        let display = item_id(&t.core, DictionaryKind::PartType, "Дисплей").await;
        let r = t
            .core
            .rename_dictionary_item_everywhere(&admin(), display, rename("Экран", true))
            .await?;
        assert_eq!(
            (r.item.value.as_str(), r.records_changed),
            ("Экран", 2),
            "{}",
            t.label
        );
        let mut got = Vec::new();
        for it in [&upper, &lower, &other] {
            let now = t.core.get_stock_item(&admin(), it.id).await?;
            got.push((now.part_type, now.display_name, now.version));
        }
        assert_eq!(
            got,
            [
                ("Экран".to_owned(), "Экран A52".to_owned(), 2),
                ("Экран".to_owned(), "Экран A52".to_owned(), 2),
                ("Аккумулятор".to_owned(), "Аккумулятор A52".to_owned(), 1),
            ],
            "{}",
            t.label
        );
        assert_eq!(reload(&t, &order).await.version, order.version);
        let history = t
            .core
            .stock_item_history(&admin(), lower.id, PageRequest::default())
            .await?;
        let entry = &history.items[0];
        assert_eq!(
            (entry.action.as_str(), entry.summary.as_str()),
            ("stock.updated", "Изменено: тип запчасти (из справочника)"),
            "{}",
            t.label
        );
        assert_eq!(
            entry.details.as_ref().unwrap()["changes"],
            json!({ "part_type": ["дисплей", "Экран"] })
        );
        assert_eq!(count_audit(&t.core, "stock.updated").await, 2);
        let renamed = audit_details(&t.core, "dictionary.renamed").await;
        assert_eq!(renamed[0]["records_changed"], json!(2));
        let summary = crate::common::audit_json(&t.core, "dictionary.renamed").await;
        assert!(
            summary.starts_with(
                "Справочник «Типы запчастей»: «Дисплей» переименовано в «Экран», изменено позиций склада: 2"
            ),
            "{summary}"
        );
        // Поиск и сортировка — по новому наименованию.
        let found = t
            .core
            .list_stock(
                &admin(),
                &StockFilter {
                    query: "экран".into(),
                    ..Default::default()
                },
                50,
                0,
            )
            .await?;
        assert_eq!(
            found.items.iter().map(|i| i.id).collect::<Vec<_>>(),
            vec![upper.id, lower.id]
        );
        let usage = t
            .core
            .dictionary_usage(&admin(), DictionaryKind::PartType)
            .await?;
        assert!(usage.iter().any(|u| u.id == display && u.count == 2));
    }
    Ok(())
}

#[tokio::test]
async fn brand_preview_and_rewrite_include_secondary_pairs_and_merge_duplicates()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let id = item_id(c, DictionaryKind::Brand, "Samsung").await;
        let target = "Samsung Electronics";
        let pair = |brand: &str, model: &str| mw_core::StockCompatibleDevice {
            brand: brand.into(),
            model: model.into(),
        };
        let it = c
            .create_stock_item(
                &a,
                NewStockItem {
                    brand: target.into(),
                    model: "A52".into(),
                    compatibility: vec![
                        pair("Samsung", "A52"),
                        pair("samsung", "A53"),
                        pair(target, "a53"),
                        pair("Honor", "X9"),
                    ],
                    ..Default::default()
                },
            )
            .await?;
        let preview = c.dictionary_stock_preview(&a, id, target).await?;
        assert_eq!(preview.items.len(), 1);
        assert_eq!(preview.items[0].id, it.id);
        let result = c
            .rename_dictionary_item_everywhere(
                &a,
                id,
                DictionaryRename {
                    stock_preview: Some(preview.token),
                    ..rename(target, false)
                },
            )
            .await?;
        assert_eq!(result.stock_changed, 1);
        let now = c.get_stock_item(&a, it.id).await?;
        assert_eq!(now.version, 2);
        assert_eq!(now.brand, target);
        assert_eq!(
            now.compatibility,
            vec![pair(target, "A53"), pair("Honor", "X9")]
        );
        let history = audit_details(c, "stock.updated").await;
        assert_eq!(
            history[0]["changes"]["compatibility"],
            json!([it.compatibility, now.compatibility])
        );
    }
    Ok(())
}

#[tokio::test]
async fn shared_dictionary_stock_preview_is_exact_optional_and_checked_at_write()
-> Result<(), CoreError> {
    for t in cores().await {
        let kind = DictionaryKind::Brand;
        let id = item_id(&t.core, kind, "Samsung").await;
        let order = order_with(&t, |o| o.brand = "Samsung".into()).await;
        let make = async |brand: &str| {
            t.core
                .create_stock_item(
                    &admin(),
                    NewStockItem {
                        brand: brand.into(),
                        model: "A52".into(),
                        ..Default::default()
                    },
                )
                .await
        };
        let first = make("samsung").await?;
        let other = make("Samsung S").await?;
        let gone = make("Samsung").await?;
        t.core
            .delete_stock_item(&admin(), gone.id, gone.version)
            .await?;
        let settings = actor_with(&[Permission::SettingsManage]);
        let reader = actor_with(&[Permission::SettingsManage, Permission::StockView]);
        let target = "Samsung Electronics";
        assert!(matches!(
            t.core.dictionary_stock_preview(&settings, id, target).await,
            Err(CoreError::Forbidden(Permission::StockView))
        ));
        let preview = t.core.dictionary_stock_preview(&reader, id, target).await?;
        assert_eq!(preview.from, "Samsung");
        assert_eq!(preview.items.len(), 1);
        assert_eq!(preview.items[0].id, first.id);
        assert_eq!(preview.items[0].display_name, "samsung A52");
        let req = |token| DictionaryRename {
            stock_preview: Some(token),
            ..rename(target, true)
        };
        assert!(matches!(
            t.core
                .rename_dictionary_item_everywhere(&reader, id, req(preview.token.clone()))
                .await,
            Err(CoreError::Forbidden(Permission::StockEdit))
        ));
        let extra = make("Samsung").await?;
        assert_validation(
            t.core
                .rename_dictionary_item_everywhere(&admin(), id, req(preview.token))
                .await,
            &[("stock_preview", "stale")],
        );
        assert_eq!(reload(&t, &order).await.version, order.version);
        assert_eq!(
            t.core.get_stock_item(&admin(), first.id).await?.brand,
            "samsung"
        );
        let refreshed = t
            .core
            .dictionary_stock_preview(&admin(), id, target)
            .await?;
        assert_eq!(refreshed.items.len(), 2);
        let result = t
            .core
            .rename_dictionary_item_everywhere(&admin(), id, req(refreshed.token))
            .await?;
        assert_eq!((result.records_changed, result.stock_changed), (1, 2));
        assert_eq!(reload(&t, &order).await.brand, target);
        for before in [first, extra] {
            let item = t.core.get_stock_item(&admin(), before.id).await?;
            assert_eq!(item.brand, target);
            assert_eq!(item.display_name, "Samsung Electronics A52");
            assert_eq!(item.version, before.version + 1);
            let history = t
                .core
                .stock_item_history(&admin(), item.id, PageRequest::default())
                .await?;
            assert_eq!(history.items[0].summary, "Изменено: бренд (из справочника)");
        }
        assert_eq!(
            t.core.get_stock_item(&admin(), other.id).await?.brand,
            "Samsung S"
        );
        assert_eq!(
            audit_details(&t.core, "dictionary.renamed").await[0]["stock_changed"],
            2
        );
    }
    Ok(())
}

#[tokio::test]
async fn stock_and_orders_can_be_renamed_independently_for_shared_fields() -> Result<(), CoreError>
{
    for t in cores().await {
        let item = t
            .core
            .create_stock_item(
                &admin(),
                NewStockItem {
                    device_type: "Устройство X".into(),
                    color: "Цвет X".into(),
                    ..Default::default()
                },
            )
            .await?;
        let order = order_with(&t, |o| {
            o.device_type = "Устройство X".into();
            o.color = "Цвет X".into();
        })
        .await;
        for (kind, old, target) in [
            (DictionaryKind::DeviceType, "Устройство X", "Устройство Y"),
            (DictionaryKind::Color, "Цвет X", "Цвет Y"),
        ] {
            let id = t.core.add_dictionary_item(&admin(), kind, old).await?.id;
            let preview = t
                .core
                .dictionary_stock_preview(&admin(), id, target)
                .await?;
            let result = t
                .core
                .rename_dictionary_item_everywhere(
                    &admin(),
                    id,
                    DictionaryRename {
                        stock_preview: Some(preview.token),
                        ..rename(target, false)
                    },
                )
                .await?;
            assert_eq!((result.records_changed, result.stock_changed), (0, 1));
            let plain = t
                .core
                .rename_dictionary_item_everywhere(&admin(), id, rename(old, true))
                .await?;
            assert_eq!(plain.stock_changed, 0);
        }
        assert_eq!(reload(&t, &order).await.version, order.version);
        assert_eq!(
            t.core.get_stock_item(&admin(), item.id).await?.display_name,
            "Устройство Y Цвет Y"
        );
    }
    Ok(())
}

#[tokio::test]
async fn rename_in_orders_uses_bounded_queries() -> Result<(), CoreError> {
    use mw_db::entity::{audit_log, order};
    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
    use std::collections::HashSet;
    let mut measurements = Vec::new();
    for t in cores().await {
        let sample = order_with(&t, |n| n.brand = "samsung".into()).await;
        let other = order_with(&t, |n| n.brand = "Apple".into()).await;
        let mut changed: HashSet<_> = crate::common::copy_orders(&t, sample.id, 1199)
            .await
            .into_iter()
            .collect();
        changed.insert(sample.id);
        crate::common::copy_orders(&t, other.id, 1199).await;
        t.clock.advance(Duration::minutes(10));
        let id = item_id(&t.core, DictionaryKind::Brand, "Samsung").await;
        let (writer, log) = crate::common::logged_core(&t).await;
        log.take();
        let result = writer
            .rename_dictionary_item_everywhere(&admin(), id, rename("Samsung Electronics", true))
            .await?;
        let count = log.take().len();
        eprintln!("{} запросов на 1200 замен: {count}", t.label);
        measurements.push((t.label, count));
        assert_eq!(result.records_changed, 1200);
        let orders = order::Entity::find().all(t.core.db()).await?;
        assert_eq!(orders.len(), 2400);
        for row in orders {
            if changed.contains(&row.id) {
                assert_eq!(row.version, sample.version + 1);
                assert_eq!(row.updated_at, t.core.now());
                assert_eq!(row.brand, "Samsung Electronics");
                assert_eq!(row.brand_key, "samsung electronics");
                assert!(row.search_text.contains("samsung electronics"));
            } else {
                assert_eq!(row.version, other.version);
                assert_eq!(row.updated_at, other.updated_at);
                assert_eq!(row.brand, "Apple");
            }
        }
        let history = audit_log::Entity::find()
            .filter(audit_log::Column::Action.eq("order.updated"))
            .all(t.core.db())
            .await?;
        assert_eq!(history.len(), 1200);
        for row in history {
            assert!(changed.remove(&row.order_id.unwrap()));
            assert_eq!(row.client_id, Some(sample.client_id));
            assert_eq!(row.summary, "Изменено: бренд (из справочника)");
            let details: serde_json::Value =
                serde_json::from_str(row.details.as_deref().unwrap()).unwrap();
            assert_eq!(
                details,
                json!({"changes":{"brand":["samsung","Samsung Electronics"]}})
            );
        }
        assert!(changed.is_empty());
    }
    assert!(
        measurements.iter().all(|(_, n)| *n <= 60),
        "{measurements:?}"
    );
    Ok(())
}

#[tokio::test]
async fn batch_rename_preserves_validation_and_device_versions() -> Result<(), CoreError> {
    use mw_db::entity::{device, order, order_device};
    use mw_domain::money::Money;
    use sea_orm::EntityTrait;
    for t in cores().await {
        let o = order_with(&t, |_| {}).await;
        let db = t.core.db();
        let device_id = order_device::Entity::find_by_id(o.id)
            .one(db)
            .await?
            .unwrap()
            .device_id;
        let device_version = async || {
            device::Entity::find_by_id(device_id.clone())
                .one(db)
                .await
                .unwrap()
                .unwrap()
                .version
        };
        let version = device_version().await;
        let id = item_id(&t.core, DictionaryKind::Brand, "Samsung").await;
        for (price, valid) in [(200, false), (50, true)] {
            order::ActiveModel {
                id: Set(o.id),
                estimate_from: Set(Some(Money::from_rubles(price).kopecks())),
                estimate_to: Set(Some(Money::from_rubles(100).kopecks())),
                ..Default::default()
            }
            .update(db)
            .await?;
            let result = t
                .core
                .rename_dictionary_item_everywhere(
                    &admin(),
                    id,
                    rename("Samsung Electronics", true),
                )
                .await;
            if valid {
                assert_eq!(result?.records_changed, 1);
                assert_eq!(device_version().await, version + 1);
            } else {
                assert_validation(result, &[("estimate_to", "estimate_range")]);
                assert_eq!(device_version().await, version);
                assert_eq!(reload(&t, &o).await.version, o.version);
            }
        }
    }
    Ok(())
}

#[tokio::test]
async fn part_type_rewrite_requires_stock_rights() -> Result<(), CoreError> {
    use Permission::{SettingsManage, StockEdit, StockView};
    for t in cores().await {
        let core = &t.core;
        let kind = DictionaryKind::PartType;
        let source = item_id(core, kind, "Дисплей").await;
        let target = item_id(core, kind, "Аккумулятор").await;
        let item = core
            .create_stock_item(
                &admin(),
                NewStockItem {
                    part_type: "Дисплей".into(),
                    model: "А1".into(),
                    ..Default::default()
                },
            )
            .await?;
        for (permissions, missing) in [
            (&[SettingsManage][..], StockView),
            (&[SettingsManage, StockView], StockEdit),
        ] {
            let who = actor_with(permissions);
            assert!(
                matches!(core.rename_dictionary_item_everywhere(&who,source,rename("Экран",true)).await,Err(CoreError::Forbidden(p)) if p==missing)
            );
            assert!(
                matches!(core.merge_dictionary_items(&who,kind,merge(target,&[source])).await,Err(CoreError::Forbidden(p)) if p==missing)
            );
        }
        let editor = actor_with(&[SettingsManage]);
        core.rename_dictionary_item_everywhere(&editor, source, rename("Экран", false))
            .await?;
        core.merge_dictionary_items(
            &editor,
            kind,
            DictionaryMerge {
                in_orders: false,
                ..merge(target, &[source])
            },
        )
        .await?;
        let kept = core.get_stock_item(&admin(), item.id).await?;
        assert_eq!(kept.part_type, "Дисплей");
        assert_eq!(kept.version, item.version);
    }
    Ok(())
}
