#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common::{actor_with, admin, assert_validation, cores, count_audit, sample_new_order};
use mw_core::{
    CatalogUsage, ClientPartInfo, Core, CoreError, DictionaryItemPatch, NewClient, NewOrder,
};
use mw_domain::dictionary::DictionaryKind;
use mw_domain::permission::Permission;

async fn order_with(core: &Core, f: impl FnOnce(&mut NewOrder)) -> i64 {
    let mut new = sample_new_order();
    f(&mut new);
    core.create_order(&admin(), new).await.unwrap().id
}

async fn delete(core: &Core, id: i64) {
    let o = core.get_order(&admin(), id).await.unwrap();
    core.delete_order(&admin(), id, o.version).await.unwrap();
}

async fn order_with_work(
    core: &Core,
    device_type: &str,
    work_done: &str,
) -> Result<i64, CoreError> {
    let order = core
        .create_order(
            &admin(),
            NewOrder {
                device_type: device_type.into(),
                ..sample_new_order()
            },
        )
        .await?;
    core.update_order(
        &admin(),
        order.id,
        order.version,
        mw_core::OrderPatch {
            work_done: Some(work_done.into()),
            ..Default::default()
        },
    )
    .await?;
    Ok(order.id)
}

async fn item_id(core: &Core, kind: DictionaryKind, value: &str) -> i64 {
    let items = core.list_dictionary(kind, true).await.unwrap();
    items
        .iter()
        .find(|i| i.value == value)
        .unwrap_or_else(|| panic!("нет значения {value}"))
        .id
}

fn usage(list: &[CatalogUsage]) -> Vec<(i64, u64)> {
    list.iter().map(|u| (u.id, u.count)).collect()
}

#[tokio::test]
async fn archived_items_hidden_by_default() -> Result<(), CoreError> {
    for t in cores().await {
        let apple = item_id(&t.core, DictionaryKind::Brand, "Apple").await;
        let archive = DictionaryItemPatch {
            archived: Some(true),
            ..Default::default()
        };
        let item = t
            .core
            .update_dictionary_item(&admin(), apple, archive.clone())
            .await?;
        assert!(item.archived, "{}", t.label);
        let visible = t.core.list_dictionary(DictionaryKind::Brand, false).await?;
        assert!(visible.iter().all(|i| i.id != apple), "{}", t.label);
        let all = t.core.list_dictionary(DictionaryKind::Brand, true).await?;
        assert!(all.iter().any(|i| i.id == apple && i.archived));
        assert_eq!(count_audit(&t.core, "dictionary.archived").await, 1);
        // повтор — без изменений и без записи
        t.core
            .update_dictionary_item(&admin(), apple, archive)
            .await?;
        assert_eq!(count_audit(&t.core, "dictionary.archived").await, 1);
        let back = t
            .core
            .update_dictionary_item(
                &admin(),
                apple,
                DictionaryItemPatch {
                    archived: Some(false),
                    ..Default::default()
                },
            )
            .await?;
        assert!(!back.archived);
        assert_eq!(count_audit(&t.core, "dictionary.restored").await, 1);
    }
    Ok(())
}

#[tokio::test]
async fn update_dictionary_item_value_rules() -> Result<(), CoreError> {
    for t in cores().await {
        let items = t.core.list_dictionary(DictionaryKind::Brand, true).await?;
        let (a, b) = (&items[0], &items[1]);
        let dup = t
            .core
            .update_dictionary_item(
                &admin(),
                a.id,
                DictionaryItemPatch {
                    value: Some(b.value.to_uppercase()),
                    ..Default::default()
                },
            )
            .await;
        assert_validation(dup, &[("value", "duplicate")]);
        let same = t
            .core
            .update_dictionary_item(
                &admin(),
                a.id,
                DictionaryItemPatch {
                    value: Some(format!(" {} ", a.value)),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(&same, a);
        assert_eq!(count_audit(&t.core, "dictionary.renamed").await, 0);
        let renamed = t
            .core
            .update_dictionary_item(
                &admin(),
                a.id,
                DictionaryItemPatch {
                    value: Some("Новое".into()),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(renamed.value, "Новое");
        assert_eq!(count_audit(&t.core, "dictionary.renamed").await, 1);
        assert!(matches!(
            t.core
                .update_dictionary_item(&admin(), 999_999, DictionaryItemPatch::default())
                .await,
            Err(CoreError::NotFound { .. })
        ));
    }
    Ok(())
}

#[tokio::test]
async fn dictionary_usage_whole_value_ignores_case_and_deleted() -> Result<(), CoreError> {
    for t in cores().await {
        order_with(&t.core, |o| o.brand = "Samsung".into()).await;
        order_with(&t.core, |o| o.brand = "samsung".into()).await;
        order_with(&t.core, |o| o.brand = "Apple".into()).await;
        let gone = order_with(&t.core, |o| o.brand = "Samsung".into()).await;
        delete(&t.core, gone).await;
        let samsung = item_id(&t.core, DictionaryKind::Brand, "Samsung").await;
        let apple = item_id(&t.core, DictionaryKind::Brand, "Apple").await;
        let got = t
            .core
            .dictionary_usage(&admin(), DictionaryKind::Brand)
            .await?;
        let mut expected = vec![(samsung, 2), (apple, 1)];
        expected.sort();
        let mut got = usage(&got);
        got.sort();
        assert_eq!(got, expected, "{}", t.label);
    }
    Ok(())
}

#[tokio::test]
async fn dictionary_usage_splits_lists_and_counts_order_once() -> Result<(), CoreError> {
    for t in cores().await {
        let cover = item_id(&t.core, DictionaryKind::Completeness, "Чехол").await;
        let charger = item_id(&t.core, DictionaryKind::Completeness, "Зарядка").await;
        order_with(&t.core, |o| o.completeness = "Чехол, зарядка".into()).await;
        order_with(&t.core, |o| o.completeness = "чехол".into()).await;
        order_with(&t.core, |o| o.completeness = "Чехол, чехол".into()).await;
        let got = t
            .core
            .dictionary_usage(&admin(), DictionaryKind::Completeness)
            .await?;
        let got: std::collections::HashMap<_, _> = usage(&got).into_iter().collect();
        assert_eq!(got.get(&cover), Some(&3), "{}", t.label);
        assert_eq!(got.get(&charger), Some(&1), "{}", t.label);
    }
    Ok(())
}

/// Повторы с разным регистром (из MyWork 2) — у каждого тот же счёт, а не только у последнего.
#[tokio::test]
async fn dictionary_usage_credits_every_case_duplicate() -> Result<(), CoreError> {
    use sea_orm::{ActiveModelTrait, NotSet, Set};
    for t in cores().await {
        let cover = item_id(&t.core, DictionaryKind::Completeness, "Чехол").await;
        let lower = mw_db::entity::dictionary_item::ActiveModel {
            id: NotSet,
            kind: Set(DictionaryKind::Completeness.as_str().to_owned()),
            value: Set("чехол".to_owned()),
            sort_order: Set(100),
            archived: Set(false),
        }
        .insert(t.core.db())
        .await
        .unwrap()
        .id;
        order_with(&t.core, |o| o.completeness = "Чехол, Зарядка".into()).await;
        order_with(&t.core, |o| o.completeness = "ЧЕХОЛ".into()).await;
        let got = t
            .core
            .dictionary_usage(&admin(), DictionaryKind::Completeness)
            .await?;
        let got: std::collections::HashMap<_, _> = usage(&got).into_iter().collect();
        assert_eq!(
            (got.get(&cover), got.get(&lower)),
            (Some(&2), Some(&2)),
            "{}",
            t.label
        );
    }
    Ok(())
}

/// Списки состояния, неисправностей и работ: каждое поле читается из своей колонки.
#[tokio::test]
async fn dictionary_usage_reads_condition_malfunction_and_work_done() -> Result<(), CoreError> {
    for t in cores().await {
        let id = order_with(&t.core, |o| {
            o.device_condition = "Царапины, сколы".into();
            o.malfunction = "не включается, Нет звука".into();
        })
        .await;
        let o = t.core.get_order(&admin(), id).await?;
        t.core
            .update_order(
                &admin(),
                id,
                o.version,
                mw_core::OrderPatch {
                    work_done: Some("Диагностика, чистка".into()),
                    ..Default::default()
                },
            )
            .await?;
        for (kind, values) in [
            (DictionaryKind::Condition, ["Царапины", "Сколы"]),
            (DictionaryKind::Malfunction, ["Не включается", "Нет звука"]),
            (DictionaryKind::WorkDone, ["Диагностика", "Чистка"]),
        ] {
            let mut expected = Vec::new();
            for v in values {
                expected.push((item_id(&t.core, kind, v).await, 1));
            }
            expected.sort();
            let mut got = usage(&t.core.dictionary_usage(&admin(), kind).await?);
            got.sort();
            assert_eq!(got, expected, "{}: {kind:?}", t.label);
        }
    }
    Ok(())
}

#[tokio::test]
async fn frequent_works_counts_orders_once_and_breaks_ties_in_catalog_order()
-> Result<(), CoreError> {
    for t in cores().await {
        let core = &t.core;
        let kind = DictionaryKind::WorkDone;
        let mut ids: Vec<_> = core
            .list_dictionary(kind, true)
            .await?
            .into_iter()
            .map(|i| i.id)
            .collect();
        ids.reverse();
        core.reorder_dictionary(&admin(), kind, &ids, None).await?;
        order_with_work(
            core,
            "Радиоприёмник",
            "Чистка, Диагностика, ДИАГНОСТИКА.\nдиагностика\r\nЗамена дисплея.\nЗамена аккумулятора, Замена разъема зарядки, Прошивка",
        )
        .await?;
        for _ in 0..2 {
            order_with_work(core, "радиоприемник", "Замена дисплея").await?;
        }
        order_with_work(core, "Радиоприёмник", "замена АККУМУЛЯТОРА.").await?;
        assert_eq!(
            core.frequent_works(&admin(), " РАДИОПРИЕМНИК ").await?,
            [
                "Замена дисплея",
                "Замена аккумулятора",
                "Прошивка",
                "Чистка",
                "Замена разъёма зарядки",
            ],
            "{}",
            t.label
        );
    }
    Ok(())
}

#[tokio::test]
async fn frequent_works_ignores_archives_deleted_orders_other_types_and_free_text()
-> Result<(), CoreError> {
    for t in cores().await {
        let core = &t.core;
        order_with_work(
            core,
            "Телефон",
            "Прошивка, Чистка платы, Произвольный текст",
        )
        .await?;
        order_with_work(core, "Телефон с кнопками", "Диагностика").await?;
        let gone = order_with_work(core, "Телефон", "Замена дисплея").await?;
        delete(core, gone).await;
        let id = item_id(core, DictionaryKind::WorkDone, "Прошивка").await;
        core.update_dictionary_item(
            &admin(),
            id,
            DictionaryItemPatch {
                archived: Some(true),
                ..Default::default()
            },
        )
        .await?;
        for ty in ["Телефон", "Ноутбук", "  "] {
            assert!(
                core.frequent_works(&admin(), ty).await?.is_empty(),
                "{}: {ty}",
                t.label
            );
        }
    }
    Ok(())
}

// Многострочные названия и дубли регистра могли попасть в справочник при импорте.
async fn insert_legacy_work(core: &Core, name: &str) -> Result<(), CoreError> {
    use sea_orm::{ActiveModelTrait, NotSet, Set};
    mw_db::entity::dictionary_item::ActiveModel {
        id: NotSet,
        kind: Set(DictionaryKind::WorkDone.as_str().to_owned()),
        value: Set(name.to_owned()),
        sort_order: Set(100),
        archived: Set(false),
    }
    .insert(core.db())
    .await?;
    Ok(())
}

#[tokio::test]
async fn frequent_works_preserves_legacy_labels_and_deduplicates_names() -> Result<(), CoreError> {
    for t in cores().await {
        let core = &t.core;
        insert_legacy_work(core, "Чистка\nПрошивка").await?;
        insert_legacy_work(core, "диагностика").await?;
        order_with_work(core, "Телефон", "чистка\r\nпрошивка, Диагностика.").await?;
        for permission in [
            Permission::SettingsManage,
            Permission::OrdersCreate,
            Permission::OrdersEdit,
        ] {
            assert_eq!(
                core.frequent_works(&actor_with(&[permission]), "Телефон")
                    .await?,
                ["Диагностика", "Чистка\nПрошивка"],
                "{}: {permission:?}",
                t.label
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn frequent_works_matches_the_longest_legacy_work_between_lines() -> Result<(), CoreError> {
    for t in cores().await {
        let core = &t.core;
        let kind = DictionaryKind::WorkDone;
        insert_legacy_work(core, "Чистка\nПрошивка").await?;
        insert_legacy_work(core, "Чистка\nПрошивка\nЗамена дисплея").await?;
        order_with_work(core, "Телефон", "Диагностика\nЧистка\nПрошивка").await?;
        // У прежнего маршрута статистики только целый пункт между запятыми считается единым.
        let mut expected = Vec::new();
        for name in ["Диагностика", "Чистка", "Прошивка"] {
            expected.push((item_id(core, kind, name).await, 1));
        }
        expected.sort();
        assert_eq!(
            usage(&core.dictionary_usage(&admin(), kind).await?),
            expected
        );
        assert_eq!(
            core.frequent_works(&admin(), "Телефон").await?,
            ["Диагностика", "Чистка\nПрошивка"],
            "{}",
            t.label
        );
        order_with_work(
            core,
            "Планшет",
            "Диагностика\r\nЧИСТКА\rпрошивка\nЗамена дисплея\nЗамена аккумулятора",
        )
        .await?;
        assert_eq!(
            core.frequent_works(&admin(), "Планшет").await?,
            [
                "Диагностика",
                "Замена аккумулятора",
                "Чистка\nПрошивка\nЗамена дисплея"
            ],
            "{}",
            t.label
        );
    }
    Ok(())
}

#[tokio::test]
async fn dictionary_usage_counts_clients_for_source() -> Result<(), CoreError> {
    for t in cores().await {
        for (i, source) in ["Интернет", "интернет", "Авито"].into_iter().enumerate()
        {
            t.core
                .create_client(
                    &admin(),
                    NewClient {
                        full_name: format!("Клиент {i}"),
                        phones: crate::common::phones(&[&format!("+7 921 000-00-0{i}")]),
                        source: source.into(),
                        ..Default::default()
                    },
                )
                .await?;
        }
        let ad = item_id(&t.core, DictionaryKind::ClientSource, "Интернет").await;
        let got = t
            .core
            .dictionary_usage(&admin(), DictionaryKind::ClientSource)
            .await?;
        let got: std::collections::HashMap<_, _> = usage(&got).into_iter().collect();
        assert_eq!(got.get(&ad), Some(&2), "{}", t.label);
    }
    Ok(())
}

#[tokio::test]
async fn warranty_usage_uses_warranty_text() -> Result<(), CoreError> {
    for t in cores().await {
        order_with(&t.core, |o| o.warranty = "30 дней".into()).await;
        let id = item_id(&t.core, DictionaryKind::Warranty, "30 дней").await;
        let got = t
            .core
            .dictionary_usage(&admin(), DictionaryKind::Warranty)
            .await?;
        assert_eq!(usage(&got), vec![(id, 1)], "{}", t.label);
    }
    Ok(())
}

/// Типы запчастей считаются по живым позициям склада, без учёта регистра.
#[tokio::test]
async fn part_type_usage_counts_live_stock_items() -> Result<(), CoreError> {
    use mw_db::entity::stock_item;
    use sea_orm::{ActiveModelTrait, Set};
    for t in cores().await {
        let at = t.core.now();
        for (part_type, deleted) in [("Дисплей", false), ("дисплей", false), ("Дисплей", true)]
        {
            stock_item::ActiveModel {
                part_type: Set(part_type.to_owned()),
                created_at: Set(at),
                updated_at: Set(at),
                deleted_at: Set(deleted.then_some(at)),
                ..Default::default()
            }
            .insert(t.core.db())
            .await
            .unwrap();
        }
        let display = item_id(&t.core, DictionaryKind::PartType, "Дисплей").await;
        let got = t
            .core
            .dictionary_usage(&admin(), DictionaryKind::PartType)
            .await?;
        assert_eq!(usage(&got), vec![(display, 2)], "{}", t.label);
        // Заказы типы запчастей не используют.
        order_with(&t.core, |o| o.device_type = "Дисплей".into()).await;
        let got = t
            .core
            .dictionary_usage(&admin(), DictionaryKind::PartType)
            .await?;
        assert_eq!(usage(&got), vec![(display, 2)], "{}", t.label);
    }
    Ok(())
}

#[tokio::test]
async fn status_and_service_point_usage() -> Result<(), CoreError> {
    for t in cores().await {
        let sp = t.core.list_service_points(true).await?;
        let sp_id = match sp.first() {
            Some(p) => p.id,
            None => t.core.create_service_point(&admin(), "Центр").await?.id,
        };
        order_with(&t.core, |o| o.service_point_id = Some(sp_id)).await;
        order_with(&t.core, |o| o.service_point_id = Some(sp_id)).await;
        order_with(&t.core, |_| {}).await;
        let gone = order_with(&t.core, |o| o.service_point_id = Some(sp_id)).await;
        delete(&t.core, gone).await;
        let points = t.core.service_point_usage(&admin()).await?;
        assert_eq!(usage(&points), vec![(sp_id, 2)], "{}", t.label);
        let statuses = t.core.status_usage(&admin()).await?;
        assert_eq!(statuses.len(), 1, "{}", t.label);
        assert_eq!(statuses[0].count, 3, "{}", t.label);
    }
    Ok(())
}

#[tokio::test]
async fn next_order_number_reads_the_sequence() -> Result<(), CoreError> {
    for t in cores().await {
        t.core.set_next_order_number(&admin(), 500).await?;
        assert_eq!(
            t.core.next_order_number(&admin()).await?,
            500,
            "{}",
            t.label
        );
        order_with(&t.core, |_| {}).await;
        assert_eq!(
            t.core.next_order_number(&admin()).await?,
            501,
            "{}",
            t.label
        );
    }
    Ok(())
}

#[tokio::test]
async fn new_reads_need_settings_manage() -> Result<(), CoreError> {
    for t in cores().await {
        let clerk = actor_with(&[Permission::OrdersCreate]);
        let forbidden = |r: Result<(), CoreError>| matches!(r, Err(CoreError::Forbidden(_)));
        assert!(forbidden(t.core.status_usage(&clerk).await.map(drop)));
        assert!(forbidden(
            t.core.service_point_usage(&clerk).await.map(drop)
        ));
        assert!(forbidden(t.core.next_order_number(&clerk).await.map(drop)));
        assert!(forbidden(t.core.about_totals(&clerk).await.map(drop)));
        assert!(forbidden(
            t.core
                .update_dictionary_item(&clerk, 1, DictionaryItemPatch::default())
                .await
                .map(drop)
        ));
    }
    Ok(())
}

/// Приём ставит частые значения «Комплектности» и «Состояния» первыми: счёт нужен и без
/// `settings_manage` — тому, кто принимает или правит заказы.
#[tokio::test]
async fn an_intake_clerk_can_read_usage_counts() -> Result<(), CoreError> {
    for t in cores().await {
        let cover = item_id(&t.core, DictionaryKind::Completeness, "Чехол").await;
        order_with(&t.core, |o| o.completeness = "Чехол, Зарядка".into()).await;
        order_with(&t.core, |o| o.completeness = "чехол".into()).await;
        for permission in [Permission::OrdersCreate, Permission::OrdersEdit] {
            let clerk = actor_with(&[permission]);
            let got = t
                .core
                .dictionary_usage(&clerk, DictionaryKind::Completeness)
                .await?;
            let got: std::collections::HashMap<_, _> = usage(&got).into_iter().collect();
            assert_eq!(got.get(&cover), Some(&2), "{}: {permission:?}", t.label);
        }
    }
    Ok(())
}

#[tokio::test]
async fn usage_counts_need_settings_intake_or_edit() -> Result<(), CoreError> {
    for t in cores().await {
        // Все права, кроме трёх нужных.
        let others: Vec<Permission> = Permission::ALL
            .into_iter()
            .filter(|p| {
                ![
                    Permission::SettingsManage,
                    Permission::OrdersCreate,
                    Permission::OrdersEdit,
                ]
                .contains(p)
            })
            .collect();
        let r = t
            .core
            .dictionary_usage(&actor_with(&others), DictionaryKind::Completeness)
            .await;
        assert!(matches!(
            t.core.frequent_works(&actor_with(&others), "Телефон").await,
            Err(CoreError::Forbidden(Permission::SettingsManage))
        ));
        assert!(
            matches!(r, Err(CoreError::Forbidden(Permission::SettingsManage))),
            "{}: {r:?}",
            t.label
        );
    }
    Ok(())
}

#[tokio::test]
async fn client_part_waiting_received_and_removed_are_atomic() -> Result<(), CoreError> {
    use mw_core::{DictionaryRename, OrderPatch};

    let part = |name: &str, pending| ClientPartInfo {
        name: name.into(),
        pending,
    };
    let change = |info| OrderPatch {
        client_part_info: Some(info),
        ..Default::default()
    };
    let waiting = || change(Some(part(" Дисплей ", true)));
    for t in cores().await {
        let core = &t.core;
        let editor = actor_with(&[Permission::OrdersEdit]);
        let id = order_with(core, |o| o.need_parts = true).await;
        let initial = core.get_order(&admin(), id).await?;
        assert!(matches!(
            core.update_order(&actor_with(&[]), id, initial.version, waiting())
                .await,
            Err(CoreError::Forbidden(Permission::OrdersEdit))
        ));
        let order = core
            .update_order(&editor, id, initial.version, waiting())
            .await?;
        assert_eq!(order.client_part, None);
        assert_eq!(order.client_part_info, Some(part("Дисплей", true)));
        assert_eq!(order.version, initial.version + 1);
        assert_eq!(
            core.update_order(&editor, id, initial.version, waiting())
                .await?,
            order
        );
        assert_eq!(count_audit(core, "order.updated").await, 1);
        assert!(matches!(
            core.update_order(&editor, id, initial.version, change(None))
                .await,
            Err(CoreError::Conflict { .. })
        ));
        let kind = DictionaryKind::ClientPart;
        let display = item_id(core, kind, "Дисплей").await;
        assert_eq!(
            usage(&core.dictionary_usage(&admin(), kind).await?),
            [(display, 1)]
        );
        core.rename_dictionary_item_everywhere(
            &admin(),
            display,
            DictionaryRename {
                value: "Экран".into(),
                in_orders: true,
                stock_preview: None,
            },
        )
        .await?;
        let renamed = core.get_order(&admin(), id).await?;
        assert_eq!(renamed.client_part, None);
        assert_eq!(renamed.client_part_info, Some(part("Экран", true)));
        let received = core
            .update_order(
                &editor,
                id,
                renamed.version,
                change(Some(part("Экран", false))),
            )
            .await?;
        assert_eq!(received.client_part.as_deref(), Some("Экран"));
        assert_eq!(received.version, renamed.version + 1);
        assert!(
            crate::common::audit_json(core, "order.updated")
                .await
                .contains("client_part_pending")
        );
        assert_eq!(received.warranty_term, initial.warranty_term);
        assert_eq!(received.status_id, initial.status_id);
        assert!(received.need_parts);
        assert!(core.list_order_parts(&admin(), id).await?.parts.is_empty());
        let mixed = OrderPatch {
            client_part: Some(None),
            ..change(None)
        };
        assert_validation(
            core.update_order(&editor, id, received.version, mixed)
                .await,
            &[("client_part_info", "invalid")],
        );
        let cleared = core
            .update_order(&editor, id, received.version, change(None))
            .await?;
        assert_eq!(cleared.client_part, None);
        assert_eq!(cleared.client_part_info, None);
        assert!(core.dictionary_usage(&admin(), kind).await?.is_empty());
        delete(core, id).await;
        assert_validation(
            core.update_order(&editor, id, cleared.version, waiting())
                .await,
            &[("id", "deleted")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn client_part_distinguishes_absent_unspecified_and_named() -> Result<(), CoreError> {
    use mw_core::OrderPatch;

    for t in cores().await {
        let kind = DictionaryKind::ClientPart;
        let display = item_id(&t.core, kind, "Дисплей").await;
        let id = order_with(&t.core, |o| o.client_part = Some(" Дисплей ".into())).await;
        let o = t.core.get_order(&admin(), id).await?;
        assert_eq!(o.client_part.as_deref(), Some("Дисплей"));
        let unnamed = order_with(&t.core, |o| o.client_part = Some("  ".into())).await;
        let received = t.core.get_order(&admin(), unnamed).await?;
        assert_eq!(
            received.client_part_info,
            Some(ClientPartInfo {
                name: String::new(),
                pending: false
            })
        );
        assert_eq!(received.client_part.as_deref(), Some(""));
        assert_eq!(
            usage(&t.core.dictionary_usage(&admin(), kind).await?),
            [(display, 1)]
        );
        let no_op = OrderPatch {
            client_part: Some(o.client_part.clone()),
            ..Default::default()
        };
        assert_eq!(t.core.update_order(&admin(), id, 0, no_op).await?, o);
        let clear: OrderPatch = serde_json::from_str(r#"{"client_part": null}"#).unwrap();
        let cleared = t.core.update_order(&admin(), id, o.version, clear).await?;
        assert_eq!(cleared.client_part, None);
        assert!(t.core.dictionary_usage(&admin(), kind).await?.is_empty());
    }
    Ok(())
}
