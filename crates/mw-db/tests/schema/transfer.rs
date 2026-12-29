#![allow(clippy::unwrap_used)]
use mw_db::entity::{device, device_serial, order_device, order_handoff};
use mw_db::testing::{all_backends, all_backends_up_to};
use mw_db::transfer::{check_schema, copy_records};
use sea_orm::{ConnectionTrait, DbErr, EntityTrait, TransactionTrait};

#[tokio::test]
async fn a_new_or_unknown_table_cannot_be_silently_lost() {
    for (_, db) in all_backends().await {
        check_schema(&db).await.unwrap();
        db.execute_unprepared("CREATE TABLE extra_data (id BIGINT PRIMARY KEY)")
            .await
            .unwrap();
        assert!(check_schema(&db).await.is_err());
    }
}

#[tokio::test]
async fn composite_and_text_keys_survive_page_borders() -> Result<(), DbErr> {
    for (source, db) in all_backends().await {
        db.execute_unprepared(
            "INSERT INTO clients (id, created_at, updated_at) VALUES (1,'2026-01-17 01:02:03','2026-01-17 01:02:03');
             WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n<400)
             INSERT INTO orders(id,client_id,status_id,received_at,created_at,updated_at)
             SELECT n,1,(SELECT id FROM statuses WHERE kind='open' LIMIT 1),'2026-01-17 01:02:03','2026-01-17 01:02:03','2026-01-17 01:02:03' FROM seq;
             INSERT INTO audit_log(id,at,order_id,action) SELECT id*2,created_at,id,'intake' FROM orders;
             INSERT INTO audit_log(id,at,order_id,action) SELECT id*2+1,updated_at,id,'issue' FROM orders;
             INSERT INTO order_handoffs(audit_id,order_id,kind,at) SELECT id,order_id,action,at FROM audit_log WHERE order_id IS NOT NULL;
             INSERT INTO devices (id) SELECT 'У-' || CAST(id AS TEXT) FROM orders;
             INSERT INTO order_devices (order_id,device_id) SELECT id, 'У-' || CAST(id AS TEXT) FROM orders;
             INSERT INTO device_serials (order_id,serial_key,serial)
                 SELECT id, prefix || CAST(id AS TEXT), prefix || CAST(id AS TEXT) FROM orders
                 CROSS JOIN (SELECT 'Z' AS prefix UNION ALL SELECT 'a' UNION ALL SELECT 'А') AS letters;"
        ).await?;
        // На странице 128 строк. У одного заказа три номера, граница делит составной ключ.
        for (target, other) in all_backends_up_to(0).await {
            let tx = other.begin().await?;
            let counts = copy_records(&db, &tx).await?;
            assert_eq!(counts.orders, 400, "{source} → {target}");
            tx.commit().await?;
            macro_rules! same_rows {
                ($entity:ident, $rows:expr, $key:expr) => {{
                    let mut before = $entity::Entity::find().all(&db).await?;
                    let mut after = $entity::Entity::find().all(&other).await?;
                    before.sort_by_key($key);
                    after.sort_by_key($key);
                    assert_eq!(before.len(), $rows);
                    assert_eq!(
                        before,
                        after,
                        "{}: {source} → {target}",
                        stringify!($entity)
                    );
                }};
            }
            same_rows!(order_handoff, 800, |r| r.audit_id);
            same_rows!(device, 400, |r| r.id.clone());
            same_rows!(order_device, 400, |r| r.order_id);
            same_rows!(device_serial, 1200, |r| (r.order_id, r.serial_key.clone()));
        }
    }
    Ok(())
}

#[tokio::test]
async fn a_renamed_sequence_preserves_the_next_id() -> Result<(), DbErr> {
    for (source, db) in all_backends().await {
        if source != "postgres" {
            continue;
        }
        use mw_db::ids::{IdTable, next_id, set_next_id};
        db.execute_unprepared("ALTER SEQUENCE orders_id_seq RENAME TO order_numbers")
            .await?;
        set_next_id(&db, IdTable::Orders, 432).await?;
        for (_, other) in all_backends_up_to(0).await {
            let tx = other.begin().await?;
            copy_records(&db, &tx).await?;
            tx.commit().await?;
            assert_eq!(next_id(&other, IdTable::Orders).await?, 432);
        }
    }
    Ok(())
}

#[tokio::test]
async fn the_source_cursor_keeps_a_nul_at_the_page_boundary() -> Result<(), DbErr> {
    for (source, db) in all_backends().await {
        if source != "sqlite" {
            continue;
        }
        // Ключ 128-й строки в SQLite заканчивается NUL. Если искать следующую
        // страницу уже по очищенному ключу PostgreSQL, эта строка попадёт в неё повторно.
        db.execute_unprepared(
            "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n<129)
             INSERT INTO devices(id) SELECT printf('%04d', n) ||
                 CASE WHEN n=128 THEN char(0) ELSE '' END FROM seq;",
        )
        .await?;
        for (target, other) in all_backends_up_to(0).await {
            let tx = other.begin().await?;
            copy_records(&db, &tx).await?;
            tx.commit().await?;
            let records = device::Entity::find().all(&other).await?;
            assert_eq!(records.len(), 129);
            let key = if target == "postgres" {
                "0128"
            } else {
                "0128\0"
            };
            assert!(records.iter().any(|r| r.id == key));
            assert!(records.iter().any(|r| r.id == "0129"));
        }
    }
    Ok(())
}

#[tokio::test]
async fn labels_transfer_preserves_designs_and_history_but_never_binds_or_replays()
-> Result<(), DbErr> {
    use mw_db::entity::{label_binding, label_job, label_printer, label_template};
    use sea_orm::{PaginatorTrait, QueryOrder};
    for (source, db) in all_backends().await {
        db.execute_unprepared("
            INSERT INTO label_templates (id,name,name_key,owner_id,shared,profile,spec,version,updated_at)
                VALUES(1,'Плата','1',0,TRUE,'{}','{}',3,'2026-12-29 13:00:00');
            INSERT INTO label_printers (id,name,station,shared,emulator,profile,version,paused,pending,retired)
                VALUES(1,'Тест','Стол',TRUE,FALSE,'{}',2,FALSE,'',FALSE),
                      (2,'Проба','Стол',TRUE,TRUE,'{}',4,FALSE,'',FALSE);
            INSERT INTO label_bindings (printer_id,verifier,device_key,seen_utc,state,detail) VALUES (1,'demo','one',1,'ready','');
            INSERT INTO label_jobs (request_key,fingerprint,owner_id,author_name,printer_id,printer_name,printer_version,local,profile,request,digest,count,status,reason,created_at,modified_utc,hidden)
                SELECT s,'',0,'',1,'',2,FALSE,'{}','{}','',1,s,'','2026-12-29 13:00:00',1,FALSE
                FROM (SELECT 'queued' s UNION ALL SELECT 'reserved' UNION ALL SELECT 'blocked' UNION ALL SELECT 'sending' UNION ALL SELECT 'complete') AS states;
        ").await?;
        for (target, other) in all_backends_up_to(0).await {
            let tx = other.begin().await?;
            copy_records(&db, &tx).await?;
            tx.commit().await?;
            assert_eq!(label_binding::Entity::find().count(&other).await?, 0);
            let printers = label_printer::Entity::find()
                .order_by_asc(label_printer::Column::Id)
                .all(&other)
                .await?;
            let (real, test) = (&printers[0], &printers[1]);
            assert!(real.paused, "в момент копирования шла передача");
            assert!(
                !real.shared && !test.shared,
                "доступ даётся новому подключению явно"
            );
            assert_eq!(real.pending, real.profile);
            assert_eq!((real.version, test.version), (3, 5));
            assert!(!test.paused && test.pending.is_empty());
            assert_eq!(
                label_template::Entity::find().all(&other).await?,
                label_template::Entity::find().all(&db).await?
            );
            let rows = label_job::Entity::find()
                .order_by_asc(label_job::Column::Id)
                .all(&other)
                .await?;
            assert_eq!(rows.len(), 5);
            for row in rows {
                assert_eq!(
                    row.status,
                    match row.request_key.as_str() {
                        "complete" => "complete",
                        "sending" => "unknown",
                        _ => "cancelled",
                    },
                    "{source} → {target}"
                );
            }
        }
        assert_eq!(label_binding::Entity::find().count(&db).await?, 1);
    }
    Ok(())
}
