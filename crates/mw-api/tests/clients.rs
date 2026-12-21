//! Клиенты: список, поиск, создание, правка с версией.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::Method;
use common::{Listen, apis};
use mw_domain::permission::Permission;
use serde_json::json;

#[tokio::test]
async fn international_phone_suggestions_are_scoped_by_selected_country() {
    for t in apis(Listen::Network).await {
        let token = t.token_with("intake", &[Permission::OrdersCreate]).await;
        for (number, country) in [
            ("375290000000", "BY"),
            ("72900000000", "RU"),
            ("2900000000", "none"),
            ("3906123456", "IT"),
            ("442073334444", "GB"),
            ("802912", "none"),
        ] {
            let new = json!({"full_name":country,"phones":[{"phone":number,"note":"","country":country}],
                "address":"","note":"","source":"","blacklisted":false});
            let r = t
                .send(Method::POST, "/api/v1/clients", Some(&token), Some(new))
                .await;
            assert_eq!(r.status, 201, "{}", r.body);
            assert_eq!(r.body["phones"][0]["country"], country);
        }
        for (query, expected) in [
            ("290&country=BY", vec!["BY", "none"]),
            ("290&country=RU", vec!["RU", "none"]),
            ("290&country=none", vec!["none"]),
            ("%2B37529", vec!["BY"]),
            ("%2B3906", vec!["IT"]),
            ("%2B7290", vec!["RU"]),
            ("290&country=IT", vec!["none"]),
            ("8029&country=BY", vec!["BY", "none"]),
            ("029&country=BY", vec!["BY"]),
            ("0207&country=GB", vec!["GB"]),
            ("06&country=IT", vec!["IT"]),
            ("6&country=IT", vec![]),
        ] {
            let r = t
                .get(
                    &format!("/api/v1/clients/suggestions?field=phone&q={query}"),
                    Some(&token),
                )
                .await;
            assert_eq!(r.status, 200, "{query} {}", r.body);
            let mut found: Vec<_> = r
                .body
                .as_array()
                .unwrap()
                .iter()
                .map(|row| row["full_name"].as_str().unwrap())
                .collect();
            found.sort();
            assert_eq!(found, expected, "{query}");
        }
    }
}

#[tokio::test]
async fn intake_suggestions_search_names_and_any_phone() {
    for t in apis(Listen::Network).await {
        let token = t.token_with("intake", &[Permission::OrdersCreate]).await;
        let viewer = t.token_with("viewer", &[Permission::ClientsView]).await;
        let denied = t.token_with("other", &[Permission::ReportsView]).await;
        let mut clients = Vec::new();
        for (name, phones) in [
            (
                "Пётр Тестовый",
                vec!["123456", "89001234567", "9001234568", "441987654321"],
            ),
            ("Анна Тестовая", vec!["+7 900 222-33-44"]),
            (
                "Тест кодов",
                vec!["+7 812 123-45-67", "+7 890 033-44-55", "+81 1234 567890"],
            ),
        ] {
            let phones: Vec<_> = phones
                .iter()
                .map(|p| json!({"phone": p, "note": ""}))
                .collect();
            let new = json!({
                "full_name": name,
                "phones": phones,
                "address": "", "note": "Семён", "source": "", "blacklisted": false
            });
            let r = t
                .send(Method::POST, "/api/v1/clients", Some(&token), Some(new))
                .await;
            assert_eq!(r.status, 201, "{}", t.label);
            clients.push(r.body);
        }
        let path = "/api/v1/clients/suggestions";
        for (field, query, expected) in [
            ("phone", "9", vec![&clients[1], &clients[0]]),
            ("phone", "90012", vec![&clients[0]]),
            ("phone", "8%20(900)%2012", vec![&clients[0]]),
            ("phone", "%2B7%20(900)%2012", vec![&clients[0]]),
            ("phone", "44", vec![&clients[0]]),
            ("phone", "198765", vec![]),
            ("phone", "123", vec![&clients[0]]),
            ("phone", "81", vec![&clients[2]]), // «812» без кода и +81; городской 123456 сюда не входит.
            ("phone", "%2B7123", vec![]),
            ("phone", "%2B7812", vec![&clients[2]]),
            ("phone", "%2B81234", vec![]), // Международный код, а не российский телефон 812….
            ("phone", "%2B811234", vec![&clients[2]]),
            ("phone", "890033", vec![]), // 8 900 33; национальный номер 890 033… начинается иначе.
            ("phone", "22233", vec![]),
            ("phone", "8", vec![]),
            ("phone", "%2B7", vec![]),
            ("name", "%D0%BF%D0%B5%D1%82", vec![&clients[0]]), // «пет» в имени «Пётр»
            (
                "name",
                "%D1%82%D0%B5%D1%81+%D0%BF%D0%B5%D1%82",
                vec![&clients[0]],
            ), // «тес пет»
            ("name", "%D1%81%D0%B5%D0%BC", vec![]),            // «сем» встречается лишь в заметке
            ("name", "%25", vec![]),
            ("name", "", vec![]),
        ] {
            let r = t
                .get(&format!("{path}?field={field}&q={query}"), Some(&token))
                .await;
            assert_eq!(
                (r.status, r.body),
                (200, json!(expected)),
                "{} {field} {query}",
                t.label
            );
        }
        let query = format!("{path}?field=phone&q=9");
        assert_eq!(t.get(&query, Some(&viewer)).await.status, 200);
        assert_eq!(t.get(&query, Some(&denied)).await.status, 403);
        assert_eq!(
            t.get(&format!("{path}?field=note&q=x"), Some(&token))
                .await
                .status,
            400
        );
    }
}

#[tokio::test]
async fn client_endpoints() {
    for t in apis(Listen::Network).await {
        let token = t
            .token_with(
                "kassa",
                &[
                    Permission::ClientsView,
                    Permission::ClientsCreate,
                    Permission::ClientsEdit,
                ],
            )
            .await;
        let new = json!({ "full_name": " ПЁТР ИВАНОВ ", "phones": [{"phone": "+7 (921) 123-45-67", "note": ""}, {"phone": "8 911 765-43-21", "note": "жена"}], "address": "", "note": "", "source": "", "blacklisted": false });
        let r = t
            .send(Method::POST, "/api/v1/clients", Some(&token), Some(new))
            .await;
        assert_eq!(
            (r.status, &r.body["phones"][1], &r.body["version"]),
            (
                201,
                &json!({"phone": "89117654321", "note": "жена"}),
                &json!(1)
            ),
            "{}",
            t.label
        );
        let id = r.body["id"].as_i64().unwrap();
        let page = t
            .get(
                "/api/v1/clients?query=%D0%BF%D1%91%D1%82%D1%80",
                Some(&token),
            )
            .await
            .body;
        assert_eq!(
            (&page["total"], &page["items"][0]["id"]),
            (&json!(1), &json!(id)),
            "{}",
            t.label
        );
        assert_eq!(
            t.get("/api/v1/clients/by-phone?phone=89117654321", Some(&token))
                .await
                .body[0]["id"],
            json!(id),
            "{}",
            t.label
        );
        let old_shape = json!({ "full_name": "А", "phone": "1", "address": "", "note": "", "source": "", "blacklisted": false });
        assert_eq!(
            t.send(
                Method::POST,
                "/api/v1/clients",
                Some(&token),
                Some(old_shape)
            )
            .await
            .status,
            400,
            "{}",
            t.label
        );
        assert_eq!(
            t.get(
                "/api/v1/clients/by-phone?phone=8%20921%20123%2045%2067",
                Some(&token)
            )
            .await
            .body[0]["id"],
            json!(id),
            "{}",
            t.label
        );
        assert_eq!(
            t.get(&format!("/api/v1/clients/{id}"), Some(&token))
                .await
                .body["full_name"],
            json!("ПЁТР ИВАНОВ"),
            "{}",
            t.label
        );
        let r = t.get("/api/v1/clients?limit=0", Some(&token)).await;
        assert_eq!(
            (r.status, &r.body["fields"][0]["field"]),
            (422, &json!("limit")),
            "{}",
            t.label
        );
        assert_eq!(
            t.get("/api/v1/clients?page=2", Some(&token)).await.status,
            400,
            "{}",
            t.label
        );
        let other = t.token_with("master", &[Permission::OrdersEdit]).await;
        let r = t.get("/api/v1/clients", Some(&other)).await;
        assert_eq!(
            (r.status, &r.body["permission"]),
            (403, &json!("clients_view")),
            "{}",
            t.label
        );
    }
}

#[tokio::test]
async fn old_client_receives_an_actionable_phone_error() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let new = json!({"full_name":"Тест","phones":[{"phone":"12025550143","country":"US","note":""}],
            "address":"","note":"","source":"","blacklisted":false});
        let r = t
            .send(Method::POST, "/api/v1/clients", Some(&token), Some(new))
            .await;
        assert_eq!(r.status, 201);
        let id = r.body["id"].as_i64().unwrap();
        let r = t
            .send(
                Method::PATCH,
                &format!("/api/v1/clients/{id}?version=1"),
                Some(&token),
                Some(json!({"phones":[{"phone":"12025550144","note":""}]})),
            )
            .await;
        assert_eq!(r.status, 422);
        assert_eq!(r.body["fields"][0]["code"], "country_required");
        assert_eq!(
            r.body["message"],
            "Для изменения номеров с кодом страны обновите программу."
        );
        assert_eq!(r.body["fields"][0]["message"], r.body["message"]);
    }
}

#[tokio::test]
async fn client_versions_over_http() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let new = json!({ "full_name": "Анна", "phones": [], "address": "", "note": "", "source": "", "blacklisted": false });
        let r = t
            .send(Method::POST, "/api/v1/clients", Some(&token), Some(new))
            .await;
        assert_eq!(r.status, 201, "{}", t.label);
        let id = r.body["id"].as_i64().unwrap();
        let patch = async |v: i64, body: serde_json::Value| {
            t.send(
                Method::PATCH,
                &format!("/api/v1/clients/{id}?version={v}"),
                Some(&token),
                Some(body),
            )
            .await
        };
        assert_eq!(
            patch(1, json!({ "address": "Ленина, 1" })).await.body["version"],
            json!(2),
            "{}",
            t.label
        );
        let r = patch(1, json!({ "address": "Мира, 2" })).await;
        assert_eq!(
            (r.status, &r.body["code"], &r.body["current_version"]),
            (409, &json!("conflict"), &json!(2)),
            "{}",
            t.label
        );
        let r = patch(1, json!({ "address": " Ленина, 1 " })).await;
        assert_eq!(
            (r.status, &r.body["version"]),
            (200, &json!(2)),
            "{}",
            t.label
        );
        assert_eq!(
            patch(2, json!({ "blacklisted": null })).await.status,
            400,
            "{}",
            t.label
        );
        let r = t
            .send(
                Method::PATCH,
                &format!("/api/v1/clients/{id}"),
                Some(&token),
                Some(json!({ "note": "x" })),
            )
            .await;
        assert_eq!(
            (r.status, &r.body["code"]),
            (400, &json!("bad_request")),
            "{}",
            t.label
        );
        assert_eq!(
            t.get(&format!("/api/v1/clients/{id}"), Some(&token))
                .await
                .body["address"],
            json!("Ленина, 1"),
            "{}",
            t.label
        );
    }
}

#[tokio::test]
async fn similar_list_filters_and_merge_endpoints() {
    for t in apis(Listen::Network).await {
        let viewer = t
            .token_with(
                "kassa",
                &[Permission::ClientsView, Permission::ClientsCreate],
            )
            .await;
        let merger = t.token_with("boss", &[Permission::ClientsMerge]).await;
        let mut made = Vec::new();
        for (name, phone) in [
            ("Иванов Иван", "89001110001"),
            ("ИВАНОВ ИВАН", "89001110002"),
            ("Ким", "89001110003"),
        ] {
            let r = t
                .send(
                    Method::POST,
                    "/api/v1/clients",
                    Some(&viewer),
                    Some(json!({ "full_name": name, "phones": [{"phone": phone, "note": ""}], "address": "", "note": "", "source": "", "blacklisted": false })),
                )
                .await;
            made.push(r.body);
        }
        let (a, b) = (
            made[0]["id"].as_i64().unwrap(),
            made[1]["id"].as_i64().unwrap(),
        );
        let page = t
            .get(
                "/api/v1/clients?duplicates=true&sort=name&descending=true",
                Some(&viewer),
            )
            .await
            .body;
        assert_eq!(page["total"], json!(2), "{}", t.label);
        assert_eq!(page["items"][0]["orders_count"], json!(0));
        assert_eq!(page["items"][0]["last_order_at"], json!(null));
        let similar = t
            .get(&format!("/api/v1/clients/{a}/similar"), Some(&viewer))
            .await;
        assert_eq!(
            (similar.status, &similar.body[0]["id"]),
            (200, &json!(b)),
            "{}",
            t.label
        );
        let body = json!({
            "target_id": a, "target_version": 1,
            "sources": [{"id": b, "version": 1}],
            "full_name": "Иванов Иван", "address": "", "note": "", "source": "", "blacklisted": false
        });
        let denied = t
            .send(
                Method::POST,
                "/api/v1/clients/merge",
                Some(&viewer),
                Some(body.clone()),
            )
            .await;
        assert_eq!(denied.status, 403, "{}", t.label);
        let stale = json!({ "target_id": a, "target_version": 1, "sources": [{"id": b, "version": 7}],
            "full_name": "Иванов Иван", "address": "", "note": "", "source": "", "blacklisted": false });
        let r = t
            .send(
                Method::POST,
                "/api/v1/clients/merge",
                Some(&merger),
                Some(stale),
            )
            .await;
        assert_eq!(r.status, 409, "{}", t.label);
        let r = t
            .send(
                Method::POST,
                "/api/v1/clients/merge",
                Some(&merger),
                Some(body),
            )
            .await;
        assert_eq!(
            (r.status, r.body["phones"].as_array().unwrap().len()),
            (200, 2),
            "{}",
            t.label
        );
        assert_eq!(
            t.get(&format!("/api/v1/clients/{b}"), Some(&viewer))
                .await
                .status,
            404
        );
    }
}
