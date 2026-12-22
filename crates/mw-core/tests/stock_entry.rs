//! Новая позиция, предложение поставщика и результат для повтора — одна транзакция.
#![allow(clippy::unwrap_used)]
mod common;

use common::{
    actor_with, admin, assert_validation, audit_json, catalog, cores, count_audit, insert_user_row,
};
use mw_core::{
    Actor, CoreError, NewRole, NewStockItem, NewStockRack, RolePatch, StockCellRef,
    StockCompatibleDevice, StockEntryCommand, StockFilter, StockOfferRef, UserPatch,
};
use mw_db::entity::{stock_entry_request, stock_item, stock_offer};
use mw_domain::permission::{
    Permission::{StockCreate, StockEdit, StockView},
    PermissionSet,
};
use sea_orm::{EntityTrait, PaginatorTrait};
use serde_json::json;

fn entry(key: &str) -> StockEntryCommand {
    StockEntryCommand {
        item: NewStockItem {
            name: "Плата".into(),
            ..Default::default()
        },
        offer: None,
        purchase: None,
        request_key: key.into(),
        acknowledged_import_id: None,
    }
}

#[test]
fn entry_rejects_null_or_unknown_input() {
    let body = json!({"item":{"name":"Плата"}, "request_key":"one"});
    let decode = serde_json::from_value::<StockEntryCommand>;
    assert_eq!(decode(body.clone()).unwrap(), entry("one"));
    for (field, value) in [
        ("purchase", json!(null)),
        ("purchase", json!({"note": "без оплаты"})),
        ("offer", json!(null)),
        ("offer", json!({"id":3})),
        ("offer", json!({"id":3,"version":1,"hidden":false})),
        ("acknowledged_import_id", json!(null)),
        ("user_id", json!(2)),
        ("item", json!({"name":"Плата","id":1})),
    ] {
        let mut bad = body.clone();
        bad[field] = value;
        assert!(decode(bad).is_err(), "{field}");
    }
}

#[tokio::test]
async fn entry_once() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let point = c.create_service_point(&admin(), "Центр").await?.id;
        let rack = c
            .create_stock_rack(
                &admin(),
                NewStockRack {
                    code: "A".into(),
                    shelves: 2,
                    cells_per_shelf: 3,
                    service_point_id: Some(point),
                    ..Default::default()
                },
            )
            .await?;
        let creator = actor_with(&[StockView, StockCreate]);
        let mut cmd = entry("secret-retry-key");
        cmd.item = NewStockItem {
            part_type: "  Плата ".into(),
            brand: "Маяк".into(),
            model: "Т1".into(),
            color: "Синий".into(),
            quantity: 2,
            restock_threshold: 4,
            compatibility: vec![StockCompatibleDevice {
                brand: " Маяк".into(),
                model: " Т2 ".into(),
            }],
            place: Some(StockCellRef {
                rack_id: rack.id,
                shelf: 1,
                cell: 2,
            }),
            service_point_id: Some(point),
            ..Default::default()
        };
        let mut changes = c.subscribe_stock_changes(&creator)?;
        let (a, b) = tokio::join!(
            c.create_stock_entry(&creator, cmd.clone()),
            c.create_stock_entry(&creator, cmd.clone())
        );
        let saved = a?;
        assert_eq!(saved, b?);
        assert!(changes.has_changed().unwrap());
        changes.borrow_and_update();
        assert_eq!(c.create_stock_entry(&creator, cmd.clone()).await?, saved);
        assert!(!changes.has_changed().unwrap());
        let item = c.get_stock_item(&creator, saved.id).await?;
        assert!(item.name.is_empty());
        assert!(item.display_name.contains("Синий"));
        assert_eq!(item.places[0].code, "A-1-2");
        assert_eq!(item.balances[0].quantity, 2);
        assert_eq!(item.compatibility[0].model, "Т2");
        assert!(item.needs_restock);
        let by_device = StockFilter {
            brand: Some("маяк".into()),
            model: Some("т2".into()),
            ..Default::default()
        };
        assert_eq!(
            c.list_stock(&creator, &by_device, 10, 0).await?.items,
            vec![item]
        );
        cmd.item.quantity = 1;
        assert_validation(
            c.create_stock_entry(&creator, cmd).await,
            &[("request_key", "duplicate")],
        );
        assert_validation(
            c.create_stock_entry(&creator, entry("bad key")).await,
            &[("request_key", "invalid")],
        );
        assert_eq!(stock_item::Entity::find().count(c.db()).await?, 1);
        assert_eq!(stock_entry_request::Entity::find().count(c.db()).await?, 1);
        assert_eq!(count_audit(c, "stock.created").await, 1);
        assert_eq!(c.cash_book(&admin(), &Default::default()).await?.total, 0);
        assert_eq!(
            c.stock_report(&admin(), &Default::default()).await?.total,
            0
        );
        assert!(
            !audit_json(c, "stock.created")
                .await
                .contains("secret-retry-key")
        );
        assert!(!changes.has_changed().unwrap());
    }
    Ok(())
}

#[tokio::test]
async fn entry_link_race() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let creator = actor_with(&[StockCreate, StockView]);
        let offer = catalog::offer(c, "Вектор", None, false).await?;
        let make = |key| StockEntryCommand {
            offer: Some(StockOfferRef {
                id: offer.id,
                version: offer.version,
            }),
            ..entry(key)
        };
        let (left, right) = tokio::join!(
            c.create_stock_entry(&creator, make("first")),
            c.create_stock_entry(&creator, make("second"))
        );
        let (key, saved) = match (left, right) {
            (Ok(saved), Err(CoreError::Validation(_))) => ("first", saved),
            (Err(CoreError::Validation(_)), Ok(saved)) => ("second", saved),
            pair => panic!("должна пройти ровно одна заявка: {pair:?}"),
        };
        let changes = c.subscribe_stock_changes(&creator)?;
        assert_eq!(c.create_stock_entry(&creator, make(key)).await?, saved);
        let linked = stock_offer::Entity::find_by_id(offer.id)
            .one(c.db())
            .await?
            .unwrap();
        assert_eq!(linked.stock_item_id, Some(saved.id));
        assert_eq!(linked.version, offer.version + 1);
        assert_eq!(count_audit(c, "stock.offer_linked").await, 1);
        assert_eq!(count_audit(c, "stock.created").await, 1);
        assert_eq!(stock_item::Entity::find().count(c.db()).await?, 1);
        assert_eq!(stock_entry_request::Entity::find().count(c.db()).await?, 1);
        assert!(!changes.has_changed().unwrap());
    }
    Ok(())
}

#[tokio::test]
async fn entry_rejects_unavailable_offers_without_creating_a_card() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let id = catalog::item(c).await?;
        let linked = catalog::offer(c, "А", Some(id), false).await?;
        c.delete_stock_item(&admin(), id, 1).await?;
        let hidden = catalog::offer(c, "Б", None, true).await?;
        let free = catalog::offer(c, "В", None, false).await?;
        let creator = actor_with(&[StockView, StockCreate]);
        let changes = c.subscribe_stock_changes(&creator)?;
        for (id, version) in [
            (linked.id, linked.version),
            (hidden.id, hidden.version),
            (free.id, free.version - 1),
            (9999, 1),
        ] {
            let mut cmd = entry("another");
            cmd.offer = Some(StockOfferRef { id, version });
            assert_validation(
                c.create_stock_entry(&creator, cmd).await,
                &[("offer", "stale")],
            );
        }
        assert_eq!(stock_item::Entity::find().count(c.db()).await?, 1);
        assert_eq!(stock_entry_request::Entity::find().count(c.db()).await?, 0);
        assert_eq!(count_audit(c, "stock.offer_linked").await, 0);
        assert!(!changes.has_changed().unwrap());
    }
    Ok(())
}

#[tokio::test]
async fn entry_checks_live_permissions_and_author_even_on_replay() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let role = c
            .create_role(
                &admin(),
                NewRole {
                    name: "Кладовщик".into(),
                    permissions: PermissionSet::from_codes(["stock_view", "stock_create"]),
                },
            )
            .await?;
        let id = insert_user_row(c, "store", role.id, true).await;
        let other = insert_user_row(c, "other", role.id, true).await;
        let original = Actor::for_tests(Some(id), "Автор", role.permissions.clone());
        let cmd = entry("personal");
        c.create_stock_entry(&original, cmd.clone()).await?;
        let another = Actor::for_tests(Some(other), "Другой", role.permissions.clone());
        assert_validation(
            c.create_stock_entry(&another, cmd.clone()).await,
            &[("request_key", "duplicate")],
        );
        for (permissions, required) in [
            (&[StockCreate][..], StockView),
            (&[StockView, StockEdit], StockCreate),
        ] {
            let limited = Actor::for_tests(
                Some(id),
                "Автор",
                actor_with(permissions).permissions().clone(),
            );
            assert!(
                matches!(c.create_stock_entry(&limited,cmd.clone()).await, Err(CoreError::Forbidden(p)) if p==required)
            );
        }
        c.update_role(
            &admin(),
            role.id,
            role.version,
            RolePatch {
                permissions: Some(PermissionSet::from_codes(["stock_view"])),
                ..Default::default()
            },
        )
        .await?;
        for attempt in [cmd.clone(), entry("after-revoke")] {
            assert!(matches!(
                c.create_stock_entry(&original, attempt).await,
                Err(CoreError::Forbidden(StockCreate))
            ));
        }
        c.update_user(
            &admin(),
            id,
            1,
            UserPatch {
                active: Some(false),
                ..Default::default()
            },
        )
        .await?;
        assert!(matches!(
            c.create_stock_entry(&original, cmd).await,
            Err(CoreError::Unauthenticated)
        ));
        // У прежней ручной команды по-прежнему достаточно stock_create.
        c.create_stock_item(&actor_with(&[StockCreate]), entry("old").item)
            .await?;
        assert_eq!(stock_item::Entity::find().count(c.db()).await?, 2);
    }
    Ok(())
}

#[tokio::test]
async fn entry_rejects_unportable_text_without_consuming_the_key() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let actor = actor_with(&[StockView, StockCreate]);
        let changes = c.subscribe_stock_changes(&actor)?;
        for field in [
            "name",
            "part_type",
            "device_type",
            "brand",
            "model",
            "color",
            "note",
            "compatibility",
        ] {
            let mut cmd = entry("portable");
            let invalid = "пример\0значения".to_owned();
            match field {
                "name" => cmd.item.name = invalid,
                "part_type" => cmd.item.part_type = invalid,
                "device_type" => cmd.item.device_type = invalid,
                "brand" => cmd.item.brand = invalid,
                "model" => cmd.item.model = invalid,
                "color" => cmd.item.color = invalid,
                "note" => cmd.item.note = invalid,
                _ => {
                    cmd.item.compatibility = vec![StockCompatibleDevice {
                        brand: "Маяк".into(),
                        model: invalid,
                    }]
                }
            }
            assert_validation(
                c.create_stock_entry(&actor, cmd).await,
                &[(field, "invalid")],
            );
        }
        assert_eq!(stock_item::Entity::find().count(c.db()).await?, 0);
        assert_eq!(stock_entry_request::Entity::find().count(c.db()).await?, 0);
        assert!(!changes.has_changed().unwrap());
        c.create_stock_entry(&actor, entry("portable")).await?;
    }
    Ok(())
}

#[tokio::test]
async fn entry_purchase_records_one_payment_at_the_rack_point() -> Result<(), CoreError> {
    use mw_domain::{
        money::Money,
        payment::PaymentMethod,
        permission::Permission::{CashManage, CashView},
    };
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let point = c.create_service_point(a, "Центр").await?.id;
        let rack = c
            .create_stock_rack(
                a,
                NewStockRack {
                    code: "A".into(),
                    shelves: 1,
                    cells_per_shelf: 2,
                    service_point_id: Some(point),
                    ..Default::default()
                },
            )
            .await?;
        let creator = actor_with(&[StockCreate, StockView, CashView, CashManage]);
        let offer = catalog::offer(c, "Поставка", None, false).await?;
        let mut body = json!({
            "request_key":"paid-once",
            "offer":{"id":offer.id,"version":offer.version},
            "item":{"name":"Разъём","price":15001,"quantity":2,"note":"Склад",
                    "place":{"rack_id":rack.id,"shelf":1,"cell":1}},
            "purchase":{"payment":{"amount":29000,"method":"card"},"note":"  Партия  "}
        });
        let decode = serde_json::from_value::<StockEntryCommand>;
        let command = decode(body.clone()).unwrap();
        for permissions in [
            [StockCreate, StockView, CashView],
            [StockCreate, StockView, CashManage],
        ] {
            assert!(matches!(
                c.create_stock_entry(&actor_with(&permissions), command.clone())
                    .await,
                Err(CoreError::Forbidden(_))
            ));
        }
        let (first, second) = tokio::join!(
            c.create_stock_entry(&creator, command.clone()),
            c.create_stock_entry(&creator, command.clone())
        );
        let saved = first?;
        assert_eq!(saved, second?);
        let item = c.get_stock_item(a, saved.id).await?;
        assert_eq!(
            (item.quantity, item.places[0].quantity, item.unplaced),
            (2, 2, 0)
        );
        assert_eq!(item.note, "Склад");
        assert_eq!(item.price, Money::from_kopecks(15001));
        let cash = c.cash_book(a, &Default::default()).await?;
        assert_eq!(cash.total, 1);
        let line = &cash.items[0];
        assert_eq!(line.point_id, point);
        assert_eq!(line.amount, Money::from_kopecks(-29000));
        assert_eq!(line.method, Some(PaymentMethod::Card));
        assert_eq!(line.category, "Закупка запчастей");
        assert!(!line.can_reverse);
        assert!(line.note.contains("Партия"));
        let report = c.stock_report(a, &Default::default()).await?;
        assert_eq!(report.total, 1);
        let row = &report.items[0];
        assert_eq!(row.point_id, point);
        assert_eq!(row.note, "Партия");
        assert_eq!(row.unit_price, item.price);
        assert_eq!(row.delta, 2);
        assert_eq!(report.totals.purchases, Some(Money::from_kopecks(29000)));
        assert_eq!(count_audit(c, "stock.offer_linked").await, 1);
        assert_eq!(count_audit(c, "stock.operation").await, 1);
        assert_eq!(count_audit(c, "cash.recorded").await, 1);
        body["purchase"]["payment"]["amount"] = json!(30002);
        assert_validation(
            c.create_stock_entry(&creator, decode(body.clone()).unwrap())
                .await,
            &[("request_key", "duplicate")],
        );
        body.as_object_mut().unwrap().remove("purchase");
        assert_validation(
            c.create_stock_entry(&creator, decode(body).unwrap()).await,
            &[("request_key", "duplicate")],
        );
    }
    Ok(())
}
