//! Заказы: приём, список, правки с версиями, статус, выдача, удаление, нумерация.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::Method;
use chrono::Duration;
use common::{Listen, apis, create_order, ids, new_order, status_id_by_name};
use mw_domain::barcode::order_barcode;
use mw_domain::permission::Permission;
use serde_json::{Value, json};

#[tokio::test]
async fn json_lists_are_gzipped_on_request() {
    use axum::{body::Body, http::Request};
    use std::io::Read;
    for listen in [Listen::Network, Listen::Loopback] {
        for t in apis(listen).await {
            let token = t.admin_token().await;
            for name in ["Иван", "Алина", "Василий"] {
                create_order(&t, &token, new_order(name, "", "A", "B")).await;
            }
            let path = "/api/v1/orders";
            let (status, headers, plain) = t.get_raw(path, &token).await;
            assert_eq!(status, 200);
            assert!(plain.len() > 1024);
            assert!(!headers.contains_key("content-encoding"));
            let (status, headers, bytes) = t.get_raw_accepting_gzip(path, &token).await;
            assert_eq!(status, 200);
            if matches!(listen, Listen::Network) {
                assert_eq!(headers.get("content-encoding").unwrap(), "gzip");
                assert!(bytes.len() < plain.len());
                let mut decoded = Vec::new();
                flate2::read::GzDecoder::new(bytes.as_slice())
                    .read_to_end(&mut decoded)
                    .unwrap();
                assert_eq!(decoded, plain);
            } else {
                assert!(!headers.contains_key("content-encoding"));
                assert_eq!(bytes, plain);
            }
            let login=t.request(Request::post("/api/v1/auth/login")
                .header("host","127.0.0.1:8080")
                .header("content-type","application/json")
                .header("accept-encoding","gzip")
                .body(Body::from(json!({"login":"admin","password":common::TEST_PASSWORD,"device_label":"тест"}).to_string()))
                .unwrap()).await;
            assert_eq!(login.status, 200);
            assert!(!login.headers.contains_key("content-encoding"));
            let (status, headers, bytes) = t
                .get_raw_accepting_gzip("/api/v1/orders/summary", &token)
                .await;
            assert_eq!(status, 200);
            assert!(bytes.len() <= 1024);
            assert!(!headers.contains_key("content-encoding"));
        }
    }
}

#[tokio::test]
async fn tac_lookup_needs_intake_access_and_only_eight_digits() {
    const PATH: &str = "/api/v1/devices/tac-lookup";
    for t in apis(Listen::Network).await {
        let clerk = t.token_with("intake", &[Permission::OrdersCreate]).await;
        let other = t.token_with("stock", &[Permission::StockView]).await;
        let query = async |token: Option<&str>, body: Value| {
            t.send(Method::POST, PATH, token, Some(body)).await
        };
        let code = json!({"tac":"35004084"});
        let found = query(Some(&clerk), code.clone()).await;
        assert_eq!(found.status, 200, "{}: {}", t.label, found.body);
        let items = found.body["devices"].as_array().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["brand"], "Samsung");
        assert_eq!(items[0]["model"], "Galaxy A56 5G");
        assert_eq!(items[0]["manufacturer"], "Samsung Electronics");
        let sources = items[0]["sources"].as_array().unwrap();
        assert!(
            sources
                .iter()
                .any(|s| s["name"] == "Optus" && s["date"].is_string())
        );
        assert_eq!(query(None, code.clone()).await.status, 401);
        assert_eq!(query(Some(&other), code).await.status, 403);
        for tac in [
            "3500408",
            "35004084x",
            "350040840000000",
            " 3500408",
            "35a04084",
            "３５００４０８４",
        ] {
            let bad = query(Some(&clerk), json!({"tac":tac})).await;
            assert_eq!(bad.status, 422);
            assert!(!bad.body.to_string().contains(tac));
        }
        for bad in [
            json!({"tac":35004084}),
            json!({"tac":"35004084","imei":"extra"}),
        ] {
            assert_eq!(query(Some(&clerk), bad).await.status, 400);
        }
        let lookup = async |tac: &str| query(Some(&clerk), json!({"tac":tac})).await.body;
        assert_eq!(lookup("00000000").await, json!({"devices":[]}));
        let leading_zero = lookup("01161200").await;
        assert_eq!(leading_zero["devices"][0]["brand"], "Apple");
        assert_eq!(leading_zero["devices"][0]["model"], "iPhone 3G");
        let partial = lookup("01124500").await;
        assert_eq!(partial["devices"][0]["brand"], "");
        assert!(
            partial["devices"][0]["model"]
                .as_str()
                .unwrap()
                .contains("Apple")
        );
        let conflict = lookup("86967805").await;
        assert!(conflict["devices"].as_array().unwrap().len() > 1);
    }
}

#[tokio::test]
async fn serial_kind_accepts_only_known_codes_and_null_resets_to_automatic() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let mut input = new_order("Тест", "", "Старт", "А");
        input["serial"] = json!("001234567890123");
        input["serial_kind"] = json!("sn");
        let saved = create_order(&t, &admin, input.clone()).await;
        assert_eq!(saved["serial_kind"], "sn");
        let url = format!("/api/v1/orders/{}?version=1", saved["id"]);
        let patch = async |value: Value| {
            t.send(
                Method::PATCH,
                &url,
                Some(&admin),
                Some(json!({
                    "serial_kind":value
                })),
            )
            .await
        };
        input["serial_kind"] = json!("S/N");
        assert_eq!(
            t.send(Method::POST, "/api/v1/orders", Some(&admin), Some(input))
                .await
                .status,
            400
        );
        assert_eq!(patch(json!("auto")).await.status, 400);
        let reset = patch(Value::Null).await;
        assert_eq!(reset.status, 200);
        assert_eq!(reset.body["serial"], "001234567890123");
        assert_eq!(reset.body.get("serial_kind"), Some(&Value::Null));
        assert_eq!(reset.body["version"], 2);
    }
}

#[tokio::test]
async fn partner_order_number_round_trip_history_and_permissions() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let clerk = t.token_with("intake", &[Permission::OrdersCreate]).await;
        let mut input = new_order("СЦ «Орбита»", "", "Старт", "А");
        input["partner_order_number"] = json!("  СЦ-007/26  ");
        let created = create_order(&t, &clerk, input.clone()).await;
        let base = format!("/api/v1/orders/{}", created["id"]);
        let read = async || t.get(&base, Some(&admin)).await.body;
        let history = async || t.get(&format!("{base}/history"), Some(&admin)).await.body;
        let patch = async |actor: &str, version: u64, body: Value| {
            t.send(
                Method::PATCH,
                &format!("{base}?version={version}"),
                Some(actor),
                Some(body),
            )
            .await
        };
        assert_eq!(created["partner_order_number"], "СЦ-007/26");
        assert_eq!(read().await["partner_order_number"], "СЦ-007/26");
        let list = t.get("/api/v1/orders", Some(&clerk)).await;
        assert_eq!(list.body["items"][0]["partner_order_number"], "СЦ-007/26");
        let change = json!({"partner_order_number": "  01220  "});
        assert_eq!(patch(&clerk, 1, change.clone()).await.status, 403);
        let updated = patch(&admin, 1, change.clone()).await;
        assert_eq!(updated.status, 200, "{}", updated.body);
        assert_eq!(updated.body["partner_order_number"], "01220");
        let after = history().await;
        assert_eq!(
            after["items"][0]["details"]["changes"]["partner_order_number"],
            json!(["СЦ-007/26", "01220"])
        );
        let same = patch(&admin, 1, change).await;
        assert_eq!(same.status, 200);
        assert_eq!(same.body["version"], 2);
        assert_eq!(history().await, after);
        let clear = json!({"partner_order_number":null});
        assert_eq!(patch(&admin, 1, clear.clone()).await.status, 409);
        let other = patch(&admin, 2, json!({"color":"Синий"})).await;
        assert_eq!(other.body["partner_order_number"], "01220");
        assert_eq!(patch(&admin, 3, clear).await.status, 200);
        assert_eq!(read().await.get("partner_order_number"), Some(&Value::Null));
        assert_eq!(read().await["barcode"], created["barcode"]);
        input["partner_order_number"] = json!("   ");
        let empty = create_order(&t, &clerk, input).await;
        assert_eq!(empty.get("partner_order_number"), Some(&Value::Null));
    }
}

#[tokio::test]
async fn assigning_another_master_requires_order_master_assign() {
    for t in apis(Listen::Network).await {
        let owner = t.admin_token().await;
        let clerk = t
            .token_with("clerk", &[Permission::OrdersCreate, Permission::OrdersEdit])
            .await;
        let master = t.create_master("Антон").await;
        let orders = "/api/v1/orders";
        let mut input = new_order("Тестов", "+79001234567", "Тест", "Модель");
        input["master_user_id"] = json!(master);
        let denied = t
            .send(Method::POST, orders, Some(&clerk), Some(input.clone()))
            .await;
        assert_eq!(
            (denied.status, &denied.body["permission"]),
            (403, &json!("order_master_assign")),
            "{}: {}",
            t.label,
            denied.body
        );
        assert_eq!(t.get(orders, Some(&owner)).await.body["total"], 0);
        input["master_user_id"] = Value::Null;
        let order = create_order(&t, &clerk, input).await;
        let path = format!("{orders}/{}", order["id"]);
        let history = format!("{path}/history");
        let before = t.get(&history, Some(&owner)).await.body;
        let denied = t
            .send(
                Method::PATCH,
                &format!("{path}?version={}", order["version"]),
                Some(&clerk),
                Some(json!({"master_user_id":master})),
            )
            .await;
        assert_eq!(
            (denied.status, &denied.body["permission"]),
            (403, &json!("order_master_assign")),
            "{}: {}",
            t.label,
            denied.body
        );
        let unchanged = t.get(&path, Some(&owner)).await.body;
        assert_eq!(unchanged["version"], order["version"]);
        assert_eq!(unchanged["master_user_id"], Value::Null);
        assert_eq!(t.get(&history, Some(&owner)).await.body, before);
    }
}

#[tokio::test]
async fn manual_order_times_require_permission_and_preserve_history() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let clerk = t
            .token_with("clerk", &[Permission::OrdersEdit, Permission::OrdersCreate])
            .await;
        let mut input = new_order("Тестов", "", "Телефон", "А");
        input["received_at"] = json!("2026-11-10T19:50:00");
        assert_eq!(
            t.send(
                Method::POST,
                "/api/v1/orders",
                Some(&clerk),
                Some(input.clone())
            )
            .await
            .status,
            403
        );
        let order = create_order(&t, &admin, input.clone()).await;
        assert_eq!(order["received_at"], input["received_at"]);
        assert_eq!(order["status_dates"], json!([]));
        let base = format!("/api/v1/orders/{}", order["id"]);
        let ready = status_id_by_name(&t.core, "Готов").await;
        let r = t
            .send(
                Method::POST,
                &format!("{base}/status?version=1"),
                Some(&admin),
                Some(json!({"status_id":ready})),
            )
            .await;
        assert_eq!(r.status, 200, "{}", r.body);
        let history = async || t.get(&format!("{base}/history"), Some(&admin)).await.body;
        let before = history().await;
        let original = &before["items"][0];
        assert_eq!(original["action"], "order.status_changed");
        assert_eq!(
            before["items"][1]["details"]["received_at"],
            input["received_at"]
        );
        let patch = async |token: &str, at: &str| {
            t.send(
                Method::PATCH,
                &format!("{base}?version=2"),
                Some(token),
                Some(json!({"status_date":{"audit_id":original["id"],"at":at}})),
            )
            .await
        };
        let at = "2026-11-11T08:51:00";
        assert_eq!(patch(&clerk, at).await.status, 403);
        assert_eq!(patch(&admin, "2026-11-11T09:30:00").await.status, 422);
        let r = patch(&admin, at).await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(
            r.body["status_dates"],
            json!([{"audit_id":original["id"],"at":at}])
        );
        assert_eq!(patch(&admin, at).await.body["version"], r.body["version"]);
        let after = history().await;
        assert_eq!(after["total"], 3);
        assert_eq!(after["items"][1], *original);
        let changes = &after["items"][0]["details"];
        assert_eq!(changes["status_audit_id"], original["id"]);
        assert_eq!(
            changes["changes"]["status_date"],
            json!([original["at"], at])
        );
        let audit_id = &original["id"];
        let change = json!({"status_visibility": {"audit_id":audit_id,"hidden":true}});
        let visibility = async |token: &str, version: i64, data| {
            t.send(
                Method::PATCH,
                &format!("{base}?version={version}"),
                Some(token),
                Some(data),
            )
            .await
        };
        assert_eq!(visibility(&admin, 3, change.clone()).await.status, 422);
        let next = t
            .send(
                Method::POST,
                &format!("{base}/status?version=3"),
                Some(&admin),
                Some(json!({"status_id":order["status_id"]})),
            )
            .await;
        assert_eq!(next.status, 200);
        assert_eq!(visibility(&clerk, 4, change.clone()).await.status, 403);
        assert_eq!(visibility(&admin, 3, change.clone()).await.status, 409);
        for data in [
            json!({"status_visibility":null}),
            json!({"status_visibility":{"audit_id":audit_id}}),
            json!({"status_visibility":{"audit_id":audit_id, "hidden":true, "force":true}}),
        ] {
            assert_eq!(visibility(&admin, 4, data).await.status, 400);
        }
        let hidden = visibility(&admin, 4, change).await;
        assert_eq!(hidden.status, 200, "{}", hidden.body);
        assert_eq!(hidden.body["hidden_status_ids"], json!([audit_id]));
        assert_eq!(hidden.body["status_dates"], r.body["status_dates"]);
        assert_eq!(hidden.body["status_id"], order["status_id"]);
    }
}

#[tokio::test]
async fn delete_checks_payment_and_parts_even_when_order_version_did_not_change() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let mut input = new_order("Тестов", "", "Телефон", "А");
        input["prepayment"] = json!(50_000);
        input["request_key"] = json!("delete-prepaid-intake");
        let order = create_order(&t, &token, input).await;
        let base = format!("/api/v1/orders/{}", order["id"]);
        let remove = async |query: &str| {
            let url = format!("{base}?version={}&{query}", order["version"]);
            t.send(Method::DELETE, &url, Some(&token), None).await
        };
        assert_eq!(remove("expected_paid=0").await.status, 409, "{}", t.label);
        let item = t
            .send(
                Method::POST,
                "/api/v1/stock",
                Some(&token),
                Some(json!({"name":"Шлейф","quantity":2,"price":30000})),
            )
            .await;
        assert_eq!(item.status, 201);
        let parts = t
            .send(
                Method::POST,
                &format!("{base}/parts"),
                Some(&token),
                Some(json!({"stock_item_id":item.body["id"],"quantity":1,"request_key":"spare-a"})),
            )
            .await;
        let id = parts.body["parts"][0]["id"].as_i64().unwrap();
        assert_eq!(remove("expected_paid=50000").await.status, 409);
        assert_eq!(
            remove("expected_paid=50000&expected_part_ids=999999")
                .await
                .status,
            409
        );
        let response = remove(&format!("expected_paid=50000&expected_part_ids={id}")).await;
        assert_eq!(response.status, 204, "{}: {}", t.label, response.body);
        let empty = create_order(&t, &token, new_order("Тестова", "", "Телефон", "Б")).await;
        let url = format!("/api/v1/orders/{}?version=1&expected_paid=0", empty["id"]);
        assert_eq!(
            t.send(Method::DELETE, &url, Some(&token), None)
                .await
                .status,
            204
        );
    }
}

#[tokio::test]
async fn intake_and_read() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let mut body = new_order("Пётр Иванов", "+7 921 123-45-67", "Samsung", "A52");
        body["prepayment"] = json!(200_000);
        body["request_key"] = json!("prepaid-intake");
        let o = create_order(&t, &token, body).await;
        let id = o["id"].as_i64().unwrap();
        assert_eq!(
            o["barcode"],
            json!(order_barcode(id).unwrap()),
            "{}",
            t.label
        );
        assert_eq!(o["received_at"], json!("2026-11-11T09:00:00"));
        let pays = t
            .get(&format!("/api/v1/orders/{id}/payments"), Some(&token))
            .await;
        assert_eq!(pays.status, 200, "{}", t.label);
        assert_eq!(pays.body["payments"].as_array().unwrap().len(), 1);
        assert_eq!(pays.body["payments"][0]["amount"], json!(200_000));
        assert_eq!(pays.body["prepayment"], json!(200_000));
        assert_eq!(
            (&o["warranty"], &o["warranty_term"]),
            (&json!("30 дней"), &json!({ "unit": "days", "value": 30 }))
        );
        assert_eq!(
            t.get(&format!("/api/v1/orders/{id}"), Some(&token))
                .await
                .body,
            o
        );
        let mut bad = new_order("x", "", "Samsung", "A52");
        bad["client"] = json!({ "existing": 999_999 });
        let r = t
            .send(Method::POST, "/api/v1/orders", Some(&token), Some(bad))
            .await;
        assert_eq!(
            (r.status, &r.body["fields"][0]["field"]),
            (422, &json!("client_id"))
        );
    }
}

#[tokio::test]
async fn prepayment_is_not_patched() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let o = create_order(&t, &token, new_order("Анна", "", "Samsung", "A52")).await;
        let url = format!("/api/v1/orders/{}", o["id"].as_i64().unwrap());
        let patch = t
            .send(
                Method::PATCH,
                &format!("{url}?version=1"),
                Some(&token),
                Some(json!({ "prepayment": 100 })),
            )
            .await;
        let order = t.get(&url, Some(&token)).await;
        assert_eq!(
            (patch.status, order.status, order.body.get("prepaid_at")),
            (400, 200, None),
            "{}",
            t.label
        );
        assert_eq!(order.body["prepayment"], json!(0));
        assert_eq!(order.body["version"], json!(1));
    }
}

#[tokio::test]
async fn list_with_query_parameters() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let a = create_order(
            &t,
            &token,
            new_order("Пётр Иванов", "+7 921 123-45-67", "Samsung", "A52"),
        )
        .await["id"]
            .as_i64()
            .unwrap();
        t.clock.advance(Duration::hours(1));
        let b = create_order(
            &t,
            &token,
            new_order("Анна Ким", "8 911 000-00-00", "Apple", "MacBook"),
        )
        .await["id"]
            .as_i64()
            .unwrap();
        let ready = status_id_by_name(&t.core, "Готов").await;
        assert_eq!(
            t.send(
                Method::POST,
                &format!("/api/v1/orders/{b}/status?version=1"),
                Some(&token),
                Some(json!({ "status_id": ready }))
            )
            .await
            .status,
            200
        );
        let list = async |q: &str| t.get(&format!("/api/v1/orders{q}"), Some(&token)).await;
        assert_eq!(ids(&list("").await.body), vec![b, a], "{}", t.label);
        assert_eq!(
            ids(&list("?query=%D0%BF%D0%B5%D1%82%D1%80%20a52").await.body),
            vec![a]
        ); // «петр a52»
        assert_eq!(
            ids(&list(&format!("?status_ids={ready}&status_ids=999"))
                .await
                .body),
            vec![b]
        );
        assert_eq!(
            ids(&list("?issued=in_service&sort=client_name").await.body),
            vec![b, a]
        ); // анна, петр
        assert_eq!(
            ids(&list("?sort=client_name&descending=true").await.body),
            vec![a, b]
        );
        let page = list("?limit=1&offset=1").await.body;
        assert_eq!((&page["total"], ids(&page)), (&json!(2), vec![a]));
        assert_eq!(list("?issued=bogus").await.status, 400);
        let clerk = t.token_with("kassa", &[Permission::OrdersCreate]).await;
        let r = t
            .get("/api/v1/orders?include_deleted=true", Some(&clerk))
            .await;
        assert_eq!(
            (r.status, &r.body["permission"]),
            (403, &json!("orders_delete"))
        );
        let barcode = t
            .get(&format!("/api/v1/orders/{a}"), Some(&token))
            .await
            .body["barcode"]
            .as_str()
            .unwrap()
            .to_owned();
        let found = t
            .get(
                &format!("/api/v1/orders/by-barcode?code=0{barcode}%0D%0A"),
                Some(&token),
            )
            .await
            .body;
        assert_eq!(
            found
                .as_array()
                .unwrap()
                .iter()
                .map(|o| o["id"].as_i64().unwrap())
                .collect::<Vec<_>>(),
            vec![a]
        );
    }
}

#[tokio::test]
async fn edits_status_issue_delete_with_versions() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let id = create_order(&t, &token, new_order("Анна", "", "Samsung", "A52")).await["id"]
            .as_i64()
            .unwrap();
        let patch = async |v: i64, body: Value| {
            t.send(
                Method::PATCH,
                &format!("/api/v1/orders/{id}?version={v}"),
                Some(&token),
                Some(body),
            )
            .await
        };
        let r = patch(1, json!({ "brand": "Apple", "estimate_from": 100_000 })).await;
        assert_eq!(
            (r.status, &r.body["version"], &r.body["estimate_from"]),
            (200, &json!(2), &json!(100000)),
            "{}",
            t.label
        );
        let r = patch(2, json!({ "estimate_from": null })).await;
        assert_eq!(
            (&r.body["version"], &r.body["estimate_from"]),
            (&json!(3), &json!(null))
        );
        assert_eq!(patch(3, json!({ "brand": null })).await.status, 400);
        assert_eq!(patch(3, json!({ "brnad": "Apple" })).await.status, 400);
        assert_eq!(patch(3, json!({ "warranty_days": 30 })).await.status, 400);
        let r = patch(1, json!({ "model": "X" })).await;
        assert_eq!((r.status, &r.body["current_version"]), (409, &json!(3)));
        assert_eq!(
            patch(1, json!({ "brand": "Apple" })).await.body["version"],
            json!(3)
        );
        let r = t
            .send(
                Method::POST,
                &format!("/api/v1/orders/{id}/issue?version=3"),
                Some(&token),
                Some(json!({})),
            )
            .await;
        assert_eq!(
            (r.status, &r.body["fields"]),
            (
                422,
                &json!([
                    { "field": "final_price", "code": "required_for_issue", "message": "Заполните перед выдачей" },
                    { "field": "master", "code": "required_for_issue", "message": "Заполните перед выдачей" },
                    { "field": "work_done", "code": "required_for_issue", "message": "Заполните перед выдачей" }])
            )
        );
        assert_eq!(
            patch(
                3,
                json!({ "master_user_id": t.create_master("Антон").await,
                    "work_done": "Замена дисплея", "final_price": 100000 })
            )
            .await
            .body["version"],
            json!(4)
        );
        let r = t
            .send(
                Method::POST,
                &format!("/api/v1/orders/{id}/issue?version=4"),
                Some(&token),
                Some(json!({"expected_paid":0,"settlement":{"kind":"collectible"}})),
            )
            .await;
        assert_eq!(
            (r.status, &r.body["issued_at"]),
            (200, &json!("2026-11-11T09:00:00"))
        );
        assert_eq!(
            t.send(
                Method::DELETE,
                &format!("/api/v1/orders/{id}?version=5"),
                Some(&token),
                None
            )
            .await
            .status,
            204
        );
        assert!(
            !t.get(&format!("/api/v1/orders/{id}"), Some(&token))
                .await
                .body["deleted_at"]
                .is_null()
        );
    }
}

#[tokio::test]
async fn next_order_number() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let id = create_order(&t, &token, new_order("Анна", "", "Samsung", "A52")).await["id"]
            .as_i64()
            .unwrap();
        let r = t
            .send(
                Method::PUT,
                "/api/v1/orders/next-number",
                Some(&token),
                Some(json!({ "next": id })),
            )
            .await;
        assert_eq!(
            (r.status, &r.body["fields"][0]["field"]),
            (422, &json!("next"))
        );
        assert_eq!(
            t.send(
                Method::PUT,
                "/api/v1/orders/next-number",
                Some(&token),
                Some(json!({ "next": id + 100 }))
            )
            .await
            .status,
            204
        );
        assert_eq!(
            create_order(&t, &token, new_order("Олег", "", "Xiaomi", "Note 10")).await["id"],
            json!(id + 100)
        );
    }
}

#[tokio::test]
async fn summary_values_and_new_filters() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let a = create_order(
            &t,
            &token,
            new_order("Пётр Иванов", "+7 921 123-45-67", "Samsung", "A52"),
        )
        .await["id"]
            .as_i64()
            .unwrap();
        create_order(
            &t,
            &token,
            new_order("Анна Ким", "8 911 000-00-00", "samsung", "A53"),
        )
        .await;
        let s = t.get("/api/v1/orders/summary", Some(&token)).await;
        assert_eq!(s.status, 200, "{}", t.label);
        assert_eq!(s.body["by_status"][0]["count"], json!(2));
        assert_eq!(
            (
                &s.body["need_call"],
                &s.body["need_parts"],
                &s.body["stale_ready"]
            ),
            (&json!(0), &json!(0), &json!(0))
        );
        let s = t
            .get("/api/v1/orders/summary?service_point_id=999", Some(&token))
            .await;
        assert_eq!(s.body["by_status"], json!([]));

        let v = t
            .get("/api/v1/orders/values?field=brand&query=sam", Some(&token))
            .await;
        assert_eq!(
            (v.status, &v.body),
            (200, &json!(["Samsung"])),
            "{}",
            t.label
        );
        let v = t
            .get(
                "/api/v1/orders/values?field=model&brand=SAMSUNG",
                Some(&token),
            )
            .await;
        assert_eq!(v.body.as_array().unwrap().len(), 2);
        let bad = t
            .get("/api/v1/orders/values?field=color", Some(&token))
            .await;
        assert_eq!(
            (bad.status, &bad.body["code"]),
            (400, &json!("bad_request"))
        );

        let list = t
            .get(
                "/api/v1/orders?brand=SAMSUNG&stale_ready=false",
                Some(&token),
            )
            .await;
        assert_eq!(ids(&list.body).len(), 2);
        let list = t
            .get(
                "/api/v1/orders?received_from=2026-11-11T09:00:00&received_to=2026-11-11T09:00:00",
                Some(&token),
            )
            .await;
        assert!(ids(&list.body).contains(&a), "{}", t.label);
    }
}

/// Заказ, готовый к выдаче: мастер и работа заполнены. Возвращает (номер, версия).
async fn order_ready_to_issue(t: &common::TestApi, token: &str) -> (i64, i64) {
    let id = create_order(t, token, new_order("Анна", "", "Samsung", "A52")).await["id"]
        .as_i64()
        .unwrap();
    let r = t
        .send(
            Method::PATCH,
            &format!("/api/v1/orders/{id}?version=1"),
            Some(token),
            Some(json!({ "master_user_id": t.create_master("Антон").await,
                "work_done": "Замена дисплея", "final_price": 100000 })),
        )
        .await;
    assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
    (id, r.body["version"].as_i64().unwrap())
}

#[tokio::test]
async fn issue_with_payment() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let (id, version) = order_ready_to_issue(&t, &token).await;
        let url = format!("/api/v1/orders/{id}/issue?version={version}");
        let post = |body: Option<serde_json::Value>| t.send(Method::POST, &url, Some(&token), body);
        let r = post(Some(json!({ "payment": 0 }))).await;
        assert_eq!(r.status, 422, "{}: {}", t.label, r.body);
        assert_eq!(
            r.body["fields"],
            json!([{ "field": "payment", "code": "out_of_range", "message": r.body["fields"][0]["message"] }])
        );
        assert_eq!(
            post(Some(json!({ "bogus": 1 }))).await.status,
            400,
            "{}",
            t.label
        );
        assert_eq!(post(None).await.status, 400, "{}", t.label);
        let r = post(Some(json!({ "payment": 300_000 }))).await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        let pays = t
            .get(&format!("/api/v1/orders/{id}/payments"), Some(&token))
            .await;
        assert_eq!(pays.status, 200);
        assert_eq!(pays.body["payments"].as_array().unwrap().len(), 1);
        assert_eq!(pays.body["payments"][0]["stage"], json!("at_issue"));
        assert_eq!(pays.body["payments"][0]["amount"], json!(300_000));
    }
}

#[tokio::test]
async fn issue_checks_the_paid_total_before_taking_money() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let (id, version) = order_ready_to_issue(&t, &token).await;
        let order = format!("/api/v1/orders/{id}");
        let url = format!("{order}/issue?version={version}");
        let payments = format!("{order}/payments");
        let taken = t.send(Method::POST, &payments, Some(&token), Some(json!({
            "amount": 20000, "day": "2026-11-11", "received_by": "", "request_key": "cashier"
        }))).await;
        assert_eq!(taken.body["paid"], json!(20000), "{}", t.label);

        let issue = async |expected_paid, amount| {
            t.send(
                Method::POST,
                &url,
                Some(&token),
                Some(json!({ "expected_paid": expected_paid, "payment": amount })),
            )
            .await
        };
        let stale = issue(0, 100000).await;
        assert_eq!(
            (
                stale.status,
                &stale.body["fields"][0]["field"],
                &stale.body["fields"][0]["code"]
            ),
            (422, &json!("payment"), &json!("paid_changed")),
            "{}: {}",
            t.label,
            stale.body
        );
        let without_payment = t
            .send(
                Method::POST,
                &url,
                Some(&token),
                Some(json!({ "expected_paid": 100000 })),
            )
            .await;
        assert_eq!(without_payment.status, 422, "{}", t.label);
        assert_eq!(
            without_payment.body["fields"][0]["code"],
            json!("paid_changed")
        );
        let unchanged = t.get(&order, Some(&token)).await.body;
        assert_eq!(unchanged["version"], json!(version));
        assert_eq!(unchanged["issued_at"], json!(null));
        assert_eq!(t.get(&payments, Some(&token)).await.body, taken.body);

        let issued = issue(20000, 90000).await;
        assert_eq!(issued.status, 200);
        assert!(issued.headers.get("x-mw-replayed").is_none(), "{}", t.label);
        let retry = issue(20000, 90000).await;
        assert_eq!(retry.headers["x-mw-replayed"], "1", "{}", t.label);
        assert_eq!((retry.status, &retry.body), (200, &issued.body));
        // На другом рабочем месте диалог открыли до выдачи и ввели иную сумму.
        let other = issue(20000, 100000).await;
        assert_eq!(other.headers["x-mw-replayed"], "1", "{}", t.label);
        assert_eq!((other.status, other.body), (200, issued.body));
        let result = t.get(&payments, Some(&token)).await.body;
        assert_eq!(result["paid"], json!(110000));
        assert_eq!(result["payments"].as_array().unwrap().len(), 2);
    }
}

#[tokio::test]
async fn history_needs_only_login_and_pages_newest_first() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let (id, _) = order_ready_to_issue(&t, &token).await;
        let clerk = t.token_with("clerk", &[Permission::OrdersEdit]).await;
        let r = t
            .get(
                &format!("/api/v1/orders/{id}/history?limit=1"),
                Some(&clerk),
            )
            .await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        assert_eq!(r.body["total"], json!(2));
        assert_eq!(r.body["items"].as_array().unwrap().len(), 1);
        assert_eq!(r.body["items"][0]["action"], json!("order.updated"));
        assert_eq!(
            t.get("/api/v1/orders/999999/history", Some(&clerk))
                .await
                .status,
            404
        );
        assert_eq!(
            t.get(
                &format!("/api/v1/orders/{id}/history?limit=0"),
                Some(&clerk)
            )
            .await
            .status,
            422
        );
        assert_eq!(
            t.get(&format!("/api/v1/orders/{id}/history"), None)
                .await
                .status,
            401
        );
    }
}

#[tokio::test]
async fn patching_the_point_moves_the_order() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let point = async |name: &str| {
            let r = t
                .send(
                    Method::POST,
                    "/api/v1/service-points",
                    Some(&token),
                    Some(json!({ "name": name })),
                )
                .await;
            assert_eq!(r.status, 201, "{}: {}", t.label, r.body);
            r.body["id"].as_i64().unwrap()
        };
        let center = point("Центр").await;
        let north = point("Север").await;
        let mut body = new_order("Анна", "", "Samsung", "A52");
        body["service_point_id"] = json!(center);
        let id = create_order(&t, &token, body).await["id"].as_i64().unwrap();
        let r = t
            .send(
                Method::PATCH,
                &format!("/api/v1/orders/{id}?version=1"),
                Some(&token),
                Some(json!({ "service_point_id": north })),
            )
            .await;
        assert_eq!(
            (r.status, &r.body["service_point_id"], &r.body["version"]),
            (200, &json!(north), &json!(2)),
            "{}: {}",
            t.label,
            r.body
        );
        let h = t
            .get(&format!("/api/v1/orders/{id}/history"), Some(&token))
            .await;
        let first = &h.body["items"][0];
        assert_eq!(
            (&first["action"], &first["summary"], &first["details"]),
            (
                &json!("order.moved"),
                &json!("Перемещён: «Центр» → «Север»"),
                &json!({ "from": center, "to": north })
            ),
            "{}: {}",
            t.label,
            h.body
        );
    }
}

/// Список обращений виден читателю заказа без права на журнал или изменение заказа.
fn new_case(order: &Value, complaint: &str, key: &str) -> Value {
    json!({"request_key":key,"complaint":complaint,"device_id":order["device"]["device_id"],
           "device_version":order["device"]["device_version"],"confirm_open":false})
}

#[tokio::test]
async fn devices_are_scoped_and_changes_need_a_version_and_permission() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let reader = t.token_with("reader", &[]).await;
        let mut req = new_order("Пример", "", "Сигма", "Про");
        req["serial"] = json!("TEST-12345");
        req["device_password"] = json!("ЧужойПин");
        let o = create_order(&t, &token, req).await;
        let path = format!("/api/v1/orders/{}/device", o["id"]);
        let list = "/api/v1/devices?q=test-12345&serial_only=true";
        assert_eq!(t.get(list, None).await.status, 401);
        let page = t.get(list, Some(&reader)).await;
        assert_eq!(page.status, 200, "{}", page.body);
        assert_eq!(page.body["total"], 1);
        assert_eq!(page.body["items"][0]["id"], o["device"]["device_id"]);
        assert_eq!(t.get(&path, None).await.status, 401);
        let h = t.get(&format!("{path}?client_id=0"), Some(&reader)).await;
        assert_eq!(h.status, 200);
        assert!(!h.body.to_string().contains("ЧужойПин"));
        let visits = h.body["visits"].as_array().unwrap();
        assert_eq!(visits.len(), 1);
        assert_eq!(visits[0]["order_id"], o["id"]);
        assert_eq!(visits[0]["other_client"], true);
        assert_eq!(visits[0].get("details"), Some(&Value::Null));
        let path = format!("{path}?version={}", o["version"]);
        let mut change = json!({"device_id":o["device"]["device_id"],"device_version":o["device"]["device_version"],
            "action":{"kind":"note","text":"Синяя крышка"}});
        assert_eq!(
            t.send(Method::POST, &path, Some(&reader), Some(change.clone()))
                .await
                .status,
            403
        );
        assert_eq!(
            t.send(Method::POST, &path, Some(&token), Some(change.clone()))
                .await
                .status,
            200
        );
        change["action"]["text"] = json!("Ещё");
        assert_eq!(
            t.send(Method::POST, &path, Some(&token), Some(change.clone()))
                .await
                .status,
            409
        );
        change["action"]["extra"] = json!(true);
        assert_eq!(
            t.send(Method::POST, &path, Some(&token), Some(change))
                .await
                .status,
            400
        );
    }
}

#[tokio::test]
async fn order_warranty_cases_for_signed_in_readers() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let reader = t.token_with("reader", &[]).await;
        let (id, version) = order_ready_to_issue(&t, &admin).await;
        let path = format!("/api/v1/orders/{id}/warranty-cases");
        assert_eq!(t.get(&path, None).await.status, 401, "{}", t.label);
        let empty = t.get(&path, Some(&reader)).await;
        assert_eq!((empty.status, empty.body), (200, json!([])), "{}", t.label);
        let missing = format!("/api/v1/orders/{}/warranty-cases", id + 1);
        assert_eq!(t.get(&missing, Some(&reader)).await.status, 404);

        let issue = t
            .send(
                Method::POST,
                &format!("/api/v1/orders/{id}/issue?version={version}"),
                Some(&admin),
                Some(json!({"expected_paid":0,"settlement":{"kind":"collectible"}})),
            )
            .await;
        assert_eq!(issue.status, 200, "{}: {}", t.label, issue.body);
        let version = issue.body["version"].as_i64().unwrap();
        let complaint = "После замены снова гаснет экран";
        let accepted = t
            .send(
                Method::POST,
                &format!("/api/v1/orders/{id}/warranty-case?version={version}"),
                Some(&admin),
                Some(new_case(&issue.body, complaint, "reader-case")),
            )
            .await;
        assert_eq!(accepted.status, 200, "{}: {}", t.label, accepted.body);

        let cases = t.get(&path, Some(&reader)).await;
        assert_eq!(cases.status, 200, "{}: {}", t.label, cases.body);
        let case_id = cases.body[0]["id"].as_i64().unwrap();
        assert!(case_id > 0);
        assert_eq!(
            cases.body,
            json!([{"id": case_id,"order_id":accepted.body["id"],"warranty_state":"pending","at": t.core.now(), "complaint": complaint, "active": false}]),
            "{}",
            t.label
        );
    }
}

#[tokio::test]
async fn warranty_case_and_unstamped_issue() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let (id, version) = order_ready_to_issue(&t, &token).await;
        let issued_status = status_id_by_name(&t.core, "Выдан").await;
        let r = t
            .send(
                Method::POST,
                &format!("/api/v1/orders/{id}/issue?version={version}"),
                Some(&token),
                Some(json!({ "status_id": issued_status, "stamp_issued_at": false, "expected_paid":0,"settlement":{"kind":"collectible"} })),
            )
            .await;
        assert_eq!(
            (r.status, &r.body["issued_at"]),
            (200, &json!(null)),
            "{}: {}",
            t.label,
            r.body
        );
        let version = r.body["version"].as_i64().unwrap();
        let accept = format!("/api/v1/orders/{id}/warranty-case?version={version}");
        let legacy = t
            .send(
                Method::POST,
                &accept,
                Some(&token),
                Some(json!({"complaint":"Старая программа"})),
            )
            .await;
        assert_eq!(legacy.status, 400);
        let original = t.get(&format!("/api/v1/orders/{id}"), Some(&token)).await;
        assert_eq!(original.body, r.body);
        let w = t
            .send(
                Method::POST,
                &accept,
                Some(&token),
                Some(new_case(&r.body, "Снова не заряжается", "one-case")),
            )
            .await;
        assert_eq!(w.status, 200, "{}: {}", t.label, w.body);
        assert_eq!(
            w.body["status_id"],
            json!(status_id_by_name(&t.core, "Принят по гарантии").await)
        );
        let original_id = id;
        let id = w.body["id"].as_i64().unwrap();
        assert_ne!(id, original_id);
        let h = t
            .get(
                &format!("/api/v1/orders/{id}/history?limit=1"),
                Some(&token),
            )
            .await;
        assert_eq!(h.body["items"][0]["action"], json!("order.created"));
        assert_eq!(
            h.body["items"][0]["details"]["related_order_id"],
            original_id
        );
        let version = w.body["version"].as_i64().unwrap();
        let bad = t
            .send(
                Method::POST,
                &format!("/api/v1/orders/{id}/warranty-case?version={version}"),
                Some(&token),
                Some(json!({ "complaint": "x", "extra": 1 })),
            )
            .await;
        assert_eq!(bad.status, 400, "{}", t.label);
        let not_issued = t
            .send(
                Method::POST,
                &format!("/api/v1/orders/{id}/warranty-case?version={version}"),
                Some(&token),
                Some(new_case(&w.body, "x", "wrong-case")),
            )
            .await;
        assert_eq!(
            (not_issued.status, &not_issued.body["fields"][0]["message"]),
            (422, &json!("Основанием может быть только выданный ремонт"))
        );
        let reader = t.token_with("reader", &[]).await;
        let decide = format!("/api/v1/orders/{id}/warranty-decision?version={version}");
        let decision = json!({"state":"rejected","conclusion":"Следы жидкости"});
        assert_eq!(
            t.send(Method::POST, &decide, Some(&reader), Some(decision.clone()))
                .await
                .status,
            403
        );
        assert_eq!(
            t.send(
                Method::POST,
                &decide,
                Some(&token),
                Some(json!({"state":"extras","conclusion":""}))
            )
            .await
            .status,
            422
        );
        let result = t
            .send(Method::POST, &decide, Some(&token), Some(decision))
            .await;
        assert_eq!(result.status, 200, "{}", result.body);
        assert_eq!(result.body["device"]["warranty_state"], "rejected");
        assert_eq!(
            t.send(
                Method::POST,
                &decide,
                Some(&token),
                Some(json!({"state":"covered","conclusion":"Другое"}))
            )
            .await
            .status,
            409
        );
    }
}

/// Повтор `POST /orders` с тем же `request_key` — тот же заказ и заголовок `X-MW-Replayed: 1`;
/// первая попытка заголовка не несёт.
#[tokio::test]
async fn replayed_order_creation_is_marked() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let mut body = new_order("Анна", "", "Samsung", "A52");
        body["request_key"] = json!("replay-1");
        let first = t
            .send(
                Method::POST,
                "/api/v1/orders",
                Some(&token),
                Some(body.clone()),
            )
            .await;
        assert_eq!(first.status, 201, "{}", t.label);
        assert!(first.headers.get("x-mw-replayed").is_none(), "{}", t.label);
        let again = t
            .send(Method::POST, "/api/v1/orders", Some(&token), Some(body))
            .await;
        assert_eq!(again.status, 201, "{}", t.label);
        assert_eq!(again.headers["x-mw-replayed"], "1", "{}", t.label);
        assert_eq!(again.body["id"], first.body["id"]);
        let plain = create_order(&t, &token, new_order("Анна", "", "Samsung", "A52")).await;
        assert_ne!(plain["id"], first.body["id"]);
    }
}

#[tokio::test]
async fn history_cursor_gives_only_older_entries_and_needs_both_fields() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let (id, _) = order_ready_to_issue(&t, &token).await;
        let all = t
            .get(&format!("/api/v1/orders/{id}/history"), Some(&token))
            .await;
        let newest = &all.body["items"][0];
        let (at, eid) = (
            newest["at"].as_str().unwrap(),
            newest["id"].as_i64().unwrap(),
        );
        let r = t
            .get(
                &format!("/api/v1/orders/{id}/history?before_at={at}&before_id={eid}"),
                Some(&token),
            )
            .await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        let items = r.body["items"].as_array().unwrap();
        assert_eq!(items.len(), 1, "{}", t.label);
        assert_eq!(items[0]["action"], json!("order.created"));
        assert_eq!(r.body["total"], json!(2));
        for half in [format!("before_id={eid}"), format!("before_at={at}")] {
            let r = t
                .get(&format!("/api/v1/orders/{id}/history?{half}"), Some(&token))
                .await;
            assert_eq!(r.status, 422, "{}: {}", t.label, r.body);
        }
    }
}

#[tokio::test]
async fn the_master_is_chosen_by_user_and_the_masters_dictionary_is_closed() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let anton = t.create_master("Антон").await;
        let mut body = new_order("Анна", "", "Samsung", "A52");
        body["master_user_id"] = json!(anton);
        let o = create_order(&t, &token, body).await;
        assert_eq!(
            (&o["master_user_id"], &o["master"]),
            (&json!(anton), &json!("Антон")),
            "{}",
            t.label
        );
        let id = o["id"].as_i64().unwrap();
        let list = t
            .get(
                &format!("/api/v1/orders?master_user_id={anton}"),
                Some(&token),
            )
            .await;
        assert_eq!(ids(&list.body), [id], "{}", t.label);
        assert_eq!(list.body["items"][0]["master_user_id"], json!(anton));

        // Имя мастера текстом больше не задаётся; чужой номер — понятный отказ.
        let r = t
            .send(
                Method::PATCH,
                &format!("/api/v1/orders/{id}?version=1"),
                Some(&token),
                Some(json!({ "master": "Борис" })),
            )
            .await;
        assert_eq!(r.status, 400, "{}: {}", t.label, r.body);
        let r = t
            .send(
                Method::PATCH,
                &format!("/api/v1/orders/{id}?version=1"),
                Some(&token),
                Some(json!({ "master_user_id": 999_999 })),
            )
            .await;
        assert_eq!(
            (r.status, &r.body["fields"]),
            (
                422,
                &json!([{ "field": "master_user_id", "code": "invalid",
                    "message": "Мастер не найден или отключён" }])
            ),
            "{}",
            t.label
        );
        let r = t
            .send(
                Method::POST,
                "/api/v1/dictionaries/master",
                Some(&token),
                Some(json!({ "value": "Борис" })),
            )
            .await;
        assert_eq!(
            (r.status, &r.body["fields"][0]["code"]),
            (422, &json!("closed")),
            "{}: {}",
            t.label,
            r.body
        );
        let r = t
            .send(
                Method::PATCH,
                "/api/v1/settings",
                Some(&token),
                Some(json!({ "default_master_user_id": anton })),
            )
            .await;
        assert_eq!(
            (r.status, &r.body["default_master_user_id"]),
            (200, &json!(anton)),
            "{}",
            t.label
        );
    }
}

#[tokio::test]
async fn order_comments_are_attributed_paged_and_retry_safe() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let editor = t.token_with("master", &[Permission::OrdersEdit]).await;
        let reader = t.token_with("reader", &[]).await;
        let order = create_order(&t, &admin, new_order("Анна", "", "Samsung", "A52")).await;
        let id = order["id"].as_i64().unwrap();
        let url = format!("/api/v1/orders/{id}/comments");
        let post = async |token: &str, body: Value| {
            t.send(Method::POST, &url, Some(token), Some(body)).await
        };
        let body = json!({"body":"  Проверил питание  ", "request_key":"first"});
        let (first, retry) = tokio::join!(post(&editor, body.clone()), post(&editor, body.clone()));
        assert_eq!((first.status, retry.status), (201, 201), "{}", t.label);
        assert_eq!(first.body, retry.body);
        assert_eq!(first.body["author_name"], "master");
        assert_eq!(first.body["body"], "Проверил питание");
        assert_eq!(first.body["created_at"], order["received_at"]);
        assert_eq!(
            post(
                &editor,
                json!({"body":"Другая запись","request_key":"first"})
            )
            .await
            .status,
            422
        );
        assert_eq!(post(&reader, body.clone()).await.status, 403);
        assert_eq!(
            post(&editor, json!({"body":" ","request_key":"empty"}))
                .await
                .status,
            422
        );
        assert_eq!(
            post(
                &editor,
                json!({"body":"Запись","request_key":"second","author_name":"Другой"})
            )
            .await
            .status,
            400
        );
        let second = post(&editor, json!({"body":"Готово","request_key":"second"})).await;
        assert_eq!(second.status, 201);
        let history = t
            .get(&format!("/api/v1/orders/{id}/history"), Some(&reader))
            .await
            .body;
        assert_eq!(
            history["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|entry| entry["action"] == "order.comment")
                .count(),
            2
        );
        assert_eq!(t.get(&url, None).await.status, 401);
        assert_eq!(
            t.get(&format!("{url}?limit=1"), Some(&reader)).await.body,
            json!({"total":2,"items":[second.body]})
        );
        assert_eq!(
            t.get(&format!("{url}?limit=1&offset=1"), Some(&reader))
                .await
                .body,
            json!({"total":2,"items":[first.body]})
        );
        let third = post(
            &editor,
            json!({"body":"После первой страницы","request_key":"third"}),
        )
        .await;
        assert_eq!(third.status, 201);
        let cursor = second.body["id"].as_i64().unwrap();
        let older = t
            .get(&format!("{url}?limit=1&before_id={cursor}"), Some(&reader))
            .await;
        assert_eq!(older.status, 200, "{}", t.label);
        assert_eq!(older.body, json!({"total":3,"items":[first.body]}));
        assert_eq!(
            t.get(&format!("{url}?limit=0"), Some(&reader)).await.status,
            422
        );
        assert_eq!(
            t.get("/api/v1/orders/99999/comments", Some(&reader))
                .await
                .status,
            404
        );
        assert_eq!(
            t.send(
                Method::DELETE,
                &format!("/api/v1/orders/{id}?version=1"),
                Some(&admin),
                None
            )
            .await
            .status,
            204
        );
        assert_eq!(post(&editor, body).await.status, 422);
        assert_eq!(t.get(&url, Some(&reader)).await.body["total"], 3);
    }
}

#[tokio::test]
async fn order_parts_write_off_and_return() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let master = t
            .token_with("master", &[Permission::OrdersEdit, Permission::StockView])
            .await;
        let reader = t.token_with("reader", &[]).await;
        let item = t
            .send(
                Method::POST,
                "/api/v1/stock",
                Some(&admin),
                Some(json!({ "name": "Дисплей", "quantity": 3, "price": 250_000 })),
            )
            .await;
        assert_eq!(item.status, 201, "{}: {}", t.label, item.body);
        let item_id = item.body["id"].as_i64().unwrap();
        let order = create_order(&t, &admin, new_order("Анна", "", "Samsung", "A52")).await;
        let id = order["id"].as_i64().unwrap();
        let other = create_order(&t, &admin, new_order("Олег", "", "Apple", "iPhone")).await["id"]
            .as_i64()
            .unwrap();
        let url = format!("/api/v1/orders/{id}/parts");
        let post = async |token: &str, body: Value| {
            t.send(Method::POST, &url, Some(token), Some(body)).await
        };

        let r = post(
            &master,
            json!({ "stock_item_id": item_id, "quantity": 2, "request_key": "first" }),
        )
        .await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        let part_id = r.body["parts"][0]["id"].as_i64().unwrap();
        assert_eq!(
            r.body,
            json!({
                "parts": [{
                    "id": part_id, "stock_item_id": item_id, "item_exists": true, "places": [],
                    "service_point_id": null,
                    "name": "Дисплей", "price": 250_000, "quantity": 2, "sum": 500_000,
                    "added_by_name": "master", "added_at": order["received_at"], "legacy": false
                }],
                "total": 500_000
            }),
            "{}",
            t.label
        );
        // Список читает любой вошедший, как сам заказ.
        assert_eq!(t.get(&url, Some(&reader)).await.body, r.body);
        assert_eq!(t.get(&url, None).await.status, 401);

        let short = post(
            &master,
            json!({ "stock_item_id": item_id, "quantity": 2, "request_key": "second" }),
        )
        .await;
        assert_eq!(
            (
                short.status,
                &short.body["fields"][0]["field"],
                &short.body["fields"][0]["code"]
            ),
            (422, &json!("quantity"), &json!("not_enough_stock")),
            "{}: {}",
            t.label,
            short.body
        );
        let typo = post(
            &master,
            json!({ "stock_item_id": item_id, "quantity": 1, "request_key": "third", "price": 1 }),
        )
        .await;
        assert_eq!(typo.status, 400, "{}", t.label);
        let denied = post(
            &reader,
            json!({ "stock_item_id": item_id, "quantity": 1, "request_key": "third" }),
        )
        .await;
        assert_eq!(denied.status, 403, "{}", t.label);

        // Строка другого заказа — 404, остаток не меняется.
        let foreign = t
            .send(
                Method::DELETE,
                &format!("/api/v1/orders/{other}/parts/{part_id}"),
                Some(&master),
                None,
            )
            .await;
        assert_eq!(foreign.status, 404, "{}: {}", t.label, foreign.body);
        let back = t
            .send(
                Method::DELETE,
                &format!("{url}/{part_id}"),
                Some(&master),
                None,
            )
            .await;
        assert_eq!(
            (back.status, &back.body),
            (200, &json!({ "parts": [], "total": 0 })),
            "{}",
            t.label
        );
        assert_eq!(
            t.get(&format!("/api/v1/stock/{item_id}"), Some(&admin))
                .await
                .body["quantity"],
            3
        );
        let again = t
            .send(
                Method::DELETE,
                &format!("{url}/{part_id}"),
                Some(&master),
                None,
            )
            .await;
        assert_eq!(again.status, 404, "{}", t.label);
        // Выбор источника независим от точки заказа. Сотрудник без stock_view
        // может прочитать строку, но не расположение детали.
        let point = t
            .send(
                Method::POST,
                "/api/v1/service-points",
                Some(&admin),
                Some(json!({ "name": "Север" })),
            )
            .await
            .body["id"]
            .as_i64()
            .unwrap();
        let local = t
            .send(
                Method::POST,
                "/api/v1/stock",
                Some(&admin),
                Some(json!({ "name": "Батарея", "quantity": 1, "service_point_id": point })),
            )
            .await
            .body["id"]
            .as_i64()
            .unwrap();
        let request = json!({
            "stock_item_id": local, "quantity": 1, "request_key": "north", "service_point_id": point
        });
        let r = post(&master, request).await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        assert_eq!(r.body["parts"][0]["service_point_id"], point);
        let hidden = t.get(&url, Some(&reader)).await;
        assert_eq!(hidden.status, 200);
        assert_eq!(hidden.body["parts"][0]["name"], "Батарея");
        assert!(hidden.body["parts"][0]["service_point_id"].is_null());
    }
}

#[tokio::test]
async fn positive_balance_requires_a_decision_and_corrections_are_versioned() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let (id, version) = order_ready_to_issue(&t, &token).await;
        let url = format!("/api/v1/orders/{id}/issue?version={version}");
        let post = |body| t.send(Method::POST, &url, Some(&token), Some(body));
        let bad = post(json!({"expected_paid":0,"payment":10000})).await;
        assert_eq!(bad.status, 422, "{} {}", t.label, bad.body);
        assert_eq!(bad.body["fields"][0]["field"], "settlement");
        let ok =
            post(json!({"expected_paid":0,"payment":10000,"settlement":{"kind":"collectible"}}))
                .await;
        assert_eq!(ok.status, 200, "{}", ok.body);
        let url = format!(
            "/api/v1/orders/{id}/settlement?version={}",
            ok.body["version"]
        );
        let body = json!({"kind":"waived","reason":"Гарантия","expected_paid":10000,"expected_decision":ok.body["settlement"]["decision_id"]});
        let changed = t
            .send(Method::POST, &url, Some(&token), Some(body.clone()))
            .await;
        assert_eq!(changed.status, 200, "{}", changed.body);
        assert_eq!(changed.body["settlement"]["waiver"], 90000);
        let mut stale = body;
        stale["kind"] = json!("collectible");
        assert_eq!(
            t.send(Method::POST, &url, Some(&token), Some(stale))
                .await
                .status,
            409
        );
    }
}

#[tokio::test]
async fn extended_columns_obey_rights_for_list_barcode_sort_and_export() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let limited = t.token_with("reader", &[Permission::DataExport]).await;
        let mut input = new_order("Выборка", "", "Прибор", "Тест");
        input["client"]["new"]["address"] = json!("Улица макетов");
        input["client"]["new"]["source"] = json!("Плакат");
        input["internal_comment"] = json!("Внутренний маркер");
        input["device_password"] = json!("privateDeviceSecret");
        let o = create_order(&t, &admin, input).await;
        let q = "/api/v1/orders?zero_expenses=true&without_work=true&without_master=true&sort=extra_costs";
        let all = t.get(q, Some(&admin)).await;
        assert_eq!(all.status, 200, "{}", all.body);
        let d = &all.body["items"][0]["details"];
        assert_eq!(d["client_address"], "Улица макетов");
        assert_eq!(d["client_source"], "Плакат");
        assert_eq!(d["extra_costs"], 0);
        let barcode = format!(
            "/api/v1/orders/by-barcode?code={}",
            o["barcode"].as_str().unwrap()
        );
        for path in [q, barcode.as_str()] {
            let response = t.get(path, Some(&limited)).await;
            assert_eq!(response.status, 200, "{}", response.body);
            let text = response.body.to_string();
            assert!(text.contains("Внутренний маркер"));
            for hidden in ["Улица макетов", "Плакат", "privateDeviceSecret"] {
                assert!(!text.contains(hidden), "{path}: {hidden}");
            }
        }
        for sort in [
            "client_address",
            "client_source",
            "profit",
            "master_pay",
            "storage",
        ] {
            for path in ["orders", "exports/orders"] {
                let url = format!("/api/v1/{path}?sort={sort}");
                assert_eq!(t.get(&url, Some(&limited)).await.status, 403, "{url}");
            }
        }
    }
}
