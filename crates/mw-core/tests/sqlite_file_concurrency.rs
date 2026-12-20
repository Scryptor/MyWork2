//! Боевая конфигурация SQLite: файл, WAL, пул из 5 соединений, много одновременных писателей.
mod common;

use std::sync::Arc;

use common::*;
use mw_core::{
    Actor, Core, CoreError, DatabaseKind, NewOrderPart, NewOrderPayment, NewStockItem, OrderFilter,
    OrderPatch, OrderSort,
};
use mw_db::entity::{order_part, order_payment};
use mw_domain::money::Money;
use mw_domain::permission::PermissionSet;
use sea_orm::{EntityTrait, PaginatorTrait};
use tokio::sync::Barrier;

/// PostgreSQL уже использует пул, а SQLite в памяти надо заменить файловой.
async fn writer_core(t: TestCore, dir: &tempfile::TempDir) -> Core {
    if t.core.database_kind() == DatabaseKind::Sqlite {
        file_sqlite_core(&dir.path().join("mw.sqlite")).await
    } else {
        t.core
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_orders_on_file_sqlite_do_not_fail() {
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let core = writer_core(t, &dir).await;

        const TASKS: usize = 20;
        let mut handles = Vec::new();
        for i in 0..TASKS {
            let core = core.clone();
            handles.push(tokio::spawn(async move {
                let who = admin();
                let order = core.create_order(&who, sample_new_order()).await?;
                core.update_order(
                    &who,
                    order.id,
                    1,
                    OrderPatch {
                        model: Some(format!("модель {i}")),
                        ..Default::default()
                    },
                )
                .await?;
                core.list_orders(&who, &OrderFilter::default(), OrderSort::default(), 50, 0)
                    .await?;
                Ok::<_, mw_core::CoreError>(())
            }));
        }
        for h in handles {
            h.await.unwrap().unwrap();
        }
        let total = core
            .list_orders(
                &admin(),
                &OrderFilter::default(),
                OrderSort::default(),
                1,
                0,
            )
            .await
            .unwrap()
            .total;
        assert_eq!(total, TASKS as u64);
        let rows = mw_db::entity::order::Entity::find()
            .all(core.db())
            .await
            .unwrap();
        assert!(rows.iter().all(|o| o.version == 2));

        core.db().clone().close().await.unwrap();
    }
}

const WRITERS: usize = 8;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn last_unit_on_file_sqlite_goes_to_one_writer() -> Result<(), CoreError> {
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let core = writer_core(t, &dir).await;
        let item = core
            .create_stock_item(
                &admin(),
                NewStockItem {
                    name: "Разъём зарядки".into(),
                    quantity: 1,
                    price: Money::from_rubles(150),
                    ..Default::default()
                },
            )
            .await?;

        let start = Arc::new(Barrier::new(WRITERS));
        let mut writers = Vec::new();
        for i in 0..WRITERS {
            let order = core.create_order(&admin(), sample_new_order()).await?;
            let part = NewOrderPart {
                stock_item_id: item.id,
                service_point_id: None,
                quantity: 1,
                request_key: format!("part-{i}"),
            };
            let core = core.clone();
            let start = start.clone();
            writers.push(tokio::spawn(async move {
                start.wait().await;
                core.add_order_part(&admin(), order.id, part).await
            }));
        }
        let mut successful = 0;
        for writer in writers {
            match writer.await.unwrap() {
                Ok(result) => {
                    successful += 1;
                    assert_eq!(result.parts.len(), 1);
                }
                Err(error) => {
                    assert_validation(Err::<(), _>(error), &[("quantity", "not_enough_stock")])
                }
            }
        }
        assert_eq!(successful, 1);
        assert_eq!(core.get_stock_item(&admin(), item.id).await?.quantity, 0);
        assert_eq!(order_part::Entity::find().count(core.db()).await?, 1);
        assert_eq!(count_audit(&core, "order.part_added").await, 1);
        core.db().clone().close().await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn payment_retries_on_file_sqlite_write_once() -> Result<(), CoreError> {
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let core = writer_core(t, &dir).await;
        let order = core.create_order(&admin(), sample_new_order()).await?;
        let role = role_id_by_name(&core, "Приёмщик").await;
        let id = insert_user_row(&core, "cashier", role, true).await;
        let cashier = Actor::for_tests(Some(id), "Приёмщик", PermissionSet::all());
        let payment = NewOrderPayment {
            payment_point_id: None,
            expected_version: None,
            expected_paid: None,
            expected_decision: None,
            payment_method: None,
            payment_time: None,
            day: core.now().date(),
            amount: Money::from_rubles(150),
            received_by: "Приёмщик".into(),
            request_key: "same".into(),
        };

        let start = Arc::new(Barrier::new(WRITERS));
        let mut writers = Vec::new();
        for _ in 0..WRITERS {
            let core = core.clone();
            let start = start.clone();
            let cashier = cashier.clone();
            let payment = payment.clone();
            writers.push(tokio::spawn(async move {
                start.wait().await;
                core.add_order_payment(&cashier, order.id, payment).await
            }));
        }
        for writer in writers {
            let result = writer.await.unwrap()?;
            assert_eq!(result.payments.len(), 1);
            assert_eq!(result.paid, payment.amount);
        }
        assert_eq!(order_payment::Entity::find().count(core.db()).await?, 1);
        assert_eq!(count_audit(&core, "order.payment_added").await, 1);
        core.db().clone().close().await?;
    }
    Ok(())
}
