//! Общие шаблоны, снимки при приёме и выдаче, права и конфликты версий.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;

use axum::http::Method;
use chrono::Duration;
use common::{Listen, apis, create_order, new_order};
use mw_domain::permission::Permission;
use serde_json::{Value, json};

const PATH: &str = "/api/v1/checklist-templates";

fn template() -> Value {
    json!({"id":"phone","name":"Телефон","items":[
        {"key":"screen","label":"Экран","group":"Изображение","icon":"display"}
    ]})
}

fn checklist() -> Value {
    json!({"template":template(), "results":[
        {"key":"screen","status":"defect","note":"Полоса сверху"}
    ],"note":"","photos":[]})
}

fn model_template() -> Value {
    let mut form = template();
    form["id"] = json!("phone-a");
    form["device"] = json!({"device_type":"Телефон","brand":"Марка","model":"Модель А"});
    form
}

#[tokio::test]
async fn checklist_layout_roundtrip() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let clerk = t.token_with("intake", &[Permission::OrdersCreate]).await;
        let put = async |token: &str, version: u64, form: &Value| {
            t.send(
                Method::PUT,
                PATH,
                Some(token),
                Some(json!({"version":version,"templates":[template(),form]})),
            )
            .await
        };
        let mut form = model_template();
        form["outline"] = json!("phone");
        form["other_devices"] =
            json!([{"device_type":"Телефон","brand":"Марка","model":"Модель Б"}]);
        form["items"][0]["position"] = json!({"side":"left","offset":2500});
        assert_eq!(put(&clerk, 0, &form).await.status, 403);
        let saved = put(&admin, 0, &form).await;
        assert_eq!(saved.status, 200, "{}", saved.body);
        assert_eq!(saved.body["templates"], json!([template(), form]));
        assert_eq!(put(&admin, 0, &form).await.body, saved.body);
        let library = t.get(PATH, Some(&clerk)).await.body;
        assert_eq!(library, saved.body);
        assert_eq!(
            library["templates"][1]["items"][0]["position"]["offset"],
            2500
        );

        let mut input = new_order("Тестов", "", "Марка", "Модель Б");
        input["checklist"] = checklist();
        input["checklist"]["template"] = form.clone();
        let order = create_order(&t, &clerk, input.clone()).await;
        assert_eq!(order["checklist"], input["checklist"]);
        let post = async |data: &Value| {
            t.send(
                Method::POST,
                "/api/v1/orders",
                Some(&clerk),
                Some(data.clone()),
            )
            .await
            .status
        };
        let mut duplicate = form.clone();
        duplicate["other_devices"][0]["model"] = json!("   мОДЕЛЬ   а ");
        assert_eq!(put(&admin, 1, &duplicate).await.status, 422);
        input["checklist"]["template"] = duplicate;
        assert_eq!(post(&input).await, 422);
        input["checklist"]["template"] = form.clone();
        input["checklist"]["published_template_id"] = json!(" ");
        assert_eq!(post(&input).await, 422);
        let mut orphan = form.clone();
        orphan.as_object_mut().unwrap().remove("device");
        assert_eq!(put(&admin, 1, &orphan).await.status, 422);
        let mut incomplete = form.clone();
        incomplete["other_devices"][0]["brand"] = json!(" ");
        assert_eq!(put(&admin, 1, &incomplete).await.status, 422);
        let mut invalid = form.clone();
        invalid["outline"] = json!("unknown");
        assert_eq!(put(&admin, 1, &invalid).await.status, 400);
        for (position, status) in [
            (json!({"side":"middle","offset":5}), 400),
            (json!({"side":"left","offset":-1}), 400),
            (json!({"side":"left","offset":1.5}), 400),
            (json!({"side":"right","offset":10001}), 422),
            (Value::Null, 400),
        ] {
            let mut bad = form.clone();
            bad["items"][0]["position"] = position;
            assert_eq!(put(&admin, 1, &bad).await.status, status);
        }
        for (version, offset) in [(1, 0), (2, 10000)] {
            form["items"][0]["position"]["offset"] = json!(offset);
            assert_eq!(
                put(&admin, version, &form).await.body["version"],
                version + 1
            );
        }
        let url = format!("/api/v1/orders/{}", order["id"]);
        assert_eq!(
            t.get(&url, Some(&clerk)).await.body["checklist"],
            order["checklist"]
        );
    }
}

const USAGE: &str =
    "/api/v1/checklist-templates/usage?device_type=+Laptop+&brand=LENOVO&model=+X550";

fn laptop_order(id: &str) -> Value {
    let mut data = new_order("Тестов", "", "Lenovo", "x550");
    data["device_type"] = json!("laptop");
    data["checklist"] = checklist();
    data["checklist"]["template"] = laptop_template(id);
    data
}

fn laptop_template(id: &str) -> Value {
    let mut form = template();
    form["name"] = json!("Ноутбук");
    form["id"] = json!(id);
    form
}

#[tokio::test]
async fn model_usage_follows_saved_orders() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let clerk = t.token_with("intake", &[Permission::OrdersCreate]).await;
        assert_eq!(t.get(USAGE, None).await.status, 401);
        let usage = async || {
            let response = t.get(USAGE, Some(&clerk)).await;
            assert_eq!(response.status, 200, "{}", response.body);
            response.body
        };
        assert_eq!(usage().await, json!([]));
        assert_eq!(
            t.get(
                "/api/v1/checklist-templates/usage?brand=Lenovo&model=X550",
                Some(&clerk)
            )
            .await
            .status,
            400
        );
        assert_eq!(
            t.get(&USAGE.replace("X550", ""), Some(&clerk)).await.status,
            422
        );
        let fast = laptop_template("fast");
        let library = json!({"version":0,"templates":[fast,laptop_template("full")]});
        assert_eq!(
            t.send(Method::PUT, PATH, Some(&admin), Some(library))
                .await
                .status,
            200
        );
        let first = create_order(&t, &clerk, laptop_order("fast")).await;
        t.clock.advance(Duration::minutes(1));
        let complete = create_order(&t, &clerk, laptop_order("full")).await;
        let by_date = json!([{"id":"full","count":1},{"id":"fast","count":1}]);
        assert_eq!(usage().await, by_date);
        let mut data = laptop_order("fast");
        data["request_key"] = json!("repeated");
        let repeated = create_order(&t, &clerk, data.clone()).await;
        assert_eq!(create_order(&t, &clerk, data).await["id"], repeated["id"]);

        for (field, value) in [
            ("model", "X550A"),
            ("brand", "Другая"),
            ("device_type", "Планшет"),
        ] {
            let mut other = laptop_order("full");
            other[field] = json!(value);
            create_order(&t, &clerk, other).await;
        }
        let by_count = json!([{"id":"fast","count":2},{"id":"full","count":1}]);
        assert_eq!(usage().await, by_count);
        let patch = async |order: &Value, data: Value| {
            let url = format!(
                "/api/v1/orders/{}?version={}",
                order["id"], order["version"]
            );
            let saved = t.send(Method::PATCH, &url, Some(&admin), Some(data)).await;
            assert_eq!(saved.status, 200, "{}", saved.body);
            saved.body
        };
        let outgoing = json!({"outgoing_checklist":complete["checklist"]});
        let updated = patch(&first, outgoing.clone()).await;
        assert_eq!(patch(&first, outgoing).await, updated);
        assert_eq!(usage().await, by_count);
        patch(&repeated, json!({"model":"X550A"})).await;
        assert_eq!(usage().await, by_date);
        patch(&updated, json!({"checklist":complete["checklist"]})).await;
        assert_eq!(usage().await, json!([{"id":"full","count":2}]));
        let url = format!("/api/v1/orders/{}?version=1", complete["id"]);
        assert_eq!(
            t.send(Method::DELETE, &url, Some(&admin), None)
                .await
                .status,
            204
        );
        assert_eq!(usage().await, json!([{"id":"full","count":1}]));
        let saved = json!({"version":1,"templates":[fast]});
        assert_eq!(
            t.send(Method::PUT, PATH, Some(&admin), Some(saved))
                .await
                .status,
            200
        );
        // Удалённую форму не заменяем другой с тем же названием.
        assert_eq!(usage().await, json!([]));
    }
}

#[tokio::test]
async fn published_copy_counts_only_after_successful_publication() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let clerk = t.token_with("intake", &[Permission::OrdersCreate]).await;
        let mut input = laptop_order("laptop");
        input["checklist"]["published_template_id"] = json!("copy");
        input["request_key"] = json!("copy-intake");
        let order = create_order(&t, &clerk, input.clone()).await;
        assert_eq!(order["checklist"], input["checklist"]);
        let source = json!([{"id":"laptop","count":1}]);
        assert_eq!(t.get(USAGE, Some(&clerk)).await.body, source);
        let library = json!({"version":0,"templates":[laptop_template("copy")]});
        let publish = async |token: &str| {
            t.send(Method::PUT, PATH, Some(token), Some(library.clone()))
                .await
        };
        assert_eq!(publish(&clerk).await.status, 403);
        assert_eq!(
            t.get(PATH, Some(&admin)).await.body,
            json!({"version":0,"templates":[]})
        );
        assert_eq!(t.get(USAGE, Some(&clerk)).await.body, source);
        assert_eq!(publish(&admin).await.status, 200);
        assert_eq!(create_order(&t, &clerk, input).await["id"], order["id"]);
        assert_eq!(
            t.get(USAGE, Some(&clerk)).await.body,
            json!([{"id":"copy","count":1}])
        );
        let empty = json!({"version":1,"templates":[]});
        assert_eq!(
            t.send(Method::PUT, PATH, Some(&admin), Some(empty))
                .await
                .status,
            200
        );
        assert_eq!(t.get(USAGE, Some(&clerk)).await.body, source);
    }
}

#[tokio::test]
async fn checklist_version_is_ignored_when_printing_an_order_act() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let order = create_order(&t, &token, new_order("Тестов", "", "Телефон", "А")).await;
        let url = format!(
            "/api/v1/orders/{}/documents/intake_act?format=png&dpi=72&checklist_version=42",
            order["id"]
        );
        let act = t.get(&url, Some(&token)).await;
        assert_eq!(act.status, 200);
        assert_eq!(act.body.get("checklist_version"), Some(&Value::Null));
    }
}

#[tokio::test]
async fn checklist_printing_checks_the_order_version_used_for_the_preview() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let mut input = new_order("Тестов", "", "Телефон", "А");
        input["checklist"] = checklist();
        let order = create_order(&t, &token, input).await;
        let path = format!("/api/v1/orders/{}", order["id"]);
        let save = async |version: &Value, sheet: Value| {
            t.send(
                Method::PATCH,
                &format!("{path}?version={version}"),
                Some(&token),
                Some(json!({"checklist":sheet, "outgoing_checklist":sheet})),
            )
            .await
        };
        let saved = save(&order["version"], checklist()).await;
        assert_eq!(saved.status, 200, "{}", saved.body);
        let version = &saved.body["version"];
        for stage in ["intake", "outgoing"] {
            let url = format!("{path}/checklist/{stage}/document");
            let preview = t
                .get(&format!("{url}?format=png&dpi=72"), Some(&token))
                .await;
            assert_eq!(preview.status, 200);
            assert_eq!(&preview.body["checklist_version"], version, "{stage}");
            let (status, _, pdf) = t
                .get_raw(&format!("{url}?checklist_version={version}"), &token)
                .await;
            assert_eq!(status, 200);
            assert!(pdf.starts_with(b"%PDF-"));
        }

        // После просмотра другое рабочее место меняет оба листа.
        let mut changed = checklist();
        changed["note"] = json!("Другая проверка");
        let updated = save(version, changed).await;
        assert_eq!(updated.status, 200, "{}", updated.body);
        let current = &updated.body["version"];
        assert_ne!(current, version);
        for stage in ["intake", "outgoing"] {
            let url = format!("{path}/checklist/{stage}/document");
            for format in ["pdf", "png"] {
                let stale = t
                    .get(
                        &format!("{url}?format={format}&pages=1&checklist_version={version}"),
                        Some(&token),
                    )
                    .await;
                assert_eq!(stale.status, 409, "{stage} {format}");
                assert_eq!(stale.body["code"], "conflict");
                assert_eq!(&stale.body["current_version"], current);
            }
            let fresh = t
                .get(
                    &format!("{url}?format=png&dpi=72&checklist_version={current}"),
                    Some(&token),
                )
                .await;
            assert_eq!(fresh.status, 200);
            assert_eq!(&fresh.body["checklist_version"], current);
            assert_eq!(t.get_raw(&url, &token).await.0, 200);
        }
    }
}

#[tokio::test]
async fn model_templates_coexist_with_generic_forms_and_orders_keep_their_own_copy() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let put = async |data: Value| t.send(Method::PUT, PATH, Some(&admin), Some(data)).await;
        let mut second = model_template();
        second["id"] = json!("phone-a-extended");
        second["name"] = json!("Дополнительный осмотр");
        let mut library = json!({"version":0,"templates":[template(),model_template(),second]});
        let saved = put(library.clone()).await;
        assert_eq!(saved.status, 200, "{}", saved.body);
        library["version"] = json!(1);
        assert_eq!(saved.body, library);
        assert_eq!(t.get(PATH, Some(&admin)).await.body, library);

        let mut input = new_order("Тестов", "", "Марка", "Модель А");
        input["checklist"] = checklist();
        input["checklist"]["template"] = model_template();
        let order = create_order(&t, &admin, input.clone()).await;
        assert_eq!(order["checklist"], input["checklist"]);

        // Изменение только привязки участвует в контроле версий.
        let mut next = library.clone();
        next["templates"][1]["device"]["model"] = json!("Модель Б");
        let updated = put(next.clone()).await;
        next["version"] = json!(2);
        assert_eq!(updated.body, next);
        assert_eq!(put(library).await.status, 409);
        assert_eq!(t.get(PATH, Some(&admin)).await.body, next);
        let url = format!("/api/v1/orders/{}", order["id"]);
        assert_eq!(
            t.get(&url, Some(&admin)).await.body["checklist"],
            input["checklist"]
        );
    }
}

#[tokio::test]
async fn device_binding_is_complete_and_validated_in_both_templates_and_orders() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let put = async |form: Value| {
            t.send(
                Method::PUT,
                PATH,
                Some(&admin),
                Some(json!({"version":0,"templates":[form]})),
            )
            .await
        };
        let mut boundary = model_template();
        for field in ["device_type", "brand", "model"] {
            boundary["device"][field] = json!("я".repeat(256));
            for value in ["   ".to_owned(), "я".repeat(257), "А\nБ".to_owned()] {
                let mut form = model_template();
                form["device"][field] = json!(value);
                assert_eq!(put(form.clone()).await.status, 422, "{field}");
                let mut data = new_order("Тестов", "", "Марка", "Модель А");
                data["checklist"] = checklist();
                data["checklist"]["template"] = form;
                let result = t
                    .send(Method::POST, "/api/v1/orders", Some(&admin), Some(data))
                    .await;
                assert_eq!(result.status, 422, "{field}");
            }
        }
        let mut extra = model_template();
        extra["device"]["serial"] = json!("123");
        assert_eq!(put(extra).await.status, 400);
        let mut incomplete = model_template();
        incomplete["device"] = json!({"device_type":"Телефон","brand":"Марка"});
        assert_eq!(put(incomplete).await.status, 400);
        let mut null = template();
        null["device"] = Value::Null;
        assert_eq!(put(null).await.status, 400);
        assert_eq!(put(boundary).await.status, 200);
    }
}

#[tokio::test]
async fn shared_templates_require_settings_permission_and_guard_against_lost_edits() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let clerk = t.token_with("intake", &[Permission::OrdersCreate]).await;
        assert_eq!(t.get(PATH, None).await.status, 401);
        let empty = json!({"version":0,"templates":[]});
        assert_eq!(t.get(PATH, Some(&clerk)).await.body, empty);
        let put = async |token: &str, data: Value| {
            t.send(Method::PUT, PATH, Some(token), Some(data)).await
        };
        let mut data = json!({"version":0,"templates":[template()]});
        assert_eq!(put(&clerk, data.clone()).await.status, 403);
        let saved = put(&admin, data.clone()).await;
        assert_eq!(saved.status, 200, "{}", saved.body);
        data["version"] = json!(1);
        assert_eq!(saved.body, data);
        assert_eq!(t.get(PATH, Some(&clerk)).await.body, data);
        assert_eq!(put(&admin, empty).await.status, 409);
        data["version"] = json!(0);
        assert_eq!(put(&admin, data.clone()).await.body, saved.body);
        data["version"] = json!(1);
        data["templates"][0]["items"]
            .as_array_mut()
            .unwrap()
            .push(template()["items"][0].clone());
        assert_eq!(put(&admin, data).await.status, 422);
        let mut too_many = template();
        too_many["items"] = Value::Array(
            (0..49)
                .map(
                    |key| json!({"key":key.to_string(),"group":"Порты","label":"USB","icon":"usb"}),
                )
                .collect(),
        );
        assert_eq!(
            put(&admin, json!({"version":1,"templates":[too_many]}))
                .await
                .status,
            422
        );
        assert_eq!(t.get(PATH, Some(&clerk)).await.body, saved.body);
    }
}

#[tokio::test]
async fn two_independent_snapshots_survive_template_changes_and_reject_invalid_results() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let clerk = t.token_with("intake", &[Permission::OrdersCreate]).await;
        let mut input = new_order("Тестов", "", "Телефон", "А");
        input["checklist"] = checklist();
        let order = create_order(&t, &clerk, input).await;
        let url = format!("/api/v1/orders/{}", order["id"]);
        assert_eq!(order["checklist"], checklist());
        assert_eq!(order["checklist_stamp"]["at"], "2026-11-11T09:00:00");
        assert!(
            order["checklist_stamp"]["by"]
                .as_str()
                .is_some_and(|s| !s.is_empty())
        );
        let patch = async |token: &str, version: i64, data: Value| {
            t.send(
                Method::PATCH,
                &format!("{url}?version={version}"),
                Some(token),
                Some(data),
            )
            .await
        };
        let mut outgoing = checklist();
        outgoing["results"][0]["status"] = json!("ok");
        outgoing["results"][0]["note"] = json!("");
        let update = json!({"outgoing_checklist":outgoing});
        assert_eq!(patch(&clerk, 1, update.clone()).await.status, 403);
        let saved = patch(&admin, 1, update.clone()).await;
        assert_eq!(saved.status, 200, "{}", saved.body);
        assert_eq!(saved.body["version"], 2);
        assert_eq!(saved.body["outgoing_checklist"], outgoing);
        assert_eq!(saved.body["checklist_stamp"], order["checklist_stamp"]);
        assert_eq!(patch(&admin, 1, update).await.body, saved.body);
        assert_eq!(
            patch(&admin, 1, json!({"checklist":null})).await.status,
            409
        );
        let mut changed = template();
        changed["items"][0]["label"] = json!("Дисплей");
        assert_eq!(
            t.send(
                Method::PUT,
                PATH,
                Some(&admin),
                Some(json!({"version":0,"templates":[changed]}))
            )
            .await
            .status,
            200
        );
        let mut foreign = checklist();
        foreign["results"][0]["key"] = json!("wifi");
        assert_eq!(
            patch(&admin, 2, json!({"checklist":foreign})).await.status,
            422
        );
        let mut bad = checklist();
        bad["results"][0]["extra"] = json!(1);
        assert_eq!(patch(&admin, 2, json!({"checklist":bad})).await.status, 400);
        let mut duplicate = checklist();
        duplicate["results"]
            .as_array_mut()
            .unwrap()
            .push(checklist()["results"][0].clone());
        assert_eq!(
            patch(&admin, 2, json!({"checklist":duplicate}))
                .await
                .status,
            422
        );
        assert_eq!(t.get(&url, Some(&admin)).await.body, saved.body);
        let cleared = patch(&admin, 2, json!({"checklist":null})).await;
        assert_eq!(cleared.body["version"], 3);
        assert!(cleared.body["checklist"].is_null());
        assert!(cleared.body["checklist_stamp"].is_null());
        assert_eq!(cleared.body["outgoing_checklist"], outgoing);
    }
}
