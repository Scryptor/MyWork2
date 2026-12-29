//! В 3.1.0 обоих ключей нет и до первого включения, и после замены данных старой базой.
#![allow(clippy::unwrap_used)]

use mw_db::{
    entity::{label_binding, label_printer, setting},
    testing::all_backends_up_to,
};
use sea_orm::{ConnectionTrait, DatabaseConnection, EntityTrait, Set};

const RELEASE_3_1_0: u32 = 60;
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
