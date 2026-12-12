//! Приём и выдача в карточке, списке, выгрузке и отчёте.
#![allow(clippy::unwrap_used)]
mod common;

use axum::http::Method;
use common::{Listen, apis, create_order, new_order};
use mw_core::{Actor, SettingsPatch};
use mw_domain::permission::Permission;
use serde_json::json;

#[tokio::test]
async fn handoffs_require_reports_view_and_match_orders() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let worker = t
            .token_with("worker", &[Permission::OrdersEdit, Permission::DataExport])
            .await;
        t.core
            .update_settings(
                &Actor::unrestricted("Тест"),
                SettingsPatch {
                    issue_required: Some(vec![]),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let o = create_order(&t, &admin, new_order("Имя", "", "Apple", "Телефон")).await;
        let id = o["id"].as_i64().unwrap();
        let uid = o["received_by"]["user_id"].as_i64().unwrap();
        let issue = t
            .send(
                Method::POST,
                &format!("/api/v1/orders/{id}/issue?version=1"),
                Some(&worker),
                Some(json!({"stamp_issued_at":false})),
            )
            .await;
        assert_eq!(issue.status, 200, "{}", issue.body);
        let who = issue.body["issued_by"]["user_id"].as_i64().unwrap();
        assert_ne!(uid, who);
        let people = t.get("/api/v1/orders/handoff-people", Some(&worker)).await;
        assert_eq!(people.status, 200);
        assert_eq!(people.body.as_array().unwrap().len(), 2);
        let list = t
            .get(
                &format!("/api/v1/orders?receiver={uid}&issuer={who}"),
                Some(&worker),
            )
            .await;
        assert_eq!(list.body["total"], 1);
        assert_eq!(list.body["items"][0]["issued_by"], issue.body["issued_by"]);
        let details = format!("/api/v1/reports/handoffs/details?person={who}&side=issue&limit=5");
        let from_report = format!("/api/v1/orders?handoff_person={who}&handoff_side=issue");
        let export = format!("/api/v1/exports/orders?handoff_person={who}");
        for path in ["/api/v1/reports/handoffs", &details, &from_report, &export] {
            assert_eq!(t.get(path, Some(&worker)).await.status, 403, "{path}");
        }
        let report = t.get("/api/v1/reports/handoffs", Some(&admin)).await;
        assert_eq!(report.body["received"], 1);
        assert_eq!(report.body["issued"], 1);
        let page = t.get(&details, Some(&admin)).await;
        assert_eq!(page.body["items"][0]["order_id"], id);
        assert_eq!(page.body["items"][0]["kind"], "issue");
        assert_eq!(t.get(&from_report, Some(&admin)).await.body["total"], 1);
        assert_eq!(t.get_raw(&export, &admin).await.0, 200);
        for path in [
            "/api/v1/orders?receiver=abc",
            "/api/v1/orders?issuer=0",
            "/api/v1/orders?handoff_side=intake",
            "/api/v1/reports/handoffs/details?person=-1",
            "/api/v1/reports/handoffs/details?person=open&limit=0",
            "/api/v1/reports/handoffs?from=2026-03-20&to=2026-03-19",
        ] {
            assert_eq!(t.get(path, Some(&admin)).await.status, 422, "{path}");
        }
        let url = format!("/api/v1/orders/{id}/status?version=2");
        let undo = |version| json!({"status_id":o["status_id"],"undo_issue_version":version});
        assert_eq!(
            t.send(Method::POST, &url, Some(&worker), Some(undo(1)))
                .await
                .status,
            409
        );
        let result = t
            .send(Method::POST, &url, Some(&worker), Some(undo(2)))
            .await;
        assert_eq!(result.status, 200, "{}", result.body);
        assert!(result.body["issued_by"].is_null());
        assert_eq!(t.get(&details, Some(&admin)).await.body["total"], 0);
        assert_eq!(t.get(&from_report, Some(&admin)).await.body["total"], 0);
        let again = t.get("/api/v1/reports/handoffs", Some(&admin)).await;
        assert_eq!(again.body["issued"], 0);
    }
}
