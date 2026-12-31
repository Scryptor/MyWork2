#![allow(clippy::unwrap_used)]
use crate::common::*;
use axum::{
    body::Body,
    http::{Method, Request},
};
use mw_core::{Actor, RolePatch};
use mw_domain::{
    labels::LabelProfile,
    permission::{Permission, PermissionSet},
};
use serde_json::{Value, json};

fn upload(token: &str, path: &str, data: Vec<u8>) -> Request<Body> {
    Request::post(path)
        .header("host", "127.0.0.1:8080")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/octet-stream")
        .body(Body::from(data))
        .unwrap()
}

async fn worker(t: &TestApi, key: &str, path: &str, body: Value) -> TestResponse {
    let req = Request::post(format!("/api/v1/labels/executor/{path}"))
        .header("host", "127.0.0.1:8080")
        .header("authorization", format!("Label {key}"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    t.request(req).await
}

#[tokio::test]
async fn labels_api_contract() {
    let state = "/api/v1/labels/state";
    let images = "/api/v1/labels/images";
    let catalog = "/api/v1/labels/catalog";
    for t in apis(Listen::Network).await {
        assert_eq!(t.get(state, None).await.status, 401);
        assert_eq!(
            t.get("/api/v1/server-info", None).await.body["thermal_labels"],
            true
        );
        let admin = t.admin_token().await;
        let user = t
            .create_user_with("worker", &[Permission::LabelsPrint])
            .await;
        let tech = t.login("worker").await;
        let initial = t.get(state, Some(&admin)).await.body;
        assert_eq!(initial["enabled"], true);
        assert_eq!(t.get(catalog, Some(&tech)).await.status, 200);
        let off = json!({"enabled":false});
        assert_eq!(
            t.send(Method::PUT, state, Some(&admin), Some(off))
                .await
                .status,
            200
        );
        assert_eq!(t.get(catalog, Some(&tech)).await.status, 409);
        let on = json!({"enabled":true});
        assert_eq!(
            t.send(Method::PUT, state, Some(&tech), Some(on.clone()))
                .await
                .status,
            403
        );
        assert_eq!(
            t.send(Method::PUT, state, Some(&admin), Some(on))
                .await
                .status,
            200
        );
        assert_eq!(t.get(state, Some(&tech)).await.body, initial);
        let scope = initial["scope"].clone();
        assert_eq!(scope.as_str().unwrap().len(), 64);
        assert_eq!(
            t.send(
                Method::PUT,
                state,
                Some(&admin),
                Some(json!({"enabled":true,"scope":"another"}))
            )
            .await
            .status,
            400
        );
        assert_eq!(t.get(state, Some(&admin)).await.body["scope"], scope);
        let data = t.get(catalog, Some(&tech)).await;
        assert_eq!(data.body["forms"].as_array().unwrap().len(), 19);
        assert!(data.body["example"]["layers"].is_array());
        let page = t
            .get("/api/v1/labels/icons?offset=245&limit=2", Some(&tech))
            .await;
        assert_eq!(page.status, 200);
        assert_eq!(page.body.as_array().unwrap().len(), 2);
        assert!(page.body[0]["png"].as_str().unwrap().starts_with("iVBOR"));
        let icons = t.get("/api/v1/labels/icons?query=soic8", Some(&tech)).await;
        assert!(
            icons
                .body
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["id"] == "fx:soic8")
        );
        let r = t.request(upload(&admin, images, png())).await;
        assert_eq!(r.status, 200, "{}", r.body);
        let path = format!("{images}/{}", r.body["id"].as_str().unwrap());
        let (status, headers, raw) = t.get_raw(&path, &admin).await;
        assert_eq!(status, 200);
        assert_eq!(headers["content-type"], "image/png");
        assert!(
            headers["cache-control"]
                .to_str()
                .unwrap()
                .contains("no-store")
        );
        assert!(raw.starts_with(b"\x89PNG"));
        assert_ne!(t.get_raw(&path, &tech).await.0, 200);
        assert_eq!(
            t.request(upload(&admin, images, vec![0; 10 * 1024 * 1024 + 1]))
                .await
                .status,
            413
        );
        assert_eq!(
            t.request(upload(&admin, "/api/v1/labels/preview", png()))
                .await
                .status,
            415
        );
        t.core
            .update_role(
                &Actor::unrestricted("Тест"),
                user.role_id,
                1,
                RolePatch {
                    name: None,
                    permissions: Some(PermissionSet::empty()),
                },
            )
            .await
            .unwrap();
        assert_eq!(t.get(catalog, Some(&tech)).await.status, 403);
        assert_eq!(t.request(upload(&tech, images, png())).await.status, 403);
    }
}

#[tokio::test]
async fn labels_legacy_executor_cannot_pair_a_driver_as_direct() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let token = Some(admin.as_str());
        let body = json!({"id":null, "version":0, "name":"Драйвер", "station":"Стол",
            "profile":LabelProfile::large(), "shared":false, "emulator":false, "system":true});
        let saved = t
            .send(Method::POST, "/api/v1/labels/printers", token, Some(body))
            .await;
        assert_eq!(saved.status, 200, "{}", saved.body);
        let mut request = json!({"id":saved.body["id"], "version":saved.body["version"]});
        let endpoint = "/api/v1/labels/pair";
        let denied = t
            .send(Method::POST, endpoint, token, Some(request.clone()))
            .await;
        assert_eq!(denied.status, 409, "{}", denied.body);
        assert!(denied.body.to_string().contains("драйвер"));
        assert_eq!(
            t.get("/api/v1/labels/printers", token).await.body[0]["paired"],
            false
        );
        request["system"] = json!(true);
        let ticket = t.send(Method::POST, endpoint, token, Some(request)).await;
        assert_eq!(ticket.status, 200, "{}", ticket.body);
        let pair = json!({"ticket":ticket.body,"device_key":"b8e7".repeat(16)});
        let paired = worker(&t, &"fe14".repeat(16), "pair", pair).await;
        assert_eq!(paired.status, 200);
        assert_eq!(paired.body["system"], true);
    }
}

#[tokio::test]
async fn labels_executor_cannot_use_a_browser_session_or_read_other_data() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let logs = capture_logs();
        let key = "753c".repeat(16);
        let token = Some(admin.as_str());
        t.send(
            Method::PUT,
            "/api/v1/labels/state",
            token,
            Some(json!({"enabled":true})),
        )
        .await;
        let profile = LabelProfile::large();
        let r=t.send(Method::POST,"/api/v1/labels/printers",token,Some(json!({"id":null,"version":0,"name":"Тест","station":"Стол","profile":profile,"shared":false,"emulator":true}))).await;
        assert_eq!(r.status, 200, "{}", r.body);
        let id = json!({"id":r.body["id"],"version":r.body["version"]});
        let ticket = t
            .send(Method::POST, "/api/v1/labels/pair", token, Some(id.clone()))
            .await
            .body;
        let pair = json!({"ticket":ticket,"device_key":"17da".repeat(16)});
        assert_eq!(worker(&t, &key, "pair", pair.clone()).await.status, 200);
        assert_eq!(worker(&t, &key, "pair", pair).await.status, 401);
        let status = worker(&t, &key, "heartbeat", json!("ready")).await;
        assert_eq!(status.body["online"], true);
        assert!(!status.body.to_string().contains("verifier"));
        assert_eq!(
            t.get("/api/v1/labels/history", Some(&key)).await.status,
            401
        );
        assert_eq!(
            t.send(Method::POST, "/api/v1/labels/executor/reserve", token, None)
                .await
                .status,
            401
        );
        let data = json!({"profile":profile,"copies":1,"printer":id,"source":{"kind":"form","spec":{"template":"text","version":1,"values":{"text":"Резистор R17"}}}});
        let v = t
            .send(Method::POST, "/api/v1/labels/preview", token, Some(data))
            .await;
        assert_eq!(v.status, 200, "{}", v.body);
        for proof in [Value::Null, json!("expired")] {
            let submit = json!({"token":v.body["token"],"request_key":"one","proof":proof});
            assert_eq!(
                t.send(Method::POST, "/api/v1/labels/jobs", token, Some(submit))
                    .await
                    .status,
                409
            );
        }
        assert!(worker(&t, &key, "reserve", json!({})).await.body.is_null());
        let text = logs.text();
        for private in [
            &key,
            &admin,
            ticket.as_str().unwrap(),
            v.body["token"].as_str().unwrap(),
            "Резистор R17",
        ] {
            assert!(!text.contains(private));
        }
    }
}
