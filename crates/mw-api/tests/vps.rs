#![allow(clippy::unwrap_used)]
mod common;

use common::{Listen, apis};
use mw_domain::permission::Permission;

#[tokio::test]
async fn vps_management_requires_both_permissions_and_a_real_session() {
    let path = "/api/v1/vps/access";
    for t in apis(Listen::Loopback).await {
        assert_eq!(t.get(path, None).await.status, 401);
    }
    for t in apis(Listen::Network).await {
        assert_eq!(t.get(path, None).await.status, 401);
        let admin = t.admin_token().await;
        for (i, p) in [Permission::SettingsManage, Permission::UsersManage]
            .into_iter()
            .enumerate()
        {
            let token = t.token_with(&format!("Пользователь {i}"), &[p]).await;
            assert_eq!(t.get(path, Some(&token)).await.status, 403);
        }
        assert_eq!(t.get(path, Some(&admin)).await.status, 204);
        t.send(
            axum::http::Method::POST,
            "/api/v1/auth/logout",
            Some(&admin),
            None,
        )
        .await;
        assert_eq!(t.get(path, Some(&admin)).await.status, 401);
    }
}

#[tokio::test]
async fn vps_id_is_explicit_and_optional() {
    for mut t in apis(Listen::Network).await {
        let path = "/api/v1/server-info";
        let mut info = t.get(path, None).await.body;
        assert!(info["vps_id"].is_null());
        info.as_object_mut().unwrap().remove("vps_id");
        let addr = ([0, 0, 0, 0], 8080).into();
        let id = "e7".repeat(16);
        t.router = mw_api::router(
            t.core.clone(),
            mw_api::ApiConfig::for_listen_addr(addr).with_vps_id(id.clone()),
        );
        assert_eq!(t.get(path, None).await.body["vps_id"], id);
        assert!(serde_json::from_value::<mw_api::ServerInfo>(info).is_ok());
    }
}
