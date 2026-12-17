//! Один экземпляр ядра, два слушателя, независимые сеансы рабочего места и телефона.
#![allow(clippy::unwrap_used)]
mod common;

use axum::body::Body;
use axum::http::{Method, Request};
use chrono::Duration;
use common::{
    Listen, TestApi, TestResponse, apis, capture_logs, create_order, new_order, role_by_name,
};
use mw_core::{Actor, RolePatch};
use mw_domain::permission::{Permission, PermissionSet};
use serde_json::{Value, json};

const ISSUE: &str = "/api/v1/mobile/tickets";
const STATUS: &str = "/api/v1/mobile/status";
const LOGIN: &str = "/api/v1/mobile/login";
const CAMERA: &str = "/api/v1/mobile/camera";
const PHOTOS: &str = "/api/v1/mobile/photos";
const REVOKE: &str = "/api/v1/mobile/revoke";
const OCTET: &str = "application/octet-stream";
const DRAFT: &str = "/api/v1/intake-drafts/mobile";
const FILES: &str = "/api/v1/intake-drafts/mobile/attachments";

fn draft() -> Value {
    json!({"kind":"draft", "draft_key":"mobile"})
}

fn png() -> Vec<u8> {
    let mut buffer = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(8, 8)
        .write_to(&mut buffer, image::ImageFormat::Png)
        .unwrap();
    buffer.into_inner()
}

async fn send(t: &TestApi, path: &str, token: Option<&str>, body: Value) -> TestResponse {
    t.send(Method::POST, path, token, Some(body)).await
}

async fn issue(t: &TestApi, owner: &str, target: Value) -> Value {
    let r = send(t, ISSUE, Some(owner), target).await;
    assert_eq!(r.status, 200, "{}: {}", t.label, r.body);
    assert_eq!(r.body["ttl_seconds"], 90);
    let code = r.body["code"].as_str().unwrap();
    assert_eq!(code.len(), 64);
    assert!(code.bytes().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(r.headers["cache-control"], "no-store");
    r.body
}

async fn login_code(t: &TestApi, owner: &str) -> Value {
    let ticket = issue(t, owner, json!({"kind":"login"})).await;
    let pin = ticket["pin"].as_str().unwrap();
    assert_eq!(pin.len(), 6);
    assert!(pin.bytes().all(|b| b.is_ascii_digit()));
    json!({"code":ticket["code"],"pin":pin})
}

async fn status(t: &TestApi, owner: &str, ticket: &Value) -> Value {
    let response = send(t, STATUS, Some(owner), json!({"code":ticket["code"]})).await;
    assert_eq!(response.status, 200);
    assert_eq!(response.headers["cache-control"], "no-store");
    response.body
}

async fn camera(t: &TestApi, owner: &str, target: Value) -> (Value, String) {
    let ticket = issue(t, owner, target).await;
    assert_eq!(ticket["pin"], Value::Null);
    let code = json!({"code":ticket["code"]});
    let r = send(t, CAMERA, None, code.clone()).await;
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.body["ttl_seconds"], 600);
    let token = r.body["token"].as_str().unwrap().to_string();
    assert_ne!(token, owner);
    assert_eq!(token.len(), 64);
    assert!(token.bytes().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(r.body.as_object().unwrap().len(), 2);
    (code, token)
}

async fn upload(t: &TestApi, token: &str, mime: &str, data: Vec<u8>) -> TestResponse {
    let req = Request::post(PHOTOS)
        .header("host", "127.0.0.1:8080")
        .header("content-type", mime)
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(data))
        .unwrap();
    t.request(req).await
}

#[tokio::test]
async fn login_links_listeners_once_without_sharing_the_session() {
    for mut t in apis(Listen::Loopback).await {
        assert_eq!(
            send(&t, ISSUE, None, json!({"kind":"login"})).await.status,
            401
        );
        let owner = t.admin_token().await;
        let logs = capture_logs();
        let body = login_code(&t, &owner).await;
        let code = json!({"code":body["code"]});
        assert_eq!(send(&t, STATUS, None, code.clone()).await.status, 401);
        assert_eq!(status(&t, &owner, &body).await, json!({"kind":"pending"}));
        let network = mw_api::ApiConfig::for_listen_addr(([0, 0, 0, 0], 8443).into());
        t.router = mw_api::router(t.core.clone(), network);
        let (a, b) = tokio::join!(
            send(&t, LOGIN, None, body.clone()),
            send(&t, LOGIN, None, body.clone())
        );
        let (ok, denied) = if a.status == 200 { (a, b) } else { (b, a) };
        assert_eq!((ok.status, denied.status), (200, 401));
        let phone = ok.body["token"].as_str().unwrap();
        assert_ne!(owner, phone);
        assert_eq!(ok.body["user"]["login"], "admin");
        assert_eq!(status(&t, phone, &body).await, json!({"kind":"closed"}));
        assert_eq!(status(&t, &owner, &body).await, json!({"kind":"signed_in"}));
        // Повторная проверка не теряет подтверждение, закрытие окна не завершает вход.
        assert_eq!(status(&t, &owner, &body).await, json!({"kind":"signed_in"}));
        assert_eq!(send(&t, REVOKE, Some(&owner), code).await.status, 204);
        assert_eq!(status(&t, &owner, &body).await, json!({"kind":"closed"}));
        let text = logs.text();
        for secret in [owner.as_str(), body["code"].as_str().unwrap(), phone] {
            assert!(!text.contains(secret));
        }
        let me = "/api/v1/auth/me";
        assert_eq!(
            t.get(me, Some(phone)).await.body,
            t.get(me, Some(&owner)).await.body
        );
        t.core.logout(&owner).await.unwrap();
        assert_eq!(t.get(me, Some(phone)).await.status, 200);
        assert_eq!(t.get(me, Some(&owner)).await.status, 401);
    }
}

#[tokio::test]
async fn last_second_login_is_reported_without_holding_an_invitation_slot() {
    for t in apis(Listen::Network).await {
        let owner = t.admin_token().await;
        let login = login_code(&t, &owner).await;
        t.clock.advance(Duration::seconds(89));
        assert_eq!(send(&t, LOGIN, None, login.clone()).await.status, 200);
        t.clock.advance(Duration::seconds(2));
        assert_eq!(
            status(&t, &owner, &login).await,
            json!({"kind":"signed_in"})
        );
        let next = login_code(&t, &owner).await;
        for _ in 1..8 {
            login_code(&t, &owner).await;
        }
        assert_eq!(status(&t, &owner, &login).await, json!({"kind":"closed"}));
        assert_eq!(status(&t, &owner, &next).await, json!({"kind":"pending"}));
    }
}

#[tokio::test]
async fn incorrect_pin_expiry_revocation_and_logout_end_the_invitation() {
    for t in apis(Listen::Network).await {
        let owner = t.admin_token().await;
        let body = login_code(&t, &owner).await;
        let mut bad = body.clone();
        bad["pin"] = if body["pin"] == "000000" {
            json!("123456")
        } else {
            json!("000000")
        };
        for request in [bad, body.clone()] {
            assert_eq!(send(&t, LOGIN, None, request).await.status, 401);
        }
        assert_eq!(status(&t, &owner, &body).await, json!({"kind":"closed"}));
        let expired = login_code(&t, &owner).await;
        t.clock.advance(Duration::seconds(90));
        assert_eq!(status(&t, &owner, &expired).await, json!({"kind":"closed"}));
        assert_eq!(send(&t, LOGIN, None, expired).await.status, 401);
        let revoked = login_code(&t, &owner).await;
        let code = json!({"code":revoked["code"]});
        assert_eq!(send(&t, REVOKE, Some(&owner), code).await.status, 204);
        assert_eq!(send(&t, LOGIN, None, revoked).await.status, 401);
        let orphan = login_code(&t, &owner).await;
        let (_, cam) = camera(&t, &owner, draft()).await;
        t.core.logout(&owner).await.unwrap();
        let request = json!({"code":orphan["code"]});
        assert_eq!(send(&t, STATUS, Some(&owner), request).await.status, 401);
        assert_eq!(send(&t, LOGIN, None, orphan).await.status, 401);
        assert_eq!(upload(&t, &cam, OCTET, png()).await.status, 401);
    }
}

#[tokio::test]
async fn camera_only_adds_images_to_its_target_until_the_owner_closes_it() {
    for t in apis(Listen::Network).await {
        let owner = t.admin_token().await;
        let other = t.admin_token().await;
        let login = login_code(&t, &owner).await;
        assert_eq!(
            send(&t, CAMERA, None, json!({"code":login["code"]}))
                .await
                .status,
            401
        );
        let ticket = issue(&t, &owner, draft()).await;
        assert_eq!(
            send(
                &t,
                LOGIN,
                None,
                json!({"code":ticket["code"],"pin":"000000"})
            )
            .await
            .status,
            401
        );
        let (code, cam) = camera(&t, &owner, draft()).await;
        assert_eq!(
            status(&t, &owner, &code).await,
            json!({"kind":"camera","ttl_seconds":600})
        );
        assert_eq!(status(&t, &other, &code).await, json!({"kind":"closed"}));
        assert_eq!(status(&t, &owner, &login).await, json!({"kind":"pending"}));
        assert_eq!(send(&t, CAMERA, None, code.clone()).await.status, 401);
        assert_eq!(
            send(&t, REVOKE, Some(&other), code.clone()).await.status,
            204
        );
        for path in ["/api/v1/auth/me", "/api/v1/orders", FILES] {
            assert_eq!(t.get(path, Some(&cam)).await.status, 401);
        }
        assert_eq!(
            send(
                &t,
                "/api/v1/devices/tac-lookup",
                Some(&cam),
                json!({"tac":"35004084"})
            )
            .await
            .status,
            401
        );
        assert_eq!(upload(&t, &owner, OCTET, png()).await.status, 401);
        for mime in ["multipart/form-data", "text/plain", "application/json"] {
            assert_eq!(upload(&t, &cam, mime, png()).await.status, 415);
        }
        for bytes in [vec![], b"%PDF-1.6".to_vec()] {
            assert_eq!(upload(&t, &cam, OCTET, bytes).await.status, 422);
        }
        assert_eq!(
            upload(&t, &cam, OCTET, vec![0; 26 * 1024 * 1024])
                .await
                .status,
            413
        );
        for _ in 0..2 {
            let r = upload(&t, &cam, OCTET, png()).await;
            assert_eq!(r.status, 201, "{}", r.body);
            assert!(r.body.is_null());
        }
        assert_eq!(send(&t, REVOKE, Some(&owner), code).await.status, 204);
        assert_eq!(upload(&t, &cam, OCTET, png()).await.status, 401);
        let list = t.get(FILES, Some(&owner)).await;
        let files = list.body.as_array().unwrap();
        assert_eq!(files.len(), 2);
        assert!(files.iter().all(|f| f["kind"] == "photo"));
    }
}

#[tokio::test]
async fn closing_a_draft_ends_pending_tickets_and_active_cameras_even_when_empty() {
    for t in apis(Listen::Network).await {
        let owner = t.admin_token().await;
        for accept in [false, true] {
            let ticket = issue(&t, &owner, draft()).await;
            let (_, cam) = camera(&t, &owner, draft()).await;
            if accept {
                let mut new = new_order("Тест", "", "A", "B");
                new["attachment_draft"] = json!("mobile");
                create_order(&t, &owner, new).await;
            } else {
                assert_eq!(
                    t.send(Method::DELETE, DRAFT, Some(&owner), None)
                        .await
                        .status,
                    204
                );
            }
            assert_eq!(
                send(&t, CAMERA, None, json!({"code":ticket["code"]}))
                    .await
                    .status,
                401
            );
            assert_eq!(upload(&t, &cam, OCTET, png()).await.status, 401);
            assert_eq!(t.get(FILES, Some(&owner)).await.body, json!([]));
        }
    }
}

#[tokio::test]
async fn password_reset_ends_photo_access_before_image_processing() {
    for t in apis(Listen::Network).await {
        let owner = t.admin_token().await;
        let user = t.core.authenticate(&owner).await.unwrap();
        let invite = login_code(&t, &owner).await;
        let (_, cam) = camera(&t, &owner, draft()).await;
        t.core
            .set_password(&user, user.user_id().unwrap(), "new-password")
            .await
            .unwrap();
        assert_eq!(send(&t, LOGIN, None, invite).await.status, 401);
        assert_eq!(upload(&t, &cam, OCTET, vec![]).await.status, 401);
    }
}

#[tokio::test]
async fn login_ticket_rejects_foreign_fields() {
    for t in apis(Listen::Network).await {
        let owner = t.admin_token().await;
        let target = json!({"kind":"login","draft_key":"other"});
        assert_eq!(send(&t, ISSUE, Some(&owner), target).await.status, 400);
    }
}

#[tokio::test]
async fn camera_respects_limits_actual_rights_and_order_deletion() {
    for t in apis(Listen::Network).await {
        let owner = t.admin_token().await;
        let editor = t.token_with("editor", &[Permission::OrdersEdit]).await;
        assert_eq!(send(&t, ISSUE, Some(&editor), draft()).await.status, 403);
        assert_eq!(
            send(
                &t,
                ISSUE,
                Some(&owner),
                json!({"kind":"draft","draft_key":"../x"})
            )
            .await
            .status,
            422
        );
        assert_eq!(
            send(
                &t,
                ISSUE,
                Some(&owner),
                json!({"kind":"order","order_id":1,"draft_key":"x"})
            )
            .await
            .status,
            400
        );
        let order = create_order(&t, &owner, new_order("Тест", "", "A", "B")).await;
        let id = order["id"].as_i64().unwrap();
        let target = json!({"kind":"order","order_id":id});
        let (_, expired) = camera(&t, &editor, target.clone()).await;
        t.clock.advance(Duration::seconds(600));
        assert_eq!(upload(&t, &expired, OCTET, png()).await.status, 401);
        let (_, cam) = camera(&t, &editor, target.clone()).await;
        for _ in 0..9 {
            assert_eq!(upload(&t, &cam, OCTET, png()).await.status, 201);
        }
        let (a, b) = tokio::join!(
            upload(&t, &cam, OCTET, png()),
            upload(&t, &cam, OCTET, png())
        );
        let mut statuses = [a.status, b.status];
        statuses.sort();
        assert_eq!(statuses, [201, 401]);
        assert_eq!(upload(&t, &cam, OCTET, png()).await.status, 401);
        let (_, revoked) = camera(&t, &editor, target.clone()).await;
        let login = login_code(&t, &editor).await;
        let role = role_by_name(&t.core, "Роль editor").await;
        let admin = Actor::unrestricted("Тест");
        t.core
            .update_role(
                &admin,
                role.id,
                role.version,
                RolePatch {
                    name: None,
                    permissions: Some(PermissionSet::empty()),
                },
            )
            .await
            .unwrap();
        let phone = send(&t, LOGIN, None, login).await;
        assert_eq!(phone.status, 200);
        assert_eq!(phone.body["permissions"], json!([]));
        assert!(matches!(
            upload(&t, &revoked, OCTET, png()).await.status,
            401 | 403
        ));
        let (_, deleted) = camera(&t, &owner, target).await;
        t.core
            .delete_order(&admin, id, order["version"].as_i64().unwrap())
            .await
            .unwrap();
        assert_eq!(upload(&t, &deleted, OCTET, png()).await.status, 401);
        let files = t.core.list_order_attachments(&admin, id).await.unwrap();
        assert_eq!(files.len(), 10);
    }
}

#[tokio::test]
async fn photo_event_only_reaches_the_issuing_session() {
    use futures::StreamExt;
    use tokio_tungstenite::{
        connect_async,
        tungstenite::{Message, client::IntoClientRequest},
    };
    for t in apis(Listen::Network).await {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let router = t.router.clone();
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                router.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
            .unwrap()
        });
        let owner = t.admin_token().await;
        let other = t.admin_token().await;
        let subscribe = async |token: &str| {
            let events = "/api/v1/orders/events";
            let ticket = t.send(Method::POST, events, Some(token), None).await.body;
            let mut request = format!("ws://{addr}{events}")
                .into_client_request()
                .unwrap();
            request.headers_mut().insert(
                "sec-websocket-protocol",
                ticket.as_str().unwrap().parse().unwrap(),
            );
            let (mut socket, _) = connect_async(request).await.unwrap();
            assert_eq!(
                socket.next().await.unwrap().unwrap(),
                Message::text("ready")
            );
            socket
        };
        let mut a = subscribe(&owner).await;
        let mut b = subscribe(&other).await;
        let (_, cam) = camera(&t, &owner, draft()).await;
        assert_eq!(upload(&t, &cam, OCTET, png()).await.status, 201);
        let wait = std::time::Duration::from_secs(3);
        assert_eq!(
            tokio::time::timeout(wait, a.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap(),
            Message::text("photo")
        );
        create_order(&t, &owner, new_order("Тест", "", "A", "B")).await;
        assert_eq!(
            tokio::time::timeout(wait, b.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap(),
            Message::text("created")
        );
        server.abort();
    }
}

#[tokio::test]
async fn repeated_bad_codes_use_the_login_ip_limit() {
    for t in apis(Listen::Network).await {
        for _ in 0..mw_api::IP_FAILURE_LIMIT {
            assert_eq!(
                send(&t, CAMERA, None, json!({"code":"bad"})).await.status,
                401
            );
        }
        let r = send(&t, LOGIN, None, json!({"code":"bad","pin":"123456"})).await;
        assert_eq!(r.status, 429);
        assert!(r.headers.contains_key("retry-after"));
    }
}
