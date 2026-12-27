//! Решения по всему прайсу проверяются на одном снимке. Все имена и цены вымышлены.
#![allow(clippy::unwrap_used)]

use crate::common::{actor_with, admin, assert_validation, catalog, cores};
use mw_core::{
    Core, CoreError, NewStockCategory, NewStockItem, ServicePointPatch, SettingsPatch,
    StockCategoryPatch, StockItemPatch, StockItemRef, StockLoadAction as Action,
    StockLoadCategoryChoice as Category, StockLoadCell, StockLoadChoice, StockLoadField as Field,
    StockLoadInput, StockLoadItemChoice as Item, StockLoadOfferChoice as Offer, StockLoadOptions,
    StockLoadPreview, StockLoadReview, StockLoadRow, StockLoadStatus as Status,
    StockOfferLinkState, StockOfferPatch, StockSourceCellKind as Kind,
};
use mw_db::entity::{audit_log, legacy_import, legacy_row, stock_balance, stock_item, stock_offer};
use mw_db::ids::{IdTable, set_next_id};
use mw_domain::money::Money;
use mw_domain::permission::Permission::{StockCreate, StockEdit, StockView};
use sea_orm::{ActiveModelTrait, EntityTrait, Set};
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

fn choice(offer: Offer, stock: Item) -> StockLoadChoice {
    StockLoadChoice {
        offer,
        stock,
        ..Default::default()
    }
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

fn confirmed(request: &StockLoadInput, preview: &StockLoadPreview) -> StockLoadInput {
    let rows = request
        .rows
        .iter()
        .zip(&preview.rows)
        .filter(|(_, checked)| checked.token.is_some())
        .map(|(r, checked)| {
            assert_eq!(r.source_row, checked.source_row);
            let decision = checked.choice.clone().unwrap();
            assert_ne!(decision.offer, Offer::Auto);
            assert_ne!(decision.stock, Item::Auto);
            assert_ne!(decision.category, Category::Auto);
            StockLoadRow {
                choice: Some(decision),
                ..r.clone()
            }
        })
        .collect();
    StockLoadInput {
        options: request.options.clone(),
        rows,
    }
}

fn error(row: &StockLoadReview, field: &str, code: &str) -> bool {
    row.errors
        .iter()
        .flatten()
        .any(|e| e.field == field && e.code == code && !e.message.is_empty())
}

fn allowed(row: &StockLoadReview, a: Action) -> bool {
    row.allowed.iter().flatten().any(|&action| action == a)
}

async fn preview(core: &Core, request: &StockLoadInput) -> StockLoadPreview {
    core.preview_stock_load(&admin(), request.clone())
        .await
        .unwrap()
}

async fn item(core: &Core, name: &str, service_point_id: Option<i64>) -> StockItemRef {
    let it = core
        .create_stock_item(
            &admin(),
            NewStockItem {
                name: name.into(),
                model: "М1".into(),
                color: "Синий".into(),
                price: Money::from_rubles(2200),
                quantity: 3,
                service_point_id,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    StockItemRef {
        id: it.id,
        version: it.version,
    }
}

async fn category(c: &Core, name: &str, parent_id: Option<i64>) -> i64 {
    c.create_stock_category(
        &admin(),
        NewStockCategory {
            parent_id,
            name: name.into(),
        },
    )
    .await
    .unwrap()
    .id
}

async fn saved(c: &Core, sku: &str, name: &str, linked: Option<i64>) -> i64 {
    let o = catalog::offer(c, "Временный", linked, false).await.unwrap();
    c.update_stock_offer(
        &admin(),
        o.id,
        o.version,
        StockOfferPatch {
            supplier: Some("Вектор".into()),
            sku: Some(sku.into()),
            name: Some(name.into()),
            category_path: Some("".into()),
            price: Some(Some(Money::from_rubles(2300))),
            color: Some("Красный".into()),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id
}

#[tokio::test]
async fn preview_seven_rows() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        set_next_id(c.db(), IdTable::StockItems, 418).await?;
        let target = item(c, "Модуль Galaxy A52 OLED", None).await;
        assert_eq!(target.id, 418);
        let linked = item(c, "Дисплей Redmi Note 11", None).await;
        saved(c, "D-061", "Дисплей Redmi Note 11", Some(linked.id)).await;
        let mut q = input(vec![
            row(2, "D-031", "Дисплей iPhone 13, чёрный", "3 250 ₽"),
            row(3, "D-032", "Дисплей iPhone 13, белый", "3 350 ₽"),
            row(4, "D-040", "Модуль Galaxy A52 OLED", "2 380 ₽"),
            row(5, "D-061", "Дисплей Redmi Note 11", "2 150 ₽"),
            row(6, "D-031", "Дисплей iPhone 13, чёрный", "3 250 ₽"),
            row(7, "D-075", "Дисплей Honor 50", "по запросу"),
            row(8, "D-082", "Дисплей Pixel 7 OLED", ""),
        ]);
        q.options.service_point_id = Some(c.create_service_point(&admin(), "Центр").await?.id);
        let root = category(c, "Экраны", None).await;
        q.options.category_id = Some(category(c, "Дисплеи", Some(root)).await);
        q.rows[1].choice = Some(choice(Offer::Auto, Item::Skip));
        q.rows[2].choice = Some(choice(Offer::Auto, Item::Link(target)));
        q.rows[3].choice = Some(choice(Offer::Update(vec![Field::Price]), Item::Auto));

        let before = || async {
            (
                stock_offer::Entity::find().all(c.db()).await.unwrap(),
                stock_item::Entity::find().all(c.db()).await.unwrap(),
                stock_balance::Entity::find().all(c.db()).await.unwrap(),
                audit_log::Entity::find().all(c.db()).await.unwrap(),
            )
        };
        let snapshot = before().await;
        let check = preview(c, &q).await;
        let s = &check.summary;
        assert_eq!(
            (
                s.selected,
                s.insert_offers,
                s.update_offers,
                s.create_items,
                s.link_existing,
                s.skipped
            ),
            (5, 4, 1, 2, 1, 2),
            "{:?}",
            check.rows
        );
        assert_eq!(check.rows[0].item_price, Some(Money::ZERO));
        assert_eq!(check.rows[1].item_price, None);
        assert_eq!(check.rows[2].target.as_ref().unwrap().id, 418);
        assert_eq!(check.rows[3].price, Some(Money::from_kopecks(215_000)));
        assert_eq!(
            check.rows[3].offer.as_ref().unwrap().price,
            Some(Money::from_kopecks(230_000))
        );
        assert!(!allowed(&check.rows[3], Action::Create));
        assert_eq!(check.rows[4].duplicate_of, Some(2));
        assert_eq!(check.rows[5].status, Status::Invalid);
        assert!(error(&check.rows[5], "price", "invalid"));
        assert_eq!(check.rows[6].price, None);
        let replay = preview(c, &confirmed(&q, &check)).await;
        assert_eq!(
            replay
                .rows
                .iter()
                .map(|r| r.token.as_ref().unwrap())
                .collect::<Vec<_>>(),
            check
                .rows
                .iter()
                .filter_map(|r| r.token.as_ref())
                .collect::<Vec<_>>()
        );
        assert_eq!(before().await, snapshot);
    }
    Ok(())
}

#[tokio::test]
async fn duplicates_across_pages() {
    for t in cores().await {
        let c = &t.core;
        let mut q = input(
            (1..=50_000)
                .map(|i| row(i, "", &format!("Деталь {i}"), ""))
                .collect(),
        );
        q.rows[49_999].name = q.rows[0].name.clone();
        let checked = preview(c, &q).await;
        assert_eq!(checked.summary.selected, 49_999);
        assert_eq!(checked.rows[49_999].duplicate_of, Some(1));
        let replay = confirmed(&q, &checked);
        for (part, bytes) in [
            ("запрос", serde_json::to_vec(&q).unwrap().len()),
            ("ответ", serde_json::to_vec(&checked).unwrap().len()),
            ("явные решения", serde_json::to_vec(&replay).unwrap().len()),
        ] {
            eprintln!("{} · {part} · {bytes} байт", t.label);
            assert!(bytes < 16 * 1024 * 1024);
        }
        let mut q = input(vec![
            row(50_000, "X", "Первый", "1"),
            row(1, "X", "Второй", "0"),
        ]);
        let unresolved = preview(c, &q).await;
        assert_eq!(unresolved.summary.selected, 0);
        assert!(
            unresolved
                .rows
                .iter()
                .all(|r| r.status == Status::Conflict && r.token.is_none())
        );
        q.rows[1].choice = Some(choice(Offer::Skip, Item::Skip));
        let chosen = preview(c, &q).await;
        assert_eq!(chosen.summary.selected, 1);
        assert!(chosen.rows[0].token.is_some());
        let single = preview(c, &confirmed(&q, &chosen)).await;
        assert_eq!(chosen.rows[0].token, single.rows[0].token);
    }
}

#[tokio::test]
async fn same_name_in_two_batches_is_independent() {
    for t in cores().await {
        let c = &t.core;
        let mut q = input(vec![row(1, "a", "Шлейф", ""), row(999, "A", "ШЛЕЙФ", "")]);
        let unresolved = preview(c, &q).await;
        assert_eq!(unresolved.summary.create_items, 0);
        assert!(unresolved.rows.iter().all(|r| r.status == Status::Conflict));
        q.rows[1].choice = Some(choice(Offer::Auto, Item::Skip));
        let resolved = preview(c, &q).await;
        assert_eq!(
            (
                resolved.summary.insert_offers,
                resolved.summary.create_items
            ),
            (2, 1)
        );
        let mut rest = confirmed(&q, &resolved);
        rest.rows.remove(0);
        let target = item(c, "Шлейф", None).await;
        saved(c, "a", "Шлейф", Some(target.id)).await;
        let after = preview(c, &rest).await;
        assert!(after.rows[0].token.is_some());
        assert_eq!(after.rows[0].token, resolved.rows[1].token);
        rest.rows[0].choice = None;
        let changed_code = preview(c, &rest).await;
        assert_eq!(changed_code.summary.selected, 0);
        assert_eq!(changed_code.rows[0].similar.as_ref().unwrap().total, 1);
        rest.rows[0].choice = Some(choice(Offer::Insert, Item::Skip));
        saved(c, "A", "ШЛЕЙФ", None).await;
        assert_eq!(preview(c, &rest).await.summary.selected, 0);
    }
}

#[tokio::test]
async fn price_is_opt_in() {
    for t in cores().await {
        let c = &t.core;
        saved(c, "0012", "Плата", None).await;
        let mut q = input(vec![
            row(1, "01", "Новая", "1 250,50"),
            row(2, "0012", "Заменить", "0"),
        ]);
        let check = preview(c, &q).await;
        assert_eq!(check.rows[0].price, Some(Money::from_kopecks(125_050)));
        assert_eq!(check.rows[0].item_price, Some(Money::ZERO));
        assert!(check.rows[1].token.is_none());
        assert_eq!(
            check.rows[1].differences.as_deref(),
            Some(&[Field::Name, Field::Price][..])
        );
        q.options.use_price = true;
        q.rows[1].choice = Some(choice(Offer::Skip, Item::Create));
        let check = preview(c, &q).await;
        assert_eq!(check.rows[0].item_price, Some(Money::from_kopecks(125_050)));
        assert!(check.rows[1].token.is_none());
        q.rows[1].choice.as_mut().unwrap().use_saved = Some(true);
        let check = preview(c, &q).await;
        assert_eq!(check.rows[1].item_name.as_deref(), Some("Плата"));
        assert_eq!(check.rows[1].item_price, Some(Money::from_rubles(2300)));
        assert_eq!(check.summary.create_items, 2);
        q.rows[1].choice = Some(choice(Offer::Update(vec![Field::Price]), Item::Create));
        let check = preview(c, &q).await;
        assert_eq!(check.rows[1].item_name.as_deref(), Some("Плата"));
        assert_eq!(check.rows[1].item_price, Some(Money::ZERO));
        assert_eq!(check.summary.update_offers, 1);
        q.rows[1].price = None;
        assert!(preview(c, &q).await.rows[1].token.is_none());
        q.rows[1].choice = Some(choice(Offer::Update(vec![Field::Name]), Item::Create));
        let check = preview(c, &q).await;
        assert_eq!(check.rows[1].item_name, None); // Совпадает с исходным текстом.
        assert_eq!(check.rows[1].item_price, Some(Money::from_rubles(2300)));
        q.rows[1].name = "Плата".into();
        q.rows[1].choice = Some(choice(Offer::Auto, Item::Skip));
        let unchanged = preview(c, &q).await;
        assert_eq!(unchanged.summary.update_offers, 0);
        assert!(unchanged.rows[1].differences.is_none());
        assert!(unchanged.rows[1].token.is_none());
    }
}

#[tokio::test]
async fn currency_and_cells() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let mut q = input(
            [
                "1 250,50 руб.",
                "1,005",
                "-1",
                "10000000.01",
                "10000000",
                "2 €",
                "2",
                "2",
                "2",
            ]
            .into_iter()
            .enumerate()
            .map(|(n, price)| row(n as u32 + 1, "", &format!("Модель {n}"), price))
            .collect(),
        );
        let cell = |field, kind, currency: Option<&str>| StockLoadCell {
            field,
            kind,
            currency: currency.map(str::to_owned),
        };
        q.rows[6].cells = Some(vec![cell(Field::Price, Kind::Number, Some("€"))]);
        q.rows[7].cells = Some(vec![cell(Field::Price, Kind::Number, Some("₽"))]);
        q.rows[8].cells = Some(vec![
            cell(Field::Name, Kind::Formula, None),
            cell(Field::Price, Kind::Error, None),
            cell(Field::Brand, Kind::Unsupported, None),
        ]);
        q.rows.push(row(10, "12", "Провод", "700"));
        q.rows[9].cells = Some(vec![cell(Field::Sku, Kind::Number, None)]);
        let checked = preview(c, &q).await;
        assert_eq!(checked.summary.selected, 3);
        assert!(checked.rows[0].token.is_some());
        assert!(checked.rows[4].token.is_some());
        assert!(checked.rows[7].token.is_some());
        assert_eq!(checked.rows[8].errors.as_ref().unwrap().len(), 3);
        assert!(error(&checked.rows[9], "sku", "confirm_number"));
        q.rows[9].choice = Some(StockLoadChoice {
            confirm_numeric_sku: Some(true),
            ..Default::default()
        });
        let before = preview(c, &q).await;
        assert!(before.rows[9].token.is_some());
        c.update_settings(
            &admin(),
            SettingsPatch {
                currency_symbol: Some("€".into()),
                ..Default::default()
            },
        )
        .await?;
        let after = preview(c, &q).await;
        assert_eq!(after.summary.selected, 4);
        assert!(after.rows[0].token.is_none());
        assert!(after.rows[5].token.is_some());
        assert!(after.rows[6].token.is_some());
        assert!(after.rows[7].token.is_none());
        assert_ne!(before.rows[9].token, after.rows[9].token);
    }
    Ok(())
}

#[tokio::test]
async fn same_name_needs_choice() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = c.create_service_point(&admin(), "Центр").await?.id;
        let b = c.create_service_point(&admin(), "Север").await?.id;
        let mut targets = Vec::new();
        for i in 0..7 {
            targets.push(item(c, "Разъём", Some(if i == 0 { a } else { b })).await);
        }
        let mut q = input(vec![row(1, "003", "разъем", "")]);
        q.options.service_point_id = Some(a);
        let check = preview(c, &q).await;
        assert_eq!(check.summary.create_items, 0);
        assert_eq!(check.summary.insert_offers, 1);
        let matches = check.rows[0].matches.as_ref().unwrap();
        assert_eq!((matches.total, matches.examples.len()), (7, 5));
        assert_eq!(matches.examples[0].model, "М1");
        assert_eq!(matches.examples[0].color, "Синий");
        assert!(
            matches
                .examples
                .windows(2)
                .all(|pair| pair[0].id < pair[1].id)
        );
        assert!(allowed(&check.rows[0], Action::CreateSeparate));
        assert!(!allowed(&check.rows[0], Action::Create));
        q.rows[0].choice = Some(choice(Offer::Insert, Item::Create));
        assert_eq!(preview(c, &q).await.summary.selected, 0);
        q.rows[0].choice = Some(choice(Offer::Insert, Item::CreateSeparate));
        let separate = preview(c, &q).await.rows.remove(0).token.unwrap();
        item(c, "Разъём другой", None).await;
        assert_eq!(preview(c, &q).await.rows[0].token.as_ref(), Some(&separate));
        let target = targets[6];
        q.rows[0].choice = Some(choice(Offer::Insert, Item::Link(target)));
        let selected = preview(c, &q).await;
        assert_eq!(selected.summary.link_existing, 1);
        assert_eq!(selected.rows[0].target.as_ref().unwrap().id, target.id);
        c.update_stock_item(
            &admin(),
            target.id,
            target.version,
            StockItemPatch {
                color: Some("Другой".into()),
                ..Default::default()
            },
        )
        .await?;
        assert!(preview(c, &q).await.rows[0].token.is_none());
        q.rows[0].choice = Some(choice(Offer::Insert, Item::CreateSeparate));
        assert_ne!(preview(c, &q).await.rows[0].token.as_ref(), Some(&separate));
        q.rows[0].choice = Some(choice(
            Offer::Insert,
            Item::Link(StockItemRef {
                id: 99999,
                version: 1,
            }),
        ));
        assert!(preview(c, &q).await.rows[0].token.is_none());
        q.options.catalog = false;
        q.rows[0].choice = Some(choice(Offer::Skip, Item::Link(targets[0])));
        assert!(preview(c, &q).await.rows[0].token.is_none());
    }
    Ok(())
}

#[tokio::test]
async fn category_and_point() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let p = c.create_service_point(&admin(), "Центр").await?.id;
        let root = category(c, "Экраны", None).await;
        let leaf = category(c, "Дисплеи", Some(root)).await;
        let other = category(c, "Разное", None).await;
        category(c, "Дисплеи", Some(other)).await;
        let mut q = input(
            ["экраны› ДИСПЛЕИ", "Дисплеи", "Нет ветки", ""]
                .into_iter()
                .enumerate()
                .map(|(n, path)| StockLoadRow {
                    category_path: Some(path.into()),
                    ..row(n as u32 + 1, "", &format!("Модуль {n}"), "")
                })
                .collect(),
        );
        q.options.service_point_id = Some(p);
        q.options.category_id = Some(other);
        let check = preview(c, &q).await;
        assert_eq!(
            check.rows[0].choice.as_ref().unwrap().category,
            Category::Id(leaf)
        );
        assert!(error(&check.rows[1], "category_path", "ambiguous"));
        assert!(error(&check.rows[2], "category_path", "unknown"));
        assert_eq!(
            check.rows[3].choice.as_ref().unwrap().category,
            Category::Id(other)
        );
        q.rows[1].choice = Some(StockLoadChoice {
            category: Category::None,
            ..Default::default()
        });
        q.rows[2].choice = Some(choice(Offer::Auto, Item::Skip));
        let resolved = preview(c, &q).await;
        assert_eq!(
            (
                resolved.summary.create_items,
                resolved.summary.insert_offers
            ),
            (3, 4)
        );
        let q = confirmed(&q, &resolved);
        assert_eq!(preview(c, &q).await.rows[0].token, resolved.rows[0].token);
        c.update_stock_category(
            &admin(),
            root,
            1,
            StockCategoryPatch {
                parent_id: Some(Some(other)),
                ..Default::default()
            },
        )
        .await?;
        let moved = preview(c, &q).await;
        assert_ne!(moved.rows[0].token, resolved.rows[0].token);
        assert_eq!(moved.rows[1].token, resolved.rows[1].token);
        c.update_service_point(
            &admin(),
            p,
            ServicePointPatch {
                archived: Some(true),
                ..Default::default()
            },
        )
        .await?;
        let blocked = preview(c, &q).await;
        assert_eq!(blocked.summary.create_items, 0);
        assert!(error(&blocked.rows[0], "service_point_id", "archived"));
        assert_eq!(blocked.rows[2].token, resolved.rows[2].token);
        let mut q = q;
        q.options.service_point_id = Some(999);
        q.rows[0].choice.as_mut().unwrap().category = Category::Id(999);
        let invalid = preview(c, &q).await;
        assert!(error(&invalid.rows[0], "category_id", "invalid"));
        assert!(error(&invalid.rows[0], "service_point_id", "invalid"));
    }
    Ok(())
}

#[tokio::test]
async fn hidden_and_deleted_are_not_targets() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let actor = actor_with(&[StockView, StockCreate, StockEdit]);
        let target = item(c, "Закрытая деталь", None).await;
        saved(c, "01", "Привязано", Some(target.id)).await;
        c.delete_stock_item(&admin(), target.id, target.version)
            .await?;
        catalog::offer(c, "Вектор", None, true).await?;
        let mut q = input(vec![
            row(1, "0012", "Скрытое", ""),
            row(2, "01", "Привязано", ""),
            row(3, "02", "Закрытая деталь", ""),
            row(4, "03", "Провод", ""),
        ]);
        q.rows[3].choice = Some(choice(Offer::Insert, Item::Link(target)));
        let protected = c.preview_stock_load(&actor, q.clone()).await?;
        assert_eq!(protected.rows[0].status, Status::Hidden);
        assert!(protected.rows[0].offer.is_none());
        assert!(protected.rows[0].allowed.is_none());
        assert_eq!(
            protected.rows[1].offer.as_ref().unwrap().link,
            StockOfferLinkState::Unavailable
        );
        assert!(
            !serde_json::to_string(&protected.rows[1])
                .unwrap()
                .contains("Закрытая")
        );
        assert!(protected.rows[2].matches.is_none());
        assert_eq!(protected.summary.create_items, 1);
        assert!(protected.rows[3].target.is_none());
        assert!(protected.rows[3].choice.is_none());
        let mut unknown = q.clone();
        unknown.rows[3].choice = Some(choice(
            Offer::Insert,
            Item::Link(StockItemRef {
                id: 999,
                version: 1,
            }),
        ));
        assert_eq!(
            protected.rows[3],
            c.preview_stock_load(&actor, unknown).await?.rows[3]
        );
        let visible = preview(c, &q).await;
        assert_eq!(
            visible.rows[1].offer.as_ref().unwrap().link,
            StockOfferLinkState::Deleted { id: target.id }
        );
        assert!(visible.rows[2].matches.as_ref().unwrap().examples[0].deleted);
        assert!(visible.rows[3].token.is_none());
        q.options.catalog = false;
        q.rows[0].cells = Some(vec![StockLoadCell {
            field: Field::Sku,
            kind: Kind::Number,
            currency: None,
        }]);
        let stock_only = preview(c, &q).await;
        assert!(stock_only.rows[0].token.is_some());
        assert!(stock_only.rows[1].offer.is_none());
        assert_eq!(stock_only.summary.insert_offers, 0);
        q.options.supplier = "Ф".repeat(201);
        q.rows[0].sku = Some("x".repeat(201));
        assert_eq!(preview(c, &q).await.rows[0].token, stock_only.rows[0].token);
    }
    Ok(())
}

#[tokio::test]
async fn actual_permissions_and_independent_choices() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let target = item(c, "Другая", None).await;
        saved(c, "01", "Плата", None).await;
        let mut q = input(vec![row(1, "01", "Плата", "0"), row(2, "02", "Новая", "")]);
        for actor in [
            actor_with(&[StockView]),
            actor_with(&[StockCreate]),
            actor_with(&[StockEdit]),
        ] {
            assert!(matches!(
                c.preview_stock_load(&actor, q.clone()).await,
                Err(CoreError::Forbidden(_))
            ));
        }
        let editor = actor_with(&[StockView, StockEdit]);
        let creator = actor_with(&[StockView, StockCreate]);
        q.rows[0].choice = Some(choice(
            Offer::Update(vec![Field::Price]),
            Item::Link(target),
        ));
        q.rows[1].choice = Some(choice(Offer::Insert, Item::Link(target)));
        let edit = c.preview_stock_load(&editor, q.clone()).await?;
        assert_eq!(
            (
                edit.summary.selected,
                edit.summary.link_existing,
                edit.summary.update_offers
            ),
            (1, 1, 1)
        );
        assert!(!allowed(&edit.rows[1], Action::Insert));
        let create = c.preview_stock_load(&creator, q.clone()).await?;
        assert_eq!(create.summary.selected, 0);
        assert!(!allowed(&create.rows[0], Action::Update));
        assert!(!allowed(&create.rows[1], Action::Link));
        q.rows[0].choice = Some(StockLoadChoice {
            use_saved: Some(true),
            ..choice(Offer::Skip, Item::Create)
        });
        q.rows[1].choice = Some(choice(Offer::Skip, Item::Create));
        let create = c.preview_stock_load(&creator, q.clone()).await?;
        assert_eq!(
            (create.summary.create_items, create.summary.insert_offers),
            (2, 0)
        );
        assert!(create.rows[0].offer.is_some());
        assert!(create.rows[1].offer.is_none());
        q.rows[0].choice = Some(choice(Offer::Update(vec![Field::Price]), Item::Create));
        assert_eq!(
            c.preview_stock_load(&creator, q.clone())
                .await?
                .summary
                .selected,
            1
        );
        assert_eq!(
            c.preview_stock_load(&editor, q.clone())
                .await?
                .summary
                .selected,
            0
        );
        q.options.stock = false;
        assert_eq!(preview(c, &q).await.summary.selected, 0);
        q.rows[0].choice = Some(choice(Offer::Update(vec![Field::Price]), Item::Skip));
        assert_eq!(
            c.preview_stock_load(&editor, q.clone())
                .await?
                .summary
                .selected,
            1
        );
    }
    Ok(())
}

#[tokio::test]
async fn input_limits_and_multiple_errors() {
    for t in cores().await {
        let c = &t.core;
        let mut q = input(vec![row(1, "", "  ", ""), row(2, "А", "", "-1")]);
        q.rows[1].model = Some("я".repeat(201));
        q.rows[1].color = Some("а\0б".into());
        q.rows[1].category_path = Some("ы".repeat(1001));
        let checked = preview(c, &q).await;
        assert_eq!((checked.summary.selected, checked.summary.empty), (0, 1));
        for field in ["name", "price", "color", "category_path", "model"] {
            assert!(
                checked.rows[1]
                    .errors
                    .iter()
                    .flatten()
                    .any(|e| e.field == field),
                "{field}"
            );
        }
        q.rows[0].source_row = 2;
        assert_validation(
            c.preview_stock_load(&admin(), q.clone()).await,
            &[("source_row", "duplicate")],
        );
        q.rows[0].source_row = 0;
        assert_validation(
            c.preview_stock_load(&admin(), q.clone()).await,
            &[("source_row", "out_of_range")],
        );
        q.rows[0].source_row = 1;
        q.options.catalog = false;
        q.options.stock = false;
        assert_validation(
            c.preview_stock_load(&admin(), q).await,
            &[("options", "required")],
        );
        let mut huge = input(vec![row(1, "", "Цена", "")]);
        huge.rows[0].model = Some(" ".repeat(16 * 1024 * 1024));
        assert_validation(
            c.preview_stock_load(&admin(), huge).await,
            &[("rows", "too_large")],
        );
    }
}

#[test]
fn input_rejects_inventory_and_unknown_fields() {
    for forbidden in [
        "quantity",
        "restock_threshold",
        "place",
        "stock_item_id",
        "version",
        "compatibility",
    ] {
        assert!(
            serde_json::from_value::<StockLoadRow>(
                json!({"source_row":1, "name":"Плата", forbidden:0})
            )
            .is_err()
        );
    }
    assert!(
        serde_json::from_value::<StockLoadRow>(
            json!({"source_row":1, "name":"Плата", "price":null})
        )
        .is_err()
    );
    assert!(
        serde_json::from_value::<StockLoadChoice>(
            json!({"offer":"skip","stock":"skip","category":"none","version":1})
        )
        .is_err()
    );
    assert!(
        serde_json::from_value::<StockLoadRow>(json!({"source_row":1, "name":"Плата"})).is_ok()
    );
}

#[tokio::test]
async fn legacy_warning() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let legacy = legacy_import::ActiveModel {
            imported_at: Set(c.now()),
            source_path: Set("пример".into()),
            mode: Set("into_empty".into()),
            report: Set(json!({"warnings":[{"code":"stock_preserved"}]}).to_string()),
            ..Default::default()
        }
        .insert(c.db())
        .await?;
        legacy_row::ActiveModel {
            import_id: Set(legacy.id),
            source: Set("Stock".into()),
            source_key: Set("a".into()),
            raw: Set("{}".into()),
            ..Default::default()
        }
        .insert(c.db())
        .await?;
        let mut q = input(vec![row(1, "", "Плата", "")]);
        let creator = actor_with(&[StockView, StockCreate]);
        let checked = c.preview_stock_load(&creator, q.clone()).await?;
        assert_eq!(checked.pending_import_id, Some(legacy.id));
        q.options.stock = false;
        assert_eq!(preview(c, &q).await.pending_import_id, None);
        assert!(c.legacy_stock_state(&creator).await?.available);
        item(c, "Другая", None).await;
        q.options.stock = true;
        let after = preview(c, &q).await;
        assert_eq!(after.pending_import_id, None);
        assert_eq!(after.rows[0].token, checked.rows[0].token);
        assert!(c.legacy_stock_state(&creator).await?.blocked_by_stock);
    }
    Ok(())
}

#[tokio::test]
async fn saved_price_list_remains_compact() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let mut q = input(
            (1..=50_000)
                .map(|i| row(i, "", &format!("Деталь {i}"), ""))
                .collect(),
        );
        q.options.stock = false;
        let now = c.now();
        for chunk in q.rows.chunks(300) {
            stock_offer::Entity::insert_many(chunk.iter().map(|r| {
                let name_key = mw_domain::search::normalize_search(&r.name);
                stock_offer::ActiveModel {
                    supplier: Set("Вектор".into()),
                    supplier_key: Set("вектор".into()),
                    identity_kind: Set("name".into()),
                    identity_key: Set(name_key.clone()),
                    name: Set(r.name.clone()),
                    name_key: Set(name_key),
                    created_at: Set(now),
                    updated_at: Set(now),
                    ..Default::default()
                }
            }))
            .exec_without_returning(c.db())
            .await?;
        }
        let checked = c.preview_stock_load(&admin(), q).await?;
        assert_eq!(checked.summary.skipped, 50_000);
        assert_eq!(checked.rows.len(), 50_000, "{}", t.label);
        for (number, row) in (1..=50_000).zip(&checked.rows) {
            assert_eq!(row.source_row, number, "{}", t.label);
            assert_eq!(row.status, Status::Unchanged, "{} · {number}", t.label);
        }
        let json = serde_json::to_string(&checked).unwrap();
        eprintln!(
            "{} · повтор 50 000 предложений · {} байт",
            t.label,
            json.len()
        );
        assert!(!json.contains("Деталь"));
        assert!(json.len() <= 16 * 1024 * 1024);
    }
    Ok(())
}

#[tokio::test]
async fn many_matches_have_a_response_limit() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        for _ in 0..5 {
            c.create_stock_item(
                &admin(),
                NewStockItem {
                    name: "Одинаковое имя".into(),
                    model: "м".repeat(200),
                    color: "ц".repeat(200),
                    ..Default::default()
                },
            )
            .await?;
        }
        let q = input(
            (1..=4000)
                .map(|i| row(i, &i.to_string(), "Одинаковое имя", ""))
                .collect(),
        );
        assert_validation(
            c.preview_stock_load(&admin(), q).await,
            &[("rows", "preview_too_large")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn changed_matches_and_sorted_choices() {
    for t in cores().await {
        let c = &t.core;
        saved(c, "a", "Шлейф", None).await;
        let mut q = input(vec![row(1, "a", "Другая деталь", "300")]);
        q.rows[0].choice = Some(choice(
            Offer::Update(vec![Field::Price, Field::Name]),
            Item::Auto,
        ));
        let initial = preview(c, &q).await;
        let explicit = confirmed(&q, &initial);
        assert_eq!(
            explicit.rows[0].choice.as_ref().unwrap().offer,
            Offer::Update(vec![Field::Name, Field::Price])
        );
        assert_eq!(
            preview(c, &explicit).await.rows[0].token,
            initial.rows[0].token
        );
        item(c, "другая деталь", None).await;
        assert_eq!(preview(c, &explicit).await.summary.selected, 0);
        q.rows[0].choice = Some(choice(
            Offer::Update(vec![Field::Price, Field::Price]),
            Item::Skip,
        ));
        assert_eq!(preview(c, &q).await.summary.selected, 0);
    }
}

#[tokio::test]
async fn invalid_variant_does_not_choose_a_different_price() {
    for t in cores().await {
        let c = &t.core;
        let mut q = input(vec![
            row(1, "A", "Разъём", "20"),
            row(50_000, "A", "Разъём", "?"),
        ]);
        let unresolved = preview(c, &q).await;
        assert_eq!(unresolved.summary.selected, 0);
        assert_eq!(unresolved.rows[0].conflict_with, Some(50_000));
        assert!(error(&unresolved.rows[1], "price", "invalid"));
        q.rows[1].choice = Some(choice(Offer::Skip, Item::Skip));
        assert_eq!(preview(c, &q).await.summary.selected, 1);
    }
}

#[tokio::test]
async fn unconfirmed_numeric_sku_still_conflicts_with_text() {
    for t in cores().await {
        let c = &t.core;
        for numeric in [0, 1] {
            let text = 1 - numeric;
            let mut q = input(vec![
                row(1, "12", "Разъём", "100"),
                row(50_000, "12", "Разъём", "200"),
            ]);
            q.rows[numeric].cells = Some(vec![StockLoadCell {
                field: Field::Sku,
                kind: Kind::Number,
                currency: None,
            }]);
            let unresolved = preview(c, &q).await;
            assert_eq!(unresolved.summary.selected, 0);
            assert!(unresolved.rows.iter().all(|r| r.token.is_none()));
            assert!(error(&unresolved.rows[numeric], "sku", "confirm_number"));
            assert_eq!(unresolved.rows[text].status, Status::Conflict);
            assert_eq!(
                unresolved.rows[text].conflict_with,
                Some(q.rows[numeric].source_row)
            );
            q.rows.reverse();
            assert_eq!(preview(c, &q).await.summary.selected, 0);
            q.rows.reverse();

            q.rows[numeric].choice = Some(choice(Offer::Skip, Item::Skip));
            assert!(preview(c, &q).await.rows[text].token.is_some());
            q.rows[numeric].choice = Some(StockLoadChoice {
                confirm_numeric_sku: Some(true),
                ..Default::default()
            });
            let confirmed = preview(c, &q).await;
            assert!(
                confirmed
                    .rows
                    .iter()
                    .all(|r| r.status == Status::Conflict && r.token.is_none())
            );
            q.rows[text].choice = Some(choice(Offer::Skip, Item::Skip));
            assert!(preview(c, &q).await.rows[numeric].token.is_some());
            q.rows[text].choice = Some(choice(Offer::Auto, Item::Skip));
            q.rows[text].sku = Some("0012".into());
            assert_eq!(preview(c, &q).await.summary.insert_offers, 2);
        }
    }
}

#[tokio::test]
async fn supplier_raw_length_is_bounded_only_for_catalog() {
    for t in cores().await {
        let c = &t.core;
        let mut q = input(vec![row(1, "", "Плата", ""), row(2, "", "Шлейф", "")]);
        q.options.supplier = "Я".into();
        let clean = preview(c, &q).await;
        q.options.supplier = format!("{}Я", " ".repeat(199));
        assert_eq!(preview(c, &q).await, clean);
        q.options.supplier.push(' ');
        assert_validation(
            c.preview_stock_load(&admin(), q.clone()).await,
            &[("supplier", "too_long")],
        );

        q.options.catalog = false;
        q.options.supplier = format!("{}Я", " ".repeat(1024 * 1024));
        let ignored = preview(c, &q).await;
        q.options.supplier.clear();
        assert_eq!(ignored, preview(c, &q).await);
    }
}

#[tokio::test]
async fn editor_can_compare_targets_without_creating() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let target = item(c, "Шлейф", None).await;
        saved(c, "", "Шлейф", None).await;
        let editor = actor_with(&[StockView, StockEdit]);
        let mut q = input(vec![row(1, "", "Шлейф", "")]);
        q.options.supplier = "  вёктор ".into();
        q.rows[0].color = Some("Синий".into());
        let check = c.preview_stock_load(&editor, q.clone()).await?;
        let review = &check.rows[0];
        assert_eq!(review.status, Status::Compare);
        assert!(allowed(review, Action::Link));
        assert!(!allowed(review, Action::CreateSeparate));
        assert_eq!(review.matches.as_ref().unwrap().examples[0].id, target.id);
        assert_eq!(
            review.offer.as_ref().unwrap().color.as_deref(),
            Some("Красный")
        );
        assert_eq!(review.differences.as_deref(), Some(&[Field::Color][..]));
        q.rows[0].choice = Some(choice(Offer::Skip, Item::Link(target)));
        assert_eq!(
            c.preview_stock_load(&editor, q)
                .await?
                .summary
                .link_existing,
            1
        );
    }
    Ok(())
}

#[tokio::test]
async fn changing_a_code_requires_comparison_in_both_directions() {
    for t in cores().await {
        let c = &t.core;
        saved(c, "", "Шлейф", None).await;
        saved(c, "x", "Кнопка", None).await;
        let mut q = input(vec![row(1, "x1", "Шлейф", ""), row(2, "", "Кнопка", "")]);
        let compared = preview(c, &q).await;
        assert_eq!(compared.summary.selected, 0);
        assert_eq!(
            compared
                .rows
                .iter()
                .map(|r| r.source_row)
                .collect::<Vec<_>>(),
            [1, 2],
            "{}",
            t.label
        );
        assert!(
            compared
                .rows
                .iter()
                .all(|r| r.status == Status::Compare && r.similar.is_some() && r.offer.is_none())
        );
        for stock in [Item::Skip, Item::Auto] {
            for row in &mut q.rows {
                row.choice = Some(choice(Offer::Insert, stock));
            }
            assert_eq!(preview(c, &q).await.summary.insert_offers, 2);
        }
    }
}

#[tokio::test]
async fn editor_cannot_insert_a_similar_offer_with_a_different_sku() -> Result<(), CoreError> {
    for t in cores().await {
        saved(&t.core, "А", "Шлейф", None).await;
        let editor = actor_with(&[StockView, StockEdit]);
        let q = input(vec![row(1, "Б", "Шлейф", "")]);
        let check = t.core.preview_stock_load(&editor, q).await?;
        assert_eq!(check.rows[0].status, Status::NoAccess);
        assert!(check.rows[0].allowed.is_none());
        assert!(check.rows[0].token.is_none());
    }
    Ok(())
}
