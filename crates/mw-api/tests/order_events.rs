#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use axum::http::{Method, Request, header};
use common::{Listen, TestApi, apis, create_order, new_order, role_by_name};
use futures::StreamExt;
use mw_domain::permission::Permission;
use serde_json::json;
use tokio::net::TcpListener;
use tokio::time::timeout;
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Message, client::IntoClientRequest},
};

const EVENTS: &str = "/api/v1/orders/events";

async fn serve(t: &TestApi) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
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
    (format!("ws://{addr}{EVENTS}"), server)
}

fn handshake(url: &str, ticket: &str) -> Request<()> {
    let mut request = url.into_client_request().unwrap();
    request
        .headers_mut()
        .insert(header::SEC_WEBSOCKET_PROTOCOL, ticket.parse().unwrap());
    request
}

#[tokio::test]
async fn stock_events_follow_stock_view_permission() {
    for t in apis(Listen::Network).await {
        let admin = t.admin_token().await;
        let reader = t.token_with("reader", &[]).await;
        let viewer = t.token_with("viewer", &[Permission::StockView]).await;
        let (url, server) = serve(&t).await;
        let limit = Duration::from_secs(3);
        let subscribe = async |token: &str| {
            let ticket = t.send(Method::POST, EVENTS, Some(token), None).await;
            assert_eq!(ticket.status, 200);
            let request = handshake(&url, ticket.body.as_str().unwrap());
            let (mut socket, _) = connect_async(request).await.unwrap();
            let ready = timeout(limit, socket.next()).await.unwrap();
            assert_eq!(ready.unwrap().unwrap(), Message::text("ready"));
            socket
        };
        let mut reader = subscribe(&reader).await;
        let mut viewer = subscribe(&viewer).await;
        let add = async |name: &str| {
            let r = t
                .send(
                    Method::POST,
                    "/api/v1/stock",
                    Some(&admin),
                    Some(json!({"name":name})),
                )
                .await;
            assert_eq!(r.status, 201, "{}: {}", t.label, r.body);
        };
        add("Экран").await;
        let event = timeout(limit, viewer.next()).await.unwrap();
        assert_eq!(event.unwrap().unwrap(), Message::text("stock"));
        assert!(
            timeout(Duration::from_millis(500), reader.next())
                .await
                .is_err()
        );

        let role = role_by_name(&t.core, "Роль viewer").await;
        let changed = t
            .send(
                Method::PATCH,
                &format!("/api/v1/roles/{}?version={}", role.id, role.version),
                Some(&admin),
                Some(json!({"permissions": []})),
            )
            .await;
        assert_eq!(changed.status, 200, "{}: {}", t.label, changed.body);
        add("Шлейф").await;
        let last = timeout(limit, viewer.next()).await.unwrap();
        assert!(matches!(last, Some(Ok(Message::Close(_)))), "{}", t.label);
        server.abort();
    }
}

#[tokio::test]
async fn only_signed_in_readers_receive_intake_notifications_until_logout() {
    let mut servers = apis(Listen::Network).await;
    servers.extend(apis(Listen::Loopback).await);
    for t in servers {
        let (url, server) = serve(&t).await;
        let connect = |ticket: &str| connect_async(handshake(&url, ticket));
        assert_eq!(t.send(Method::POST, EVENTS, None, None).await.status, 401);
        assert!(connect("unknown").await.is_err());
        let ordinary = t.send(Method::GET, EVENTS, None, None).await;
        assert_eq!(ordinary.status, 400);
        assert_eq!(ordinary.body["code"], "bad_request");
        let master = t.token_with("reader", &[]).await;
        let receiver = t.admin_token().await;
        let ticket = || async {
            let r = t.send(Method::POST, EVENTS, Some(&master), None).await;
            assert_eq!(r.status, 200);
            r.body.as_str().unwrap().to_owned()
        };
        let expired = ticket().await;
        t.clock.advance(chrono::Duration::minutes(1));
        assert!(connect(&expired).await.is_err());
        let single_use = ticket().await;
        let mut pending = Vec::new();
        for _ in 0..17 {
            let r = t.send(Method::POST, EVENTS, Some(&receiver), None).await;
            assert_eq!(r.status, 200);
            pending.push(r.body.as_str().unwrap().to_owned());
        }
        assert!(connect(&pending[0]).await.is_err());
        let (mut current, _) = connect(&pending[16]).await.unwrap();
        current.close(None).await.unwrap();
        let (mut reader, _) = connect(&single_use).await.unwrap();
        assert!(connect(&single_use).await.is_err());
        let ready = timeout(Duration::from_secs(3), reader.next())
            .await
            .unwrap();
        assert_eq!(ready.unwrap().unwrap(), Message::text("ready"));
        let order = create_order(
            &t,
            &receiver,
            new_order("Тестов", "+79001234567", "Тест", "Модель"),
        )
        .await;
        let event = timeout(Duration::from_secs(3), reader.next())
            .await
            .unwrap();
        assert_eq!(event.unwrap().unwrap(), Message::text("created"));
        let response = t
            .send(
                Method::PATCH,
                &format!(
                    "/api/v1/orders/{}?version={}",
                    order["id"], order["version"]
                ),
                Some(&receiver),
                Some(serde_json::json!({"model":"Другая модель"})),
            )
            .await;
        assert_eq!(response.status, 200);
        let update = timeout(Duration::from_secs(3), reader.next())
            .await
            .unwrap();
        assert_eq!(update.unwrap().unwrap(), Message::text("updated"));
        let revoked = ticket().await;
        t.core.logout(&master).await.unwrap();
        assert!(connect(&revoked).await.is_err());
        create_order(
            &t,
            &receiver,
            new_order("Тестова", "+79001234568", "Тест", "Другая"),
        )
        .await;
        let last = timeout(Duration::from_secs(3), reader.next())
            .await
            .unwrap();
        assert!(matches!(last, Some(Ok(Message::Close(_)))), "{}", t.label);
        server.abort();
    }
}
