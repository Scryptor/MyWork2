//! Предложения поставщиков хранят собственные названия, цену и связь с одной позицией.
#![allow(clippy::unwrap_used)]

use crate::common::{
    actor_with, admin, assert_validation, catalog, cores, count_audit, insert_user_row,
};
use mw_core::{
    Actor, AuditFilter, Core, CoreError, NewRole, NewStockItem, PageRequest, RolePatch,
    StockItemRef, StockOffer, StockOfferLink, StockOfferLinkState, StockOfferPatch,
    StockOfferQuery,
};
use mw_domain::money::Money;
use mw_domain::permission::Permission::{
    AuditView, StockCreate, StockDelete, StockEdit, StockView,
};
use mw_domain::permission::PermissionSet;
use serde_json::{Value, json};

fn query(text: &str) -> StockOfferQuery {
    StockOfferQuery {
        query: text.into(),
        ..Default::default()
    }
}

fn for_item(id: i64) -> StockOfferQuery {
    StockOfferQuery {
        stock_item_id: Some(id),
        ..Default::default()
    }
}

async fn edit(core: &Core, id: i64, version: i64, patch: Value) -> Result<StockOffer, CoreError> {
    core.update_stock_offer(
        &admin(),
        id,
        version,
        serde_json::from_value(patch).unwrap(),
    )
    .await
}

fn link(version: i64, id: i64, item_version: i64) -> StockOfferLink {
    StockOfferLink {
        version,
        target: Some(StockItemRef {
            id,
            version: item_version,
        }),
    }
}

fn unlink(version: i64) -> StockOfferLink {
    StockOfferLink {
        version,
        target: None,
    }
}

#[test]
fn unlink_is_explicit_and_only_price_is_nullable() {
    let command = |v| serde_json::from_value::<StockOfferLink>(v);
    assert_eq!(
        command(json!({"version":4,"target":null})).unwrap(),
        unlink(4)
    );
    assert!(command(json!({"version":4})).is_err());
    assert!(command(json!({"version":4,"target":{"id":2}})).is_err());
    assert!(command(json!({"version":4,"target":{"id":2,"version":1,"price":0}})).is_err());
    let patch = |v| serde_json::from_value::<StockOfferPatch>(v);
    assert_eq!(patch(json!({})).unwrap().price, None);
    assert_eq!(patch(json!({"price":null})).unwrap().price, Some(None));
    assert!(patch(json!({"sku":null})).is_err());
    assert!(patch(json!({"hidden":null})).is_err());
    assert!(patch(json!({"stock_item_id":null})).is_err());
}

#[tokio::test]
async fn offer_key_is_not_a_phone() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let supplier = "Ёлка";
        let original = catalog::offer(c, supplier, None, false).await?;
        let mut ids = vec![original.id];
        for sku in [
            "12",
            "AB-12",
            "ab-12",
            "AB12",
            "990123456789",
            "880123456789",
        ] {
            let other = catalog::offer(c, "Временный", None, false).await?;
            let row = edit(
                c,
                other.id,
                other.version,
                json!({"supplier":" елка ", "sku":format!(" {sku} ")}),
            )
            .await?;
            assert_eq!(row.sku, sku);
            ids.push(row.id);
        }
        let page = c.stock_offers(&admin(), query("12")).await?;
        assert_eq!(page.total, 7);
        assert_eq!(
            page.items[0].id, ids[1],
            "точный артикул выше совпадения по части"
        );
        assert_eq!(
            c.stock_offers(&admin(), query("ab-12")).await?.items[0].id,
            ids[3]
        );
        let page = c.stock_offers(&admin(), query("990123456789")).await?;
        assert_eq!(page.total, 1);
        assert_eq!(page.items[0].id, ids[5]);
        assert_eq!(
            c.stock_offers(&admin(), query("110123456789")).await?.total,
            0
        );
        assert_eq!(
            c.stock_offers(&admin(), query("плата 880123456789"))
                .await?
                .total,
            1
        );
        let another = catalog::offer(c, "Временный", None, false).await?;
        let no_code = edit(
            c,
            another.id,
            another.version,
            json!({"supplier":supplier,"sku":"  ","name":"Ёлка"}),
        )
        .await?;
        assert_eq!(no_code.sku, "");
        assert_validation(
            edit(
                c,
                original.id,
                original.version,
                json!({"sku":"","name":" елка "}),
            )
            .await,
            &[("name", "duplicate")],
        );
        // Артикул одной записи может совпасть с ключом по имени другой.
        let same_text = catalog::offer(c, "Временный", None, false).await?;
        let coded = edit(
            c,
            same_text.id,
            same_text.version,
            json!({
                "supplier": supplier, "sku": "елка"
            }),
        )
        .await?;
        let found = c
            .stock_offers(
                &admin(),
                StockOfferQuery {
                    supplier: Some(" елка ".into()),
                    limit: 2,
                    ..query(" елка ")
                },
            )
            .await?;
        assert_eq!(found.items[0].id, coded.id);
        assert_eq!(found.items[1].id, no_code.id);
        assert_eq!(
            c.stock_offers(&admin(), query("0012")).await?.items[0].id,
            original.id
        );
    }
    Ok(())
}

#[tokio::test]
async fn suppliers_filters_index_and_page_follow_changes() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let first = catalog::offer(c, "Ёлка", None, false).await?;
        let second = catalog::offer(c, "Маяк", None, false).await?;
        let third = catalog::offer(c, "", None, false).await?;
        edit(
            c,
            second.id,
            second.version,
            json!({"supplier":"елка","sku":"T%_9","brand":"Заря","model":"А42"}),
        )
        .await?;
        let found = c.stock_offers(&admin(), query("ЗАРЯ А42 ёлка %_")).await?;
        assert_eq!(found.total, 1);
        assert_eq!(found.items[0].id, second.id);
        assert_eq!(c.stock_offers(&admin(), query("Маяк")).await?.total, 0);
        assert_eq!(c.stock_offers(&admin(), query("%")).await?.total, 1);
        let page = c
            .stock_offers(
                &admin(),
                StockOfferQuery {
                    supplier: Some(" Ёлка ".into()),
                    linked: Some(false),
                    limit: 1,
                    offset: 1,
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(page.total, 2);
        assert_eq!(page.items[0].id, second.id);
        let unnamed = c
            .stock_offers(
                &admin(),
                StockOfferQuery {
                    supplier: Some(String::new()),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(unnamed.total, 1);
        assert_eq!(unnamed.items[0].id, third.id);
        assert_eq!(c.stock_suppliers(&admin()).await?, ["елка"]);
        t.clock.advance(chrono::Duration::minutes(1));
        edit(c, first.id, first.version, json!({"price":0})).await?;
        assert_eq!(c.stock_suppliers(&admin()).await?, ["Ёлка"]);
        assert_validation(
            c.stock_offers(
                &admin(),
                StockOfferQuery {
                    limit: 0,
                    offset: u64::MAX,
                    ..Default::default()
                },
            )
            .await,
            &[("limit", "out_of_range"), ("offset", "out_of_range")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn two_suppliers_one_item() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let item = c
            .create_stock_item(
                &admin(),
                NewStockItem {
                    name: "Модуль".into(),
                    quantity: 3,
                    price: Money::from_kopecks(220000),
                    ..Default::default()
                },
            )
            .await?;
        let a = catalog::offer(c, "Вектор", None, false).await?;
        let b = catalog::offer(c, "Спектр", None, false).await?;
        let editor = actor_with(&[StockView, StockEdit]);
        let mut changes = c.subscribe_stock_changes(&editor)?;
        for row in [&a, &b] {
            let saved = c
                .set_stock_offer_link(&editor, row.id, link(row.version, item.id, item.version))
                .await?;
            assert_eq!(
                saved.link,
                StockOfferLinkState::Live {
                    id: item.id,
                    version: item.version,
                    display_name: "Модуль".into()
                }
            );
            assert_eq!(saved.version, row.version + 1);
            assert!(changes.has_changed().unwrap());
            changes.borrow_and_update();
        }
        let price = edit(c, a.id, a.version + 1, json!({"price":238000})).await?;
        assert_eq!(price.price, Some(Money::from_kopecks(238000)));
        let page = c.stock_offers(&editor, for_item(item.id)).await?;
        assert_eq!(page.total, 2);
        assert_eq!(page.items[0], price);
        let freed = c
            .set_stock_offer_link(&editor, a.id, unlink(price.version))
            .await?;
        assert_eq!(freed.link, StockOfferLinkState::Free);
        assert_eq!(
            c.stock_offers(
                &editor,
                StockOfferQuery {
                    linked: Some(true),
                    ..Default::default()
                }
            )
            .await?
            .items[0]
                .id,
            b.id
        );
        assert_eq!(c.get_stock_item(&editor, item.id).await?, item);
        let history = c
            .stock_item_history(&editor, item.id, PageRequest::default())
            .await?;
        assert_eq!(history.total, 4);
        assert_eq!(history.items[0].action, "stock.offer_unlinked");
        assert_eq!(history.items[0].details.as_ref().unwrap()["offer_id"], a.id);
        assert_eq!(history.items[1].action, "stock.offer_linked");
        assert_eq!(history.items[1].details.as_ref().unwrap()["offer_id"], b.id);
        assert_eq!(count_audit(c, "stock.offer_updated").await, 1);
    }
    Ok(())
}

#[tokio::test]
async fn offer_permissions() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let item = catalog::item(c).await?;
        let row = catalog::offer(c, "Вектор", None, false).await?;
        let blind = actor_with(&[StockEdit, StockCreate, StockDelete]);
        let viewer = actor_with(&[StockView]);
        let creator = actor_with(&[StockView, StockCreate]);
        assert!(matches!(
            c.stock_suppliers(&blind).await,
            Err(CoreError::Forbidden(StockView))
        ));
        assert!(matches!(
            c.stock_offers(&blind, query("")).await,
            Err(CoreError::Forbidden(StockView))
        ));
        assert_eq!(c.stock_suppliers(&viewer).await?, ["Вектор"]);
        assert_eq!(c.stock_offers(&viewer, query("")).await?.total, 1);
        for (actor, required) in [
            (&blind, StockView),
            (&viewer, StockEdit),
            (&creator, StockEdit),
        ] {
            let patch = StockOfferPatch {
                hidden: Some(true),
                ..Default::default()
            };
            assert!(
                matches!(c.update_stock_offer(actor, row.id, row.version, patch).await, Err(CoreError::Forbidden(p)) if p == required)
            );
            assert!(
                matches!(c.set_stock_offer_link(actor, row.id, link(row.version, item, 1)).await, Err(CoreError::Forbidden(p)) if p == required)
            );
            assert!(
                matches!(c.set_stock_offer_link(actor, row.id, unlink(row.version)).await, Err(CoreError::Forbidden(p)) if p == required)
            );
        }
        assert_eq!(
            c.stock_offers(&viewer, query("")).await?.items[0].link,
            StockOfferLinkState::Free
        );
    }
    Ok(())
}

async fn stale_editor(c: &Core, retained: &[&str]) -> Result<Actor, CoreError> {
    let role = c
        .create_role(
            &admin(),
            NewRole {
                name: "Кладовщик".into(),
                permissions: PermissionSet::from_codes([
                    "stock_view",
                    "stock_edit",
                    "stock_delete",
                ]),
            },
        )
        .await?;
    let id = insert_user_row(c, "store", role.id, true).await;
    let actor = Actor::for_tests(Some(id), "Автор", role.permissions);
    c.update_role(
        &admin(),
        role.id,
        role.version,
        RolePatch {
            permissions: Some(PermissionSet::from_codes(retained.iter().copied())),
            ..Default::default()
        },
    )
    .await?;
    Ok(actor)
}

#[tokio::test]
async fn offer_update_rechecks_edit_permission() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let row = catalog::offer(c, "Вектор", None, false).await?;
        let actor = stale_editor(c, &["stock_view"]).await?;
        let patch = StockOfferPatch {
            hidden: Some(true),
            ..Default::default()
        };
        assert!(matches!(
            c.update_stock_offer(&actor, row.id, row.version, patch)
                .await,
            Err(CoreError::Forbidden(StockEdit))
        ));
        assert_eq!(
            c.stock_offers(&admin(), query("")).await?.items[0].version,
            row.version
        );
    }
    Ok(())
}

#[tokio::test]
async fn offer_link_rechecks_view_permission() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let item = catalog::item(c).await?;
        let row = catalog::offer(c, "Вектор", None, false).await?;
        let actor = stale_editor(c, &["stock_edit"]).await?;
        assert!(matches!(
            c.set_stock_offer_link(&actor, row.id, link(row.version, item, 1))
                .await,
            Err(CoreError::Forbidden(StockView))
        ));
        assert_eq!(c.stock_offers(&admin(), for_item(item)).await?.total, 0);
    }
    Ok(())
}

#[tokio::test]
async fn offer_writes_respect_revoked_access_to_deleted_item() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let item = catalog::item(c).await?;
        let row = catalog::offer(c, "Вектор", Some(item), false).await?;
        c.delete_stock_item(&admin(), item, 1).await?;
        let actor = stale_editor(c, &["stock_view", "stock_edit"]).await?;
        let patch = StockOfferPatch {
            price: Some(None),
            ..Default::default()
        };
        let saved = c
            .update_stock_offer(&actor, row.id, row.version, patch)
            .await?;
        assert_validation(
            c.set_stock_offer_link(&actor, row.id, unlink(saved.version))
                .await,
            &[("target", "unavailable")],
        );
        assert_eq!(saved.link, StockOfferLinkState::Unavailable);
        assert_eq!(
            c.stock_offers(&admin(), for_item(item)).await?.items[0].version,
            saved.version
        );
    }
    Ok(())
}

#[tokio::test]
async fn hidden_offer_keeps_identity() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let item = catalog::item(c).await?;
        let row = catalog::offer(c, "Вектор", Some(item), false).await?;
        let other = catalog::offer(c, "Спектр", None, false).await?;
        let hidden = edit(c, row.id, row.version, json!({"hidden":true})).await?;
        assert!(hidden.hidden);
        assert!(matches!(hidden.link, StockOfferLinkState::Live { id, .. } if id == item));
        assert_eq!(c.stock_offers(&admin(), query("")).await?.total, 1);
        assert_eq!(
            c.stock_offers(&admin(), for_item(item)).await?.items,
            std::slice::from_ref(&hidden)
        );
        let mut visible = for_item(item);
        visible.hidden = Some(false);
        assert_eq!(c.stock_offers(&admin(), visible).await?.total, 0);
        assert_validation(
            edit(c, other.id, other.version, json!({"supplier":" вектор "})).await,
            &[("sku", "duplicate_hidden")],
        );
        let page = c
            .stock_offers(
                &admin(),
                StockOfferQuery {
                    hidden: Some(true),
                    ..query("0012")
                },
            )
            .await?;
        assert_eq!(page.items[0], hidden);
        let free = c
            .set_stock_offer_link(&admin(), hidden.id, unlink(hidden.version))
            .await?;
        assert!(free.hidden);
        assert!(matches!(
            c.set_stock_offer_link(&admin(), hidden.id, link(free.version, item, 1))
                .await,
            Err(CoreError::Validation(_))
        ));
        let visible = edit(c, free.id, free.version, json!({"hidden":false})).await?;
        assert!(!visible.hidden);
        assert_eq!(c.stock_offers(&admin(), query("")).await?.total, 2);
    }
    Ok(())
}

#[tokio::test]
async fn deleted_link_is_redacted() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let item = catalog::item(c).await?;
        let row = catalog::offer(c, "Вектор", None, false).await?;
        let row = c
            .set_stock_offer_link(&admin(), row.id, link(row.version, item, 1))
            .await?;
        let other = catalog::offer(c, "Спектр", None, false).await?;
        c.delete_stock_item(&admin(), item, 1).await?;
        let editor = actor_with(&[StockView, StockEdit]);
        let page = c
            .stock_offers(
                &editor,
                StockOfferQuery {
                    linked: Some(true),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(page.total, 1);
        let visible = &page.items[0];
        assert_eq!(visible.link, StockOfferLinkState::Unavailable);
        assert_eq!(
            serde_json::to_value(visible).unwrap()["link"],
            json!({"kind":"unavailable"})
        );
        assert!(
            serde_json::to_value(visible)
                .unwrap()
                .get("stock_item_id")
                .is_none()
        );
        assert_eq!(c.stock_offers(&editor, for_item(item)).await?.total, 0);
        let page = c.stock_offers(&admin(), for_item(item)).await?;
        assert_eq!(
            page.items[0].link,
            StockOfferLinkState::Deleted { id: item }
        );
        let saved = c
            .update_stock_offer(
                &editor,
                row.id,
                row.version,
                StockOfferPatch {
                    price: Some(None),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(saved.link, StockOfferLinkState::Unavailable);
        for cmd in [
            unlink(row.version),
            link(row.version, item, 1),
            unlink(saved.version),
            link(saved.version, item, 1),
            link(saved.version, item + 1, 1),
        ] {
            assert_validation(
                c.set_stock_offer_link(&editor, row.id, cmd).await,
                &[("target", "unavailable")],
            );
        }
        for id in [item, item + 1] {
            assert_validation(
                c.set_stock_offer_link(&editor, other.id, link(other.version, id, 1))
                    .await,
                &[("target", "unavailable")],
            );
        }
        let restored = c.restore_stock_item(&admin(), item, 2).await?;
        assert!(
            matches!(c.stock_offers(&editor, for_item(item)).await?.items[0].link, StockOfferLinkState::Live { id, .. } if id == item)
        );
        c.delete_stock_item(&admin(), item, restored.version)
            .await?;
        let freed = c
            .set_stock_offer_link(&admin(), row.id, unlink(saved.version))
            .await?;
        assert_eq!(freed.link, StockOfferLinkState::Free);
    }
    Ok(())
}

#[tokio::test]
async fn deleted_link_events_are_hidden_before_count_and_pagination_until_restored()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let reader = actor_with(&[StockView]);
        let auditor = actor_with(&[AuditView]);
        let item = catalog::item(c).await?;
        let other_item = catalog::item(c).await?;
        let other = catalog::offer(c, "Спектр", None, false).await?;
        c.set_stock_offer_link(&admin(), other.id, link(other.version, other_item, 1))
            .await?;
        let row = catalog::offer(c, "Вектор", None, false).await?;
        let attached = c
            .set_stock_offer_link(&admin(), row.id, link(row.version, item, 1))
            .await?;
        let free = c
            .set_stock_offer_link(&admin(), row.id, unlink(attached.version))
            .await?;
        c.set_stock_offer_link(&admin(), row.id, link(free.version, item, 1))
            .await?;
        let events = AuditFilter {
            action_prefix: Some("stock.offer_".into()),
            ..Default::default()
        };
        let own = AuditFilter {
            stock_item_id: Some(item),
            ..events.clone()
        };
        assert_eq!(c.list_audit(&auditor, &events, 10, 0).await?.total, 4);
        assert_eq!(
            c.stock_item_history(&reader, item, PageRequest::default())
                .await?
                .total,
            4
        );

        c.delete_stock_item(&admin(), item, 1).await?;
        // Удаление видно в истории как прежде, оба вида событий связи исключены до разбивки.
        let history = c
            .stock_item_history(
                &reader,
                item,
                PageRequest {
                    limit: 1,
                    offset: 1,
                },
            )
            .await?;
        assert_eq!(history.total, 2);
        assert_eq!(history.items[0].action, "stock.created");
        assert_eq!(
            c.stock_item_history(&reader, item, PageRequest::default())
                .await?
                .items[0]
                .action,
            "stock.deleted"
        );
        for actor in [&reader, &auditor] {
            let filtered = c.list_audit(actor, &own, 10, 0).await?;
            assert_eq!(filtered.total, 0);
            assert!(filtered.items.is_empty());
        }
        // Права на общий журнал недостаточно. В нём остаётся событие другой действующей позиции.
        let visible = c.list_audit(&auditor, &events, 1, 0).await?;
        assert_eq!(visible.total, 1);
        assert_eq!(visible.items[0].stock_item_id, Some(other_item));
        assert_eq!(c.list_audit(&admin(), &own, 10, 0).await?.total, 3);
        assert_eq!(
            c.stock_item_history(&admin(), item, PageRequest::default())
                .await?
                .total,
            5
        );

        c.restore_stock_item(&admin(), item, 2).await?;
        let restored = c
            .stock_item_history(&reader, item, PageRequest::default())
            .await?;
        assert_eq!(restored.total, 6);
        assert_eq!(restored.items[2].action, "stock.offer_linked");
        assert_eq!(restored.items[3].action, "stock.offer_unlinked");
        assert_eq!(c.list_audit(&auditor, &events, 10, 0).await?.total, 4);
        assert_eq!(c.list_audit(&reader, &own, 10, 0).await?.total, 3);
    }
    Ok(())
}

#[tokio::test]
async fn stale_offer_edits_and_repeated_commands_do_not_add_history() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let item = catalog::item(c).await?;
        let another = catalog::item(c).await?;
        let row = catalog::offer(c, "Вектор", None, false).await?;
        let mut changes = c.subscribe_stock_changes(&admin())?;
        let first = edit(
            c,
            row.id,
            row.version,
            json!({"name":" Плата 2 ", "price":null}),
        )
        .await?;
        assert_eq!((first.name.as_str(), first.price), ("Плата 2", None));
        assert!(changes.has_changed().unwrap());
        changes.borrow_and_update();
        assert_eq!(
            edit(
                c,
                row.id,
                row.version,
                json!({"name":" Плата 2 ", "price":null})
            )
            .await?,
            first
        );
        assert!(
            matches!(edit(c, row.id, row.version, json!({"price":0})).await, Err(CoreError::Conflict{current_version,..}) if current_version == first.version)
        );
        assert_eq!(count_audit(c, "stock.offer_updated").await, 1);
        assert!(
            matches!(c.set_stock_offer_link(&admin(), row.id, link(row.version,item,1)).await, Err(CoreError::Conflict{current_version,..}) if current_version == first.version)
        );
        assert!(
            matches!(c.set_stock_offer_link(&admin(), row.id, link(first.version,item,0)).await, Err(CoreError::Conflict{id,current_version:1,..}) if id == item)
        );
        assert!(!changes.has_changed().unwrap());
        let command = link(first.version, item, 1);
        let linked = c.set_stock_offer_link(&admin(), row.id, command).await?;
        changes.borrow_and_update();
        assert_eq!(
            c.set_stock_offer_link(&admin(), row.id, command).await?,
            linked
        );
        assert!(matches!(
            c.set_stock_offer_link(&admin(), row.id, link(linked.version, another, 1))
                .await,
            Err(CoreError::Validation(_))
        ));
        assert!(matches!(
            c.set_stock_offer_link(&admin(), row.id, unlink(first.version))
                .await,
            Err(CoreError::Conflict { .. })
        ));
        assert_eq!(count_audit(c, "stock.offer_linked").await, 1);
        assert!(!changes.has_changed().unwrap());
        let freed = c
            .set_stock_offer_link(&admin(), row.id, unlink(linked.version))
            .await?;
        changes.borrow_and_update();
        assert_eq!(
            c.set_stock_offer_link(&admin(), row.id, unlink(linked.version))
                .await?,
            freed
        );
        assert_eq!(count_audit(c, "stock.offer_unlinked").await, 1);
        assert!(!changes.has_changed().unwrap());
    }
    Ok(())
}

#[tokio::test]
async fn concurrent_links_cannot_replace_each_other() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let one = catalog::item(c).await?;
        let two = catalog::item(c).await?;
        let row = catalog::offer(c, "Вектор", None, false).await?;
        let actor = admin();
        let (a, b) = tokio::join!(
            c.set_stock_offer_link(&actor, row.id, link(row.version, one, 1)),
            c.set_stock_offer_link(&actor, row.id, link(row.version, two, 1))
        );
        assert!(
            matches!(
                (&a, &b),
                (Ok(_), Err(CoreError::Conflict { .. })) | (Err(CoreError::Conflict { .. }), Ok(_))
            ),
            "{a:?} {b:?}"
        );
        let page = c.stock_offers(&actor, query("")).await?;
        assert_eq!(page.items[0], a.or(b)?);
        assert_eq!(count_audit(c, "stock.offer_linked").await, 1);
    }
    Ok(())
}

#[tokio::test]
async fn validate_offer_fields_before_writing() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let row = catalog::offer(c, "Вектор", None, false).await?;
        let edit_row = async |p| edit(c, row.id, row.version, p).await;
        assert_validation(
            edit_row(json!({"name":"  "})).await,
            &[("name", "required")],
        );
        for field in [
            "supplier",
            "sku",
            "name",
            "device_type",
            "part_type",
            "brand",
            "model",
            "color",
            "category_path",
        ] {
            let max = if field == "category_path" { 1000 } else { 200 };
            assert_validation(
                edit_row(json!({field:"Я".repeat(max+1)})).await,
                &[(field, "too_long")],
            );
        }
        for price in [-1, 1_000_000_001] {
            assert_validation(
                edit_row(json!({"price":price})).await,
                &[("price", "out_of_range")],
            );
        }
        let edge = edit_row(
            json!({"name":"Я".repeat(200),"category_path":"я".repeat(1000),"price":1000000000}),
        )
        .await?;
        assert_eq!(edge.price, Some(Money::from_kopecks(1_000_000_000)));
        assert_eq!(
            edit(c, row.id, edge.version, json!({"price":0}))
                .await?
                .price,
            Some(Money::from_kopecks(0))
        );
    }
    Ok(())
}

#[tokio::test]
async fn offer_search_accepts_full_names_and_rejects_oversized_paste() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let supplier = "Ф".repeat(200);
        let row = catalog::offer(c, &supplier, None, false).await?;
        let name = format!("{}ЯЯ", "Я ".repeat(99));
        let saved = edit(c, row.id, row.version, json!({"name":name})).await?;
        let found = c
            .stock_offers(
                &admin(),
                StockOfferQuery {
                    supplier: Some(supplier),
                    ..query(&name)
                },
            )
            .await?;
        assert_eq!(found.items, [saved]);
        let oversized = StockOfferQuery {
            supplier: Some("Ф".repeat(201)),
            ..query(&"я ".repeat(2_000))
        };
        assert_validation(
            c.stock_offers(&admin(), oversized).await,
            &[("query", "too_long"), ("supplier", "too_long")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn nul_is_invalid_for_both_backends() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let row = catalog::offer(c, "Вектор", None, false).await?;
        assert_validation(
            edit(c, row.id, row.version, json!({"sku":"AB\0CD"})).await,
            &[("sku", "invalid")],
        );
        assert_validation(
            c.stock_offers(&admin(), query("A\0B")).await,
            &[("query", "invalid")],
        );
    }
    Ok(())
}
