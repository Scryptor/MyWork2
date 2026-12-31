//! В 3.1.0 обоих ключей нет и до первого включения, и после замены данных старой базой.
#![allow(clippy::unwrap_used)]

use mw_db::{
    entity::{label_binding, label_job, label_printer, label_template, setting},
    testing::all_backends_up_to,
};
use sea_orm::{ConnectionTrait, DatabaseConnection, EntityTrait, PaginatorTrait, Set};

const RELEASE_3_1_0: u32 = 60;
const RELEASE_3_1_1: u32 = 61;
const ENABLED: &str = "thermal_labels_enabled";
const SCOPE: &str = "thermal_labels_scope";

async fn stored(db: &DatabaseConnection, key: &str) -> String {
    setting::Entity::find_by_id(key)
        .one(db)
        .await
        .unwrap()
        .unwrap_or_else(|| panic!("Отсутствует настройка {key}"))
        .value
}

#[tokio::test]
async fn upgrade_keeps_existing_direct_printers_and_emulators_out_of_system_queues() {
    for (backend, db) in all_backends_up_to(RELEASE_3_1_1).await {
        db.execute_unprepared(
            "INSERT INTO label_printers (id,name,station,shared,emulator,profile,version,paused,pending,retired)
             VALUES (1,'Прямой','Стол',TRUE,FALSE,'{}',2,FALSE,'',FALSE),
                    (2,'Макет','Стол',FALSE,TRUE,'{}',3,FALSE,'',FALSE);
             INSERT INTO label_bindings (printer_id,verifier,device_key,seen_utc,state,detail)
             VALUES (1,'demo','one',1,'ready','');",
        ).await.unwrap();
        mw_db::migrate(&db).await.unwrap();
        let mut stored = label_printer::Entity::find().all(&db).await.unwrap();
        stored.sort_by_key(|p| p.id);
        assert_eq!(stored.len(), 2, "{backend}");
        assert!(!stored[0].emulator && stored[0].shared && stored[1].emulator);
        assert_eq!((stored[0].version, stored[1].version), (2, 3));
        assert_eq!(label_binding::Entity::find().count(&db).await.unwrap(), 1);
        assert!(stored.iter().all(|p| !p.system_driver), "{backend}");
        crate::common::assert_constraint(
            backend,
            sqlx::error::ErrorKind::CheckViolation,
            db.execute_unprepared("UPDATE label_printers SET system_driver = TRUE WHERE id = 2")
                .await,
        );
        mw_db::transfer::check_schema(&db).await.unwrap();
    }
}

#[tokio::test]
async fn upgrade_isolates_labels_only_after_an_unconfigured_legacy_replacement() {
    for (replaced, configured, printer, expected) in [
        (true, false, false, (0, 0)),
        (true, false, true, (0, 0)),
        (true, true, true, (2, 1)),
        (false, false, false, (2, 0)),
    ] {
        for (backend, db) in all_backends_up_to(RELEASE_3_1_0).await {
            // Личный и общий макеты можно сохранить и до подключения принтера.
            db.execute_unprepared(
                "INSERT INTO label_templates (name,name_key,owner_id,shared,profile,spec,version,updated_at)
                 VALUES ('Плата','0:плата',0,FALSE,'{}','{}',1,'2026-12-29 13:00:00'),
                        ('Плата','-1:плата',-1,TRUE,'{}','{}',1,'2026-12-29 13:00:00');",
            ).await.unwrap();
            if printer {
                db.execute_unprepared(
                    "INSERT INTO label_printers (id,name,station,shared,emulator,profile,version,paused,pending,retired)
                     VALUES (1,'Проба','Стол',TRUE,FALSE,'{}',2,FALSE,'',FALSE);
                     INSERT INTO label_jobs (request_key,fingerprint,owner_id,author_name,printer_id,printer_name,printer_version,local,profile,request,digest,count,status,reason,created_at,modified_utc,hidden)
                     VALUES ('test','',0,'',1,'',2,FALSE,'{}','{}','',1,'complete','','2026-12-29 13:00:00',1,FALSE);",
                ).await.unwrap();
            }
            if replaced {
                db.execute_unprepared(
                    "INSERT INTO legacy_imports (imported_at,source_path,mode,report)
                     VALUES ('2026-12-29 14:00:00','','replace','{}');",
                )
                .await
                .unwrap();
            }
            if configured {
                db.execute_unprepared(
                    "INSERT INTO settings (key,value) VALUES ('thermal_labels_enabled','true');",
                )
                .await
                .unwrap();
            }
            mw_db::migrate(&db).await.unwrap();
            assert_eq!(stored(&db, ENABLED).await, "true");
            let templates = label_template::Entity::find().count(&db).await.unwrap();
            let jobs = label_job::Entity::find().count(&db).await.unwrap();
            assert_eq!((templates, jobs), expected, "{backend}");
        }
    }
}

#[tokio::test]
async fn upgrade_keeps_label_choice_and_printer_scope() {
    let previous = serde_json::json!("ab".repeat(32)).to_string();
    for (choice, scope, keep_access) in [
        (None, None, false),
        (Some("false"), Some(previous.as_str()), true),
        (Some("true"), Some(previous.as_str()), true),
        (Some("false"), None, true),
        (Some("true"), None, true),
        (None, Some(previous.as_str()), true),
    ] {
        for (backend, db) in all_backends_up_to(RELEASE_3_1_0).await {
            // В 3.1.0 замена базы через импорт стирала оба ключа, но оставляла общий принтер.
            db.execute_unprepared(
                "INSERT INTO label_printers (id,name,station,shared,emulator,profile,version,paused,pending,retired)
                 VALUES (1,'Проба','Стол',TRUE,FALSE,'{}',2,FALSE,'',FALSE);
                 INSERT INTO label_bindings (printer_id,verifier,device_key,seen_utc,state,detail)
                 VALUES (1,'demo','one',1,'ready','');",
            )
            .await
            .unwrap();
            for (key, value) in [(ENABLED, choice), (SCOPE, scope)] {
                if let Some(value) = value {
                    setting::Entity::insert(setting::ActiveModel {
                        key: Set(key.to_owned()),
                        value: Set(value.to_owned()),
                    })
                    .exec(&db)
                    .await
                    .unwrap();
                }
            }
            mw_db::migrate(&db).await.unwrap();
            let expected = choice.unwrap_or("true");
            assert_eq!(stored(&db, ENABLED).await, expected, "{backend}");
            let actual = stored(&db, SCOPE).await;
            if let Some(old) = scope {
                assert_eq!(actual, old, "{backend}");
            } else {
                let id: String = serde_json::from_str(&actual).unwrap();
                assert_eq!(hex::decode(id).unwrap().len(), 32, "{backend}");
            }
            mw_db::migrate(&db).await.unwrap();
            assert_eq!(stored(&db, ENABLED).await, expected, "{backend}");
            assert_eq!(stored(&db, SCOPE).await, actual, "{backend}");
            let printer = label_printer::Entity::find_by_id(1)
                .one(&db)
                .await
                .unwrap()
                .unwrap();
            let binding = label_binding::Entity::find_by_id(1).one(&db).await.unwrap();
            assert_eq!(printer.shared, keep_access, "{backend}");
            assert_eq!(binding.is_some(), keep_access, "{backend}");
            assert_eq!(
                printer.version,
                if keep_access { 2 } else { 3 },
                "{backend}"
            );
        }
    }
}
