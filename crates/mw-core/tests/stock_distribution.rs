//! Распределение позиций без категории с предварительной проверкой списка.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;

use common::{actor_with, admin, cores, count_audit};
use mw_core::{
    CoreError, NewStockItem, PageRequest, StockDistributionRequest, StockDistributionTarget,
    StockItemPatch,
};
use mw_domain::permission::Permission;

fn item(device: &str, part: &str) -> NewStockItem {
    NewStockItem {
        name: "Деталь".into(),
        device_type: device.into(),
        part_type: part.into(),
        quantity: 3,
        ..Default::default()
    }
}

#[tokio::test]
async fn distribution_groups_names_and_only_assigns_confirmed_positions() -> Result<(), CoreError> {
    for t in cores().await {
        let a = admin();
        let first = t
            .core
            .create_stock_item(&a, item("Ноутбук", "Матрица"))
            .await?;
        let second = t
            .core
            .create_stock_item(&a, item("ноутбук", "МАТРИЦА"))
            .await?;
        let other = t
            .core
            .create_stock_item(&a, item("Ноутбук", "Память"))
            .await?;
        let unknown = t.core.create_stock_item(&a, item("", "")).await?;
        let preview = t.core.stock_distribution(&a).await?;
        assert_eq!(preview.groups.len(), 2);
        assert_eq!(preview.uncategorized, 4);
        let group = preview
            .groups
            .iter()
            .find(|g| g.part_type == "Матрица")
            .unwrap();
        assert_eq!(group.items.len(), 2);
        let request = StockDistributionRequest {
            token: preview.token,
            targets: vec![StockDistributionTarget {
                group_id: group.id,
                category_id: None,
            }],
        };
        let view = actor_with(&[Permission::StockView]);
        assert!(matches!(
            t.core.stock_distribution(&view).await,
            Err(CoreError::Forbidden(Permission::StockEdit))
        ));
        assert!(matches!(
            t.core.distribute_stock(&view, request.clone()).await,
            Err(CoreError::Forbidden(Permission::StockEdit))
        ));
        assert_eq!(t.core.stock_distribution(&a).await?.token, request.token);
        assert_eq!(count_audit(&t.core, "stock.updated").await, 0);
        t.core.distribute_stock(&a, request.clone()).await?;
        assert!(t.core.distribute_stock(&a, request).await.is_err());
        let tree = t.core.stock_categories(&a).await?;
        assert_eq!((tree.categories.len(), tree.uncategorized), (2, 2));
        let leaf = tree
            .categories
            .iter()
            .find(|c| c.name == "Матрица")
            .unwrap();
        for old in [first, second] {
            let saved = t.core.get_stock_item(&a, old.id).await?;
            assert_eq!(saved.category_id, Some(leaf.id));
            let history = t
                .core
                .stock_item_history(&a, old.id, PageRequest::default())
                .await?;
            assert_eq!(history.total, 2);
            assert_eq!(history.items[0].action, "stock.updated");
            assert_eq!(
                history.items[0].details,
                Some(serde_json::json!({
                    "changes": {"category_id": [null, leaf.id]}
                }))
            );
            assert_eq!(
                (saved.quantity, saved.part_type, saved.version),
                (3, old.part_type, old.version + 1)
            );
        }
        for old in [other, unknown] {
            assert_eq!(t.core.get_stock_item(&a, old.id).await?, old);
        }
        let next = t.core.stock_distribution(&a).await?;
        assert_eq!(next.groups.len(), 1);
        let id = next.groups[0].id;
        t.core
            .distribute_stock(
                &a,
                StockDistributionRequest {
                    token: next.token,
                    targets: vec![StockDistributionTarget {
                        group_id: id,
                        category_id: Some(leaf.id),
                    }],
                },
            )
            .await?;
        assert_eq!(t.core.stock_categories(&a).await?.uncategorized, 1);
    }
    Ok(())
}

#[tokio::test]
async fn distribution_never_partially_applies_a_stale_preview() -> Result<(), CoreError> {
    for t in cores().await {
        let a = admin();
        let first = t
            .core
            .create_stock_item(&a, item("Ноутбук", "Матрица"))
            .await?;
        let second = t
            .core
            .create_stock_item(&a, item("Ноутбук", "Матрица"))
            .await?;
        let preview = t.core.stock_distribution(&a).await?;
        t.core
            .update_stock_item(
                &a,
                second.id,
                second.version,
                StockItemPatch {
                    note: Some("Исправление".into()),
                    ..Default::default()
                },
            )
            .await?;
        let result = t
            .core
            .distribute_stock(
                &a,
                StockDistributionRequest {
                    token: preview.token,
                    targets: vec![StockDistributionTarget {
                        group_id: preview.groups[0].id,
                        category_id: None,
                    }],
                },
            )
            .await;
        assert!(matches!(result, Err(CoreError::Validation(_))));
        assert!(t.core.stock_categories(&a).await?.categories.is_empty());
        assert_eq!(t.core.get_stock_item(&a, first.id).await?, first);
    }
    Ok(())
}
