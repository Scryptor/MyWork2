//! Личные настройки принадлежат сотруднику и сохраняются между его сеансами.
use crate::common::{Listen, apis, capture_logs};
use axum::body::Body;
use axum::http::{Method, Request};
use serde_json::json;

const PATH: &str = "/api/v1/me/context-menus";

#[tokio::test]
async fn each_user_has_their_own_version_and_reset_keeps_it() {
    let logs = capture_logs();
    for api in apis(Listen::Network).await {
        let admin = api.admin_token().await;
        let user = api.token_with("employee", &[]).await;
        let initial = json!({"version": 0, "document": ""});
        let first = api.get(PATH, Some(&user)).await;
        assert_eq!(
            (first.status, &first.body),
            (200, &initial),
            "{}",
            api.label
        );
        let document = r#"{"title":"ЛичнаяПодпись"}"#;
        let put = |version, document: &str| {
            api.send(
                Method::PUT,
                PATH,
                Some(&user),
                Some(json!({"version": version, "document": document})),
            )
        };
        let saved = json!({"version": 1, "document": document});
        for _ in 0..2 {
            let result = put(0, document).await;
            assert_eq!((result.status, &result.body), (200, &saved));
        }
        assert_eq!(api.get(PATH, Some(&admin)).await.body, initial);
        let other = api
            .send(
                Method::PUT,
                PATH,
                Some(&admin),
                Some(json!({"version": 0, "document": "{}"})),
            )
            .await;
        assert_eq!(other.body, json!({"version": 1, "document": "{}"}));
        let conflict = put(0, "").await;
        assert_eq!(conflict.status, 409);
        assert_eq!(conflict.body["current_version"], 1);
        assert!(!conflict.body.to_string().contains("ЛичнаяПодпись"));
        let next = api.login("employee").await;
        assert_eq!(api.get(PATH, Some(&next)).await.body, saved);
        let common = api.get("/api/v1/settings", Some(&admin)).await;
        assert_eq!(common.status, 200);
        assert!(!common.body.to_string().contains("ЛичнаяПодпись"));
        let reset = json!({"version": 2, "document": ""});
        assert_eq!(put(1, "").await.body, reset);
        assert_eq!(api.get(PATH, Some(&next)).await.body, reset);
        assert_eq!(put(0, document).await.status, 409);
        assert_eq!(api.get(PATH, Some(&admin)).await.body, other.body);
        let audit = api
            .get("/api/v1/audit?action_prefix=context_menus.", Some(&admin))
            .await;
        assert_eq!(audit.status, 200);
        assert_eq!(audit.body["total"], 3);
        assert_eq!(audit.body["items"][0]["details"], json!({"version": 2}));
        assert!(!audit.body.to_string().contains("ЛичнаяПодпись"));
        assert!(!logs.text().contains("ЛичнаяПодпись"));
    }
}

#[tokio::test]
async fn open_mode_and_revoked_sessions_cannot_read_or_write() -> Result<(), axum::http::Error> {
    for api in apis(Listen::Loopback).await {
        let change = json!({"version": 0, "document": "{}"});
        let denied = async |token: Option<&str>| {
            assert_eq!(api.get(PATH, token).await.status, 401, "{}", api.label);
            let put = api
                .send(Method::PUT, PATH, token, Some(change.clone()))
                .await;
            assert_eq!(put.status, 401);
            assert_eq!(put.body["code"], "unauthenticated");
        };
        denied(None).await;
        let token = api.admin_token().await;
        // Выход произошёл после проверки заголовков, пока запрос ещё передавал документ.
        let core = api.core.clone();
        let revoked = token.clone();
        let request = Request::put(PATH)
            .header("host", "127.0.0.1")
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {token}"))
            .body(Body::from_stream(futures::stream::once(async move {
                core.logout(&revoked).await?;
                Ok::<_, mw_core::CoreError>(r#"{"version":0,"document":"{}"}"#)
            })))?;
        assert_eq!(api.request(request).await.status, 401, "{}", api.label);
        denied(Some(&token)).await;
        let fresh = api.login("admin").await;
        assert_eq!(
            api.get(PATH, Some(&fresh)).await.body,
            json!({"version": 0, "document": ""})
        );
    }
    Ok(())
}

#[tokio::test]
async fn invalid_input_cannot_replace_the_document_and_limit_is_in_utf8_bytes() {
    let logs = capture_logs();
    for api in apis(Listen::Network).await {
        let admin = api.create_admin_user("admin").await;
        let user = api.token_with("employee", &[]).await;
        let put = |body| api.send(Method::PUT, PATH, Some(&user), Some(body));
        let limit = format!(r#"{{"x":"{}"}}"#, "я".repeat((256 * 1024 - 8) / 2));
        let saved = put(json!({"version": 0, "document": limit})).await;
        assert_eq!(saved.status, 200, "{}", api.label);
        assert_eq!(saved.body["version"], 1);
        assert!(saved.body["document"] == limit);
        for (body, status) in [
            (
                json!({"version": 1, "document": "", "user_id": admin.id}),
                400,
            ),
            (json!({"version": 1}), 400),
            (json!({"document": ""}), 400),
            (json!({"version": 1, "document": {}}), 400),
            (json!({"version": 1, "document": "СкрытыйТекст"}), 422),
            (json!({"version": 1, "document": "[]"}), 422),
            (json!({"version": 1, "document": "null"}), 422),
            (json!({"version": 1, "document": format!("{limit} ")}), 422),
        ] {
            let rejected = put(body).await;
            assert_eq!(rejected.status, status);
            assert!(!rejected.body.to_string().contains("СкрытыйТекст"));
        }
        assert!(api.get(PATH, Some(&user)).await.body == saved.body);
        assert!(!logs.text().contains("СкрытыйТекст"));
    }
}

#[tokio::test]
async fn only_one_concurrent_change_can_win() {
    for api in apis(Listen::Network).await {
        let user = api.admin_token().await;
        let put = |document: &str| {
            api.send(
                Method::PUT,
                PATH,
                Some(&user),
                Some(json!({"version": 0, "document": document})),
            )
        };
        let (a, b) = tokio::join!(put(r#"{"a":1}"#), put(r#"{"b":2}"#));
        let (winner, loser) = if a.status == 200 { (a, b) } else { (b, a) };
        assert_eq!((winner.status, loser.status), (200, 409), "{}", api.label);
        assert_eq!(winner.body["version"], 1);
        assert_eq!(loser.body["current_version"], 1);
        assert_eq!(api.get(PATH, Some(&user)).await.body, winner.body);
    }
}
