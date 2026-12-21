#![allow(clippy::unwrap_used)]
mod common;

use common::{
    actor_with, admin, cores, count_audit, ids, phones, set_search_text_directly,
    set_setting_directly, setting_value,
};
use mw_core::{Core, CoreError, NewClient, NewStockItem, SEARCH_INDEX_VERSION, StockFilter};
use mw_domain::permission::Permission;
use sea_orm::EntityTrait;
use serde_json::json;

#[tokio::test]
async fn international_phone_rebuilt_before_first_request() -> Result<(), CoreError> {
    use mw_db::entity::{client, client_phone};
    use sea_orm::{ActiveModelTrait, Set, sea_query::Expr};
    for t in cores().await {
        let us = common::country_phone("12025550143", "US");
        let c = t
            .core
            .create_client(
                &admin(),
                NewClient {
                    phones: vec![us.clone()],
                    ..Default::default()
                },
            )
            .await?;
        client::ActiveModel {
            id: Set(c.id),
            phone_key: Set("2025550143".into()),
            ..Default::default()
        }
        .update(t.core.db())
        .await?;
        client_phone::Entity::update_many()
            .col_expr(client_phone::Column::PhoneKey, Expr::value("2025550143"))
            .exec(t.core.db())
            .await?;
        set_setting_directly(&t.core, "search_index_version", json!(11)).await;
        let opened = Core::open(t.core.db().clone(), t.clock.clone(), "UTC").await?;
        let row = client::Entity::find_by_id(c.id)
            .one(opened.db())
            .await?
            .unwrap();
        assert_eq!(row.phone_key, us.key());
        assert_eq!(row.version, c.version);
        assert_eq!(opened.get_client(&admin(), c.id).await?.phones, [us]);
        assert_eq!(
            ids(opened
                .find_clients_by_phone(&admin(), "+12025550143")
                .await?),
            [c.id]
        );
        assert!(
            opened
                .find_clients_by_phone(&admin(), "+72025550143")
                .await?
                .is_empty()
        );
    }
    Ok(())
}

#[tokio::test]
async fn open_reindexes_when_version_differs() -> Result<(), CoreError> {
    for t in cores().await {
        let c = t
            .core
            .create_client(
                &admin(),
                NewClient {
                    full_name: "Пётр".into(),
                    phones: phones(&["8 911 765 43 21"]),
                    ..Default::default()
                },
            )
            .await?;
        set_search_text_directly(&t.core, c.id, "мусор").await;
        set_setting_directly(&t.core, "search_index_version", json!(1)).await;
        let reopened = Core::open(t.core.db().clone(), t.clock.clone(), "UTC").await?;
        assert_eq!(
            ids(reopened
                .find_clients(&admin(), "петр 911", 50, 0)
                .await?
                .items),
            vec![c.id],
            "{}",
            t.label
        );
        assert_eq!(
            common::setting_value(&reopened, "search_index_version").await,
            json!(SEARCH_INDEX_VERSION)
        );
    }
    Ok(())
}

#[tokio::test]
async fn decomposed_input_is_found_both_ways() -> Result<(), CoreError> {
    for t in cores().await {
        let c = t
            .core
            .create_client(
                &admin(),
                NewClient {
                    full_name: "Се\u{0308}мин".into(),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(
            ids(t.core.find_clients(&admin(), "Сёмин", 50, 0).await?.items),
            vec![c.id],
            "{}",
            t.label
        );
        assert_eq!(
            ids(t.core.find_clients(&admin(), "семин", 50, 0).await?.items),
            vec![c.id],
            "{}",
            t.label
        );
    }
    Ok(())
}

#[tokio::test]
async fn manual_reindex_needs_settings_right_and_audits() -> Result<(), CoreError> {
    for t in cores().await {
        assert!(matches!(
            t.core.reindex_search(&actor_with(&[])).await,
            Err(CoreError::Forbidden(Permission::SettingsManage))
        ));
        let stats = t.core.reindex_search(&admin()).await?;
        assert_eq!((stats.clients, stats.orders), (0, 0), "{}", t.label);
        assert_eq!(count_audit(&t.core, "search.reindexed").await, 1);
        assert_eq!(
            setting_value(&t.core, "search_index_version").await,
            json!(SEARCH_INDEX_VERSION),
            "{}",
            t.label
        );
    }
    Ok(())
}

#[tokio::test]
async fn partner_order_reindexes_previous_version_on_open() -> Result<(), CoreError> {
    use mw_db::entity::order;
    use sea_orm::{ActiveModelTrait, Set};
    for t in cores().await {
        let o =
            common::create_order_with(&t, |n| n.partner_order_number = Some("СЦ-007/26".into()))
                .await;
        order::ActiveModel {
            id: Set(o.id),
            partner_order_number_key: Set(String::new()),
            search_text: Set(String::new()),
            ..Default::default()
        }
        .update(t.core.db())
        .await
        .unwrap();
        set_setting_directly(&t.core, "search_index_version", json!(6)).await;
        let reopened = Core::open(t.core.db().clone(), t.clock.clone(), "UTC").await?;
        let row = order::Entity::find_by_id(o.id)
            .one(reopened.db())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.partner_order_number_key, "сц00726");
        assert!(row.search_text.contains("сц-007/26"));
        assert_eq!(row.version, o.version);
    }
    Ok(())
}

#[tokio::test]
async fn open_fills_order_sort_keys_of_old_rows() -> Result<(), CoreError> {
    for t in cores().await {
        let yozhikov = common::make_master(&t.core, "Ёжиков").await;
        let o = common::create_order_with(&t, |n| {
            n.brand = "Samsung".into();
            n.master_user_id = Some(yozhikov);
        })
        .await;
        common::set_order_keys_directly(&t, o.id, None, "").await;
        set_setting_directly(&t.core, "search_index_version", json!(2)).await;
        let reopened = Core::open(t.core.db().clone(), t.clock.clone(), "UTC").await?;
        let row = mw_db::entity::order::Entity::find_by_id(o.id)
            .one(reopened.db())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (
                row.brand_key.as_str(),
                row.master_key.as_str(),
                row.device_type_key.as_str()
            ),
            ("samsung", "ежиков", "телефон"),
            "{}",
            t.label
        );
        assert_eq!(row.model_key, "a52");
    }
    Ok(())
}

/// Портит индекс позиции склада в обход `Core` (имитация устаревших правил).
async fn spoil_stock_index(core: &Core, id: i64) {
    use sea_orm::{ActiveModelTrait, Set};
    mw_db::entity::stock_item::ActiveModel {
        id: Set(id),
        search_text: Set("мусор".into()),
        name_key: Set("мусор".into()),
        ..Default::default()
    }
    .update(core.db())
    .await
    .unwrap();
}

fn stock_query(q: &str) -> StockFilter {
    StockFilter {
        query: q.into(),
        ..Default::default()
    }
}

#[tokio::test]
async fn reindex_counts_stock_items() -> Result<(), CoreError> {
    for t in cores().await {
        let it = t
            .core
            .create_stock_item(
                &admin(),
                NewStockItem {
                    part_type: "Дисплей".into(),
                    brand: "Samsung".into(),
                    ..Default::default()
                },
            )
            .await?;
        let found = async |core: &Core| {
            core.list_stock(&admin(), &stock_query("дисплей samsung"), 50, 0)
                .await
                .unwrap()
                .items
                .into_iter()
                .map(|i| i.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(found(&t.core).await, vec![it.id], "{}", t.label);
        assert_eq!(t.core.reindex_search(&admin()).await?.stock_items, 0);

        spoil_stock_index(&t.core, it.id).await;
        assert!(found(&t.core).await.is_empty(), "{}", t.label);
        let stats = t.core.reindex_search(&admin()).await?;
        assert_eq!(
            (stats.clients, stats.orders, stats.stock_items),
            (0, 0, 1),
            "{}",
            t.label
        );
        assert_eq!(found(&t.core).await, vec![it.id]);
        let row = mw_db::entity::stock_item::Entity::find_by_id(it.id)
            .one(t.core.db())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.name_key, "дисплей samsung");
        assert_eq!(
            common::audit_details(&t.core, "search.reindexed").await[1],
            json!({ "clients": 0, "orders": 0, "stock_items": 1 })
        );

        // Индекс прежней версии (4 — без склада) пересчитывается при открытии.
        spoil_stock_index(&t.core, it.id).await;
        set_setting_directly(&t.core, "search_index_version", json!(4)).await;
        let reopened = Core::open(t.core.db().clone(), t.clock.clone(), "UTC").await?;
        assert_eq!(found(&reopened).await, vec![it.id], "{}", t.label);
        assert_eq!(
            setting_value(&reopened, "search_index_version").await,
            json!(SEARCH_INDEX_VERSION)
        );
    }
    Ok(())
}

#[tokio::test]
async fn long_legacy_stock_name_key_fits_the_index() -> Result<(), CoreError> {
    use mw_db::entity::stock_item;
    use sea_orm::ConnectionTrait;

    let model = long_model();
    for t in cores().await.into_iter().rev() {
        t.core
            .db()
            .execute_unprepared(&format!(
                "INSERT INTO stock_items (id, name, brand, model, created_at, updated_at)
             VALUES (9, '', 'Экран', '{model}', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)"
            ))
            .await?;
        set_setting_directly(&t.core, "search_index_version", json!(4)).await;
        let core = Core::open(t.core.db().clone(), t.clock.clone(), "UTC").await?;
        let row = stock_item::Entity::find_by_id(9)
            .one(core.db())
            .await?
            .unwrap();
        assert_eq!(row.name_key.chars().count(), 256, "{}", t.label);
        assert!(row.name.is_empty());
        assert_eq!(row.model, model);
        assert_eq!(row.model_key, model);
        assert!(row.search_text.contains(&model));
        let found = core
            .list_stock(&admin(), &stock_query(&model[11984..]), 50, 0)
            .await?;
        assert_eq!(found.items.len(), 1);
        assert_eq!(found.items[0].id, row.id);
    }
    Ok(())
}

// Повторяющаяся строка сожмётся и скроет ограничение индекса PostgreSQL.
fn long_model() -> String {
    (0u32..1500)
        .map(|i| format!("{:08x}", i.wrapping_mul(2654435761)))
        .collect()
}

#[tokio::test]
async fn long_legacy_stock_model_stays_searchable_after_import_and_transfer()
-> Result<(), CoreError> {
    use sea_orm::TransactionTrait;

    let model = long_model();
    for t in cores().await {
        let mut bundle = common::sample_bundle();
        bundle.stock.items[0].name.clear();
        bundle.stock.items[0].model.clone_from(&model);
        t.core
            .import_bundle(&admin(), bundle, mw_core::ImportMode::IntoEmpty)
            .await?;
        for (target, db) in mw_db::testing::all_backends_up_to(0).await {
            let tx = db.begin().await?;
            mw_db::transfer::copy_records(t.core.db(), &tx).await?;
            tx.commit().await?;
            let transferred = Core::open(db, t.clock.clone(), "UTC").await?;
            let found = transferred
                .list_stock(&admin(), &stock_query(&model[11984..]), 50, 0)
                .await?;
            assert_eq!(found.items.len(), 1, "{} → {target}", t.label);
            assert_eq!(found.items[0].model, model);
        }
    }
    Ok(())
}

/// Копии с одинаковым ФИО и телефоном. Последняя запись нужна для параллельной правки.
async fn sample_clients(t: &common::TestCore, count: usize) -> i64 {
    use mw_db::entity::{client, client_phone};
    use sea_orm::{IntoActiveModel, NotSet, Set};
    let db = t.core.db();
    let first = common::make_client(t, "Первое имя", &["8 921 765 43 21"]).await;
    let mut sample = client::Entity::find_by_id(first.id)
        .one(db)
        .await
        .unwrap()
        .unwrap()
        .into_active_model();
    sample.id = NotSet;
    sample.search_text = Set("мусор".into());
    let mut phone = client_phone::Entity::find()
        .one(db)
        .await
        .unwrap()
        .unwrap()
        .into_active_model();
    phone.id = NotSet;
    let mut last = first.id;
    for start in (1..count).step_by(200) {
        let n = (count - start).min(200);
        let ids = client::Entity::insert_many(std::iter::repeat_n(sample.clone(), n))
            .exec_with_returning_keys(db)
            .await
            .unwrap();
        client_phone::Entity::insert_many(ids.iter().map(|&id| client_phone::ActiveModel {
            client_id: Set(id),
            ..phone.clone()
        }))
        .exec(db)
        .await
        .unwrap();
        last = *ids.last().unwrap();
    }
    last
}

fn full_scans(log: &common::QueryLog) -> Vec<String> {
    let tables = [
        "orders",
        "clients",
        "client_phones",
        "stock_items",
        "stock_compatibility",
    ];
    log.take()
        .iter()
        .filter_map(|s| {
            let sql = &s.sql;
            if !sql.starts_with("SELECT") || sql.contains(" LIMIT ") || sql.contains(" IN (") {
                return None;
            }
            tables
                .iter()
                .find(|table| sql.contains(&format!("FROM \"{table}\"")))
                .map(|name| name.to_string())
        })
        .collect()
}

#[tokio::test]
async fn open_does_not_reindex() -> Result<(), CoreError> {
    let mut scans = Vec::new();
    for t in cores().await {
        let id = sample_clients(&t, 1200).await;
        let sample = common::make_order_for(&t, id).await;
        common::copy_orders(&t, sample.id, 1199).await;
        set_setting_directly(&t.core, "search_index_version", json!(SEARCH_INDEX_VERSION)).await;
        let (opened, log) = common::logged_core(&t).await;
        let rows = log.rows(t.core.db()).await;
        let all = full_scans(&log);
        eprintln!("{} open: {rows} rows, scans: {all:?}", t.label);
        if !all.is_empty() || rows >= 100 {
            scans.push((t.label, rows, all));
            continue;
        }
        assert_eq!(
            setting_value(&opened, "search_index_version").await,
            json!(SEARCH_INDEX_VERSION)
        );
        let client = mw_db::entity::client::Entity::find_by_id(id)
            .one(opened.db())
            .await?
            .unwrap();
        assert_eq!(client.search_text, "мусор");
    }
    assert!(scans.is_empty(), "{scans:?}");
    Ok(())
}

#[tokio::test]
async fn refresh_restores_phone_keys() -> Result<(), CoreError> {
    use mw_db::entity::{client, client_phone};
    use sea_orm::{ActiveModelTrait, Set, sea_query::Expr};
    for t in cores().await {
        let c = common::make_client(&t, "Телефоны", &["8 921 765 43 21", "+7 925 2345678"]).await;
        client::ActiveModel {
            id: Set(c.id),
            phone_key: Set("старый".into()),
            ..Default::default()
        }
        .update(t.core.db())
        .await?;
        client_phone::Entity::update_many()
            .col_expr(client_phone::Column::PhoneKey, Expr::value("старый"))
            .exec(t.core.db())
            .await?;
        set_setting_directly(&t.core, "search_index_version", json!(9)).await;
        let stats = t.core.refresh_search_index().await?.unwrap();
        let row = client::Entity::find_by_id(c.id)
            .one(t.core.db())
            .await?
            .unwrap();
        assert_eq!(row.phone_key, "9217654321", "{}", t.label);
        assert_eq!((row.version, row.updated_at), (c.version, c.updated_at));
        assert_eq!(stats.clients, 1);
        for query in ["+79217654321", "89252345678"] {
            assert_eq!(
                ids(t.core.find_clients_by_phone(&admin(), query).await?),
                vec![c.id]
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn refresh_reads_in_chunks() -> Result<(), CoreError> {
    for t in cores().await {
        let id = sample_clients(&t, 450).await;
        let sample = common::make_order_for(&t, id).await;
        common::copy_orders(&t, sample.id, 449).await;
        let stock = t
            .core
            .create_stock_item(
                &admin(),
                NewStockItem {
                    brand: "Samsung".into(),
                    model: "A505".into(),
                    compatibility: vec![mw_core::StockCompatibleDevice {
                        brand: "Honor".into(),
                        model: "X9".into(),
                    }],
                    ..Default::default()
                },
            )
            .await?;
        spoil_stock_index(&t.core, stock.id).await;
        let (opened, log) = common::logged_core(&t).await;
        set_setting_directly(&t.core, "search_index_version", json!(9)).await;
        log.take();
        let stats = opened.refresh_search_index().await?.unwrap();
        let all = full_scans(&log);
        assert!(all.is_empty(), "{} {all:?}", t.label);
        assert_eq!(
            (stats.clients, stats.orders, stats.stock_items),
            (449, 449, 1),
            "{}",
            t.label
        );
        assert_eq!(
            setting_value(&opened, "search_index_version").await,
            json!(SEARCH_INDEX_VERSION)
        );
        assert_eq!(opened.refresh_search_index().await?, None);
        let fresh = opened.reindex_search(&admin()).await?;
        assert_eq!((fresh.clients, fresh.orders, fresh.stock_items), (0, 0, 0));
    }
    Ok(())
}

#[tokio::test]
async fn refresh_keeps_a_concurrent_edit() -> Result<(), CoreError> {
    use sea_orm::{ActiveModelTrait, Set};
    for t in cores().await {
        let id = sample_clients(&t, 450).await;
        mw_db::entity::client::ActiveModel {
            id: Set(id),
            full_name: Set("Прежняя фамилия".into()),
            ..Default::default()
        }
        .update(t.core.db())
        .await?;
        set_setting_directly(&t.core, "search_index_version", json!(9)).await;
        let a = admin();
        let patch = mw_core::ClientPatch {
            full_name: Some("Новая фамилия".into()),
            ..Default::default()
        };
        let (refreshed, edited) = tokio::join!(
            biased;
            t.core.refresh_search_index(),
            t.core.update_client(&a,id,1,patch)
        );
        assert!(refreshed?.is_some());
        assert_eq!(edited?.version, 2);
        assert_eq!(
            ids(t.core.find_clients(&a, "новая", 50, 0).await?.items),
            vec![id]
        );
        assert!(
            t.core
                .find_clients(&a, "прежняя", 50, 0)
                .await?
                .items
                .is_empty()
        );
    }
    Ok(())
}

#[tokio::test]
async fn refresh_stops_on_shutdown() -> Result<(), CoreError> {
    for t in cores().await {
        sample_clients(&t, 2).await;
        set_setting_directly(&t.core, "search_index_version", json!(9)).await;
        assert!(
            t.core
                .wait_background(std::time::Duration::from_secs(2))
                .await
        );
        assert_eq!(t.core.refresh_search_index().await?, None);
        assert_eq!(
            setting_value(&t.core, "search_index_version").await,
            json!(9)
        );
        let opened = Core::open(t.core.db().clone(), t.clock.clone(), "UTC").await?;
        assert_eq!(opened.refresh_search_index().await?, None);
        assert_eq!(opened.reindex_search(&admin()).await?.clients, 0);
        assert_eq!(
            setting_value(&opened, "search_index_version").await,
            json!(SEARCH_INDEX_VERSION)
        );
    }
    Ok(())
}
