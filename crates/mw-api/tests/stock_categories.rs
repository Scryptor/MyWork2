//! Связь HTTP-маршрутов категорий с позициями, картой и распределением.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;

use axum::http::Method;
use common::{Listen, apis};
use mw_domain::permission::Permission;
use serde_json::json;

#[tokio::test]
async fn category_tree_and_distribution_are_shared_by_stock_routes() {
    for t in apis(Listen::Network).await {
        let token = t
            .token_with(
                "categories",
                &[
                    Permission::StockView,
                    Permission::StockEdit,
                    Permission::StockCreate,
                ],
            )
            .await;
        let auth = Some(token.as_str());
        let url = "/api/v1/stock/categories";
        let preview = "/api/v1/stock/categories/distribution";
        let r = t
            .send(
                Method::POST,
                url,
                auth,
                Some(json!({"name":"Матрицы","parent_id":null})),
            )
            .await;
        assert_eq!(r.status, 201, "{}", r.body);
        let id = r.body["id"].as_i64().unwrap();
        let r = t
            .send(
                Method::POST,
                "/api/v1/stock",
                auth,
                Some(json!({"device_type":"Ноутбук","part_type":"Матрица","quantity":2})),
            )
            .await;
        let item = r.body["id"].as_i64().unwrap();
        let p = t.get(preview, auth).await;
        assert_eq!(p.status, 200, "{}", p.body);
        let r=t.send(Method::POST,preview,auth,Some(json!({"token":p.body["token"],"targets":[{"group_id":p.body["groups"][0]["id"],"category_id":id}]}))).await;
        assert_eq!(r.status, 204, "{}", r.body);
        let category = format!("{url}/{id}?version=1");
        let r = t
            .send(
                Method::PATCH,
                &category,
                auth,
                Some(json!({"name":"Экраны"})),
            )
            .await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(t.get(url, auth).await.body["categories"][0]["positions"], 1);
        let filtered = format!("/api/v1/stock?category_id={id}&unplaced_only=true");
        let p = t.get(&filtered, auth).await;
        assert_eq!(p.body["items"][0]["category_id"], id);
        assert_eq!(
            t.get(&format!("/api/v1/stock/racks?category_id={id}"), auth)
                .await
                .status,
            200
        );
        let patch = format!("/api/v1/stock/{item}?version=2");
        let r = t
            .send(
                Method::PATCH,
                &patch,
                auth,
                Some(json!({"category_id":null})),
            )
            .await;
        assert_eq!(r.status, 200, "{}", r.body);
        assert_eq!(t.get(&filtered, auth).await.body["total"], 0);
        assert_eq!(
            t.get("/api/v1/stock?uncategorized=true", auth).await.body["total"],
            1
        );
        let r = t
            .send(Method::DELETE, &format!("{url}/{id}?version=2"), auth, None)
            .await;
        assert_eq!(r.status, 204, "{}", r.body);
    }
}
