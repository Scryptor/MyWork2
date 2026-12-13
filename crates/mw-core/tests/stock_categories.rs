//! Категории склада, независимые от полей позиции и от мест хранения.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;

use common::{actor_with, admin, assert_validation, cores, count_audit};
use mw_core::{
    Core, CoreError, NewStockCategory, NewStockItem, NewStockRack, StockCategory,
    StockCategoryPatch, StockCellRef, StockFilter, StockItemPatch,
};
use mw_domain::permission::Permission;
use serde_json::json;

fn new_category(name: &str, parent_id: Option<i64>) -> NewStockCategory {
    NewStockCategory {
        name: name.into(),
        parent_id,
    }
}

async fn category(core: &Core, name: &str, parent: Option<i64>) -> StockCategory {
    core.create_stock_category(&admin(), new_category(name, parent))
        .await
        .unwrap()
}

fn move_to(parent: Option<i64>) -> StockCategoryPatch {
    StockCategoryPatch {
        parent_id: Some(parent),
        ..Default::default()
    }
}

fn item(name: &str, category_id: Option<i64>) -> NewStockItem {
    NewStockItem {
        name: name.into(),
        category_id,
        ..Default::default()
    }
}

#[tokio::test]
async fn category_permissions_and_invalid_input() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let viewer = actor_with(&[Permission::StockView]);
        let editor = actor_with(&[Permission::StockEdit, Permission::StockView]);
        let hidden = actor_with(&[Permission::StockEdit]);
        assert!(matches!(
            c.create_stock_category(&hidden, new_category("Скрытая", None))
                .await,
            Err(CoreError::Forbidden(Permission::StockView))
        ));
        assert!(matches!(
            c.stock_categories(&actor_with(&[])).await,
            Err(CoreError::Forbidden(Permission::StockView))
        ));
        assert!(matches!(
            c.create_stock_category(&viewer, new_category("Корень", None))
                .await,
            Err(CoreError::Forbidden(Permission::StockEdit))
        ));
        let main = c
            .create_stock_category(&editor, new_category("  Разъёмы  ", None))
            .await?;
        assert_eq!(
            (main.name.as_str(), main.version, main.positions),
            ("Разъёмы", 1, 0)
        );
        assert_eq!(
            c.stock_categories(&viewer).await?.categories,
            vec![main.clone()]
        );
        assert!(matches!(
            c.update_stock_category(&hidden, main.id, 1, move_to(None))
                .await,
            Err(CoreError::Forbidden(Permission::StockView))
        ));
        assert!(matches!(
            c.delete_stock_category(&hidden, main.id, 1).await,
            Err(CoreError::Forbidden(Permission::StockView))
        ));
        assert!(matches!(
            c.update_stock_category(&viewer, main.id, 1, move_to(None))
                .await,
            Err(CoreError::Forbidden(Permission::StockEdit))
        ));
        assert!(matches!(
            c.delete_stock_category(&viewer, main.id, 1).await,
            Err(CoreError::Forbidden(Permission::StockEdit))
        ));
        for (name, code) in [
            ("  ", "required"),
            ("РАЗЪЕМЫ", "duplicate"),
            ("Па\0мять", "invalid"),
            (&"Я".repeat(101), "too_long"),
        ] {
            assert_validation(
                c.create_stock_category(&editor, new_category(name, None))
                    .await,
                &[("name", code)],
            );
        }
        assert_validation(
            c.create_stock_category(&editor, new_category("Соты", Some(999)))
                .await,
            &[("parent_id", "invalid")],
        );
        assert_validation(
            c.create_stock_item(&admin(), item("Дисплей", Some(999)))
                .await,
            &[("category_id", "invalid")],
        );
        let sub = category(c, "Разъёмы", Some(main.id)).await;
        assert_validation(
            c.update_stock_category(&editor, sub.id, 1, move_to(None))
                .await,
            &[("name", "duplicate")],
        );
        assert_eq!(count_audit(c, "stock_category.created").await, 2);
    }
    Ok(())
}

#[tokio::test]
async fn moving_a_branch_preserves_items_and_rejects_cycles_and_stale_writes()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let mut events = c.subscribe_stock_changes(&a)?;
        let root = category(c, "Ноутбуки", None).await;
        assert!(events.has_changed().unwrap());
        let mid = category(c, "Матрицы", Some(root.id)).await;
        let leaf = category(c, "BOE", Some(mid.id)).await;
        let display = c
            .create_stock_item(&a, item("Панель", Some(leaf.id)))
            .await?;
        for parent in [root.id, leaf.id] {
            assert_validation(
                c.update_stock_category(&a, root.id, 1, move_to(Some(parent)))
                    .await,
                &[("parent_id", "cycle")],
            );
        }
        for id in [root.id, leaf.id] {
            assert!(matches!(
                c.delete_stock_category(&a, id, 1).await,
                Err(CoreError::InUse(_))
            ));
        }
        events.borrow_and_update();
        let patch: StockCategoryPatch =
            serde_json::from_value(json!({"parent_id":null,"name":" Дисплеи "})).unwrap();
        let moved = c.update_stock_category(&a, mid.id, 1, patch).await?;
        assert_eq!(
            (
                moved.parent_id,
                moved.name.as_str(),
                moved.positions,
                moved.version
            ),
            (None, "Дисплеи", 1, 2)
        );
        assert!(events.has_changed().unwrap());
        events.borrow_and_update();
        assert_eq!(
            c.update_stock_category(&a, mid.id, 1, move_to(None))
                .await?,
            moved
        );
        assert!(!events.has_changed().unwrap());
        assert_eq!(count_audit(c, "stock_category.updated").await, 1);
        assert!(matches!(
            c.update_stock_category(&a, mid.id, 1, move_to(Some(root.id)))
                .await,
            Err(CoreError::Conflict {
                current_version: 2,
                ..
            })
        ));
        assert!(matches!(
            c.delete_stock_category(&a, mid.id, 1).await,
            Err(CoreError::Conflict {
                current_version: 2,
                ..
            })
        ));
        assert_eq!(c.get_stock_item(&a, display.id).await?, display);
        assert_eq!(
            c.stock_categories(&a)
                .await?
                .categories
                .iter()
                .find(|r| r.id == root.id)
                .unwrap()
                .positions,
            0
        );
        c.delete_stock_category(&a, root.id, 1).await?;
        assert!(events.has_changed().unwrap());
        assert_eq!(count_audit(c, "stock_category.deleted").await, 1);
    }
    Ok(())
}

#[tokio::test]
async fn categories_filter_before_pagination_and_highlight_matching_cells_only()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let root = category(c, "Ноутбуки", None).await.id;
        let mid = category(c, "Матрицы", Some(root)).await.id;
        let leaf = category(c, "BOE", Some(mid)).await.id;
        let rack = c
            .create_stock_rack(
                &a,
                NewStockRack {
                    code: "A".into(),
                    shelves: 1,
                    cells_per_shelf: 2,
                    ..Default::default()
                },
            )
            .await?;
        let at = |cell| {
            Some(StockCellRef {
                rack_id: rack.id,
                shelf: 1,
                cell,
            })
        };
        let mut rows = Vec::new();
        for (name, cat, qty, threshold, place) in [
            ("Альфа 14", None, 2, 4, at(2)),
            ("Бета 14", Some(leaf), 2, 3, at(1)),
            ("Вега 14", Some(mid), 8, 3, at(2)),
            ("Гамма 15", Some(leaf), 1, 3, None),
            ("Дельта 16", Some(root), 0, 1, None),
        ] {
            rows.push(
                c.create_stock_item(
                    &a,
                    NewStockItem {
                        quantity: qty,
                        restock_threshold: threshold,
                        place,
                        ..item(name, cat)
                    },
                )
                .await?,
            );
        }
        let tree = c.stock_categories(&a).await?;
        assert_eq!((tree.total, tree.uncategorized), (5, 1));
        for (id, n) in [(root, 4), (mid, 3), (leaf, 2)] {
            assert_eq!(
                tree.categories
                    .iter()
                    .find(|r| r.id == id)
                    .unwrap()
                    .positions,
                n
            );
        }
        let branch = StockFilter {
            category_id: Some(root),
            ..Default::default()
        };
        let result = c.list_stock(&a, &branch, 1, 1).await?;
        assert_eq!(result.total, 4);
        assert_eq!(result.items, [rows[2].clone()]);
        let filter = StockFilter {
            restock: true,
            query: "14".into(),
            ..branch.clone()
        };
        assert_eq!(
            c.list_stock(&a, &filter, 50, 0).await?.items,
            [rows[1].clone()]
        );
        let racks = c.list_stock_racks(&a, &filter).await?;
        assert!(racks[0].cells[0].found);
        assert!(!racks[0].cells[1].found);
        assert_eq!(racks[0].cells[1].positions, 2);
        let leaf_only = StockFilter {
            category_id: Some(leaf),
            ..Default::default()
        };
        let racks = c.list_stock_racks(&a, &leaf_only).await?;
        assert!(racks[0].cells[0].found);
        assert!(!racks[0].cells[1].found);
        let loose = StockFilter {
            uncategorized: true,
            ..Default::default()
        };
        assert_eq!(
            c.list_stock(&a, &loose, 50, 0).await?.items,
            [rows[0].clone()]
        );
        let racks = c.list_stock_racks(&a, &loose).await?;
        assert!(!racks[0].cells[0].found);
        assert!(racks[0].cells[1].found);
        let unplaced = StockFilter {
            unplaced_only: true,
            ..branch.clone()
        };
        let zero = StockFilter {
            out_of_stock: true,
            ..branch
        };
        assert_eq!(
            c.list_stock(&a, &unplaced, 50, 0).await?.items,
            [rows[3].clone()]
        );
        assert_eq!(
            c.list_stock(&a, &zero, 50, 0).await?.items,
            [rows[4].clone()]
        );
        let r = &rows[1];
        let clear: StockItemPatch = serde_json::from_value(json!({"category_id":null})).unwrap();
        let cleared = c.update_stock_item(&a, r.id, 1, clear.clone()).await?;
        assert_eq!((cleared.category_id, cleared.version), (None, 2));
        assert_eq!(cleared.places, r.places);
        assert_eq!(cleared.quantity, r.quantity);
        assert_eq!(c.update_stock_item(&a, r.id, 1, clear).await?, cleared);
        assert_eq!(count_audit(c, "stock.updated").await, 1);
        assert_validation(
            c.update_stock_item(
                &a,
                r.id,
                2,
                StockItemPatch {
                    category_id: Some(Some(999)),
                    ..Default::default()
                },
            )
            .await,
            &[("category_id", "invalid")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn restored_item_keeps_category_unless_removed_in_the_meantime() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let leaf = category(c, "Батареи", None).await;
        let r = c.create_stock_item(&a, item("Батарея", None)).await?;
        let patch = StockItemPatch {
            category_id: Some(Some(leaf.id)),
            ..Default::default()
        };
        let r = c.update_stock_item(&a, r.id, r.version, patch).await?;
        let r = c
            .update_stock_item(
                &a,
                r.id,
                r.version,
                StockItemPatch {
                    brand: Some("Бренд".into()),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(r.category_id, Some(leaf.id));
        c.delete_stock_item(&a, r.id, r.version).await?;
        let state = c.stock_categories(&a).await?;
        assert_eq!((state.total, state.categories[0].positions), (0, 0));
        let r = c.restore_stock_item(&a, r.id, r.version + 1).await?;
        assert_eq!(r.category_id, Some(leaf.id));
        c.delete_stock_item(&a, r.id, r.version).await?;
        c.delete_stock_category(&a, leaf.id, 1).await?;
        let r = c.restore_stock_item(&a, r.id, r.version + 1).await?;
        assert_eq!(r.category_id, None);
        assert_eq!(c.stock_categories(&a).await?.uncategorized, 1);
    }
    Ok(())
}

#[tokio::test]
async fn transfer_preserves_later_parent_and_item_category() -> Result<(), CoreError> {
    for t in cores().await {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("мастерская");
        std::fs::create_dir(&data).unwrap();
        let copy = root.path().join("перенос");
        let c = t.core.with_attachments_dir(data);
        let a = admin();
        let leaf = category(&c, "Матрицы", None).await;
        // Перенос читает по 128 строк в порядке номеров. Родитель во второй порции.
        for n in 1..128 {
            category(&c, &format!("Группа {n}"), None).await;
        }
        let parent = category(&c, "Ноутбуки", None).await;
        c.update_stock_category(&a, leaf.id, 1, move_to(Some(parent.id)))
            .await?;
        let item = c
            .create_stock_item(&a, item("Матрица", Some(leaf.id)))
            .await?;
        c.export_workshop(&a, &copy).await?;
        let db = mw_db::connect(&mw_db::sqlite_url(&copy.join("mywork.db"))).await?;
        let restored = Core::open(db.clone(), t.clock, "UTC").await?;
        assert_eq!(
            restored.stock_categories(&a).await?,
            c.stock_categories(&a).await?
        );
        assert_eq!(restored.get_stock_item(&a, item.id).await?, item);
        assert!(category(&restored, "Телефоны", None).await.id > parent.id);
        db.close().await?;
    }
    Ok(())
}
