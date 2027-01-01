//! Единые ошибки, защита запроса, `server-info` и `openapi.json`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common::{Listen, apis, get_with_host, role_id_by_name};
use axum::body::Body;
use axum::http::{Method, Request};
use mw_core::{Actor, NewUser};
use serde_json::json;

#[tokio::test]
async fn unknown_paths_and_methods_answer_with_json_errors() {
    for t in apis(Listen::Network).await {
        let r = t.get("/api/v1/nope", None).await;
        assert_eq!(
            (r.status, &r.body["code"]),
            (404, &json!("not_found")),
            "{}",
            t.label
        );
        // Ошибки своего кода есть в каждом ответе, пустые у всех, кроме ошибки кода.
        assert_eq!(r.body["diagnostics"], json!([]), "{}", t.label);
        let r = t
            .send(Method::DELETE, "/api/v1/server-info", None, None)
            .await;
        assert_eq!(
            (r.status, &r.body["code"], &r.body["fields"]),
            (405, &json!("bad_request"), &json!([])),
            "{}",
            t.label
        );
    }
}

#[tokio::test]
async fn server_info_tells_whether_login_is_needed() {
    for t in apis(Listen::Loopback).await {
        let r = t.get("/api/v1/server-info", None).await;
        assert_eq!(
            r.body,
            json!({ "app": "mw", "version": mw_domain::product_version(), "api_version": 1,
                    "auth_required": false, "has_users": false, "setup_required": true, "vps_id": null,
                    "server_time": "2026-11-11T09:00:00", "cash_ledger": true, "warranty_refund": true, "stock_operations": true, "stock_catalog": true, "stock_entry_purchase": true,
                    "cash_opening":true, "legacy_cash_review":true, "status_visibility":true, "serial_kind":true, "thermal_labels":true, "firm_link_icons":true }),
            "{}",
            t.label
        );
        let mut old = r.body;
        for key in [
            "cash_opening",
            "legacy_cash_review",
            "status_visibility",
            "serial_kind",
            "thermal_labels",
            "firm_link_icons",
        ] {
            old.as_object_mut().unwrap().remove(key);
        }
        let info: mw_api::ServerInfo = serde_json::from_value(old).unwrap();
        assert!(
            !info.cash_opening
                && !info.legacy_cash_review
                && !info.status_visibility
                && !info.serial_kind
                && !info.thermal_labels
                && !info.firm_link_icons
        );
        let role = role_id_by_name(&t.core, "Администратор").await;
        t.core
            .create_user(
                &Actor::unrestricted("Тест"),
                NewUser {
                    login: "boss".into(),
                    display_name: String::new(),
                    role_id: role,
                    password: "1234".into(),
                    can_sign_in: true,
                    is_master: false,
                },
            )
            .await
            .unwrap();
        let r = t.get("/api/v1/server-info", None).await;
        assert_eq!(
            (&r.body["auth_required"], &r.body["has_users"]),
            (&json!(true), &json!(true)),
            "{}",
            t.label
        );
    }
    for t in apis(Listen::Network).await {
        assert_eq!(
            t.get("/api/v1/server-info", None).await.body["auth_required"],
            json!(true),
            "{}",
            t.label
        );
    }
}

#[tokio::test]
async fn changing_methods_need_json_content_type() {
    for t in apis(Listen::Network).await {
        let no_json = Request::post("/api/v1/server-info")
            .header("host", "127.0.0.1")
            .body(Body::empty())
            .unwrap();
        let r = t.request(no_json).await;
        assert_eq!(
            (r.status, &r.body["code"]),
            (415, &json!("bad_request")),
            "{}",
            t.label
        );
        assert_eq!(r.headers["cache-control"], "no-store", "{}", t.label);
        assert_eq!(r.headers["x-content-type-options"], "nosniff");
        // с JSON доходит до роутера
        assert_eq!(
            t.send(Method::POST, "/api/v1/server-info", None, None)
                .await
                .status,
            405,
            "{}",
            t.label
        );
    }
}

#[tokio::test]
async fn loopback_server_accepts_only_local_host_names() {
    for t in apis(Listen::Loopback).await {
        for host in ["127.0.0.1:8080", "localhost", "LOCALHOST:1", "[::1]:8080"] {
            assert_eq!(
                t.request(get_with_host("/api/v1/server-info", host))
                    .await
                    .status,
                200,
                "{} {host}",
                t.label
            );
        }
        for host in [
            "evil.example",
            "127.0.0.1.evil.example:8080",
            "192.168.1.5:8080",
        ] {
            let r = t.request(get_with_host("/api/v1/server-info", host)).await;
            assert_eq!(
                (r.status, &r.body["code"]),
                (403, &json!("forbidden")),
                "{} {host}",
                t.label
            );
            assert_eq!(r.headers["cache-control"], "no-store", "{host}");
            assert_eq!(r.headers["x-content-type-options"], "nosniff", "{host}");
        }
    }
    for t in apis(Listen::Network).await {
        assert_eq!(
            t.request(get_with_host("/api/v1/server-info", "192.168.1.5:8080"))
                .await
                .status,
            200,
            "{}",
            t.label
        );
    }
}

#[tokio::test]
async fn responses_are_not_cached_and_document_is_served() {
    for t in apis(Listen::Network).await {
        let r = t.get("/api/v1/openapi.json", None).await;
        assert_eq!(r.headers["cache-control"], "no-store", "{}", t.label);
        assert_eq!(r.headers["x-content-type-options"], "nosniff");
        assert_eq!(r.body["openapi"], json!("3.1.0"));
        assert!(r.body["paths"]["/api/v1/server-info"]["get"].is_object());
        assert_eq!(
            r.body["components"]["schemas"]["ErrorBody"]["type"],
            json!("object")
        );
    }
}

#[tokio::test]
async fn nul_is_rejected_in_any_text() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let send =
            async |method, path: &str, body| t.send(method, path, Some(&token), Some(body)).await;
        let new = crate::common::new_order("Клиент", "", "А", "Б");
        let o = crate::common::create_order(&t, &token, new.clone()).await;
        let item = send(Method::POST, "/api/v1/stock", json!({"name":"Экран"})).await;
        assert_eq!(item.status, 201);
        let stock = format!("/api/v1/stock/{}?version=1", item.body["id"]);
        let client = format!("/api/v1/clients/{}?version=1", o["client_id"]);
        let comments = format!("/api/v1/orders/{}/comments", o["id"]);
        let mut bad = new;
        bad["malfunction"] = json!("Нет\0сигнала");
        let check = |r: crate::common::TestResponse, field: &str| {
            assert_eq!(r.status, 422, "{} {field}: {}", t.label, r.body);
            assert_eq!(r.body["fields"][0]["field"], field);
            assert_eq!(r.body["fields"][0]["code"], "invalid");
            assert_eq!(
                r.body["fields"][0]["message"],
                "Удалите нулевой символ из текста"
            );
        };
        check(
            send(Method::POST, "/api/v1/orders", bad).await,
            "malfunction",
        );
        check(
            send(Method::PATCH, &client, json!({"full_name":"Иван\0ов"})).await,
            "full_name",
        );
        check(
            send(
                Method::POST,
                &comments,
                json!({"body":"А\0Б","request_key":"comment-nul"}),
            )
            .await,
            "body",
        );
        check(
            send(Method::PATCH, &stock, json!({"note":"А\0Б"})).await,
            "note",
        );
        check(
            send(
                Method::PATCH,
                &stock,
                json!({"compatibility":[{"brand":"А","model":"X\09"}]}),
            )
            .await,
            "model",
        );
        check(
            t.get("/api/v1/stock?query=a%00", Some(&token)).await,
            "query",
        );
        check(
            t.get("/api/v1/stock?%71uery=a%00", Some(&token)).await,
            "query",
        );
        let valid = send(Method::PATCH, &stock, json!({"note": r"текст \u0000"})).await;
        assert_eq!(valid.status, 200);
        assert_eq!(valid.body["note"], r"текст \u0000");
        assert_eq!(
            t.get("/api/v1/stock?query=%2500", Some(&token))
                .await
                .status,
            200
        );
    }
}
