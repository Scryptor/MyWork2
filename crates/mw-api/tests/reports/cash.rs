//! Права, валидация и денежные суммы кассы по HTTP.
#![allow(clippy::unwrap_used, clippy::expect_used)]
use crate::common::{Listen, apis, create_order, new_order};
use axum::http::Method;
use mw_domain::permission::Permission;
use serde_json::json;
const BOOK: &str = "/api/v1/cash";
const FILE: &str = "/api/v1/cash/xlsx";

#[tokio::test]
async fn legacy_cash_review_requires_view_and_management() {
    const REVIEW: &str = "/api/v1/cash/legacy-review";
    for t in apis(Listen::Network).await {
        let viewer = t.token_with("reader", &[Permission::CashView]).await;
        let manager = t.token_with("manager", &[Permission::CashManage]).await;
        let owner = t
            .token_with("owner", &[Permission::CashView, Permission::CashManage])
            .await;
        let decision = json!({"point_id":0,"revision":"abc","exclude":false});
        for (token, status) in [
            (None, 401),
            (Some(viewer.as_str()), 403),
            (Some(manager.as_str()), 403),
        ] {
            let read = t.get(REVIEW, token).await;
            let write = t
                .send(Method::POST, REVIEW, token, Some(decision.clone()))
                .await;
            assert_eq!((read.status, write.status), (status, status), "{}", t.label);
        }
        let review = t
            .get("/api/v1/cash/legacy-review?limit=1", Some(&owner))
            .await;
        assert_eq!(review.status, 200, "{}", review.body);
        assert_eq!(
            review.body,
            json!({"import_id":null,"imported_at":null,"day":null,"points":[],"items":[],"total":0})
        );
        assert_eq!(
            t.get("/api/v1/cash/legacy-review?unknown=1", Some(&owner))
                .await
                .status,
            400
        );
        assert_eq!(t.get(BOOK, Some(&owner)).await.body["total"], 0);
    }
}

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
        let preview = "/api/v1/cash/warranty-refund/1";
        let opening = "/api/v1/cash/opening?day=2026-11-12&point_id=0&limit=1&offset=2";
        assert_eq!(t.get(opening, None).await.status, 401);
        assert_eq!(t.get(opening, Some(&old)).await.status, 403);
        for (query, status) in [
            ("", 400),
            ("day=2026-11-12&search=1", 400),
            ("day=2026-11-12&point_id=-1", 422),
            ("day=2026-11-12&limit=501", 422),
            ("day=2026-11-12&offset=9223372036854775808", 422),
        ] {
            let url = format!("/api/v1/cash/opening?{query}");
            assert_eq!(t.get(&url, Some(&viewer)).await.status, status, "{url}");
        }
        assert_eq!(t.get(preview, None).await.status, 401);
        assert_eq!(t.get(preview, Some(&viewer)).await.status, 403);
        assert_eq!(t.get(preview, Some(&full)).await.status, 404);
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
            input["request_key"] = json!(format!("cash-intake-{i}"));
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
        let detail = t.get(opening, Some(&viewer)).await;
        assert_eq!(detail.status, 200);
        assert_eq!(detail.body["amount"], 4380000);
        assert_eq!(detail.body["total"], 3);
        assert_eq!(detail.body["items"].as_array().unwrap().len(), 1);
        assert_eq!(detail.body["items"][0]["id"], saved.body["id"]);
        assert_eq!(detail.body["items"][0]["can_reverse"], false);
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

#[tokio::test]
async fn cash_articles_require_settings_management() {
    for t in apis(Listen::Network).await {
        let clerk = t.token_with("intake", &[Permission::OrdersCreate]).await;
        let settings = t
            .token_with("settings", &[Permission::SettingsManage])
            .await;
        for kind in ["cash_income", "cash_expense"] {
            let path = format!("/api/v1/dictionaries/{kind}");
            let value = json!({"value":"Согласованная статья"});
            let added = t
                .send(Method::POST, &path, Some(&clerk), Some(value.clone()))
                .await;
            assert_eq!(added.status, 403, "{kind} {}", added.body);
            let added = t
                .send(Method::POST, &path, Some(&settings), Some(value))
                .await;
            assert_eq!(added.status, 201, "{kind} {}", added.body);
        }
    }
}

#[tokio::test]
async fn cash_articles_accept_only_names_usable_in_operations() {
    for t in apis(Listen::Network).await {
        let settings = t
            .token_with("settings", &[Permission::SettingsManage])
            .await;
        for kind in ["cash_income", "cash_expense"] {
            let path = format!("/api/v1/dictionaries/{kind}");
            let add = async |len| {
                t.send(
                    Method::POST,
                    &path,
                    Some(&settings),
                    Some(json!({"value":"я".repeat(len)})),
                )
                .await
            };
            assert_eq!(add(501).await.status, 422);
            assert_eq!(add(500).await.status, 201);
        }
    }
}

#[tokio::test]
async fn empty_filters_select_only_entries_without_category_or_employee() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let spend = json!({"request_key":"paper","operation":{"kind":"expense","point_id":0,"day":"2026-11-11","amount":5000,"method":"card","category":"Расходники","contact":"","note":""}});
        assert_eq!(
            t.send(Method::POST, BOOK, Some(&token), Some(spend))
                .await
                .status,
            200
        );
        let mut input = new_order("Клиент", "", "Тест", "Макет");
        input["prepayment"] = json!(8500);
        input["request_key"] = json!("anonymous-intake");
        input["payment_method"] = json!("cash");
        create_order(&t, &token, input).await;
        let all = t.get(BOOK, Some(&token)).await.body;
        assert_eq!(all["total"], 2);
        let no_article = t.get("/api/v1/cash?category=", Some(&token)).await.body;
        assert_eq!(no_article["total"], 1);
        assert_eq!(no_article["selected"]["expense"], 0);
        assert_eq!(no_article["selected"]["closing"], 8500);
        let anonymous = t.get("/api/v1/cash?employee=", Some(&token)).await.body;
        assert_eq!(anonymous["total"], 0);
    }
}
