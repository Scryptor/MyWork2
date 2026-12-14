//! Платежи по заказу в API: приём, список, удаление, ошибки и права.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::Method;
use common::{Listen, apis, create_order, new_order};
use mw_domain::permission::Permission;
use serde_json::json;

#[tokio::test]
async fn payments_are_added_listed_and_removed() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let o = create_order(&t, &token, new_order("Анна", "", "Samsung", "A52")).await;
        let id = o["id"].as_i64().unwrap();
        let url = format!("/api/v1/orders/{id}/payments");
        let r = t
            .send(
                Method::POST,
                &url,
                Some(&token),
                Some(json!({
                    "day": "2026-11-11", "amount": 150_000,
                    "received_by": "Иванов", "request_key": "k-1",
                    "payment_method": "card", "payment_time": "08:24:00"
                })),
            )
            .await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        assert_eq!(r.body["payments"][0]["day"], json!("2026-11-11"));
        assert_eq!(r.body["paid"], json!(150_000));
        assert_eq!(r.body["payments"][0]["payment_method"], "card");
        assert_eq!(r.body["payments"][0]["payment_time"], "08:24:00");
        let report = t
            .get(
                "/api/v1/reports/receipts?from=2026-11-11&to=2026-11-11",
                Some(&token),
            )
            .await;
        assert_eq!(report.status, 200);
        assert_eq!(report.body["totals"]["card"], 150_000);
        assert_eq!(t.get(&url, Some(&token)).await.body, r.body);
        let pid = r.body["payments"][0]["id"].as_i64().unwrap();
        let del = format!("{url}/{pid}");
        let r = t.send(Method::DELETE, &del, Some(&token), None).await;
        assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
        assert_eq!(r.body["paid"], json!(0));
        let r = t.send(Method::DELETE, &del, Some(&token), None).await;
        assert_eq!(r.status, 404);
    }
}

#[tokio::test]
async fn wrong_payments_answer_422_or_400() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let o = create_order(&t, &token, new_order("Анна", "", "Samsung", "A52")).await;
        let url = format!("/api/v1/orders/{}/payments", o["id"]);
        let post = async |body: serde_json::Value| {
            t.send(Method::POST, &url, Some(&token), Some(body)).await
        };
        let r = post(json!({
            "day": "2026-11-12", "amount": 100, "received_by": "", "request_key": "a"
        }))
        .await;
        assert_eq!(r.status, 422, "{}: {}", t.label, r.body);
        assert_eq!(r.body["fields"][0]["field"], json!("day"));
        assert_eq!(r.body["fields"][0]["code"], json!("payment_day"));
        assert!(!r.body["fields"][0]["message"].as_str().unwrap().is_empty());
        let r = post(json!({
            "day": "2026-11-11", "amount": 0, "received_by": "", "request_key": "b"
        }))
        .await;
        assert_eq!(r.status, 422);
        assert_eq!(r.body["fields"][0]["field"], json!("amount"));
        assert_eq!(r.body["fields"][0]["code"], json!("out_of_range"));
        let r = post(json!({
            "day": "2026-11-11", "amount": 100, "received_by": "", "request_key": "c",
            "extra": 1
        }))
        .await;
        assert_eq!(r.status, 400);
        let r = post(json!({ "day": "2026-11-11", "amount": 100, "received_by": "" })).await;
        assert_eq!(r.status, 400);
    }
}

#[tokio::test]
async fn payment_rights() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let weak = t.token_with("kassa", &[Permission::OrdersCreate]).await;
        let o = create_order(&t, &admin, new_order("Анна", "", "Samsung", "A52")).await;
        let url = format!("/api/v1/orders/{}/payments", o["id"]);
        let r = t
            .send(
                Method::POST,
                &url,
                Some(&weak),
                Some(json!({
                    "day": "2026-11-11", "amount": 100, "received_by": "", "request_key": "a"
                })),
            )
            .await;
        assert_eq!(r.status, 403, "{}", t.label);
        let r = t
            .send(Method::DELETE, &format!("{url}/1"), Some(&weak), None)
            .await;
        assert_eq!(r.status, 403);
        assert_eq!(t.get(&url, Some(&weak)).await.status, 200);
    }
}

#[tokio::test]
async fn only_the_original_cashier_can_reconcile_a_lost_reply() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let other = t.token_with("other", &[Permission::Cash]).await;
        let weak = t.token_with("weak", &[Permission::OrdersCreate]).await;
        let o = create_order(&t, &token, new_order("Анна", "", "Samsung", "A52")).await;
        let path = format!("/api/v1/orders/{}/payments", o["id"]);
        let status = format!("{path}/status");
        let lookup = async |who: &str| {
            t.send(
                Method::POST,
                &status,
                Some(who),
                Some(json!({"request_key":"attempt-1"})),
            )
            .await
        };
        let request =
            json!({"day":"2026-11-11","amount":4500,"received_by":"","request_key":"attempt-1"});
        let first = lookup(&token).await;
        assert_eq!(first.status, 200, "{}: {}", t.label, first.body);
        assert_eq!(first.body, "unknown");
        assert_eq!(
            t.send(
                Method::POST,
                &status,
                None,
                Some(json!({"request_key":"x"}))
            )
            .await
            .status,
            401
        );
        assert_eq!(lookup(&weak).await.status, 403);
        assert_eq!(
            t.send(
                Method::POST,
                &status,
                Some(&token),
                Some(json!({"request_key":"x","extra":1}))
            )
            .await
            .status,
            400
        );
        assert_eq!(
            t.send(
                Method::POST,
                &status,
                Some(&token),
                Some(json!({"request_key":""}))
            )
            .await
            .status,
            422
        );
        let done = t
            .send(Method::POST, &path, Some(&token), Some(request.clone()))
            .await;
        assert_eq!(done.status, 200);
        assert_eq!(lookup(&token).await.body, "recorded");
        assert_eq!(lookup(&other).await.body, "unknown");
        let pid = done.body["payments"][0]["id"].as_i64().unwrap();
        assert_eq!(
            t.send(Method::DELETE, &format!("{path}/{pid}"), Some(&other), None)
                .await
                .status,
            200
        );
        assert_eq!(lookup(&token).await.body, "removed");
        assert_eq!(lookup(&other).await.body, "unknown");
        let retry = t
            .send(Method::POST, &path, Some(&token), Some(request))
            .await;
        assert_eq!(retry.status, 422);
        assert_eq!(t.get(&path, Some(&token)).await.body["paid"], 0);
    }
}

#[tokio::test]
async fn stale_card_cannot_take_a_payment_for_a_changed_order() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let o = create_order(&t, &token, new_order("Анна", "", "Телефон", "К1")).await;
        let url = format!("/api/v1/orders/{}/payments", o["id"]);
        let body = |v| json!({"expected_version":v,"day":"2026-11-11","amount":100,"received_by":"","request_key":"version-1"});
        let stale = t
            .send(Method::POST, &url, Some(&token), Some(body(0)))
            .await;
        assert_eq!(stale.status, 409, "{}", stale.body);
        let ok = t
            .send(Method::POST, &url, Some(&token), Some(body(1)))
            .await;
        assert_eq!(ok.status, 200, "{}", ok.body);
        assert_eq!(ok.body["payments"].as_array().unwrap().len(), 1);
    }
}
