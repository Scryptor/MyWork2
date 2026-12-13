//! Свободные остатки доступны всем операциям склада по одному контракту.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;
use axum::http::Method;
use common::{Listen, apis};
use serde_json::json;

#[tokio::test]
async fn assign_transfer_and_count_by_point() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let auth = Some(token.as_str());
        let p = t
            .send(
                Method::POST,
                "/api/v1/service-points",
                auth,
                Some(json!({"name":"Центр"})),
            )
            .await
            .body["id"]
            .as_i64()
            .unwrap();
        let i = t
            .send(
                Method::POST,
                "/api/v1/stock",
                auth,
                Some(json!({"name":"Экран","quantity":4})),
            )
            .await
            .body["id"]
            .as_i64()
            .unwrap();
        let item = format!("/api/v1/stock/{i}");
        let r = t
            .send(
                Method::POST,
                "/api/v1/stock/assign-point",
                auth,
                Some(json!({"service_point_id":p,"items":[{"id":i,"version":1}]})),
            )
            .await;
        assert_eq!(r.status, 204, "{}", r.body);
        let r = t
            .send(
                Method::POST,
                &format!("{item}/transfer"),
                auth,
                Some(json!({"from":p,"to":0,"quantity":1,"version":2})),
            )
            .await;
        assert_eq!(r.status, 200, "{}", r.body);
        let r = t
            .send(
                Method::PUT,
                &format!("{item}/balance"),
                auth,
                Some(json!({"service_point_id":p,"quantity":2,"version":3,"restock_threshold":3})),
            )
            .await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(r.body["quantity"], 3);
        let result = t
            .get(
                &format!("/api/v1/stock?service_point_id={p}&restock=true"),
                auth,
            )
            .await;
        assert_eq!(result.body["items"][0]["id"], i);
        assert_eq!(
            result.body["items"][0]["balances"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            t.get("/api/v1/stock?service_point_id=0&unplaced_only=true", auth)
                .await
                .body["total"],
            1
        );
    }
}
