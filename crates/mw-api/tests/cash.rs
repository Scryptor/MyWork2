//! Права, валидация и денежные суммы кассы по HTTP.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;
use axum::http::Method;
use common::{Listen, apis, create_order, new_order};
use mw_domain::permission::Permission;
use serde_json::json;
const BOOK: &str = "/api/v1/cash";
const FILE: &str = "/api/v1/cash/xlsx";

#[tokio::test]
async fn cash_authorization_validation_and_export() {
    for t in apis(Listen::Network).await {
        let full = t.admin_token().await;
        let old = t
            .token_with(
                "orders",
                &[
                    Permission::Cash,
                    Permission::ReportsView,
                    Permission::DataExport,
                ],
            )
            .await;
        let viewer = t.token_with("reader", &[Permission::CashView]).await;
        let cashier = t
            .token_with("desk", &[Permission::CashView, Permission::Cash])
            .await;
        let owner = t
            .token_with(
                "owner",
                &[
                    Permission::CashView,
                    Permission::CashManage,
                    Permission::DataExport,
                ],
            )
            .await;
        let spend = json!({"request_key":"spend","operation":{"kind":"expense","point_id":0,"day":"2026-11-11","amount":1955000,"method":"card","category":"Закупка запчастей","contact":"Поставщик","note":"10 шт."}});
        assert_eq!(t.get(BOOK, None).await.status, 401);
        assert_eq!(t.get(BOOK, Some(&old)).await.status, 403);
        assert_eq!(t.get(FILE, Some(&old)).await.status, 403);
        assert_eq!(t.get(FILE, Some(&viewer)).await.status, 403);
        for token in [&viewer, &old, &cashier] {
            assert_eq!(
                t.send(Method::POST, BOOK, Some(token), Some(spend.clone()))
                    .await
                    .status,
                403
            );
        }
        let post = async |body| t.send(Method::POST, BOOK, Some(&owner), Some(body)).await;
        let mut bad = spend.clone();
        bad["operation"]["received_by"] = json!("Подмена");
        assert_eq!(post(bad).await.status, 400);
        let mut wrong = spend.clone();
        wrong["operation"]["amount"] = json!(-100);
        assert_eq!(post(wrong).await.status, 422);
        let saved = post(spend.clone()).await;
        assert_eq!(saved.status, 200, "{}", saved.body);
        assert!(saved.body["id"].as_i64().is_some_and(|id| id > 0));
        assert_eq!(post(spend.clone()).await.body, saved.body);
        let mut another = spend.clone();
        another["operation"]["amount"] = json!(100);
        assert_eq!(post(another).await.status, 422);
        assert_eq!(t.get("/api/v1/cash?bad=1", Some(&full)).await.status, 400);
        assert_eq!(t.get("/api/v1/cash?limit=0", Some(&full)).await.status, 422);
        for (i, n) in [5535000, 800000].into_iter().enumerate() {
            let mut input = new_order("Пример", "", "Тест", "Макет");
            input["prepayment"] = json!(n);
            input["payment_method"] = json!("cash");
            input["payment_point_id"] = json!(0);
            let order = create_order(&t, &full, input).await;
            assert_eq!(order["paid"], n, "{i}");
        }
        let report = t
            .get(
                "/api/v1/cash?from=2026-11-11&to=2026-11-11&point_id=0&kind=payment&limit=1",
                Some(&viewer),
            )
            .await;
        assert_eq!(report.status, 200, "{}", report.body);
        assert_eq!(report.body["total"], 2);
        assert_eq!(report.body["items"].as_array().unwrap().len(), 1);
        assert_eq!(report.body["totals"]["closing"], 4380000);
        assert_eq!(report.body["selected"]["income"], 6335000);
        let (status, headers, bytes) = t
            .get_raw("/api/v1/cash/xlsx?method=cash&limit=1", &owner)
            .await;
        assert_eq!(status, 200);
        assert_eq!(headers["cache-control"], "private, no-store");
        assert!(
            headers["content-disposition"]
                .to_str()
                .unwrap()
                .contains("cash.xlsx")
        );
        assert!(bytes.starts_with(b"PK"));
        assert_eq!(
            t.get("/api/v1/server-info", None).await.body["cash_ledger"],
            true
        );
    }
}
