//! Одна позиция для нескольких устройств. Хранение, подбор, права и версия.
#![allow(clippy::unwrap_used)]

use crate::common::{
    actor_with, admin, assert_validation, audit_details, cores, sample_bundle, set_setting_directly,
};
use mw_core::{
    Core, CoreError, ImportMode, NewStockItem, NewStockRack, StockCellRef, StockCompatibleDevice,
    StockFilter, StockItemPatch,
};
use mw_domain::permission::Permission;
use sea_orm::ConnectionTrait;
use serde_json::json;

fn pair(brand: &str, model: &str) -> StockCompatibleDevice {
    StockCompatibleDevice {
        brand: brand.into(),
        model: model.into(),
    }
}

fn item(compatibility: Vec<StockCompatibleDevice>) -> NewStockItem {
    NewStockItem {
        brand: "Samsung".into(),
        model: "A505".into(),
        note: "Не для Honor A505".into(),
        compatibility,
        ..Default::default()
    }
}

fn exact(brand: &str, model: &str) -> StockFilter {
    StockFilter {
        brand: Some(brand.into()),
        model: Some(model.into()),
        ..Default::default()
    }
}

#[tokio::test]
async fn filtering_never_combines_pairs_or_duplicates_an_article() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let it = c
            .create_stock_item(
                &a,
                item(vec![
                    pair(" Honor ", " X9 "),
                    pair("samsung", "a505"),
                    pair("HONOR", "x9"),
                    pair("Mi", "X9"),
                    pair("Mi", "A505"),
                ]),
            )
            .await?;
        assert_eq!(
            it.compatibility,
            vec![pair("Honor", "X9"), pair("Mi", "X9"), pair("Mi", "A505")]
        );
        assert_eq!(it.display_name, "Samsung A505");
        assert_eq!(it.quantity, 0);
        let other = c
            .create_stock_item(
                &a,
                NewStockItem {
                    name: "Плата".into(),
                    compatibility: vec![pair("Honor", "X9")],
                    ..Default::default()
                },
            )
            .await?;
        for (f, n) in [
            (exact("Samsung", "A505"), 1),
            (exact(" Honor ", "x9"), 2),
            (exact("Honor", "A505"), 0),
            (exact("Samsung", "X9"), 0),
            (exact("Mi", "X"), 0),
            (
                StockFilter {
                    model: Some("X9".into()),
                    ..Default::default()
                },
                2,
            ),
            (
                StockFilter {
                    brand: Some("Mi".into()),
                    ..Default::default()
                },
                1,
            ),
            (
                StockFilter {
                    query: "плата".into(),
                    ..exact("Honor", "X9")
                },
                1,
            ),
        ] {
            let page = c.list_stock(&a, &f, 1, 0).await?;
            assert_eq!(page.total, n, "{f:?}");
            assert_eq!(page.items.len(), usize::from(n > 0));
        }
        let page = c.list_stock(&a, &exact("Honor", "X9"), 1, 1).await?;
        assert_eq!(page.total, 2);
        assert_eq!(page.items, vec![other]);
    }
    Ok(())
}

#[tokio::test]
async fn compatibility_is_versioned_audited_and_preserved_on_restore() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let reader = actor_with(&[Permission::StockView]);
        let editor = actor_with(&[Permission::StockEdit, Permission::StockView]);
        let creator = actor_with(&[Permission::StockCreate]);
        let new = item(vec![pair("Honor", "X9")]);
        assert!(matches!(
            c.create_stock_item(&reader, new.clone()).await,
            Err(CoreError::Forbidden(Permission::StockCreate))
        ));
        let it = c.create_stock_item(&creator, new).await?;
        assert_eq!(c.get_stock_item(&reader, it.id).await?, it);
        let patch = StockItemPatch {
            compatibility: Some(vec![pair("Honor", "X9 Pro")]),
            ..Default::default()
        };
        assert!(matches!(
            c.update_stock_item(&reader, it.id, 1, patch.clone()).await,
            Err(CoreError::Forbidden(Permission::StockEdit))
        ));
        let changed = c
            .update_stock_item(&editor, it.id, 1, patch.clone())
            .await?;
        assert_eq!(changed.version, 2);
        assert_eq!(changed.compatibility, vec![pair("Honor", "X9 Pro")]);
        assert_eq!(
            c.update_stock_item(&editor, it.id, 1, patch).await?,
            changed
        );
        let clear = StockItemPatch {
            compatibility: Some(vec![]),
            ..Default::default()
        };
        assert!(matches!(
            c.update_stock_item(&editor, it.id, 1, clear.clone()).await,
            Err(CoreError::Conflict {
                current_version: 2,
                ..
            })
        ));
        let history = audit_details(c, "stock.updated").await;
        assert_eq!(history.len(), 1);
        assert_eq!(
            history[0]["changes"]["compatibility"],
            json!([it.compatibility, changed.compatibility])
        );
        let same = c
            .update_stock_item(
                &editor,
                it.id,
                2,
                StockItemPatch {
                    note: Some("Новая".into()),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(same.compatibility, changed.compatibility);
        c.delete_stock_item(&admin(), it.id, 3).await?;
        let filter = exact("HONOR", "  x9   pro ");
        assert_eq!(c.list_stock(&reader, &filter, 50, 0).await?.total, 0);
        let restored = c.restore_stock_item(&admin(), it.id, 4).await?;
        assert_eq!(restored.compatibility, changed.compatibility);
        assert_eq!(
            c.list_stock(&reader, &filter, 50, 0).await?.items,
            vec![restored]
        );
        let emptied = c.update_stock_item(&editor, it.id, 5, clear).await?;
        assert!(emptied.compatibility.is_empty());
        assert_eq!(c.list_stock(&reader, &filter, 50, 0).await?.total, 0);
    }
    Ok(())
}

/// Файловая SQLite с WAL, чтобы запись могла завершиться во время чтения.
async fn pooled_core(
    t: &crate::common::TestCore,
    dir: &tempfile::TempDir,
) -> Result<Core, CoreError> {
    if t.core.database_kind() != mw_core::DatabaseKind::Sqlite {
        return Ok(t.core.clone());
    }
    let db = mw_db::connect(&mw_db::sqlite_url(&dir.path().join("mywork.db"))).await?;
    mw_db::migrate(&db).await?;
    Core::open(db, t.clock.clone(), "UTC").await
}

async fn parallel_stock_read(after_query: usize, list: bool) -> Result<(), CoreError> {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let writer = pooled_core(&t, &dir).await?;
        let before = writer
            .create_stock_item(&admin(), item(vec![pair("Honor", "X9")]))
            .await?;
        let mut db = writer.db().clone();
        // Сразу после выбранного запроса читателя даём другому соединению сохранить новую версию.
        // До завершения записи читатель не сможет перейти к следующему запросу.
        let remaining = Arc::new(AtomicUsize::new(0));
        let counter = remaining.clone();
        let other = writer.clone();
        db.set_metric_callback(move |_| {
            if counter.fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                == Ok(1)
            {
                tokio::task::block_in_place(|| {
                    tokio::runtime::Handle::current().block_on(other.update_stock_item(
                        &admin(),
                        before.id,
                        before.version,
                        StockItemPatch {
                            compatibility: Some(vec![pair("Honor", "X8")]),
                            ..Default::default()
                        },
                    ))
                })
                .unwrap();
            }
        });
        let reader = Core::open(db, t.clock.clone(), "UTC").await?;
        remaining.store(after_query, Ordering::Relaxed);
        if list {
            let page = reader
                .list_stock(&admin(), &exact("Honor", "X9"), 50, 0)
                .await?;
            assert_eq!(page.total, 1);
            assert_eq!(
                page.items.as_slice(),
                std::slice::from_ref(&before),
                "{}",
                t.label
            );
        } else {
            assert_eq!(
                reader.get_stock_item(&admin(), before.id).await?,
                before,
                "{}",
                t.label
            );
        }
        let after = writer.get_stock_item(&admin(), before.id).await?;
        assert_eq!(after.version, 2);
        assert_eq!(after.compatibility, [pair("Honor", "X8")]);
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn snapshot_keeps_card_version_and_pairs_together() -> Result<(), CoreError> {
    parallel_stock_read(1, false).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn snapshot_keeps_total_and_filtered_page_together() -> Result<(), CoreError> {
    parallel_stock_read(1, true).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn snapshot_keeps_filtered_page_and_pairs_together() -> Result<(), CoreError> {
    parallel_stock_read(2, true).await
}

#[tokio::test]
async fn parallel_edits_cannot_mix_or_overwrite_lists() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let actor = admin();
        let it = c.create_stock_item(&actor, item(vec![])).await?;
        let edit = |model: &str| StockItemPatch {
            compatibility: Some(vec![pair("Honor", model)]),
            ..Default::default()
        };
        let (first, second) = tokio::join!(
            c.update_stock_item(&actor, it.id, it.version, edit("X9")),
            c.update_stock_item(&actor, it.id, it.version, edit("X8"))
        );
        let (saved, conflict, model) = if first.is_ok() {
            (first?, second, "X9")
        } else {
            (second?, first, "X8")
        };
        assert!(matches!(
            conflict,
            Err(CoreError::Conflict {
                current_version: 2,
                ..
            })
        ));
        assert_eq!(saved.compatibility, vec![pair("Honor", model)]);
        assert_eq!(c.get_stock_item(&actor, it.id).await?, saved);
        assert_eq!(audit_details(c, "stock.updated").await.len(), 1);
    }
    Ok(())
}

#[tokio::test]
async fn incomplete_or_oversized_pairs_are_rejected() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        for (entry, code) in [
            (pair(" ", "X"), "required"),
            (pair("Mi", ""), "required"),
            (pair("Mi", &"я".repeat(201)), "too_long"),
            (pair(&"я".repeat(201), "X"), "too_long"),
        ] {
            assert_validation(
                c.create_stock_item(&a, item(vec![entry])).await,
                &[("compatibility", code)],
            );
        }
        let devices = |n| (0..n).map(|i| pair("Honor", &format!("X{i}"))).collect();
        assert_validation(
            c.create_stock_item(&a, item(devices(201))).await,
            &[("compatibility", "too_many")],
        );
        let it = c.create_stock_item(&a, item(devices(200))).await?;
        assert_eq!(it.compatibility.len(), 200);
        let changed = c
            .update_stock_item(
                &a,
                it.id,
                1,
                StockItemPatch {
                    brand: Some("Honor".into()),
                    model: Some("X199".into()),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(changed.compatibility, devices(199));
    }
    Ok(())
}

#[tokio::test]
async fn reindex_rebuilds_both_pairs_and_preserves_cross_field_search_on_map()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let rack = c
            .create_stock_rack(
                &a,
                NewStockRack {
                    code: "A".into(),
                    label: String::new(),
                    shelves: 1,
                    cells_per_shelf: 1,
                    service_point_id: None,
                },
            )
            .await?;
        let it = c
            .create_stock_item(
                &a,
                NewStockItem {
                    quantity: 1,
                    place: Some(StockCellRef {
                        rack_id: rack.id,
                        shelf: 1,
                        cell: 1,
                    }),
                    ..item(vec![pair("Honor", "X9")])
                },
            )
            .await?;
        c.db()
            .execute_unprepared("UPDATE stock_items SET brand_key='',model_key='',search_text=''")
            .await?;
        c.db()
            .execute_unprepared("UPDATE stock_compatibility SET brand_key='',model_key=''")
            .await?;
        set_setting_directly(c, "search_index_version", json!(6)).await;
        let fresh = Core::open(c.db().clone(), t.clock.clone(), "UTC").await?;
        for f in [
            exact("Samsung", "A505"),
            exact("Honor", "X9"),
            StockFilter {
                query: "samsung x9".into(),
                ..Default::default()
            },
        ] {
            assert_eq!(
                fresh.list_stock(&a, &f, 50, 0).await?.items,
                vec![it.clone()]
            );
        }
        let f = StockFilter {
            query: "samsung x9".into(),
            ..Default::default()
        };
        assert!(fresh.list_stock_racks(&a, &f).await?[0].cells[0].found);
        assert_eq!(fresh.reindex_search(&a).await?.stock_items, 0);
    }
    Ok(())
}

#[tokio::test]
async fn full_replacement_clears_compatibility_and_indexes_imported_items() -> Result<(), CoreError>
{
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let core = pooled_core(&t, &dir).await?;
        let it = core
            .create_stock_item(&admin(), item(vec![pair("Honor", "X9")]))
            .await?;
        assert_eq!(it.id, 1);
        assert_eq!(it.compatibility, vec![pair("Honor", "X9")]);
        core.import_bundle(
            &admin(),
            sample_bundle(),
            ImportMode::Replace {
                backup_dir: dir.path().join("backups").join("before"),
                attachments_dir: dir.path().join("attachments"),
            },
        )
        .await?;
        let page = core
            .list_stock(&admin(), &exact("Samsung", "A52"), 50, 0)
            .await?;
        assert_eq!(page.total, 1);
        assert!(page.items[0].compatibility.is_empty());
    }
    Ok(())
}
