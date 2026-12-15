//! Общая и личная истории ставок через HTTP.
mod common;

use axum::http::Method;
use common::{Listen, apis};
use mw_domain::permission::Permission;
use serde_json::json;

const PATH: &str = "/api/v1/master-rates";

#[tokio::test]
async fn changes_are_scoped_and_versioned() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let auth = Some(token.as_str());
        let master = t.create_master("Антон").await;
        let personal = format!("{PATH}?master_user_id={master}");
        let change = |percent| Some(json!({"version":0, "effective_at":null, "percent":percent}));
        let general = t.send(Method::PUT, PATH, auth, change(45)).await;
        assert_eq!(general.status, 200, "{}: {}", t.label, general.body);
        assert_eq!(general.body["current_percent"], 45);
        assert_eq!(general.body["version"], 1);
        let before = t.get(&personal, auth).await;
        assert_eq!(before.status, 200);
        assert_eq!(before.body["master_user_id"], master);
        assert_eq!(before.body["current_percent"], 45);
        assert_eq!(before.body["rates"], json!([]));
        let saved = t.send(Method::PUT, &personal, auth, change(0)).await;
        assert_eq!(saved.status, 200, "{}", saved.body);
        assert_eq!(saved.body["current_percent"], 0);
        assert_eq!(saved.body["rates"][0]["percent"], 0);
        assert_eq!(saved.body["version"], 1);
        let stale = t.send(Method::PUT, &personal, auth, change(37)).await;
        assert_eq!(stale.status, 409);
        assert_eq!(t.get(&personal, auth).await.body, saved.body);
        assert_eq!(t.get(PATH, auth).await.body, general.body);
    }
}

#[tokio::test]
async fn both_methods_check_general_and_personal_permissions() {
    for t in apis(Listen::Network).await {
        let reader = t.token_with("reader", &[Permission::ReportsView]).await;
        let settings = t
            .token_with("settings", &[Permission::SettingsManage])
            .await;
        let master = t.create_master("Антон").await;
        let personal = format!("{PATH}?master_user_id={master}");
        for (path, token, status) in [
            (PATH, None, 401),
            (PATH, Some(reader.as_str()), 403),
            (PATH, Some(settings.as_str()), 200),
            (personal.as_str(), Some(settings.as_str()), 403),
        ] {
            let change = json!({"version":0, "effective_at":null, "percent":40});
            let get = t.get(path, token).await;
            let put = t.send(Method::PUT, path, token, Some(change)).await;
            assert_eq!(get.status, status, "{}: {}", t.label, get.body);
            assert_eq!(put.status, status, "{}: {}", t.label, put.body);
        }
    }
}

#[tokio::test]
async fn invalid_changes_cannot_update_the_general_rate() {
    for t in apis(Listen::Network).await {
        let token = t.admin_token().await;
        let auth = Some(token.as_str());
        let change = json!({"version":0, "effective_at":null, "percent":40});
        for query in [
            "unknown=5",
            "master_user_id=",
            "master_user_id=abc",
            "master_user_id=1&master_user_id=2",
        ] {
            let path = format!("{PATH}?{query}");
            let get = t.get(&path, auth).await;
            let put = t.send(Method::PUT, &path, auth, Some(change.clone())).await;
            assert_eq!(get.status, 400, "{query}: {}", get.body);
            assert_eq!(put.status, 400, "{query}: {}", put.body);
        }
        for (body, status) in [
            (
                json!({"version":0, "effective_at":null, "percent":40, "unknown":true}),
                400,
            ),
            (json!({"version":0, "effective_at":null}), 400),
            (json!({"version":0, "percent":40}), 400),
            (
                json!({"version":0, "effective_at":null, "percent":101}),
                422,
            ),
            (
                json!({"version":0, "effective_at":null, "percent":null}),
                422,
            ),
        ] {
            let response = t.send(Method::PUT, PATH, auth, Some(body)).await;
            assert_eq!(response.status, status, "{}", response.body);
        }
        assert_eq!(t.get(PATH, auth).await.body["version"], 0);
    }
}
