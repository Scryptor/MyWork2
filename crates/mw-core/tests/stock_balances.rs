//! Один артикул на нескольких точках, в том числе без карты.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;

use common::{actor_with, admin, assert_validation, cores, count_audit};
use mw_core::{
    CoreError, NewStockItem, NewStockRack, StockBalanceUpdate, StockCellRef, StockFilter,
    StockItem, StockItemPatch, StockPointAssignment, StockPut, StockSort, StockSortField,
    StockTransfer, VersionedId,
};
use mw_domain::permission::Permission;

fn counts(i: &StockItem, point: Option<i64>) -> (i64, i64) {
    assert_eq!(
        i.balances.iter().map(|b| b.quantity).sum::<i64>(),
        i.quantity
    );
    assert_eq!(
        i.balances.iter().map(|b| b.unplaced).sum::<i64>(),
        i.unplaced
    );
    i.balances
        .iter()
        .find(|b| b.service_point_id == point)
        .map(|b| (b.quantity, b.unplaced))
        .unwrap_or_default()
}

#[tokio::test]
async fn transfer_and_assignment_require_stock_edit() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let owner = admin();
        let viewer = actor_with(&[Permission::StockView]);
        let from = c.create_service_point(&owner, "Центр").await?.id;
        let to = c.create_service_point(&owner, "Север").await?.id;
        let item = |point| NewStockItem {
            name: "Плата".into(),
            quantity: 2,
            service_point_id: point,
            ..Default::default()
        };
        let known = c.create_stock_item(&owner, item(Some(from))).await?;
        let unknown = c.create_stock_item(&owner, item(None)).await?;
        let transfer = StockTransfer {
            version: known.version,
            from,
            to,
            quantity: 1,
        };
        let assign = StockPointAssignment {
            service_point_id: to,
            items: vec![VersionedId {
                id: unknown.id,
                version: unknown.version,
            }],
        };
        assert!(matches!(
            c.transfer_stock(&viewer, known.id, transfer).await,
            Err(CoreError::Forbidden(Permission::StockEdit))
        ));
        assert!(matches!(
            c.assign_stock_point(&viewer, assign).await,
            Err(CoreError::Forbidden(Permission::StockEdit))
        ));
        for before in [known, unknown] {
            assert_eq!(
                c.get_stock_item(&owner, before.id).await?,
                before,
                "{}",
                t.label
            );
        }
        assert_eq!(count_audit(c, "stock.transferred").await, 0);
    }
    Ok(())
}

#[tokio::test]
async fn points_survive_shelving_transfer_and_restore() {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let x = c.create_service_point(a, "Центр").await.unwrap().id;
        let y = c.create_service_point(a, "Север").await.unwrap().id;
        let rack = c
            .create_stock_rack(
                a,
                NewStockRack {
                    code: "A".into(),
                    shelves: 1,
                    cells_per_shelf: 1,
                    service_point_id: Some(x),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let place = StockCellRef {
            rack_id: rack.id,
            shelf: 1,
            cell: 1,
        };
        let i = c
            .create_stock_item(
                a,
                NewStockItem {
                    name: "Матрица".into(),
                    quantity: 7,
                    service_point_id: Some(x),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(counts(&i, Some(x)), (7, 7));
        let i = c
            .put_stock(
                a,
                i.id,
                StockPut {
                    version: i.version,
                    place,
                    quantity: 4,
                    service_point_id: Some(x),
                },
            )
            .await
            .unwrap();
        assert_eq!(counts(&i, Some(x)), (7, 3));
        let filter = StockFilter {
            service_point_id: Some(x),
            unplaced_only: true,
            ..Default::default()
        };
        assert_eq!(c.search_stock(a, &filter, 20, 0).await.unwrap().total, 1);
        let transfer = StockTransfer {
            version: i.version,
            from: x,
            to: y,
            quantity: 5,
        };
        let i = c.transfer_stock(a, i.id, transfer.clone()).await.unwrap();
        assert_eq!(counts(&i, Some(x)), (2, 0));
        assert_eq!(counts(&i, Some(y)), (5, 5));
        assert_eq!(i.places[0].quantity, 2);
        for (point, expected) in [(x, 1), (y, 0), (0, 0)] {
            let at_cell = StockFilter {
                service_point_id: Some(point),
                place: Some(i.places[0].code.clone()),
                ..Default::default()
            };
            assert_eq!(
                c.search_stock(a, &at_cell, 20, 0).await.unwrap().total,
                expected
            );
        }
        assert_eq!(c.search_stock(a, &filter, 20, 0).await.unwrap().total, 0);
        assert!(matches!(
            c.transfer_stock(a, i.id, transfer).await,
            Err(CoreError::Conflict { .. })
        ));
        assert_validation(
            c.transfer_stock(
                a,
                i.id,
                StockTransfer {
                    version: i.version,
                    from: x,
                    to: y,
                    quantity: 3,
                },
            )
            .await,
            &[("quantity", "not_enough_stock")],
        );
        assert!(
            c.update_stock_item(
                a,
                i.id,
                i.version,
                StockItemPatch {
                    quantity: Some(1),
                    ..Default::default()
                }
            )
            .await
            .is_err()
        );
        let i = c.unplace_stock(a, i.id, place).await.unwrap();
        assert_eq!(counts(&i, Some(x)), (2, 2));
        assert_eq!(counts(&i, Some(y)), (5, 5));
        assert!(
            c.put_stock(
                a,
                i.id,
                StockPut {
                    version: i.version,
                    place,
                    quantity: 1,
                    service_point_id: None
                }
            )
            .await
            .is_err()
        );
        let i = c
            .put_stock(
                a,
                i.id,
                StockPut {
                    version: i.version,
                    place,
                    quantity: 1,
                    service_point_id: Some(y),
                },
            )
            .await
            .unwrap();
        assert_eq!(counts(&i, Some(x)), (3, 2));
        assert_eq!(counts(&i, Some(y)), (4, 4));
        c.delete_stock_item(a, i.id, i.version).await.unwrap();
        let i = c.restore_stock_item(a, i.id, i.version + 1).await.unwrap();
        assert_eq!(counts(&i, Some(x)), (3, 3));
        assert_eq!(counts(&i, Some(y)), (4, 4));
        assert_eq!(count_audit(c, "stock.transferred").await, 1);
    }
}

#[tokio::test]
async fn local_threshold_and_quantity_apply_before_pagination() {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let x = c.create_service_point(a, "Центр").await.unwrap().id;
        let y = c.create_service_point(a, "Север").await.unwrap().id;
        let i = c
            .create_stock_item(
                a,
                NewStockItem {
                    name: "Матрица".into(),
                    quantity: 20,
                    service_point_id: Some(y),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let cmd = StockBalanceUpdate {
            version: i.version,
            service_point_id: x,
            quantity: 2,
            restock_threshold: Some(3),
        };
        assert!(matches!(
            c.save_stock_balance(&actor_with(&[Permission::StockView]), i.id, cmd.clone())
                .await,
            Err(CoreError::Forbidden(Permission::StockEdit))
        ));
        assert_eq!(c.get_stock_item(a, i.id).await.unwrap(), i);
        assert_eq!(count_audit(c, "stock.balance_updated").await, 0);
        let i = c.save_stock_balance(a, i.id, cmd.clone()).await.unwrap();
        assert_eq!(i.quantity, 22);
        assert_eq!(
            c.save_stock_balance(a, i.id, cmd).await.unwrap().version,
            i.version
        );
        assert_eq!(count_audit(c, "stock.balance_updated").await, 1);
        c.create_stock_item(
            a,
            NewStockItem {
                name: "Другая".into(),
                quantity: 5,
                service_point_id: Some(x),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let filter = StockFilter {
            service_point_id: Some(x),
            sort: StockSort {
                field: StockSortField::Quantity,
                descending: false,
            },
            ..Default::default()
        };
        let page = c.search_stock(a, &filter, 1, 0).await.unwrap();
        assert_eq!((page.total, page.items[0].id), (2, i.id));
        let filter = StockFilter {
            restock: true,
            ..filter
        };
        assert_eq!(c.search_stock(a, &filter, 10, 0).await.unwrap().total, 1);
        let i = c
            .save_stock_balance(
                a,
                i.id,
                StockBalanceUpdate {
                    version: i.version,
                    service_point_id: x,
                    quantity: 0,
                    restock_threshold: Some(0),
                },
            )
            .await
            .unwrap();
        assert_eq!(i.quantity, 20);
        assert_eq!(c.search_stock(a, &filter, 10, 0).await.unwrap().total, 0);
        assert!(
            c.save_stock_balance(
                a,
                i.id,
                StockBalanceUpdate {
                    version: i.version,
                    service_point_id: x,
                    quantity: 1_000_000,
                    restock_threshold: None
                }
            )
            .await
            .is_err()
        );
    }
}

#[tokio::test]
async fn unknown_remainder_assignment_is_atomic_and_ignores_cells() {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let x = c.create_service_point(a, "Центр").await.unwrap().id;
        let rack = c
            .create_stock_rack(
                a,
                NewStockRack {
                    code: "A".into(),
                    shelves: 1,
                    cells_per_shelf: 1,
                    service_point_id: Some(x),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let place = StockCellRef {
            rack_id: rack.id,
            shelf: 1,
            cell: 1,
        };
        let new = NewStockItem {
            name: "Матрица".into(),
            quantity: 5,
            ..Default::default()
        };
        let i = c.create_stock_item(a, new.clone()).await.unwrap();
        let i = c
            .put_stock(
                a,
                i.id,
                StockPut {
                    version: i.version,
                    place,
                    quantity: 2,
                    service_point_id: None,
                },
            )
            .await
            .unwrap();
        let j = c.create_stock_item(a, new).await.unwrap();
        let j = c
            .save_stock_balance(
                a,
                j.id,
                StockBalanceUpdate {
                    version: j.version,
                    service_point_id: x,
                    quantity: 3,
                    restock_threshold: Some(4),
                },
            )
            .await
            .unwrap();
        let assign = |version| StockPointAssignment {
            service_point_id: x,
            items: vec![
                VersionedId {
                    id: i.id,
                    version: i.version,
                },
                VersionedId { id: j.id, version },
            ],
        };
        assert!(matches!(
            c.assign_stock_point(a, assign(j.version + 1)).await,
            Err(CoreError::Conflict { .. })
        ));
        assert_eq!(
            counts(&c.get_stock_item(a, i.id).await.unwrap(), None),
            (3, 3)
        );
        let filter = StockFilter {
            service_point_id: Some(0),
            ..Default::default()
        };
        assert_eq!(c.search_stock(a, &filter, 10, 0).await.unwrap().total, 2);
        c.assign_stock_point(a, assign(j.version)).await.unwrap();
        let after = c.get_stock_item(a, j.id).await.unwrap();
        assert_eq!(counts(&after, Some(x)), (8, 8));
        assert_eq!(after.balances[0].restock_threshold, Some(4));
        assert_eq!(after.version, j.version + 1);
        assert_eq!(count_audit(c, "stock.transferred").await, 2);
        assert_eq!(
            counts(&c.get_stock_item(a, i.id).await.unwrap(), Some(x)),
            (5, 3)
        );
        assert_eq!(c.search_stock(a, &filter, 10, 0).await.unwrap().total, 0);
    }
}

#[tokio::test]
async fn assignment_over_one_batch_is_atomic() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let point = c.create_service_point(a, "Центр").await?.id;
        for i in 1..=101 {
            c.create_stock_item(
                a,
                NewStockItem {
                    name: format!("Деталь {i:03}"),
                    quantity: 1,
                    ..Default::default()
                },
            )
            .await?;
        }

        let filter = StockFilter::default();
        let before = c.list_stock(a, &filter, 101, 0).await?;
        assert_eq!(before.items.len(), 101);
        let cmd = StockPointAssignment {
            service_point_id: point,
            items: before
                .items
                .iter()
                .map(|item| VersionedId {
                    id: item.id,
                    version: item.version,
                })
                .collect(),
        };
        let mut stale = cmd.clone();
        stale.items[100].version -= 1;
        assert!(matches!(
            c.assign_stock_point(a, stale).await,
            Err(CoreError::Conflict { id, .. }) if id == cmd.items[100].id
        ));
        assert_eq!(
            c.list_stock(a, &filter, 101, 0).await?,
            before,
            "{}",
            t.label
        );
        assert_eq!(count_audit(c, "stock.transferred").await, 0);

        c.assign_stock_point(a, cmd).await?;
        let after = c.list_stock(a, &filter, 101, 0).await?;
        assert_eq!(after.items.len(), 101);
        for (old, new) in before.items.iter().zip(&after.items) {
            assert_eq!((new.id, new.version), (old.id, old.version + 1));
            assert_eq!(counts(new, None), (0, 0));
            assert_eq!(counts(new, Some(point)), (1, 1));
        }
        assert_eq!(count_audit(c, "stock.transferred").await, 101);
    }
    Ok(())
}

#[tokio::test]
async fn assignment_list_limits() {
    for t in cores().await {
        let point = t
            .core
            .create_service_point(&admin(), "Центр")
            .await
            .unwrap()
            .id;
        let item = |id| VersionedId { id, version: 1 };
        for items in [
            vec![],
            (1..=501).map(item).collect(),
            vec![item(1), item(1)],
        ] {
            let cmd = StockPointAssignment {
                service_point_id: point,
                items,
            };
            assert_validation(
                t.core.assign_stock_point(&admin(), cmd).await,
                &[("items", "invalid")],
            );
        }
    }
}

#[tokio::test]
async fn changing_a_nonempty_racks_point_requires_confirmation_and_changes_only_its_cells() {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let x = c.create_service_point(a, "Центр").await.unwrap().id;
        let y = c.create_service_point(a, "Север").await.unwrap().id;
        let rack = c
            .create_stock_rack(
                a,
                NewStockRack {
                    code: "A".into(),
                    shelves: 1,
                    cells_per_shelf: 1,
                    service_point_id: Some(x),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let place = StockCellRef {
            rack_id: rack.id,
            shelf: 1,
            cell: 1,
        };
        let i = c
            .create_stock_item(
                a,
                NewStockItem {
                    name: "Матрица".into(),
                    quantity: 7,
                    service_point_id: Some(x),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let i = c
            .put_stock(
                a,
                i.id,
                StockPut {
                    version: i.version,
                    place,
                    quantity: 4,
                    service_point_id: Some(x),
                },
            )
            .await
            .unwrap();
        let patch = mw_core::StockRackPatch {
            service_point_id: Some(Some(y)),
            ..Default::default()
        };
        assert_validation(
            c.update_stock_rack(a, rack.id, patch.clone()).await,
            &[("move_contents", "required")],
        );
        let patch: mw_core::StockRackPatch =
            serde_json::from_value(serde_json::json!({"service_point_id":y,"move_contents":true}))
                .unwrap();
        c.update_stock_rack(a, rack.id, patch).await.unwrap();
        let moved = c.get_stock_item(a, i.id).await.unwrap();
        assert_eq!(moved.version, i.version + 1);
        assert_eq!(counts(&moved, Some(x)), (3, 3));
        assert_eq!(counts(&moved, Some(y)), (4, 0));
        let filter = StockFilter {
            service_point_id: Some(x),
            query: "Матрица".into(),
            ..Default::default()
        };
        assert!(!c.list_stock_racks(a, &filter).await.unwrap()[0].cells[0].found);
        let at_rack = StockFilter {
            place: Some("A".into()),
            ..filter.clone()
        };
        assert_eq!(c.search_stock(a, &at_rack, 10, 0).await.unwrap().total, 0);
        let filter = StockFilter {
            service_point_id: Some(y),
            ..filter
        };
        assert!(c.list_stock_racks(a, &filter).await.unwrap()[0].cells[0].found);
    }
}

#[tokio::test]
async fn empty_and_restock_belong_to_the_selected_branch_even_when_it_has_no_items() {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let x = c.create_service_point(a, "Центр").await.unwrap().id;
        let y = c.create_service_point(a, "Север").await.unwrap().id;
        let item = c
            .create_stock_item(
                a,
                NewStockItem {
                    name: "Матрица".into(),
                    quantity: 2,
                    service_point_id: Some(x),
                    restock_threshold: 1,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let filter = StockFilter {
            service_point_id: Some(y),
            out_of_stock: true,
            restock: true,
            ..Default::default()
        };
        assert_eq!(c.search_stock(a, &filter, 10, 0).await.unwrap().total, 0);
        c.transfer_stock(
            a,
            item.id,
            StockTransfer {
                version: item.version,
                from: x,
                to: y,
                quantity: 2,
            },
        )
        .await
        .unwrap();
        let filter = StockFilter {
            service_point_id: Some(x),
            ..filter
        };
        assert_eq!(c.search_stock(a, &filter, 10, 0).await.unwrap().total, 1);
    }
}

#[tokio::test]
async fn stock_writes_need_stock_view() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let i = c
            .create_stock_item(
                &admin(),
                NewStockItem {
                    name: "Плата".into(),
                    quantity: 1,
                    ..Default::default()
                },
            )
            .await?;
        let actor = &actor_with(&[Permission::StockEdit]);
        for result in [
            c.update_stock_item(actor, i.id, i.version, StockItemPatch::default())
                .await,
            c.save_stock_balance(
                actor,
                i.id,
                StockBalanceUpdate {
                    service_point_id: 0,
                    version: i.version,
                    quantity: 1,
                    restock_threshold: None,
                },
            )
            .await,
            c.transfer_stock(
                actor,
                i.id,
                StockTransfer {
                    version: i.version,
                    from: 0,
                    to: 0,
                    quantity: 1,
                },
            )
            .await,
        ] {
            assert!(
                matches!(result, Err(CoreError::Forbidden(Permission::StockView))),
                "{}",
                t.label
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn deleted_item_refuses_balance_changes() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let to = c.create_service_point(a, "Центр").await?.id;
        let i = c
            .create_stock_item(
                a,
                NewStockItem {
                    name: "Дисплей".into(),
                    quantity: 2,
                    ..Default::default()
                },
            )
            .await?;
        let version = i.version;
        c.delete_stock_item(a, i.id, version).await?;
        assert!(
            matches!(c.stock_returns(a, i.id).await, Err(CoreError::NotFound { id, .. }) if id == i.id)
        );
        let expected = &[("id", "deleted")];
        let update = StockBalanceUpdate {
            version,
            service_point_id: 0,
            quantity: 3,
            restock_threshold: None,
        };
        assert_validation(c.save_stock_balance(a, i.id, update).await, expected);
        let transfer = StockTransfer {
            version,
            from: 0,
            to,
            quantity: 1,
        };
        assert_validation(c.transfer_stock(a, i.id, transfer).await, expected);
        let assign = StockPointAssignment {
            service_point_id: to,
            items: vec![VersionedId { id: i.id, version }],
        };
        assert_validation(c.assign_stock_point(a, assign).await, expected);
    }
    Ok(())
}
