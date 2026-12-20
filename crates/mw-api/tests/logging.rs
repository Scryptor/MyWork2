//! Логи не содержат паролей, токенов и строк поиска.
//!
//! Один `#[tokio::test]` на текущем потоке: все задачи идут в потоке с подписчиком.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::Method;
use common::{Listen, TEST_PASSWORD, apis, capture_logs};
use serde_json::json;

#[tokio::test]
async fn logs_never_contain_passwords_tokens_or_search_text() {
    server_diagnostics_require_current_permissions_and_selected_requests().await;
    refusals_before_sign_in_are_kept_apart().await;
    invalid_request_id_is_replaced_and_local_owner_can_export().await;
    let logs = capture_logs();
    let mut secrets = vec![
        TEST_PASSWORD.to_owned(),
        "Неверный-Секрет-654".to_owned(),
        "Конфиденциально".to_owned(),
        "%D0%9A%D0%BE%D0%BD".to_owned(),
        "9211234567".to_owned(),
    ];
    for t in apis(Listen::Network).await {
        t.create_admin_user("Ирина").await;
        t.send(
            Method::POST,
            "/api/v1/auth/login",
            None,
            Some(
                json!({ "login": "ирина", "password": "Неверный-Секрет-654", "device_label": "" }),
            ),
        )
        .await;
        let token = t.login("Ирина").await;
        let word = "%D0%9A%D0%BE%D0%BD%D1%84%D0%B8%D0%B4%D0%B5%D0%BD%D1%86%D0%B8%D0%B0%D0%BB%D1%8C%D0%BD%D0%BE";
        for path in [
            format!("/api/v1/clients?query={word}"),
            "/api/v1/clients/by-phone?phone=9211234567".to_owned(),
            format!("/api/v1/orders?query={word}"),
        ] {
            let r = t.get(&path, Some(&token)).await;
            assert_eq!(r.status, 200, "{}: {path}: {}", t.label, r.body);
        }
        t.get("/api/v1/auth/me", Some(&token)).await;
        secrets.push(token);
    }
    let text = logs.text();
    for s in &secrets {
        assert!(!text.contains(s.as_str()), "в логе найдено «{s}»");
    }
    assert!(
        text.contains("/api/v1/auth/me"),
        "запросы всё же журналируются"
    );
}

const SUPPORT: &str = "/api/v1/support/diagnostics";
const REQUEST_ID: &str = "x-mw-request-id";
const ID: &str = "0123456789abcdef0123456789abcdef";

async fn report(t: &common::TestApi, token: Option<&str>, ids: Vec<&str>) -> common::TestResponse {
    t.send(
        Method::POST,
        SUPPORT,
        token,
        Some(json!({"request_ids": ids})),
    )
    .await
}

async fn server_diagnostics_require_current_permissions_and_selected_requests() {
    use mw_domain::permission::Permission::{SettingsManage, UsersManage};
    use sea_orm::ConnectionTrait;
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let scope = t.get("/api/v1/server-info", None).await.headers["x-mw-support-scope"].clone();
        assert_eq!(scope.as_bytes().len(), 32);
        assert_eq!(
            t.get("/api/v1/vps/access", Some(&admin)).await.headers["x-mw-support-scope"],
            scope
        );
        assert_eq!(
            t.get("/api/v1/unknown", None).await.headers["x-mw-support-scope"],
            scope
        );
        let manager = t
            .token_with("Старший", &[SettingsManage, UsersManage])
            .await;
        let mut req = common::get_with_host("/api/v1/clients", "localhost");
        req.headers_mut().insert(REQUEST_ID, ID.parse().unwrap());
        req.headers_mut()
            .insert("authorization", format!("Bearer {admin}").parse().unwrap());
        t.core
            .db()
            .execute_unprepared("ALTER TABLE clients RENAME TO lost_clients")
            .await
            .unwrap();
        let r = t.request(req).await;
        let info = t.get("/api/v1/server-info", None).await;
        t.core
            .db()
            .execute_unprepared("ALTER TABLE lost_clients RENAME TO clients")
            .await
            .unwrap();
        assert_eq!(info.status, 500);
        let info_id = info.headers[REQUEST_ID].to_str().unwrap();
        let info_details = report(&t, Some(&admin), vec![info_id]).await;
        assert!(
            info_details.body["entries"][0]["message"]
                .as_str()
                .unwrap()
                .contains("ошибка базы данных")
        );
        assert_eq!(r.status, 500);
        assert_eq!(r.headers["x-mw-support-scope"], scope);
        assert!(!r.body.to_string().contains("clients"));
        assert_eq!(r.headers.get(REQUEST_ID).unwrap(), ID);
        assert_eq!(report(&t, None, vec![ID]).await.status, 401);
        let limited = t.token_with("Сотрудник", &[UsersManage]).await;
        assert_eq!(report(&t, Some(&limited), vec![ID]).await.status, 403);
        let r = report(&t, Some(&manager), vec![ID]).await;
        assert_eq!(r.status, 200, "{}", r.body);
        let entry = &r.body["entries"][0];
        assert_eq!(entry["request_id"], ID);
        assert_eq!(entry["at_ms"], t.core.now_utc().timestamp_millis());
        let message = entry["message"].as_str().unwrap();
        assert!(message.contains("GET /api/v1/clients"), "{message}");
        assert!(
            message.contains("Сотрудник admin") && message.contains("№"),
            "{message}"
        );
        assert!(
            message.contains("TCP") && message.contains(":50000"),
            "{message}"
        );
        assert!(
            message.contains(mw_domain::product_version())
                && message.contains(std::env::consts::ARCH),
            "{message}"
        );
        assert!(message.contains("ошибка базы данных"), "{message}");
        assert!(
            message.contains(if t.label == "sqlite" {
                "код 1"
            } else {
                "код 42P01"
            }),
            "{message}"
        );
        assert!(!entry.to_string().contains(&admin));
        let other = r.headers[REQUEST_ID].to_str().unwrap();
        assert_eq!(
            report(&t, Some(&admin), vec![other]).await.body,
            json!({"entries":[]})
        );
        assert_eq!(report(&t, Some(&admin), vec![ID; 101]).await.status, 400);
        let role = common::role_by_name(&t.core, "Роль Старший").await;
        let changed = t
            .send(
                Method::PATCH,
                &format!("/api/v1/roles/{}?version={}", role.id, role.version),
                Some(&admin),
                Some(json!({"permissions":["settings_manage"]})),
            )
            .await;
        assert_eq!(changed.status, 200, "{}", changed.body);
        assert!(matches!(
            report(&t, Some(&manager), vec![ID]).await.status,
            401 | 403
        ));
    }
}

async fn refusals_before_sign_in_are_kept_apart() {
    use sea_orm::ConnectionTrait;
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        t.core
            .db()
            .execute_unprepared("ALTER TABLE clients RENAME TO lost_clients")
            .await
            .unwrap();
        let failure = t.get("/api/v1/server-info", None).await;
        t.core
            .db()
            .execute_unprepared("ALTER TABLE lost_clients RENAME TO clients")
            .await
            .unwrap();
        assert_eq!(failure.status, 500);
        let failure_id = failure.headers[REQUEST_ID].to_str().unwrap();
        let first = t.get("/api/v1/orders", None).await;
        let first_id = first.headers[REQUEST_ID].to_str().unwrap();
        assert_eq!(first.status, 401);
        for _ in 1..400 {
            assert_eq!(t.get("/api/v1/orders", None).await.status, 401);
        }
        let dir = t.core.data_dir_path().unwrap().join("support-server");
        let events = std::fs::read_to_string(dir.join("events-00.jsonl")).unwrap();
        assert!(events.contains(failure_id));
        assert!(!events.contains("HTTP 401"));
        let refusals = std::fs::read_to_string(dir.join("refusals/events-00.jsonl")).unwrap();
        assert_eq!(
            refusals.lines().filter(|s| !s.trim().is_empty()).count(),
            300
        );
        t.clock.advance(chrono::Duration::minutes(1));
        let next = t.get("/api/v1/orders", None).await;
        let next_id = next.headers[REQUEST_ID].to_str().unwrap();
        let r = report(&t, Some(&admin), vec![failure_id, first_id, next_id]).await;
        let entries = r.body["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 3);
        for (row, expected) in
            entries
                .iter()
                .zip(["HTTP 500", "HTTP 401", "пропущено отказов без входа: 100"])
        {
            assert!(row["message"].as_str().unwrap().contains(expected), "{row}");
        }
    }
}

async fn invalid_request_id_is_replaced_and_local_owner_can_export() {
    for t in apis(Listen::Loopback).await {
        let mut req = common::get_with_host("/api/v1/orders/9999", "localhost");
        req.headers_mut()
            .insert(REQUEST_ID, "invalid".parse().unwrap());
        let (r, other) = tokio::join!(t.request(req), t.get("/api/v1/clients/9999", None));
        let id = r.headers.get(REQUEST_ID).unwrap().to_str().unwrap();
        assert_eq!(id.len(), 32);
        assert!(
            id.bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        let r = report(&t, None, vec![id]).await;
        assert_eq!(r.status, 200);
        assert_eq!(r.body["entries"][0]["request_id"], id);
        assert!(
            r.body["entries"][0]["message"]
                .as_str()
                .unwrap()
                .contains("Без входа")
        );
        let other_id = other.headers[REQUEST_ID].to_str().unwrap();
        assert_ne!(other_id, id);
        assert!(
            r.body["entries"][0]["message"]
                .as_str()
                .unwrap()
                .contains("/orders/9999")
        );
        let both = report(&t, None, vec![other_id, id]).await;
        assert_eq!(both.body["entries"].as_array().unwrap().len(), 2);
        assert!(
            both.body["entries"][0]["message"]
                .as_str()
                .unwrap()
                .contains("/clients/9999")
        );
    }
}
