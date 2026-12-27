//! Подтвердить можно только проверенные строки, повтор возвращает тот же результат.
#![allow(clippy::unwrap_used)]

use crate::common::{
    actor_with, admin, assert_validation, audit_details, audit_entries, audit_json, catalog, cores,
    count_audit, create_order_with,
};
use mw_core::{
    Core, CoreError, NewOrderPart, NewStockCategory, NewStockItem, ServicePointPatch,
    StockCategoryPatch, StockEntryCommand, StockFilter, StockItemPatch, StockItemRef,
    StockLoadBatch, StockLoadBatchRow, StockLoadChoice, StockLoadField as Field, StockLoadInput,
    StockLoadItemChoice as Item, StockLoadOfferChoice as Offer, StockLoadOptions, StockLoadRow,
    StockLoadSummary, StockOfferLink, StockOfferPatch, StockReportFilter,
};
use mw_db::entity::{
    audit_log, cash_entry, legacy_import, legacy_row, stock_balance, stock_entry_request,
    stock_item, stock_offer, stock_operation,
};
use mw_db::ids::{IdTable, set_next_id};
use mw_domain::money::Money;
use mw_domain::permission::Permission::{StockCreate, StockEdit, StockView};
use sea_orm::{ActiveModelTrait, EntityTrait, PaginatorTrait, Set};
use serde_json::json;

fn row(source_row: u32, sku: &str, name: &str, price: &str) -> StockLoadRow {
    StockLoadRow {
        source_row,
        name: name.into(),
        sku: (!sku.is_empty()).then(|| sku.into()),
        price: (!price.is_empty()).then(|| price.into()),
        ..Default::default()
    }
}

fn choice(offer: Offer, stock: Item) -> Option<StockLoadChoice> {
    Some(StockLoadChoice {
        offer,
        stock,
        ..Default::default()
    })
}

fn input(rows: Vec<StockLoadRow>) -> StockLoadInput {
    StockLoadInput {
        options: StockLoadOptions {
            catalog: true,
            stock: true,
            supplier: "Вектор".into(),
            ..Default::default()
        },
        rows,
    }
}

async fn batch(c: &Core, key: &str, input: StockLoadInput) -> StockLoadBatch {
    let p = c.preview_stock_load(&admin(), input.clone()).await.unwrap();
    let rows: Vec<_> = input
        .rows
        .into_iter()
        .zip(p.rows)
        .filter_map(|(mut row, review)| {
            assert_eq!(review.source_row, row.source_row);
            row.choice = review.choice;
            Some(StockLoadBatchRow {
                row,
                token: review.token?,
            })
        })
        .collect();
    assert!(!rows.is_empty());
    StockLoadBatch {
        load_id: "group-id".into(),
        request_key: key.into(),
        batch_no: 1,
        batch_count: 1,
        options: input.options,
        acknowledged_import_id: None,
        rows,
    }
}

fn entry(key: &str) -> StockEntryCommand {
    StockEntryCommand {
        request_key: key.into(),
        item: NewStockItem {
            name: "Копия".into(),
            ..Default::default()
        },
        offer: None,
        purchase: None,
        acknowledged_import_id: None,
    }
}

async fn offer(c: &Core, id: i64) -> stock_offer::Model {
    stock_offer::Entity::find_by_id(id)
        .one(c.db())
        .await
        .unwrap()
        .unwrap()
}

async fn counts(c: &Core) -> Result<[u64; 5], CoreError> {
    Ok([
        stock_item::Entity::find().count(c.db()).await?,
        stock_offer::Entity::find().count(c.db()).await?,
        stock_balance::Entity::find().count(c.db()).await?,
        audit_log::Entity::find().count(c.db()).await?,
        stock_entry_request::Entity::find().count(c.db()).await?,
    ])
}

async fn stale(c: &Core, batch: StockLoadBatch, numbers: &[u32]) -> Result<(), CoreError> {
    let before = counts(c).await?;
    let changes = c.subscribe_stock_changes(&admin())?;
    let err = c.apply_stock_load(&admin(), batch).await.unwrap_err();
    let CoreError::Validation(errors) = err else {
        panic!("ожидался отказ повторной проверки: {err}")
    };
    assert_eq!(errors.len(), 1);
    let err = &errors[0];
    assert_eq!((err.field.as_str(), err.code.as_str()), ("rows", "stale"));
    let message = err.message.as_deref().unwrap();
    for n in numbers {
        assert!(message.contains(&n.to_string()), "{message}");
    }
    assert!(!message.contains("Тестовый маркер"));
    assert!(!message.contains("retry-key"));
    assert_eq!(counts(c).await?, before);
    assert!(!changes.has_changed().unwrap());
    Ok(())
}

#[tokio::test]
async fn apply_seven_rows() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        set_next_id(c.db(), IdTable::StockItems, 418).await?;
        let a = admin();
        let target = c
            .create_stock_item(
                &a,
                NewStockItem {
                    name: "Модуль Galaxy A52 OLED".into(),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(target.id, 418);
        let linked = c
            .create_stock_item(
                &a,
                NewStockItem {
                    name: "Дисплей Redmi Note 11".into(),
                    quantity: 4,
                    price: Money::from_kopecks(220_000),
                    ..Default::default()
                },
            )
            .await?;
        let order = create_order_with(&t, |_| {}).await;
        let parts = c
            .add_order_part(
                &a,
                order.id,
                NewOrderPart {
                    stock_item_id: linked.id,
                    quantity: 1,
                    service_point_id: Some(0),
                    request_key: "write-off".into(),
                },
            )
            .await?;
        let history = audit_entries(c, order.id).await;
        let linked = c.get_stock_item(&a, linked.id).await?;
        assert_eq!((linked.quantity, linked.price.kopecks()), (3, 220_000));
        let old = catalog::offer(c, "Вектор", Some(linked.id), false).await?;
        let old = c
            .update_stock_offer(
                &a,
                old.id,
                old.version,
                StockOfferPatch {
                    sku: Some("D-061".into()),
                    name: Some(linked.name.clone()),
                    price: Some(Some(Money::from_kopecks(230_000))),
                    ..Default::default()
                },
            )
            .await?;
        let point = c.create_service_point(&a, "Центр").await?.id;
        let category = c
            .create_stock_category(
                &a,
                NewStockCategory {
                    name: "Дисплеи".into(),
                    parent_id: None,
                },
            )
            .await?
            .id;
        let mut q = input(vec![
            row(2, "D-031", "Дисплей iPhone 13, чёрный", "3 250 ₽"),
            row(3, "D-032", "Дисплей iPhone 13, белый", "3 350 ₽"),
            row(4, "D-040", "Модуль Galaxy A52 OLED", "2 380 ₽"),
            row(5, "D-061", "Дисплей Redmi Note 11", "2 150 ₽"),
            row(6, "D-031", "Дисплей iPhone 13, чёрный", "3 250 ₽"),
            row(7, "D-075", "Дисплей Honor 50", "по запросу"),
            row(8, "D-082", "Дисплей Pixel 7 OLED", ""),
        ]);
        q.options.category_id = Some(category);
        q.options.service_point_id = Some(point);
        q.rows[1].choice = choice(Offer::Auto, Item::Skip);
        q.rows[2].choice = choice(
            Offer::Auto,
            Item::Link(StockItemRef {
                id: 418,
                version: target.version,
            }),
        );
        q.rows[3].choice = choice(Offer::Update(vec![Field::Price]), Item::Auto);
        let cmd = batch(c, "hidden-key", q).await;
        let cash = cash_entry::Entity::find().all(c.db()).await?;
        let report = c.stock_report(&a, &StockReportFilter::default()).await?;
        let changes = c.subscribe_stock_changes(&a)?;
        let result = c.apply_stock_load(&a, cmd).await?;
        assert!(changes.has_changed().unwrap());
        assert_eq!(
            result.summary,
            StockLoadSummary {
                selected: 5,
                insert_offers: 4,
                update_offers: 1,
                create_items: 2,
                link_existing: 1,
                ..Default::default()
            }
        );
        let rows = result.rows;
        assert_eq!(
            rows.iter().map(|r| r.source_row).collect::<Vec<_>>(),
            [2, 3, 4, 5, 8]
        );
        assert_eq!(rows[2].item_id, Some(418));
        assert_eq!(rows[1].item_id, None);
        assert_eq!(rows[3].item_id, None);
        assert_eq!(rows[3].offer_id, Some(old.id));
        for (r, (sku, price)) in rows.iter().zip([
            ("D-031", Some(325_000)),
            ("D-032", Some(335_000)),
            ("D-040", Some(238_000)),
            ("D-061", Some(215_000)),
            ("D-082", None),
        ]) {
            let saved = offer(c, r.offer_id.unwrap()).await;
            assert_eq!((saved.sku.as_str(), saved.price), (sku, price));
            assert_eq!(
                saved.stock_item_id,
                if sku == "D-061" {
                    Some(linked.id)
                } else {
                    r.item_id
                }
            );
        }
        for r in [&rows[0], &rows[4]] {
            let item = c.get_stock_item(&a, r.item_id.unwrap()).await?;
            assert_eq!(
                (
                    item.category_id,
                    item.price,
                    item.quantity,
                    item.restock_threshold
                ),
                (Some(category), Money::ZERO, 0, 0)
            );
            assert_eq!(item.balances[0].service_point_id, Some(point));
            assert!(item.places.is_empty() && item.compatibility.is_empty() && !item.needs_restock);
        }
        assert_eq!(c.get_stock_item(&a, linked.id).await?, linked);
        assert_eq!(c.get_stock_item(&a, 418).await?, target);
        assert_eq!(c.list_order_parts(&a, order.id).await?, parts);
        assert_eq!(audit_entries(c, order.id).await, history);
        assert_eq!(cash_entry::Entity::find().all(c.db()).await?, cash);
        assert_eq!(
            c.stock_report(&a, &StockReportFilter::default()).await?,
            report
        );
        assert_eq!(stock_operation::Entity::find().count(c.db()).await?, 0);
        assert_eq!(count_audit(c, "stock.offer_linked").await, 3);
        assert_eq!(count_audit(c, "stock.created").await, 4);
        let summaries = audit_details(c, "stock.load_applied").await;
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0]["load_id"], "group-id");
        assert_eq!(summaries[0]["batch_no"], 1);
        assert_eq!(summaries[0]["batch_count"], 1);
        assert_eq!(summaries[0]["summary"]["selected"], 5);
        let log = audit_json(c, "stock.load_applied").await;
        for s in ["hidden-key", "Дисплей", "D-031", "Вектор"] {
            assert!(!log.contains(s));
        }
    }
    Ok(())
}

#[tokio::test]
async fn stale_batch_rolls_back() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let target = catalog::item(c).await?;
        let mut q = input(vec![
            row(12, "a", "Тестовый маркер", "29"),
            row(499, "b", "Вторая", ""),
        ]);
        q.rows[1].choice = choice(
            Offer::Insert,
            Item::Link(StockItemRef {
                id: target,
                version: 1,
            }),
        );
        let cmd = batch(c, "retry-key", q).await;
        c.update_stock_item(
            &admin(),
            target,
            1,
            StockItemPatch {
                color: Some("Красный".into()),
                ..Default::default()
            },
        )
        .await?;
        stale(c, cmd, &[499]).await?;
        assert_eq!(stock_offer::Entity::find().count(c.db()).await?, 0);

        let p = c.create_service_point(&admin(), "Центр").await?.id;
        let cat = c
            .create_stock_category(
                &admin(),
                NewStockCategory {
                    name: "Цветные".into(),
                    parent_id: None,
                },
            )
            .await?
            .id;
        let mut q = input(vec![
            row(1, "a", "Деталь", ""),
            row(45, "b", "Тестовый маркер", "15"),
        ]);
        q.options.service_point_id = Some(p);
        q.rows[1].category_path = Some("Цветные".into());
        let cmd = batch(c, "retry-key", q).await;
        c.update_stock_category(
            &admin(),
            cat,
            1,
            StockCategoryPatch {
                name: Some("Новые".into()),
                ..Default::default()
            },
        )
        .await?;
        stale(c, cmd.clone(), &[45]).await?;
        c.update_service_point(
            &admin(),
            p,
            ServicePointPatch {
                archived: Some(true),
                ..Default::default()
            },
        )
        .await?;
        stale(c, cmd, &[1, 45]).await?;
        assert_eq!(stock_balance::Entity::find().count(c.db()).await?, 0);
    }
    Ok(())
}

#[tokio::test]
async fn hidden_and_linked_offers_cannot_be_taken_by_a_forged_command() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let saved = catalog::offer(c, "Вектор", None, false).await?;
        let target = catalog::item(c).await?;
        let mut q = input(vec![row(71, "0012", "Плата", "")]);
        q.rows[0].choice = choice(
            Offer::Skip,
            Item::Link(StockItemRef {
                id: target,
                version: 1,
            }),
        );
        let cmd = batch(c, "retry-key", q).await;
        c.set_stock_offer_link(
            &admin(),
            saved.id,
            StockOfferLink {
                version: saved.version,
                target: Some(StockItemRef {
                    id: target,
                    version: 1,
                }),
            },
        )
        .await?;
        stale(c, cmd.clone(), &[71]).await?;
        let linked = offer(c, saved.id).await;
        c.update_stock_offer(
            &admin(),
            saved.id,
            linked.version,
            StockOfferPatch {
                hidden: Some(true),
                ..Default::default()
            },
        )
        .await?;
        stale(c, cmd, &[71]).await?;
        assert_eq!(offer(c, saved.id).await.stock_item_id, Some(target));
        let mut stock = input(vec![row(2, "0012", "Другая", "")]);
        stock.options.catalog = false;
        let cmd = batch(c, "stock-only", stock).await;
        let result = c
            .apply_stock_load(&actor_with(&[StockView, StockCreate]), cmd)
            .await?;
        assert_eq!(result.rows[0].offer_id, None);
        assert!(result.rows[0].item_id.is_some());
        assert_eq!(offer(c, saved.id).await.stock_item_id, Some(target));
    }
    Ok(())
}

#[tokio::test]
async fn retry_after_lost_response() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let cmd = batch(
            c,
            "same-request",
            input(vec![row(6, "a", "Плата", "224"), row(8, "b", "Разъём", "")]),
        )
        .await;
        let (one, two) = tokio::join!(
            c.apply_stock_load(&a, cmd.clone()),
            c.apply_stock_load(&a, cmd.clone())
        );
        let result = one?;
        assert_eq!(result, two?);
        assert_eq!(count_audit(c, "stock.load_applied").await, 1);
        let item = result.rows[0].item_id.unwrap();
        c.update_stock_item(
            &a,
            item,
            1,
            StockItemPatch {
                color: Some("Белый".into()),
                ..Default::default()
            },
        )
        .await?;
        let old = offer(c, result.rows[0].offer_id.unwrap()).await;
        c.update_stock_offer(
            &a,
            old.id,
            old.version,
            StockOfferPatch {
                price: Some(None),
                ..Default::default()
            },
        )
        .await?;
        let before = counts(c).await?;
        let changes = c.subscribe_stock_changes(&a)?;
        assert_eq!(result, c.apply_stock_load(&a, cmd.clone()).await?);
        for i in 0..7 {
            let mut changed = cmd.clone();
            match i {
                0 => changed.rows.reverse(),
                1 => changed.load_id = "other".into(),
                2 => changed.batch_count = 2,
                3 => changed.acknowledged_import_id = Some(7),
                4 => changed.rows[0].token.push('a'),
                5 => changed.rows[0].row.name.push(' '),
                _ => changed.options.use_price = true,
            }
            assert_validation(
                c.apply_stock_load(&a, changed).await,
                &[("request_key", "duplicate")],
            );
        }
        assert_validation(
            c.create_stock_entry(&a, entry("same-request")).await,
            &[("request_key", "duplicate")],
        );
        assert_eq!(counts(c).await?, before);
        assert!(!changes.has_changed().unwrap());
        assert_eq!(before[0], 2);
        assert_eq!(before[1], 2);
        assert_eq!(before[4], 1);
        let receipt = stock_entry_request::Entity::find()
            .one(c.db())
            .await?
            .unwrap();
        assert_eq!(
            serde_json::from_str::<mw_core::StockLoadResult>(&receipt.result_json).unwrap(),
            result
        );
        assert!(!receipt.result_json.contains("Плата"));
    }
    Ok(())
}

#[tokio::test]
async fn point_zero_visibility() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let p = c.create_service_point(&admin(), "Центр").await?.id;
        for (id, key) in [(p, "Цветной"), (0, "Чёрный")] {
            let mut q = input(vec![row(5, "", key, "25,01")]);
            q.options.use_price = true;
            q.options.service_point_id = Some(id);
            q.options.catalog = false;
            let result = c
                .apply_stock_load(
                    &admin(),
                    batch(c, if id == 0 { "two" } else { "one" }, q).await,
                )
                .await?;
            let item = c
                .get_stock_item(&admin(), result.rows[0].item_id.unwrap())
                .await?;
            assert_eq!(item.price, Money::from_kopecks(2501));
            assert_eq!(item.quantity, 0);
            assert_eq!(item.balances.len(), usize::from(id != 0));
            assert!(!item.needs_restock);
        }
        for (service_point_id, n) in [(Some(p), 1), (Some(0), 0), (None, 2)] {
            let f = StockFilter {
                service_point_id,
                out_of_stock: true,
                ..Default::default()
            };
            let listed = c.list_stock(&admin(), &f, 20, 0).await?;
            assert_eq!(listed.total, n);
            if n == 1 {
                assert_eq!(listed.items[0].name, "Цветной");
            }
        }
        assert_eq!(stock_balance::Entity::find().count(c.db()).await?, 1);
        assert_eq!(stock_offer::Entity::find().count(c.db()).await?, 0);
        assert_eq!(c.stock_summary(&admin()).await?.restock, 0);
    }
    Ok(())
}

async fn legacy(c: &Core) -> Result<i64, CoreError> {
    let imported = legacy_import::ActiveModel {
        imported_at: Set(c.now()),
        source_path: Set("пример".into()),
        mode: Set("into_empty".into()),
        report: Set(json!({"warnings":[{"code":"stock_preserved"}]}).to_string()),
        ..Default::default()
    }
    .insert(c.db())
    .await?;
    legacy_row::ActiveModel {
        import_id: Set(imported.id),
        source: Set("Stock".into()),
        source_key: Set("a".into()),
        raw: Set("{}".into()),
        ..Default::default()
    }
    .insert(c.db())
    .await?;
    Ok(imported.id)
}

#[tokio::test]
async fn legacy_ack_matches_import() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let creator = actor_with(&[StockView, StockCreate]);
        let previous = legacy(c).await?;
        let mut q = input(vec![row(2, "1", "Первая", "")]);
        q.options.stock = false;
        let offers = batch(c, "catalog", q).await;
        c.apply_stock_load(&creator, offers).await?;
        assert!(c.legacy_stock_state(&creator).await?.available);
        let mut first = batch(c, "first", input(vec![row(3, "2", "Вторая", "")])).await;
        let mut second = batch(c, "second", input(vec![row(4, "3", "Третья", "")])).await;
        first.batch_count = 2;
        second.batch_count = 2;
        second.batch_no = 2;
        let current = legacy(c).await?;
        let before = counts(c).await?;
        let mut one = entry("manual");
        for ack in [None, Some(previous)] {
            first.acknowledged_import_id = ack;
            one.acknowledged_import_id = ack;
            assert_validation(
                c.apply_stock_load(&creator, first.clone()).await,
                &[("acknowledged_import_id", "required")],
            );
            assert_validation(
                c.create_stock_entry(&creator, one.clone()).await,
                &[("acknowledged_import_id", "required")],
            );
        }
        assert_eq!(counts(c).await?, before);
        first.acknowledged_import_id = Some(current);
        c.apply_stock_load(&creator, first).await?;
        assert!(c.legacy_stock_state(&creator).await?.blocked_by_stock);
        c.apply_stock_load(&creator, second).await?;
        assert_eq!(stock_item::Entity::find().count(c.db()).await?, 2);
    }
    Ok(())
}

#[tokio::test]
async fn entry_can_acknowledge_a_pending_import() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let mut cmd = entry("manual");
        cmd.acknowledged_import_id = Some(legacy(c).await?);
        let result = c.create_stock_entry(&admin(), cmd.clone()).await?;
        assert!(c.legacy_stock_state(&admin()).await?.blocked_by_stock);
        assert_eq!(result, c.create_stock_entry(&admin(), cmd).await?);
    }
    Ok(())
}

#[tokio::test]
async fn same_name_different_codes_in_separate_batches() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let mut q = input(vec![
            row(2, "x-1", "Плата", "10"),
            row(500, "X-1", "Плата", "20"),
        ]);
        q.rows[1].choice = choice(Offer::Auto, Item::Skip);
        let mut first = batch(c, "part-1", q).await;
        first.batch_count = 2;
        let second = StockLoadBatch {
            request_key: "part-2".into(),
            batch_no: 2,
            rows: first.rows.split_off(1),
            ..first.clone()
        };
        let creator = actor_with(&[StockView, StockCreate]);
        let initial = c.apply_stock_load(&creator, first).await?;
        let final_part = c.apply_stock_load(&creator, second).await?;
        assert_eq!(initial.summary.create_items, 1);
        assert_eq!(final_part.summary.create_items, 0);
        assert_eq!(offer(c, initial.rows[0].offer_id.unwrap()).await.sku, "x-1");
        assert_eq!(
            offer(c, final_part.rows[0].offer_id.unwrap()).await.sku,
            "X-1"
        );
        assert_eq!(stock_item::Entity::find().count(c.db()).await?, 1);
        let log = audit_details(c, "stock.load_applied").await;
        assert_eq!(log.len(), 2);
        assert_eq!(log[0]["load_id"], log[1]["load_id"]);
        assert_eq!(log[1]["batch_no"], 2);
        assert_eq!(log[1]["batch_count"], 2);
    }
    Ok(())
}

#[tokio::test]
async fn union_of_actions_required_before_writing_and_replaying() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let saved = catalog::offer(c, "Вектор", None, false).await?;
        let mut q = input(vec![row(12, "0012", "Другое название", "0")]);
        q.options.use_price = true;
        q.rows[0].color = Some("Зелёный".into());
        q.rows[0].choice = choice(
            Offer::Update(vec![Field::Price, Field::Color]),
            Item::Create,
        );
        q.rows[0].choice.as_mut().unwrap().category = mw_core::StockLoadCategoryChoice::None;
        let update_create = batch(c, "update-create", q).await;
        let id = catalog::item(c).await?;
        let mut q = input(vec![row(42, "a", "Разъём", "5")]);
        q.rows[0].choice = choice(Offer::Insert, Item::Link(StockItemRef { id, version: 1 }));
        let insert_link = batch(c, "insert-link", q).await;
        let creator = actor_with(&[StockView, StockCreate]);
        let editor = actor_with(&[StockView, StockEdit]);
        let blind = actor_with(&[StockEdit, StockCreate]);
        for replay in [false, true] {
            for cmd in [&update_create, &insert_link] {
                for (who, permission) in [
                    (&creator, StockEdit),
                    (&editor, StockCreate),
                    (&blind, StockView),
                ] {
                    assert!(
                        matches!(c.apply_stock_load(who,cmd.clone()).await, Err(CoreError::Forbidden(p)) if p==permission)
                    );
                }
            }
            if !replay {
                assert_eq!(stock_entry_request::Entity::find().count(c.db()).await?, 0);
                let actor = actor_with(&[StockView, StockEdit, StockCreate]);
                // В первой части к этому моменту есть совпадение по названию. Требуется новая проверка.
                stale(c, update_create.clone(), &[12]).await?;
                let mut retry = update_create.rows[0].row.clone();
                retry.choice.as_mut().unwrap().stock = Item::CreateSeparate;
                let mut q = input(vec![retry]);
                q.options.use_price = true;
                let current = batch(c, "separate", q).await;
                let result = c.apply_stock_load(&actor, current.clone()).await?;
                assert!(matches!(
                    c.apply_stock_load(&creator, current).await,
                    Err(CoreError::Forbidden(StockEdit))
                ));
                let item = c
                    .get_stock_item(&actor, result.rows[0].item_id.unwrap())
                    .await?;
                assert_eq!(
                    (item.name.as_str(), item.color.as_str(), item.price),
                    ("Плата", "Зелёный", Money::ZERO)
                );
                let updated = offer(c, saved.id).await;
                assert_eq!(
                    (updated.stock_item_id, updated.price),
                    (Some(item.id), Some(0))
                );
                assert_eq!(updated.name, "Плата");
                assert_eq!(updated.version, saved.version + 2);
                c.apply_stock_load(&actor, insert_link.clone()).await?;
            }
        }
    }
    Ok(())
}

#[tokio::test]
async fn use_saved_values_and_explicit_skip_are_preserved() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let saved = catalog::offer(c, "Вектор", None, false).await?;
        let mut q = input(vec![
            row(1, "0012", "Другая", "80"),
            row(2, "new", "Отдельно", "13"),
        ]);
        q.options.use_price = true;
        q.rows[0].choice = Some(StockLoadChoice {
            offer: Offer::Skip,
            stock: Item::Create,
            category: mw_core::StockLoadCategoryChoice::None,
            use_saved: Some(true),
            ..Default::default()
        });
        q.rows[1].choice = choice(Offer::Skip, Item::Create);
        let cmd = batch(c, "saved", q).await;
        let result = c
            .apply_stock_load(&actor_with(&[StockView, StockCreate]), cmd)
            .await?;
        assert_eq!(result.rows[0].offer_id, Some(saved.id));
        assert_eq!(result.rows[1].offer_id, None);
        assert_eq!(stock_offer::Entity::find().count(c.db()).await?, 1);
        let item = c
            .get_stock_item(&admin(), result.rows[0].item_id.unwrap())
            .await?;
        assert_eq!(item.name, "Плата");
        assert_eq!(item.price, Money::from_rubles(1250));
        assert_eq!(offer(c, saved.id).await.stock_item_id, Some(item.id));
    }
    Ok(())
}

#[tokio::test]
async fn stale_rows_cannot_drop_or_combine_actions() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let original = batch(
            c,
            "retry-key",
            input(vec![row(12, "1", "Тестовый маркер", "42")]),
        )
        .await;
        for i in 0..6 {
            let mut cmd = original.clone();
            let checked = &mut cmd.rows[0];
            match i {
                0 => checked.row.choice = None,
                1 => checked.row.choice.as_mut().unwrap().offer = Offer::Auto,
                2 => checked.row.choice.as_mut().unwrap().stock = Item::Skip,
                3 => checked.token.clear(),
                4 => checked.row.price = Some("17".into()),
                _ => cmd.options.use_price = true,
            }
            stale(c, cmd, &[12]).await?;
        }
        for (sku, name) in [("1", "Другой"), ("2", "Тестовый маркер")] {
            let mut cmd = original.clone();
            cmd.rows.extend(
                batch(c, "other", input(vec![row(30, sku, name, "")]))
                    .await
                    .rows,
            );
            stale(c, cmd, &[12, 30]).await?;
        }
        let mut duplicate = original.clone();
        duplicate.rows.extend(
            batch(
                c,
                "duplicate",
                input(vec![row(49, "1", "Тестовый маркер", "42")]),
            )
            .await
            .rows,
        );
        stale(c, duplicate, &[49]).await?;
        let mut stale_after = original.clone();
        stale_after.request_key = "changed".into();
        c.apply_stock_load(&admin(), original).await?;
        stale(c, stale_after, &[12]).await?;
    }
    Ok(())
}

#[tokio::test]
async fn batch_limits_and_strict_envelope() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let cmd = batch(c, "valid", input(vec![row(12, "1", "Модуль", "")])).await;
        let json = serde_json::to_value(&cmd).unwrap();
        assert!(json.get("acknowledged_import_id").is_none());
        for i in 0..5 {
            let mut invalid = json.clone();
            match i {
                0 => invalid["acknowledged_import_id"] = json!(null),
                1 => invalid["user_id"] = json!(3),
                2 => invalid["rows"][0]["offer_id"] = json!(1),
                3 => invalid["rows"][0]["row"]["quantity"] = json!(1),
                _ => invalid["rows"][0]["token"] = json!(null),
            }
            assert!(serde_json::from_value::<StockLoadBatch>(invalid).is_err());
        }
        for i in 0..8 {
            let mut invalid = cmd.clone();
            let expected = match i {
                0 => {
                    invalid.request_key = "".into();
                    ("request_key", "invalid")
                }
                1 => {
                    invalid.load_id = "../прайс".into();
                    ("load_id", "invalid")
                }
                2 => {
                    invalid.load_id = invalid.request_key.clone();
                    ("load_id", "invalid")
                }
                3 => {
                    invalid.batch_no = 2;
                    ("batch_no", "out_of_range")
                }
                4 => {
                    invalid.batch_count = 0;
                    ("batch_count", "out_of_range")
                }
                5 => {
                    invalid.rows.clear();
                    ("rows", "required")
                }
                6 => {
                    invalid.rows.resize(501, cmd.rows[0].clone());
                    ("rows", "too_many_rows")
                }
                _ => {
                    invalid.rows[0].row.name = "Я".repeat(524288);
                    ("rows", "too_large")
                }
            };
            assert_validation(c.apply_stock_load(&admin(), invalid).await, &[expected]);
        }
        assert_eq!(counts(c).await?, [0, 0, 0, 0, 0]);
    }
    Ok(())
}

#[tokio::test]
async fn full_batch_matches_database_ids_to_source_rows() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let point = c.create_service_point(&admin(), "Центр").await?.id;
        let mut q = input(
            (1..=500)
                .rev()
                .map(|i| {
                    let name = format!("Плата {i}");
                    let sku = if i % 2 == 0 {
                        format!("плата {}", i - 1)
                    } else {
                        String::new()
                    };
                    row(i, &sku, &name, "1,01")
                })
                .collect(),
        );
        q.options.use_price = true;
        q.options.service_point_id = Some(point);
        let cmd = batch(c, "five-hundred", q).await;
        let result = c.apply_stock_load(&admin(), cmd).await?;
        assert_eq!(
            (
                result.summary.selected,
                result.summary.insert_offers,
                result.summary.create_items
            ),
            (500, 500, 500)
        );
        assert_eq!(result.rows.len(), 500);
        let items: std::collections::HashMap<_, _> = stock_item::Entity::find()
            .all(c.db())
            .await?
            .into_iter()
            .map(|m| (m.id, m))
            .collect();
        let offers: std::collections::HashMap<_, _> = stock_offer::Entity::find()
            .all(c.db())
            .await?
            .into_iter()
            .map(|m| (m.id, m))
            .collect();
        for (n, r) in (1..=500).rev().zip(result.rows) {
            let item = &items[&r.item_id.unwrap()];
            let o = &offers[&r.offer_id.unwrap()];
            assert_eq!(r.source_row, n);
            assert_eq!(item.name, format!("Плата {n}"));
            assert_eq!(item.name, o.name);
            assert_eq!(o.stock_item_id, Some(item.id));
            assert_eq!(item.price, 101);
            assert_eq!(item.quantity, 0);
        }
        assert_eq!(stock_balance::Entity::find().count(c.db()).await?, 500);
        assert_eq!(count_audit(c, "stock.created").await, 500);
        assert_eq!(count_audit(c, "stock.offer_linked").await, 500);
    }
    Ok(())
}

#[tokio::test]
async fn deleted_target_stays_private_in_results_and_audit() -> Result<(), CoreError> {
    use mw_domain::permission::Permission::{AuditView, StockDelete};
    for t in cores().await {
        let c = &t.core;
        // Различимые номера не совпадают ни с номерами событий, ни со счётчиками сводки.
        set_next_id(c.db(), IdTable::StockItems, 418).await?;
        let old = stock_offer::ActiveModel {
            id: Set(731984),
            supplier: Set("Вектор".into()),
            supplier_key: Set("вектор".into()),
            sku: Set("0012".into()),
            identity_kind: Set("sku".into()),
            identity_key: Set("0012".into()),
            name: Set("Плата".into()),
            name_key: Set("плата".into()),
            created_at: Set(c.now()),
            updated_at: Set(c.now()),
            ..Default::default()
        }
        .insert(c.db())
        .await?;
        let mut q = input(vec![row(11, "0012", "Тестовый маркер", "")]);
        q.rows[0].choice = Some(StockLoadChoice {
            offer: Offer::Update(vec![Field::Name]),
            stock: Item::Create,
            category: mw_core::StockLoadCategoryChoice::None,
            ..Default::default()
        });
        let applied = c
            .apply_stock_load(&admin(), batch(c, "retry-key", q).await)
            .await?;
        let id = applied.rows[0].item_id.unwrap();
        assert_eq!((id, old.id), (418, 731984));
        c.delete_stock_item(&admin(), id, 1).await?;
        let auditor = actor_with(&[AuditView]);
        let privileged = actor_with(&[AuditView, StockDelete]);
        let events = c.list_audit(&auditor, &Default::default(), 20, 0).await?;
        assert_eq!(events.total, 4);
        assert!(
            events
                .items
                .iter()
                .all(|e| e.action != "stock.offer_linked")
        );
        // Даже без общего load_id одинаковые время, сотрудник и сводка одной
        // строки позволяют сопоставить номера в тексте и деталях двух событий.
        let visible = serde_json::to_string(&events.items).unwrap();
        assert!(!visible.contains(&old.id.to_string()), "{visible}");
        let created = events
            .items
            .iter()
            .find(|e| e.action == "stock.created")
            .unwrap();
        assert_eq!(created.stock_item_id, Some(id));
        assert_eq!(created.details.as_ref().unwrap()["id"], id);
        let changed = events
            .items
            .iter()
            .find(|e| e.action == "stock.offer_updated")
            .unwrap();
        assert_eq!(changed.stock_item_id, None);
        assert_eq!(changed.details.as_ref().unwrap()["fields"], json!(["name"]));
        let full = c
            .list_audit(&privileged, &Default::default(), 20, 0)
            .await?;
        assert_eq!(full.total, 5);
        let linked = full
            .items
            .iter()
            .find(|e| e.action == "stock.offer_linked")
            .unwrap();
        assert_eq!(linked.stock_item_id, Some(id));
        assert_eq!(linked.details.as_ref().unwrap()["offer_id"], old.id);
        assert!(linked.summary.contains(&old.id.to_string()));
        for action in [
            "stock.created",
            "stock.offer_updated",
            "stock.offer_linked",
            "stock.load_applied",
        ] {
            let text = audit_json(c, action).await;
            assert!(!text.contains("Тестовый маркер"));
            assert!(!text.contains("retry-key"));
        }
        let editor = actor_with(&[StockView, StockEdit]);
        let mut q = input(vec![row(11, "0012", "Тестовый маркер", "500")]);
        q.rows[0].choice = choice(Offer::Update(vec![Field::Price]), Item::Skip);
        let mut cmd = batch(c, "price-only", q).await;
        cmd.load_id = "next-load".into();
        let applied = c.apply_stock_load(&editor, cmd.clone()).await?;
        assert_eq!(applied.rows[0].offer_id, Some(old.id));
        assert_eq!(applied.rows[0].item_id, None);
        assert_eq!(c.apply_stock_load(&editor, cmd).await?, applied);
        assert_eq!(offer(c, old.id).await.stock_item_id, Some(id));
        // Самостоятельная правка цены остаётся в журнале предложения без номера позиции.
        for reader in [&auditor, &privileged] {
            let events = c.list_audit(reader, &Default::default(), 20, 0).await?;
            let price = events
                .items
                .iter()
                .find(|e| {
                    e.action == "stock.offer_updated"
                        && e.details.as_ref().unwrap()["fields"] == json!(["price"])
                })
                .unwrap();
            assert_eq!(price.stock_item_id, None);
            assert_eq!(price.details.as_ref().unwrap()["offer_id"], old.id);
            assert!(price.summary.contains(&old.id.to_string()));
            assert!(
                !serde_json::to_string(price)
                    .unwrap()
                    .contains(&id.to_string())
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn failed_receipt_rolls_back_the_whole_batch_only() -> Result<(), CoreError> {
    use sea_orm::ConnectionTrait;
    for t in cores().await {
        let c = &t.core;
        let shared = catalog::offer(c, "Вектор", None, false).await?;
        let mut q = input(vec![row(1, "K", "Первая", "")]);
        q.options.stock = false;
        let mut first = batch(c, "part-one", q).await;
        first.batch_count = 2;
        c.apply_stock_load(&admin(), first.clone()).await?;
        let mut q = input(vec![
            row(2, "0012", "Плата", "50"),
            row(3, "L", "Новая", ""),
        ]);
        q.rows[0].choice = choice(Offer::Update(vec![Field::Price]), Item::Skip);
        q.options.service_point_id = Some(c.create_service_point(&admin(), "Север").await?.id);
        let mut second = batch(c, "part-two", q).await;
        second.batch_count = 2;
        second.batch_no = 2;
        let before = counts(c).await?;
        let changes = c.subscribe_stock_changes(&admin())?;
        // Искусственный сбой на последней записи в изолированной тестовой базе.
        c.db()
            .execute_unprepared("CREATE UNIQUE INDEX fail_receipt ON stock_entry_requests(kind)")
            .await?;
        assert!(matches!(
            c.apply_stock_load(&admin(), second.clone()).await,
            Err(CoreError::Db(_))
        ));
        assert_eq!(counts(c).await?, before);
        assert_eq!(offer(c, shared.id).await, shared);
        assert!(!changes.has_changed().unwrap());
        c.db().execute_unprepared("DROP INDEX fail_receipt").await?;
        assert_eq!(
            c.apply_stock_load(&admin(), first).await?.summary.selected,
            1
        );
        assert!(!changes.has_changed().unwrap());
        assert_eq!(
            c.apply_stock_load(&admin(), second).await?.summary.selected,
            2
        );
        assert!(changes.has_changed().unwrap());
    }
    Ok(())
}

#[tokio::test]
async fn edit_only_user_can_link_and_update_a_whole_batch_but_cannot_replay_after_revocation()
-> Result<(), CoreError> {
    use mw_core::{Actor, NewRole, RolePatch};
    use mw_domain::permission::PermissionSet;
    for t in cores().await {
        let c = &t.core;
        let role = c
            .create_role(
                &admin(),
                NewRole {
                    name: "Редактор склада".into(),
                    permissions: PermissionSet::from_codes(["stock_view", "stock_edit"]),
                },
            )
            .await?;
        let id = crate::common::insert_user_row(c, "editor", role.id, true).await;
        let actor = Actor::for_tests(Some(id), "Редактор", role.permissions.clone());
        let dest = catalog::item(c).await?;
        let mut q = input(
            (1..=500)
                .map(|i| row(i, &format!("S{i}"), &format!("Позиция {i}"), "1"))
                .collect(),
        );
        q.options.stock = false;
        let initial = c
            .apply_stock_load(&admin(), batch(c, "insert", q.clone()).await)
            .await?;
        q.options.stock = true;
        for r in &mut q.rows {
            r.choice = choice(
                Offer::Update(vec![Field::Price]),
                Item::Link(StockItemRef {
                    id: dest,
                    version: 1,
                }),
            );
            r.price = Some("2,50".into());
        }
        let cmd = batch(c, "edit", q).await;
        let result = c.apply_stock_load(&actor, cmd.clone()).await?;
        assert_eq!(
            (result.summary.update_offers, result.summary.link_existing),
            (500, 500)
        );
        assert_eq!(c.get_stock_item(&admin(), dest).await?.version, 1);
        assert_eq!(result.rows.len(), 500, "{}", t.label);
        assert_eq!(
            result.rows.iter().map(|r| r.offer_id).collect::<Vec<_>>(),
            initial.rows.iter().map(|r| r.offer_id).collect::<Vec<_>>()
        );
        let saved = stock_offer::Entity::find().all(c.db()).await?;
        assert_eq!(saved.len(), 500, "{}", t.label);
        assert!(
            saved
                .iter()
                .all(|m| m.price == Some(250) && m.stock_item_id == Some(dest))
        );
        assert_eq!(c.apply_stock_load(&actor, cmd.clone()).await?, result);
        assert_validation(
            c.apply_stock_load(&admin(), cmd.clone()).await,
            &[("request_key", "duplicate")],
        );
        c.update_role(
            &admin(),
            role.id,
            role.version,
            RolePatch {
                permissions: Some(PermissionSet::from_codes(["stock_view", "stock_create"])),
                ..Default::default()
            },
        )
        .await?;
        assert!(matches!(
            c.apply_stock_load(&actor, cmd).await,
            Err(CoreError::Forbidden(_))
        ));
    }
    Ok(())
}
