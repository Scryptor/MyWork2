use super::*;
use axum::http::{HeaderMap, StatusCode};
use tokio::net::TcpListener;

#[test]
fn accepts_workshop_addresses_not_urls_with_credentials_or_arbitrary_paths() {
    assert_eq!(
        endpoint(" 192.168.10.2:8443 ").unwrap(),
        "192.168.10.2:8443"
    );
    assert_eq!(
        endpoint("https://workshop.local:8443/").unwrap(),
        "workshop.local:8443"
    );
    assert_eq!(endpoint("[fd00::1]:8443").unwrap(), "[fd00::1]:8443");
    for invalid in [
        "",
        "http://host:90",
        "https://user@host",
        "host:0",
        "host?token=1",
        "host#x",
        "host/path",
        "other\\bad",
    ] {
        assert!(endpoint(invalid).is_err(), "{invalid}");
    }
}

#[test]
fn discovery_uses_the_datagram_source_and_only_private_lan_addresses() {
    let packet = discovery::announcement("Мастерская", 8443);
    let entry = discovery::parse(&packet, [192, 168, 10, 1].into()).unwrap();
    assert_eq!(entry.address, "192.168.10.1:8443");
    assert_eq!(entry.name, "Мастерская");
    assert!(discovery::parse(&packet, [192, 0, 2, 1].into()).is_none());
    assert!(discovery::parse(b"not a workshop", [10, 1, 2, 3].into()).is_none());
}

#[test]
fn the_relay_does_not_serve_remote_pages_or_cookies_as_local_content() {
    let mut headers = HeaderMap::new();
    headers.insert("content-type", "text/html".parse().unwrap());
    headers.insert("set-cookie", "id=fake".parse().unwrap());
    headers.insert("location", "https://example.com".parse().unwrap());
    let safe = relay::response_headers(&headers, false);
    assert_eq!(safe["content-type"], "application/octet-stream");
    assert!(
        safe["content-security-policy"]
            .to_str()
            .unwrap()
            .contains("sandbox")
    );
    assert!(!safe.contains_key("set-cookie"));
    assert!(!safe.contains_key("location"));
}

#[tokio::test]
async fn tls_is_stable_across_restarts_and_the_pinned_client_rejects_a_different_host() {
    let dir = tempfile::tempdir().unwrap();
    let first = tls::identity(dir.path()).unwrap();
    let again = tls::identity(dir.path()).unwrap();
    assert_eq!(first.pin, again.pin);
    let other = tempfile::tempdir().unwrap();
    let other_pin = tls::identity(other.path()).unwrap().pin;
    assert_ne!(other_pin, first.pin);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let server = tokio::spawn(async move {
        for _ in 0..3 {
            let (socket, _) = listener.accept().await.unwrap();
            let _ = again.acceptor.accept(socket).await;
        }
    });
    let candidate = tls::probe(&address).await.unwrap();
    assert_eq!(candidate, first.pin);
    assert!(tls::connect(&address, &candidate).await.is_ok());
    assert!(tls::connect(&address, &other_pin).await.is_err());
    server.await.unwrap();
}

#[tokio::test]
async fn host_needs_an_account_and_the_same_database_always_requires_sign_in_over_tls() {
    use axum::body::Body;
    use axum::http::Request;
    for (_, db) in mw_db::testing::all_backends().await {
        let dir = tempfile::tempdir().unwrap();
        let core = mw_core::Core::open(db, std::sync::Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let host = Host::start(&core, dir.path(), dir.path(), 0, true).await;
        assert!(host.is_err());
        mw_server::create_admin(&core, "admin", "Администратор", "тестовый-пароль")
            .await
            .unwrap();
        let host = Host::start(&core, dir.path(), dir.path(), 0, true)
            .await
            .unwrap();
        let peer = Peer {
            address: format!("127.0.0.1:{}", host.port),
            pin: host.pin.clone(),
        };
        relay::verify(&peer).await.unwrap();
        let req = Request::get("/api/v1/auth/me").body(Body::empty()).unwrap();
        let response = relay::send(&peer, req).await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let login = serde_json::json!({
            "login": "admin", "password": "тестовый-пароль", "device_label": "Рабочее место"
        });
        let req = Request::post("/api/v1/auth/login")
            .header("content-type", "application/json")
            .body(Body::from(login.to_string()))
            .unwrap();
        let response = relay::send(&peer, req).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 16384)
            .await
            .unwrap();
        let session: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let token = session["token"].as_str().unwrap();
        let req = Request::get("/api/v1/auth/me")
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            relay::send(&peer, req).await.unwrap().status(),
            StatusCode::OK
        );
        // Реальное рабочее место открывает WebSocket на локальном порту. Upgrade и сообщения
        // должны пройти через оба сервера и TLS, а остановка хоста должна закрыть подписку.
        use futures_util::StreamExt;
        use std::time::Duration;
        use tokio::time::timeout;
        use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};
        let events = "/api/v1/orders/events";
        let ticket = Request::post(events)
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::empty())
            .unwrap();
        let reply = relay::send(&peer, ticket).await.unwrap();
        assert_eq!(reply.status(), StatusCode::OK);
        let body = axum::body::to_bytes(reply.into_body(), 1024).await.unwrap();
        let ticket: String = serde_json::from_slice(&body).unwrap();

        let local = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = local.local_addr().unwrap();
        let (stop, done) = tokio::sync::oneshot::channel();
        let local_peer = peer.clone();
        let ui = dir.path().to_owned();
        let server = tokio::spawn(async move { relay::serve(local, &ui, local_peer, done).await });
        let mut req = format!("ws://{address}{events}")
            .into_client_request()
            .unwrap();
        req.headers_mut()
            .insert("sec-websocket-protocol", ticket.parse().unwrap());
        let limit = Duration::from_secs(5);
        let (mut client, _) = timeout(limit, tokio_tungstenite::connect_async(req))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            timeout(limit, client.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap(),
            Message::text("ready")
        );
        let item = serde_json::json!({
            "name": "Плата", "device_type": "", "part_type": "", "brand": "",
            "model": "", "color": "", "note": "", "quantity": 3, "price": 5000,
            "restock_threshold": 0
        });
        let request = Request::post("/api/v1/stock")
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(Body::from(item.to_string()))
            .unwrap();
        assert!(
            relay::send(&peer, request)
                .await
                .unwrap()
                .status()
                .is_success()
        );
        assert_eq!(
            timeout(limit, client.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap(),
            Message::text("stock")
        );
        host.stop().await;
        assert!(!matches!(
            timeout(limit, client.next()).await.unwrap(),
            Some(Ok(Message::Text(_)))
        ));
        stop.send(()).unwrap();
        timeout(limit, server).await.unwrap().unwrap().unwrap();
        assert!(relay::verify(&peer).await.is_err());
    }
}

#[tokio::test]
async fn workstation_persists_its_own_origin_and_serves_the_installed_ui_offline() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("client");
    let ui = root.path().join("ui");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&ui).unwrap();
    std::fs::write(ui.join("index.html"), "Локальный интерфейс").unwrap();
    std::fs::write(data.join("local.json"), r#"{"port":20666}"#).unwrap();
    let peer = Peer {
        address: "127.0.0.1:8443".into(),
        pin: "A".repeat(64),
    };
    let other = Peer {
        pin: "B".repeat(64),
        ..peer.clone()
    };
    assert_ne!(peer.profile(), other.profile());
    let mut settings = Settings::default();
    settings.pins.insert(peer.address.clone(), peer.pin.clone());
    settings.peer = Some(peer);
    settings.save(&data).unwrap();
    let client = crate::launch::start(&data, &ui).await.unwrap();
    let url = client.url.clone();
    let addr = url.strip_prefix("http://").unwrap().trim_end_matches('/');
    assert_ne!(addr, "127.0.0.1:20666");
    let mut socket = tokio::net::TcpStream::connect(addr).await.unwrap();
    socket
        .write_all(b"GET /connection HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut response = String::new();
    socket.read_to_string(&mut response).await.unwrap();
    assert!(response.contains("Локальный интерфейс"));
    client.shutdown().await.unwrap();
    assert!(!data.join("mywork.db").exists());
    let again = crate::launch::start(&data, &ui).await.unwrap();
    assert_eq!(again.url, url);
    again.shutdown().await.unwrap();
    settings.peer = Some(other);
    settings.save(&data).unwrap();
    assert!(Settings::read(&data).is_err());
}

#[test]
fn an_inactive_workshop_requires_forgetting_its_old_pin_before_a_new_verification() {
    let a = Peer {
        address: "192.168.10.2:8443".into(),
        pin: "A".repeat(64),
    };
    let b = Peer {
        address: "192.168.10.3:8443".into(),
        pin: "B".repeat(64),
    };
    let changed = Peer {
        pin: "C".repeat(64),
        ..a.clone()
    };
    for current in [None, Some(b.clone())] {
        let dir = tempfile::tempdir().unwrap();
        let mut settings = Settings {
            peer: current,
            ..Settings::default()
        };
        settings.pins.insert(a.address.clone(), a.pin.clone());
        settings.pins.insert(b.address.clone(), b.pin.clone());
        settings.save(dir.path()).unwrap();
        let mut session = Session {
            settings,
            host: None,
            problem: None,
            pending: Some(b.clone()),
        };
        let warning = session.inspect(changed.clone()).unwrap();
        assert!(warning.changed);
        assert_eq!(warning.code, tls::code(&a.pin));
        assert!(session.pending.is_none());
        assert_eq!(session.settings.pins[&a.address], a.pin);
        assert!(
            session
                .forget(dir.path(), &a.address, "неверный код")
                .is_err()
        );
        if session.settings.peer.is_some() {
            assert!(
                session
                    .forget(dir.path(), &b.address, &tls::code(&b.pin))
                    .is_err()
            );
        }
        session
            .forget(dir.path(), &a.address, &warning.code)
            .unwrap();
        let settings = Settings::read(dir.path()).unwrap();
        assert_eq!(settings.pins.get(&a.address), None);
        assert_eq!(settings.pins[&b.address], b.pin);
        assert!(session.pending.is_none());
        let next = session.inspect(changed.clone()).unwrap();
        assert!(!next.changed && !next.known);
        assert_eq!(next.code, tls::code(&changed.pin));
        assert!(!session.settings.pins.contains_key(&a.address));
    }
}

#[tokio::test]
async fn websocket_closes_the_local_end_when_the_host_falls_silent() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};
    use tokio::time::{Duration, timeout};
    let (mut client, local) = duplex(64);
    let (mut host, upstream) = duplex(64);
    let task = tokio::spawn(relay::bridge(local, upstream, Duration::from_millis(250)));
    host.write_all(b"ping").await.unwrap();
    let mut packet = [0; 4];
    client.read_exact(&mut packet).await.unwrap();
    assert_eq!(&packet, b"ping");
    client.write_all(b"pong").await.unwrap();
    host.read_exact(&mut packet).await.unwrap();
    assert_eq!(&packet, b"pong");
    // Удалённая сторона исчезла без FIN/RST, сокет остаётся открытым.
    assert_eq!(
        timeout(Duration::from_secs(3), client.read(&mut packet))
            .await
            .unwrap()
            .unwrap(),
        0
    );
    task.await.unwrap();
}

#[tokio::test]
async fn only_signed_in_local_admin_can_prepare_the_transfer() {
    for (_, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap()
            .with_attachments_dir(data.path().into());
        mw_server::create_admin(&core, "admin", "Администратор", "тестовый-пароль")
            .await
            .unwrap();
        let net = Network::start(
            data.path(),
            data.path(),
            Some(core.clone()),
            Settings::default(),
        )
        .await;
        assert!(net.prepare_transfer("", out.path()).await.is_err());
        assert_eq!(std::fs::read_dir(out.path()).unwrap().count(), 0);
        let token = core
            .login("admin", "тестовый-пароль", "проверка")
            .await
            .unwrap()
            .token;
        let (folder, report) = net.prepare_transfer(&token, out.path()).await.unwrap();
        assert_eq!(report.orders, 0);
        Core::verify_transfer_package(Path::new(&folder))
            .await
            .unwrap();
    }
}
