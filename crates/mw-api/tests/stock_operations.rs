//! Отправка, права, повтор и окончательное решение по возврату через HTTP.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;
use axum::http::Method;
use common::{Listen, apis};
use mw_domain::permission::Permission::{Cash, CashView, ReportsView, StockEdit, StockView};
use serde_json::json;

#[tokio::test]
async fn stock_operations_are_atomic_and_permission_checked() {
    for t in apis(Listen::Network).await {
        let full = t.admin_token().await;
        let auth = Some(full.as_str());
        let stock = t.token_with("stock", &[StockView, StockEdit]).await;
        let reader = t.token_with("read", &[StockView, ReportsView]).await;
        let clerk = t
            .token_with("clerk", &[StockView, StockEdit, CashView, Cash])
            .await;
        let made = t
            .send(
                Method::POST,
                "/api/v1/stock",
                auth,
                Some(json!({"name":"Динамик","price":150000,"quantity":2})),
            )
            .await;
        let id = made.body["id"].as_i64().unwrap();
        let path = format!("/api/v1/stock/{id}/operations");
        let returns = format!("/api/v1/stock/{id}/returns");
        let report = "/api/v1/reports/stock";
        let lot = json!({"point_id":0,"quantity":1,"unit_price":150000});
        let send = json!({"request_key":"send","version":1,"note":"Гарантия","operation":{"kind":"supplier_return","lot":lot}});
        assert_eq!(t.get(report, None).await.status, 401);
        assert_eq!(t.get(&returns, None).await.status, 401);
        assert_eq!(t.get(report, Some(&stock)).await.status, 403);
        assert_eq!(
            t.get(&format!("{report}?point_id=-1"), auth).await.status,
            422
        );
        assert_eq!(
            t.get(&format!("{report}?from=2026-11-12&to=2026-11-11"), auth)
                .await
                .status,
            422
        );
        assert_eq!(t.get(&format!("{report}?foo=1"), auth).await.status, 400);
        assert_eq!(
            t.send(Method::POST, &path, Some(&reader), Some(send.clone()))
                .await
                .status,
            403
        );
        let mut bad = send.clone();
        bad["operation"]["lot"]["total"] = json!(1);
        assert_eq!(
            t.send(Method::POST, &path, auth, Some(bad)).await.status,
            400
        );
        let mut bad = send.clone();
        bad["operation"]["amount"] = json!(1);
        assert_eq!(
            t.send(Method::POST, &path, auth, Some(bad)).await.status,
            400
        );
        let sent = t
            .send(Method::POST, &path, Some(&stock), Some(send.clone()))
            .await;
        assert_eq!(sent.status, 200, "{}", sent.body);
        assert_eq!(sent.body["quantity"], 1);
        assert_eq!(
            t.send(Method::POST, &path, Some(&stock), Some(send))
                .await
                .body,
            sent.body
        );
        let r = t.get(&returns, Some(&stock)).await.body;
        assert_eq!(r[0]["unit_price"], 150000);
        let paid = json!({"request_key":"pay","version":2,"note":"Компенсация","operation":{
            "kind":"refund","return_id":r[0]["id"],"payment":{"method":"transfer","amount":120000}}});
        assert_eq!(
            t.send(Method::POST, &path, Some(&stock), Some(paid.clone()))
                .await
                .status,
            403
        );
        let mut stale = paid.clone();
        stale["version"] = json!(1);
        assert_eq!(
            t.send(Method::POST, &path, Some(&clerk), Some(stale))
                .await
                .status,
            409
        );
        let settled = t.send(Method::POST, &path, Some(&clerk), Some(paid)).await;
        assert_eq!(settled.body["quantity"], 1, "{}", settled.body);
        assert_eq!(settled.body["version"], 3);
        assert_eq!(t.get(&returns, auth).await.body, json!([]));
        let rows = t
            .get(
                &format!("{report}?point_id=0&limit=1&offset=0"),
                Some(&reader),
            )
            .await
            .body;
        assert_eq!(rows["totals"]["losses"], 30000);
        assert_eq!(rows["total"], 2);
        assert_eq!(rows["items"][0]["can_reverse"], false);
        let reversed = json!({"request_key":"rev","version":3,"note":"Ошибка","operation":{
            "kind":"reverse","operation_id":rows["items"][0]["id"]}});
        assert_eq!(
            t.send(Method::POST, &path, Some(&clerk), Some(reversed.clone()))
                .await
                .status,
            403
        );
        assert_eq!(
            t.send(Method::POST, &path, auth, Some(reversed))
                .await
                .status,
            200
        );
        let cash = t.get("/api/v1/cash", auth).await.body;
        assert_eq!(cash["totals"]["closing"], 0);
        assert_eq!(cash["total"], 2);
        assert_eq!(t.get(&returns, auth).await.body, r);
    }
}
