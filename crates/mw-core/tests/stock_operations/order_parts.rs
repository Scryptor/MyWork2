//! Запчасти заказа: списание со склада, возврат, повтор запроса, гонка за последнюю штуку,
//! версии заказа и позиции, удалённые заказ и позиция, права.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use crate::common::{
    self, TestCore, actor_with, admin, assert_validation, cores, sample_new_order,
};
use mw_core::{
    Actor, AuditEntry, AuditFilter, CoreError, NewOrderPart, NewStockItem, Order, OrderParts,
    OrderPatch, SettingsPatch, StockItem, StockItemPatch,
};
use mw_db::entity::{order_part, stock_item};
use mw_domain::money::Money;
use mw_domain::permission::{Permission, PermissionSet};
use mw_domain::stock::MAX_STOCK_QUANTITY;
use sea_orm::{
    ActiveModelTrait, ConnectionTrait, DatabaseTransaction, DbBackend, EntityTrait, PaginatorTrait,
    QuerySelect, Set, Statement, TransactionTrait,
};
use std::time::Duration;

/// Позиция склада с наименованием, остатком и ценой в рублях.
async fn item(t: &TestCore, name: &str, quantity: i64, rubles: i64) -> StockItem {
    t.core
        .create_stock_item(
            &admin(),
            NewStockItem {
                name: name.into(),
                quantity,
                price: Money::from_rubles(rubles),
                ..Default::default()
            },
        )
        .await
        .unwrap()
}

async fn order(t: &TestCore) -> Order {
    t.core
        .create_order(&admin(), sample_new_order())
        .await
        .unwrap()
}

fn part(stock_item_id: i64, quantity: i64, key: &str) -> NewOrderPart {
    NewOrderPart {
        stock_item_id,
        service_point_id: None,
        quantity,
        request_key: key.into(),
    }
}

#[tokio::test]
async fn write_off_uses_order_point_and_returns_there_after_relocation() -> Result<(), CoreError> {
    for t in cores().await {
        let a = t.core.create_service_point(&admin(), "Центр").await?.id;
        let b = t.core.create_service_point(&admin(), "Север").await?.id;
        let o = common::create_order_with(&t, |n| n.service_point_id = Some(a)).await;
        let it = t
            .core
            .create_stock_item(
                &admin(),
                NewStockItem {
                    name: "Дисплей".into(),
                    quantity: 3,
                    service_point_id: Some(a),
                    ..Default::default()
                },
            )
            .await?;
        let request = part(it.id, 2, "local");
        let added = t
            .core
            .add_order_part(&admin(), o.id, request.clone())
            .await?;
        let row = &added.parts[0];
        assert_eq!(row.service_point_id, Some(a));
        assert_eq!(t.core.get_stock_item(&admin(), it.id).await?.quantity, 1);
        assert!(
            item_journal(&t, it.id, "order.part_added").await[0]
                .summary
                .contains("Центр")
        );
        let hidden = t.core.list_order_parts(&actor_with(&[]), o.id).await?;
        assert_eq!(hidden.parts[0].service_point_id, None);
        t.core
            .update_order(
                &admin(),
                o.id,
                o.version,
                OrderPatch {
                    service_point_id: Some(Some(b)),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(
            t.core
                .add_order_part(&admin(), o.id, request.clone())
                .await?,
            added
        );
        let wrong_point = NewOrderPart {
            service_point_id: Some(b),
            ..request.clone()
        };
        assert_validation(
            t.core
                .add_order_part(&admin(), o.id, wrong_point.clone())
                .await,
            &[("request_key", "duplicate")],
        );
        t.core.return_order_part(&admin(), o.id, row.id).await?;
        let returned = t.core.get_stock_item(&admin(), it.id).await?;
        assert_eq!(returned.quantity, 3);
        let local = returned
            .balances
            .iter()
            .find(|p| p.service_point_id == Some(a))
            .unwrap();
        assert_eq!((local.quantity, local.unplaced), (3, 3));
        assert!(
            item_journal(&t, it.id, "order.part_returned").await[0]
                .summary
                .contains("Центр")
        );
        assert_validation(
            t.core.add_order_part(&admin(), o.id, wrong_point).await,
            &[("request_key", "duplicate")],
        );
        assert!(
            t.core
                .add_order_part(&admin(), o.id, request)
                .await?
                .parts
                .is_empty()
        );
        assert_eq!(t.core.get_stock_item(&admin(), it.id).await?, returned);
    }
    Ok(())
}

#[tokio::test]
async fn another_point_and_unassigned_stock_require_an_explicit_source() -> Result<(), CoreError> {
    for t in cores().await {
        let a = t.core.create_service_point(&admin(), "Центр").await?.id;
        let b = t.core.create_service_point(&admin(), "Север").await?.id;
        let o = common::create_order_with(&t, |n| n.service_point_id = Some(a)).await;
        let remote = t
            .core
            .create_stock_item(
                &admin(),
                NewStockItem {
                    name: "Дисплей".into(),
                    quantity: 2,
                    service_point_id: Some(b),
                    ..Default::default()
                },
            )
            .await?;
        let unassigned = item(&t, "Стекло", 2, 100).await;
        for (it, source, key) in [(remote, b, "remote"), (unassigned, 0, "unknown")] {
            let request = part(it.id, 1, key);
            assert_validation(
                t.core.add_order_part(&admin(), o.id, request.clone()).await,
                &[("quantity", "not_enough_stock")],
            );
            assert_eq!(t.core.get_stock_item(&admin(), it.id).await?, it);
            assert!(item_journal(&t, it.id, "order.part_added").await.is_empty());
            let added = t
                .core
                .add_order_part(
                    &admin(),
                    o.id,
                    NewOrderPart {
                        service_point_id: Some(source),
                        ..request
                    },
                )
                .await?;
            let row = added
                .parts
                .iter()
                .find(|p| p.stock_item_id == Some(it.id))
                .unwrap();
            assert_eq!(row.service_point_id, (source != 0).then_some(source));
            assert_eq!(t.core.get_stock_item(&admin(), it.id).await?.quantity, 1);
        }
    }
    Ok(())
}

#[tokio::test]
async fn write_off_only_uses_the_selected_points_cells() -> Result<(), CoreError> {
    use mw_core::{NewStockRack, StockCellRef, StockPut, StockTransfer};

    for t in cores().await {
        let a = t.core.create_service_point(&admin(), "Центр").await?.id;
        let b = t.core.create_service_point(&admin(), "Север").await?.id;
        let order = common::create_order_with(&t, |n| n.service_point_id = Some(b)).await;
        let it = t
            .core
            .create_stock_item(
                &admin(),
                NewStockItem {
                    name: "Дисплей".into(),
                    service_point_id: Some(a),
                    quantity: 6,
                    ..Default::default()
                },
            )
            .await?;
        let mut it = t
            .core
            .transfer_stock(
                &admin(),
                it.id,
                StockTransfer {
                    from: a,
                    to: b,
                    quantity: 3,
                    version: it.version,
                },
            )
            .await?;
        for (code, id) in [("A", a), ("B", b)] {
            let rack = t
                .core
                .create_stock_rack(
                    &admin(),
                    NewStockRack {
                        code: code.into(),
                        label: String::new(),
                        service_point_id: Some(id),
                        shelves: 1,
                        cells_per_shelf: 1,
                    },
                )
                .await?;
            it = t
                .core
                .put_stock(
                    &admin(),
                    it.id,
                    StockPut {
                        version: it.version,
                        service_point_id: Some(id),
                        place: StockCellRef {
                            rack_id: rack.id,
                            shelf: 1,
                            cell: 1,
                        },
                        quantity: 2,
                    },
                )
                .await?;
        }
        assert_validation(
            t.core
                .add_order_part(&admin(), order.id, part(it.id, 4, "over"))
                .await,
            &[("quantity", "not_enough_stock")],
        );
        let added = t
            .core
            .add_order_part(&admin(), order.id, part(it.id, 2, "two"))
            .await?;
        let after = t.core.get_stock_item(&admin(), it.id).await?;
        assert_eq!((after.quantity, after.unplaced), (4, 1));
        assert_eq!(
            after
                .places
                .iter()
                .map(|p| (p.service_point_id, p.quantity))
                .collect::<Vec<_>>(),
            [(Some(a), 2), (Some(b), 1)]
        );
        assert_eq!(added.parts[0].places, [after.places[1].code.clone()]);
        t.core
            .return_order_part(&admin(), order.id, added.parts[0].id)
            .await?;
        let returned = t.core.get_stock_item(&admin(), it.id).await?;
        assert_eq!(returned.places, after.places);
        assert_eq!(
            returned
                .balances
                .iter()
                .find(|p| p.service_point_id == Some(b))
                .unwrap()
                .unplaced,
            2
        );
        let reader = actor_with(&[Permission::OrdersEdit]);
        let history = t
            .core
            .order_history(&reader, order.id, Default::default())
            .await?;
        let journal = t
            .core
            .list_audit(
                &reader,
                &AuditFilter {
                    client_id: Some(order.client_id),
                    ..Default::default()
                },
                50,
                0,
            )
            .await?;
        for entries in [history.items, journal.items] {
            let movements: Vec<_> = entries
                .iter()
                .filter(|e| e.action.starts_with("order.part_"))
                .collect();
            assert_eq!(movements.len(), 2);
            for entry in movements {
                assert!(entry.summary.contains("Дисплей"));
                assert!(!entry.summary.contains("Север") && !entry.summary.contains("из ячеек"));
                let details = entry.details.as_ref().unwrap();
                assert!(details.get("service_point_id").is_none());
                assert!(details.get("places_reduced").is_none());
                assert!(!details.to_string().contains("Север"));
            }
        }
        let auditor = actor_with(&[Permission::AuditView]);
        let history = t
            .core
            .order_history(&auditor, order.id, Default::default())
            .await?;
        let record = history
            .items
            .iter()
            .find(|e| e.action == "order.part_added")
            .unwrap();
        assert!(record.summary.contains("Север") && record.summary.contains("из ячеек"));
        assert_eq!(record.details.as_ref().unwrap()["service_point_id"], b);
    }
    Ok(())
}

/// Позиция прямо из БД — и удалённая тоже.
async fn stored(t: &TestCore, id: i64) -> stock_item::Model {
    stock_item::Entity::find_by_id(id)
        .one(t.core.db())
        .await
        .unwrap()
        .unwrap()
}

/// Все строки запчастей всех заказов.
async fn part_rows(t: &TestCore) -> u64 {
    order_part::Entity::find().count(t.core.db()).await.unwrap()
}

/// Записи журнала позиции с этим действием, старые сверху.
async fn item_journal(t: &TestCore, id: i64, action: &str) -> Vec<AuditEntry> {
    let mut entries: Vec<AuditEntry> = t
        .core
        .list_audit(
            &admin(),
            &AuditFilter {
                stock_item_id: Some(id),
                ..Default::default()
            },
            50,
            0,
        )
        .await
        .unwrap()
        .items
        .into_iter()
        .filter(|e| e.action == action)
        .collect();
    entries.reverse();
    entries
}

fn not_found(res: Result<OrderParts, CoreError>, entity: &str, id: i64) {
    match res {
        Err(CoreError::NotFound { entity: e, id: i }) => {
            assert_eq!((e, i), (entity, id));
        }
        other => panic!("ожидалось «не найдено» {entity} №{id}, получено {other:?}"),
    }
}

fn forbidden(res: Result<OrderParts, CoreError>, permission: Permission) {
    match res {
        Err(CoreError::Forbidden(p)) => assert_eq!(p, permission),
        other => panic!("ожидался отказ в праве {permission:?}, получено {other:?}"),
    }
}

#[tokio::test]
async fn write_off_takes_from_stock_with_snapshot() -> Result<(), CoreError> {
    for t in cores().await {
        let it = item(&t, "Дисплей A52", 3, 2500).await;
        let o = order(&t).await;
        let parts = t
            .core
            .add_order_part(&admin(), o.id, part(it.id, 2, "first"))
            .await?;
        assert_eq!(parts.total, Money::from_rubles(5000), "{}", t.label);
        assert_eq!(parts.parts.len(), 1, "{}", t.label);
        let p = &parts.parts[0];
        assert_eq!(
            (
                p.stock_item_id,
                p.item_exists,
                p.name.as_str(),
                p.price,
                p.quantity,
                p.sum
            ),
            (
                Some(it.id),
                true,
                "Дисплей A52",
                Money::from_rubles(2500),
                2,
                Money::from_rubles(5000)
            ),
            "{}",
            t.label
        );
        assert_eq!(
            (p.added_by_name.as_str(), p.added_at, p.legacy),
            ("Тест", t.core.now(), false)
        );

        let after = t.core.get_stock_item(&admin(), it.id).await?;
        assert_eq!(
            (after.quantity, after.version),
            (1, it.version + 1),
            "{}",
            t.label
        );

        let journal = item_journal(&t, it.id, "order.part_added").await;
        assert_eq!(journal.len(), 1, "{}", t.label);
        let entry = &journal[0];
        assert_eq!(
            (entry.order_id, entry.client_id, entry.stock_item_id),
            (Some(o.id), Some(o.client_id), Some(it.id))
        );
        assert_eq!(
            entry.summary,
            "Списано со склада: Дисплей A52 × 2 — 5\u{a0}000\u{a0}₽"
        );

        // Снимок: правка позиции после списания строку заказа не меняет.
        t.core
            .update_stock_item(
                &admin(),
                it.id,
                after.version,
                StockItemPatch {
                    name: Some("Экран".into()),
                    price: Some(Money::from_rubles(3000)),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(t.core.list_order_parts(&admin(), o.id).await?, parts);
    }
    Ok(())
}

/// Суммы в журнале — со знаком валюты из настроек (без пробелов по краям), копейки — только если
/// они есть: тот же помощник, что у записи «Из расходов выделены …» переноса склада.
#[tokio::test]
async fn journal_sums_use_the_currency_setting() -> Result<(), CoreError> {
    for t in cores().await {
        t.core
            .update_settings(
                &admin(),
                SettingsPatch {
                    currency_symbol: Some(" € ".into()),
                    ..Default::default()
                },
            )
            .await?;
        let it = t
            .core
            .create_stock_item(
                &admin(),
                NewStockItem {
                    name: "Шлейф".into(),
                    quantity: 5,
                    price: Money::from_kopecks(123_455),
                    ..Default::default()
                },
            )
            .await?;
        let o = order(&t).await;
        let parts = t
            .core
            .add_order_part(&admin(), o.id, part(it.id, 2, "eur"))
            .await?;
        t.core
            .return_order_part(&admin(), o.id, parts.parts[0].id)
            .await?;
        let summaries = |action| {
            let t = &t;
            async move {
                item_journal(t, it.id, action)
                    .await
                    .into_iter()
                    .map(|e| e.summary)
                    .collect::<Vec<_>>()
            }
        };
        assert_eq!(
            summaries("order.part_added").await,
            ["Списано со склада: Шлейф × 2 — 2\u{a0}469,10\u{a0}€"],
            "{}",
            t.label
        );
        assert_eq!(
            summaries("order.part_returned").await,
            ["Возвращено на склад: Шлейф × 2 — 2\u{a0}469,10\u{a0}€"],
            "{}",
            t.label
        );
    }
    Ok(())
}

#[tokio::test]
async fn parts_are_listed_in_write_off_order_with_total() -> Result<(), CoreError> {
    for t in cores().await {
        let cable = item(&t, "Шлейф", 5, 300).await;
        let glass = item(&t, "Стекло", 5, 1000).await;
        let o = order(&t).await;
        assert_eq!(
            t.core.list_order_parts(&admin(), o.id).await?,
            OrderParts {
                parts: Vec::new(),
                total: Money::ZERO
            }
        );
        t.core
            .add_order_part(&admin(), o.id, part(glass.id, 1, "glass"))
            .await?;
        t.clock.advance(chrono::Duration::minutes(5));
        let parts = t
            .core
            .add_order_part(&admin(), o.id, part(cable.id, 3, "cable"))
            .await?;
        let names: Vec<&str> = parts.parts.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Стекло", "Шлейф"], "{}", t.label);
        assert_eq!(parts.total, Money::from_rubles(1900));
        assert_eq!(t.core.list_order_parts(&admin(), o.id).await?, parts);
        not_found(
            t.core.list_order_parts(&admin(), 999_999).await,
            "заказ",
            999_999,
        );
    }
    Ok(())
}

#[tokio::test]
async fn not_enough_stock_is_refused() -> Result<(), CoreError> {
    for t in cores().await {
        let it = item(&t, "Аккумулятор", 1, 900).await;
        let o = order(&t).await;
        assert_validation(
            t.core
                .add_order_part(&admin(), o.id, part(it.id, 2, "two"))
                .await,
            &[("quantity", "not_enough_stock")],
        );
        let after = t.core.get_stock_item(&admin(), it.id).await?;
        assert_eq!(
            (after.quantity, after.version),
            (1, it.version),
            "{}",
            t.label
        );
        assert_eq!(
            t.core.list_order_parts(&admin(), o.id).await?.parts.len(),
            0
        );
        assert_eq!(part_rows(&t).await, 0);
        assert!(item_journal(&t, it.id, "order.part_added").await.is_empty());
        // Отказ не занимает ключ: тот же ключ с доступным количеством проходит.
        t.core
            .add_order_part(&admin(), o.id, part(it.id, 1, "two"))
            .await?;
        assert_eq!(t.core.get_stock_item(&admin(), it.id).await?.quantity, 0);
    }
    Ok(())
}

#[tokio::test]
async fn last_unit_two_writers() -> Result<(), CoreError> {
    for t in cores().await {
        let it = item(&t, "Разъём зарядки", 1, 150).await;
        let (a, b) = (order(&t).await, order(&t).await);
        let actor = admin();
        // На PostgreSQL не отпускаем последнюю штуку, пока оба списания действительно
        // не заняли разные соединения. В SQLite в памяти единственное соединение.
        let db = t.core.db();
        let hold = if db.get_database_backend() == DbBackend::Postgres {
            let tx = db.begin().await?;
            stock_item::Entity::find_by_id(it.id)
                .lock_exclusive()
                .one(&tx)
                .await?;
            Some(tx)
        } else {
            None
        };
        let (ra, rb, released) = tokio::join!(
            t.core.add_order_part(&actor, a.id, part(it.id, 1, "tab-a")),
            t.core.add_order_part(&actor, b.id, part(it.id, 1, "tab-b")),
            release_for_both_writers(&t, hold),
        );
        released?;
        let (ok, refused) = match (ra, rb) {
            (Ok(ok), Err(e)) | (Err(e), Ok(ok)) => (ok, Err::<(), _>(e)),
            other => panic!("{}: ровно одно списание должно пройти: {other:?}", t.label),
        };
        assert_eq!(ok.parts.len(), 1);
        assert_validation(refused, &[("quantity", "not_enough_stock")]);
        let after = t.core.get_stock_item(&admin(), it.id).await?;
        assert_eq!((after.quantity, after.version), (0, it.version + 1));
        assert_eq!(part_rows(&t).await, 1, "{}", t.label);
        assert_eq!(item_journal(&t, it.id, "order.part_added").await.len(), 1);
    }
    Ok(())
}

async fn release_for_both_writers(
    t: &TestCore,
    hold: Option<DatabaseTransaction>,
) -> Result<(), CoreError> {
    let Some(tx) = hold else { return Ok(()) };
    // У каждого изолированного теста своё application_name, совпадающее с именем схемы.
    // Первый писатель ждёт строку позиции, второй — блокировку писателя в begin_write().
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let row = t
                .core
                .db()
                .query_one_raw(Statement::from_string(
                    DbBackend::Postgres,
                    "SELECT COUNT(DISTINCT l.pid) FROM pg_locks l \
                 JOIN pg_stat_activity a ON a.pid = l.pid \
                 WHERE NOT l.granted AND a.application_name = current_schema()",
                ))
                .await
                .unwrap()
                .unwrap();
            if row.try_get_by_index::<i64>(0).unwrap() == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("две транзакции списания должны одновременно ждать блокировок PostgreSQL");
    tx.rollback().await?;
    Ok(())
}

#[tokio::test]
async fn late_retry_after_return_never_writes_off_again() -> Result<(), CoreError> {
    for t in cores().await {
        let it = item(&t, "Аккумулятор", 5, 400).await;
        let other = item(&t, "Разъём", 2, 300).await;
        let o = order(&t).await;
        let master = common::make_master(&t.core, "Мастер").await;
        let actor = Actor::for_tests(Some(master), "Мастер", PermissionSet::all());
        let original = part(it.id, 2, "original");
        let added = t
            .core
            .add_order_part(&actor, o.id, original.clone())
            .await?;
        // Возвращает другой сотрудник. Повтор всё равно сверяется с автором списания.
        let empty = t
            .core
            .return_order_part(&admin(), o.id, added.parts[0].id)
            .await?;
        assert!(empty.parts.is_empty());
        let before = stored(&t, it.id).await;
        let journal = common::audit_entries(&t.core, o.id).await;
        let retry = t
            .core
            .add_order_part(&actor, o.id, original.clone())
            .await?;
        assert_eq!(retry, empty, "{}", t.label);
        for (who, changed) in [
            (&actor, part(it.id, 1, "original")),
            (&actor, part(other.id, 2, "original")),
            (&admin(), original.clone()),
        ] {
            assert_validation(
                t.core.add_order_part(who, o.id, changed).await,
                &[("request_key", "duplicate")],
            );
        }
        assert_eq!(stored(&t, it.id).await, before);
        assert_eq!(stored(&t, other.id).await.version, other.version);
        assert_eq!(common::audit_entries(&t.core, o.id).await, journal);
        // Новое намеренное списание с другим ключом разрешено. Ответ старого повтора
        // содержит актуальный список, в том числе новую строку.
        let new = t
            .core
            .add_order_part(&actor, o.id, part(it.id, 2, "new"))
            .await?;
        assert_eq!(new.parts.len(), 1);
        assert_eq!(t.core.add_order_part(&actor, o.id, original).await?, new);
        let after = stored(&t, it.id).await;
        assert_eq!((after.quantity, after.version), (3, before.version + 1));
        assert_eq!(item_journal(&t, it.id, "order.part_added").await.len(), 2);
        assert_eq!(t.core.get_order(&admin(), o.id).await?.version, o.version);
    }
    Ok(())
}

#[tokio::test]
async fn same_request_key_writes_off_once() -> Result<(), CoreError> {
    for t in cores().await {
        let it = item(&t, "Динамик", 5, 400).await;
        let other = item(&t, "Микрофон", 5, 200).await;
        let o = order(&t).await;
        // Двойной щелчок: два одинаковых запроса одновременно.
        let actor = admin();
        let (first, retry) = tokio::join!(
            t.core.add_order_part(&actor, o.id, part(it.id, 1, "same")),
            t.core.add_order_part(&actor, o.id, part(it.id, 1, "same")),
        );
        let first = first?;
        assert_eq!(retry?, first, "{}", t.label);
        assert_eq!(first.parts.len(), 1);
        // Повтор после обрыва связи.
        assert_eq!(
            t.core
                .add_order_part(&admin(), o.id, part(it.id, 1, "same"))
                .await?,
            first
        );
        assert_eq!(t.core.get_stock_item(&admin(), it.id).await?.quantity, 4);
        assert_eq!(part_rows(&t).await, 1, "{}", t.label);
        assert_eq!(item_journal(&t, it.id, "order.part_added").await.len(), 1);

        // Тот же ключ с другим содержимым или от другого человека — отказ, остаток не меняется.
        for (actor, new) in [
            (admin(), part(it.id, 2, "same")),
            (admin(), part(other.id, 1, "same")),
            (
                Actor::for_tests(Some(7), "Другой", PermissionSet::all()),
                part(it.id, 1, "same"),
            ),
        ] {
            assert_validation(
                t.core.add_order_part(&actor, o.id, new).await,
                &[("request_key", "duplicate")],
            );
        }
        assert_eq!(t.core.get_stock_item(&admin(), it.id).await?.quantity, 4);
        assert_eq!(t.core.get_stock_item(&admin(), other.id).await?.quantity, 5);

        // Ключ уникален в пределах заказа.
        let o2 = order(&t).await;
        t.core
            .add_order_part(&admin(), o2.id, part(it.id, 1, "same"))
            .await?;
        assert_eq!(t.core.get_stock_item(&admin(), it.id).await?.quantity, 3);

        for key in ["", "с пробелом", &"x".repeat(65)] {
            assert_validation(
                t.core
                    .add_order_part(&admin(), o.id, part(it.id, 1, key))
                    .await,
                &[("request_key", "invalid")],
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn order_version_is_untouched() -> Result<(), CoreError> {
    for t in cores().await {
        let it = item(&t, "Камера", 2, 1200).await;
        let o = order(&t).await;
        let parts = t
            .core
            .add_order_part(&admin(), o.id, part(it.id, 1, "cam"))
            .await?;
        t.core
            .return_order_part(&admin(), o.id, parts.parts[0].id)
            .await?;
        t.core
            .add_order_part(&admin(), o.id, part(it.id, 1, "cam-2"))
            .await?;
        let now = t.core.get_order(&admin(), o.id).await?;
        assert_eq!(
            (now.version, now.updated_at),
            (o.version, o.updated_at),
            "{}",
            t.label
        );
        // Карточка с несохранённой правкой, открытая до списания, сохраняется без 409.
        let saved = t
            .core
            .update_order(
                &admin(),
                o.id,
                o.version,
                OrderPatch {
                    malfunction: Some("Не работает камера".into()),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(saved.version, o.version + 1);
    }
    Ok(())
}

#[tokio::test]
async fn stale_item_edit_after_write_off_conflicts() -> Result<(), CoreError> {
    for t in cores().await {
        let it = item(&t, "Корпус", 5, 700).await;
        let seen = t.core.get_stock_item(&admin(), it.id).await?;
        let o = order(&t).await;
        t.core
            .add_order_part(&admin(), o.id, part(it.id, 1, "body"))
            .await?;
        let res = t
            .core
            .update_stock_item(
                &admin(),
                it.id,
                seen.version,
                StockItemPatch {
                    quantity: Some(6),
                    ..Default::default()
                },
            )
            .await;
        match res {
            Err(CoreError::Conflict {
                current_version, ..
            }) => assert_eq!(current_version, seen.version + 1, "{}", t.label),
            other => panic!("{}: ожидался конфликт версий, получено {other:?}", t.label),
        }
        assert_eq!(t.core.get_stock_item(&admin(), it.id).await?.quantity, 4);
    }
    Ok(())
}

#[tokio::test]
async fn return_puts_back_or_just_removes() -> Result<(), CoreError> {
    for t in cores().await {
        let it = item(&t, "Шлейф", 5, 300).await;
        let o = order(&t).await;
        let added = t
            .core
            .add_order_part(&admin(), o.id, part(it.id, 2, "flex"))
            .await?;
        let part_id = added.parts[0].id;
        let before = t.core.get_stock_item(&admin(), it.id).await?;
        let left = t.core.return_order_part(&admin(), o.id, part_id).await?;
        assert_eq!(
            left,
            OrderParts {
                parts: Vec::new(),
                total: Money::ZERO
            },
            "{}",
            t.label
        );
        let after = t.core.get_stock_item(&admin(), it.id).await?;
        assert_eq!((after.quantity, after.version), (5, before.version + 1));
        let journal = item_journal(&t, it.id, "order.part_returned").await;
        assert_eq!(journal.len(), 1, "{}", t.label);
        assert_eq!(
            (
                journal[0].order_id,
                journal[0].client_id,
                journal[0].summary.as_str()
            ),
            (
                Some(o.id),
                Some(o.client_id),
                "Возвращено на склад: Шлейф × 2 — 600\u{a0}₽"
            )
        );
        // Повторный возврат той же строки — «не найдена».
        not_found(
            t.core.return_order_part(&admin(), o.id, part_id).await,
            "запчасть заказа",
            part_id,
        );
        assert_eq!(t.core.get_stock_item(&admin(), it.id).await?.quantity, 5);

        // Позицию удалили: строка снимается, остаток удалённой позиции не меняется.
        let gone = item(&t, "Кнопка", 3, 50).await;
        let added = t
            .core
            .add_order_part(&admin(), o.id, part(gone.id, 1, "button"))
            .await?;
        let seen = t.core.get_stock_item(&admin(), gone.id).await?;
        t.core
            .delete_stock_item(&admin(), gone.id, seen.version)
            .await?;
        let listed = t.core.list_order_parts(&admin(), o.id).await?;
        assert_eq!(
            (listed.parts[0].item_exists, listed.parts[0].name.as_str()),
            (false, "Кнопка"),
            "{}",
            t.label
        );
        let deleted = stored(&t, gone.id).await;
        t.core
            .return_order_part(&admin(), o.id, added.parts[0].id)
            .await?;
        assert_eq!(stored(&t, gone.id).await, deleted, "{}", t.label);
        assert_eq!(t.core.list_order_parts(&admin(), o.id).await?.parts, []);
        let journal = item_journal(&t, gone.id, "order.part_returned").await;
        assert_eq!(
            journal[0].summary,
            "Снято с заказа, позиции на складе нет: Кнопка × 1 — 50\u{a0}₽"
        );

        // Перенесённая из MyWork 2 строка без позиции снимается так же.
        let legacy = order_part::ActiveModel {
            order_id: Set(o.id),
            stock_item_id: Set(None),
            name: Set("Позиция №41 (нет на складе)".into()),
            price: Set(10_000),
            quantity: Set(1),
            added_by_id: Set(None),
            added_by_name: Set(String::new()),
            added_at: Set(t.core.now()),
            legacy: Set(true),
            request_key: Set(None),
            ..Default::default()
        }
        .insert(t.core.db())
        .await
        .unwrap();
        let listed = t.core.list_order_parts(&admin(), o.id).await?;
        assert_eq!(
            (
                listed.parts[0].stock_item_id,
                listed.parts[0].item_exists,
                listed.parts[0].legacy
            ),
            (None, false, true)
        );
        t.core.return_order_part(&admin(), o.id, legacy.id).await?;
        assert_eq!(part_rows(&t).await, 0, "{}", t.label);
    }
    Ok(())
}

#[tokio::test]
async fn deleted_order_and_item() -> Result<(), CoreError> {
    for t in cores().await {
        let it = item(&t, "Стекло", 5, 1000).await;

        // Удалённый заказ: ни списать, ни вернуть; список запчастей читается.
        let o = order(&t).await;
        let added = t
            .core
            .add_order_part(&admin(), o.id, part(it.id, 1, "glass"))
            .await?;
        t.core.delete_order(&admin(), o.id, o.version).await?;
        assert_validation(
            t.core
                .add_order_part(&admin(), o.id, part(it.id, 1, "glass-2"))
                .await,
            &[("id", "deleted")],
        );
        assert_validation(
            t.core
                .return_order_part(&admin(), o.id, added.parts[0].id)
                .await,
            &[("id", "deleted")],
        );
        assert_eq!(t.core.list_order_parts(&admin(), o.id).await?, added);
        assert_eq!(t.core.get_stock_item(&admin(), it.id).await?.quantity, 4);

        // Удалённая и несуществующая позиция.
        let live = order(&t).await;
        let gone = item(&t, "Плата", 2, 5000).await;
        t.core
            .delete_stock_item(&admin(), gone.id, gone.version)
            .await?;
        assert_validation(
            t.core
                .add_order_part(&admin(), live.id, part(gone.id, 1, "board"))
                .await,
            &[("stock_item_id", "deleted")],
        );
        assert_eq!(stored(&t, gone.id).await.quantity, 2, "{}", t.label);
        not_found(
            t.core
                .add_order_part(&admin(), live.id, part(999_999, 1, "nothing"))
                .await,
            "позиция склада",
            999_999,
        );
        not_found(
            t.core
                .add_order_part(&admin(), 999_999, part(it.id, 1, "no-order"))
                .await,
            "заказ",
            999_999,
        );

        // Количество 1…1 000 000.
        for quantity in [0, -1, MAX_STOCK_QUANTITY + 1] {
            assert_validation(
                t.core
                    .add_order_part(&admin(), live.id, part(it.id, quantity, "qty"))
                    .await,
                &[("quantity", "out_of_range")],
            );
        }

        // Строка другого заказа — «не найдена».
        let mine = t
            .core
            .add_order_part(&admin(), live.id, part(it.id, 1, "mine"))
            .await?;
        let stranger = order(&t).await;
        not_found(
            t.core
                .return_order_part(&admin(), stranger.id, mine.parts[0].id)
                .await,
            "запчасть заказа",
            mine.parts[0].id,
        );
        assert_eq!(t.core.list_order_parts(&admin(), live.id).await?, mine);
        assert_eq!(part_rows(&t).await, 2, "{}", t.label);
    }
    Ok(())
}

#[tokio::test]
async fn rights() -> Result<(), CoreError> {
    for t in cores().await {
        let it = item(&t, "Дисплей", 5, 2500).await;
        let o = order(&t).await;
        let orders_only = actor_with(&[Permission::OrdersEdit]);
        let stock_only = actor_with(&[Permission::StockView]);
        let nobody = actor_with(&[]);
        let master = actor_with(&[Permission::OrdersEdit, Permission::StockView]);

        forbidden(
            t.core
                .add_order_part(&orders_only, o.id, part(it.id, 1, "a"))
                .await,
            Permission::StockView,
        );
        forbidden(
            t.core
                .add_order_part(&stock_only, o.id, part(it.id, 1, "a"))
                .await,
            Permission::OrdersEdit,
        );
        let added = t
            .core
            .add_order_part(&master, o.id, part(it.id, 1, "a"))
            .await?;
        let part_id = added.parts[0].id;
        forbidden(
            t.core.return_order_part(&orders_only, o.id, part_id).await,
            Permission::StockView,
        );
        forbidden(
            t.core.return_order_part(&stock_only, o.id, part_id).await,
            Permission::OrdersEdit,
        );
        // Список запчастей — как сам заказ: без отдельного права.
        assert_eq!(t.core.list_order_parts(&nobody, o.id).await?, added);
        t.core.return_order_part(&master, o.id, part_id).await?;
        assert_eq!(t.core.get_stock_item(&admin(), it.id).await?.quantity, 5);
    }
    Ok(())
}

#[tokio::test]
async fn subscriptions_follow_commits_not_failed_writes_or_replays() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        assert!(matches!(
            c.subscribe_stock_changes(&actor_with(&[])),
            Err(CoreError::Forbidden(Permission::StockView))
        ));
        let mut stock = c.subscribe_stock_changes(&a)?;
        let mut orders = c.subscribe_order_updates(&a);
        let it = item(&t, "Модуль", 2, 1500).await;
        assert!(stock.has_changed().unwrap());
        stock.borrow_and_update();
        let o = order(&t).await;
        c.update_order(&a, o.id, o.version, OrderPatch::default())
            .await?;
        assert!(!orders.has_changed().unwrap());
        c.update_order(
            &a,
            o.id,
            o.version,
            OrderPatch {
                need_call: Some(!o.need_call),
                ..Default::default()
            },
        )
        .await?;
        assert!(orders.has_changed().unwrap());
        orders.borrow_and_update();
        assert!(
            c.add_order_part(&a, o.id, part(it.id, 4, "over"))
                .await
                .is_err()
        );
        assert!(!stock.has_changed().unwrap());
        assert!(!orders.has_changed().unwrap());
        let parts = c.add_order_part(&a, o.id, part(it.id, 1, "one")).await?;
        assert!(stock.has_changed().unwrap());
        assert!(orders.has_changed().unwrap());
        stock.borrow_and_update();
        orders.borrow_and_update();
        c.add_order_part(&a, o.id, part(it.id, 1, "one")).await?;
        assert!(!stock.has_changed().unwrap());
        assert!(!orders.has_changed().unwrap());
        c.return_order_part(&a, o.id, parts.parts[0].id).await?;
        assert!(stock.has_changed().unwrap());
        assert!(orders.has_changed().unwrap());
    }
    Ok(())
}

#[tokio::test]
async fn returning_above_limit_keeps_the_part_and_exact_limit_is_allowed() -> Result<(), CoreError>
{
    for t in cores().await {
        let it = item(&t, "Стекло", MAX_STOCK_QUANTITY, 500).await;
        let o = order(&t).await;
        let parts = t
            .core
            .add_order_part(&admin(), o.id, part(it.id, 2, "glass"))
            .await?;
        let row = parts.parts[0].id;
        let full = t
            .core
            .update_stock_item(
                &admin(),
                it.id,
                it.version + 1,
                StockItemPatch {
                    quantity: Some(MAX_STOCK_QUANTITY - 1),
                    ..Default::default()
                },
            )
            .await?;
        assert_validation(
            t.core.return_order_part(&admin(), o.id, row).await,
            &[("quantity", "out_of_range")],
        );
        assert_eq!(
            t.core.get_stock_item(&admin(), it.id).await?,
            full,
            "{}",
            t.label
        );
        assert_eq!(t.core.list_order_parts(&admin(), o.id).await?, parts);
        assert!(
            item_journal(&t, it.id, "order.part_returned")
                .await
                .is_empty()
        );

        t.core
            .update_stock_item(
                &admin(),
                it.id,
                full.version,
                StockItemPatch {
                    quantity: Some(MAX_STOCK_QUANTITY - 2),
                    ..Default::default()
                },
            )
            .await?;
        let left = t.core.return_order_part(&admin(), o.id, row).await?;
        assert!(left.parts.is_empty());
        assert_eq!(
            t.core.get_stock_item(&admin(), it.id).await?.quantity,
            MAX_STOCK_QUANTITY
        );
    }
    Ok(())
}

#[tokio::test]
async fn returning_imported_part_puts_it_back_into_existing_stock() -> Result<(), CoreError> {
    for t in cores().await {
        t.core
            .import_bundle(
                &admin(),
                common::sample_bundle(),
                mw_core::ImportMode::IntoEmpty,
            )
            .await?;
        let before = stored(&t, 1).await;
        let parts = t.core.list_order_parts(&admin(), 5).await?;
        let p = &parts.parts[0];
        assert!(p.legacy && p.item_exists);
        assert_eq!((p.stock_item_id, p.quantity), (Some(1), 1));
        let left = t.core.return_order_part(&admin(), 5, p.id).await?;
        assert!(left.parts.is_empty());
        let after = stored(&t, 1).await;
        assert_eq!(
            (after.quantity, after.version),
            (before.quantity + 1, before.version + 1)
        );
        not_found(
            t.core.return_order_part(&admin(), 5, p.id).await,
            "запчасть заказа",
            p.id,
        );
        assert_eq!(stored(&t, 1).await, after);
        assert_eq!(item_journal(&t, 1, "order.part_returned").await.len(), 1);
    }
    Ok(())
}

#[tokio::test]
async fn returning_zero_from_legacy_order_does_not_change_stock() -> Result<(), CoreError> {
    for t in cores().await {
        let mut bundle = common::sample_bundle();
        bundle.stock.parts[0].quantity = 0;
        t.core
            .import_bundle(&admin(), bundle, mw_core::ImportMode::IntoEmpty)
            .await?;
        let before = t.core.get_stock_item(&admin(), 1).await?;
        let parts = t.core.list_order_parts(&admin(), 5).await?;
        let left = t
            .core
            .return_order_part(&admin(), 5, parts.parts[0].id)
            .await?;
        assert!(left.parts.is_empty());
        assert_eq!(
            t.core.get_stock_item(&admin(), 1).await?,
            before,
            "{}",
            t.label
        );
        let journal = item_journal(&t, 1, "order.part_returned").await;
        assert_eq!(journal.len(), 1);
        assert!(!journal[0].summary.contains("позиции на складе нет"));
    }
    Ok(())
}

#[tokio::test]
async fn order_parts_cost_matches_across_views() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let o = order(&t).await;
        for (name, price, count, key) in [("Стекло", 1000, 2, "glass"), ("Шлейф", 350, 3, "cable")]
        {
            let item = item(&t, name, 5, price).await;
            c.add_order_part(&a, o.id, part(item.id, count, key))
                .await?;
        }
        let o = c
            .update_order(
                &a,
                o.id,
                o.version,
                OrderPatch {
                    master_user_id: Some(Some(common::make_master(c, "Мастер").await)),
                    work_done: Some("Установлены запчасти".into()),
                    final_price: Some(Some(Money::from_rubles(5000))),
                    ..Default::default()
                },
            )
            .await?;
        common::settlements::issue_on_credit(c, &a, o.id, o.version).await?;

        let parts = c.list_order_parts(&a, o.id).await?;
        let rows = c
            .list_orders(&a, &Default::default(), Default::default(), 1, 0)
            .await?;
        let report = c.order_report(&a, &Default::default()).await?;
        assert_eq!(parts.total, Money::from_rubles(3050), "{}", t.label);
        assert_eq!(rows.items[0].id, o.id);
        assert_eq!(rows.items[0].details.parts_cost, parts.total);
        assert_eq!(report.totals.orders, 1);
        assert_eq!(report.totals.costs, parts.total);
    }
    Ok(())
}
