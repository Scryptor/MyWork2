mod diagnostics;
mod lan;
mod pairing;
mod ports;
use super::*;
use axum::http::{HeaderMap, StatusCode};
use tokio::net::TcpListener;

#[tokio::test]
async fn route_vps_reports_why_settings_were_not_saved() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path();
    let net = Network::start(data, data, None, Settings::default()).await;
    std::fs::create_dir(data.join(FILE)).unwrap();
    let root = b"synthetic-root".to_vec();
    let peer = Peer {
        address: "203.0.113.1:8443".into(),
        pin: fingerprint(&root),
        vps: Some(Transport::Public {
            install_id: "ab".repeat(16),
            root,
        }),
    };
    let (result, events) = crate::support::capture(net.route_vps(peer, true)).await;
    assert_eq!(result, Err("save_failed".into()));
    assert!(
        events.contains("настройки сети") && events.contains("os error"),
        "{events}"
    );
    let state = net.state.lock().await;
    assert!(state.settings.peer.is_none());
    assert!(state.settings.archived.is_none());
    assert!(data.join(FILE).is_dir());
}

#[tokio::test]
async fn update_on_client_needs_no_server_and_cannot_switch_mode_while_installing() {
    let data = tempfile::tempdir().unwrap();
    let settings = Settings {
        peer: Some(Peer {
            vps: None,
            address: "127.0.0.1:1".into(),
            pin: "a".repeat(64),
        }),
        ..Default::default()
    };
    let net = Network::start(data.path(), data.path(), None, settings).await;
    assert_eq!(net.update_mode().await, UpdateMode::Client);
    assert!(net.prepare_update("", UpdateMode::Host).await.is_err());
    net.check_update("", UpdateMode::Client).await.unwrap();
    let guard = net.prepare_update("", UpdateMode::Client).await.unwrap();
    assert!(guard.backup.is_none());
    assert!(net.prepare_update("", UpdateMode::Client).await.is_err());
    assert!(net.change_mode().is_err());
    assert_eq!(std::fs::read_dir(data.path()).unwrap().count(), 0);
    tokio::time::timeout(std::time::Duration::from_secs(2), net.stop())
        .await
        .unwrap();
    drop(guard);
    assert!(net.change_mode().is_ok());
}

#[tokio::test]
async fn update_rechecks_host_configuration_even_after_failed_start() {
    for (_, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let net = Network::start(data.path(), data.path(), Some(core), Settings::default()).await;
        assert_eq!(net.update_mode().await, UpdateMode::Local);
        net.check_update("", UpdateMode::Local).await.unwrap();
        assert!(
            net.check_update("недействительный", UpdateMode::Local)
                .await
                .is_err()
        );
        let mut state = net.state.lock().await;
        state.settings.host = Some(8443);
        state.problem = Some("Порт занят".into());
        drop(state);
        assert_eq!(net.update_mode().await, UpdateMode::Host);
        // Локальное подтверждение не даёт прервать работу хоста даже после проверки в интерфейсе.
        assert!(net.check_update("", UpdateMode::Local).await.is_err());
        assert!(
            matches!(net.prepare_update("", UpdateMode::Local).await, Err(message) if message.contains("Режим работы изменился"))
        );
        net.check_update("", UpdateMode::Host).await.unwrap();
        assert_eq!(std::fs::read_dir(data.path()).unwrap().count(), 0);
    }
}

async fn login_for_update(core: &Core, login: &str, rights: &[Permission]) -> String {
    let admin = mw_core::Actor::unrestricted("Тест");
    let mut permissions = mw_domain::permission::PermissionSet::empty();
    for permission in rights {
        permissions.insert(*permission);
    }
    let role = core
        .create_role(
            &admin,
            mw_core::NewRole {
                name: format!("Роль {login}"),
                permissions,
            },
        )
        .await
        .unwrap();
    core.create_user(
        &admin,
        mw_core::NewUser {
            login: login.into(),
            display_name: login.into(),
            role_id: role.id,
            password: "тестовый-пароль".into(),
            can_sign_in: true,
            is_master: false,
        },
    )
    .await
    .unwrap();
    core.login(login, "тестовый-пароль", "проверка")
        .await
        .unwrap()
        .token
}

#[tokio::test]
async fn update_on_host_protects_the_database_and_keeps_network_settings() {
    use axum::{body::Body, http::Request};
    for (label, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let db = if label == "sqlite" {
            let db = mw_db::connect(&mw_db::sqlite_url(&data.path().join("mywork.db")))
                .await
                .unwrap();
            mw_db::migrate(&db).await.unwrap();
            db
        } else {
            db
        };
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap()
            .with_attachments_dir(data.path().into())
            .with_backups();
        mw_server::create_admin(&core, "admin", "Администратор", "тестовый-пароль")
            .await
            .unwrap();
        let denied = login_for_update(&core, "operator", &[Permission::UsersManage]).await;
        let token = login_for_update(&core, "settings", &[Permission::SettingsManage]).await;
        // Настоящий HTTPS только на loopback, без объявления тестовой мастерской в сети.
        let net = Network::start(
            data.path(),
            data.path(),
            Some(core.clone()),
            Settings::default(),
        )
        .await;
        let host = Host::start(&core, data.path(), data.path(), 0, true)
            .await
            .unwrap();
        let port = host.port;
        let peer = Peer {
            vps: None,
            address: format!("127.0.0.1:{port}"),
            pin: host.pin.clone(),
        };
        {
            let mut state = net.state.lock().await;
            state.settings.host = Some(port);
            state.settings.save(data.path()).unwrap();
            state.host = Some(host);
        }
        let request = || {
            Request::get("/api/v1/auth/me")
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())
                .unwrap()
        };
        assert!(net.check_update(&denied, UpdateMode::Host).await.is_err());
        assert!(net.prepare_update(&denied, UpdateMode::Host).await.is_err());
        assert!(net.prepare_update(&token, UpdateMode::Local).await.is_err());
        net.check_update(&token, UpdateMode::Host).await.unwrap();
        let active = core.hold_api_access().await;
        assert!(net.prepare_update(&token, UpdateMode::Host).await.is_err());
        drop(active);
        assert_eq!(
            relay::send(&peer, request()).await.unwrap().status(),
            StatusCode::OK
        );
        if label == "postgres" {
            // У настольной программы нет локальной копии для выделенного сервера.
            assert!(net.prepare_update(&token, UpdateMode::Host).await.is_err());
            assert_eq!(
                relay::send(&peer, request()).await.unwrap().status(),
                StatusCode::OK
            );
            net.stop().await;
            continue;
        }
        let guard = net.prepare_update(&token, UpdateMode::Host).await.unwrap();
        mw_core::backups::RestoreSource::inspect(data.path(), guard.backup.as_deref().unwrap())
            .await
            .unwrap();
        assert_eq!(
            relay::send(&peer, request()).await.unwrap().status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert!(net.change_mode().is_err());
        // Установщик отказал — доступ возвращается на том же порту без перенастройки.
        drop(guard);
        assert_eq!(
            relay::send(&peer, request()).await.unwrap().status(),
            StatusCode::OK
        );
        let guard = net.prepare_update(&token, UpdateMode::Host).await.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), net.stop())
            .await
            .unwrap();
        assert!(tls::connect(&peer.address, &peer.pin).await.is_err());
        assert_eq!(Settings::read(data.path()).unwrap().host, Some(port));
        drop(guard);
    }
}

#[tokio::test]
async fn update_checks_permissions_again_and_holds_the_local_database_until_shutdown() {
    for (label, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let db = if label == "sqlite" {
            let db = mw_db::connect(&mw_db::sqlite_url(&data.path().join("mywork.db")))
                .await
                .unwrap();
            mw_db::migrate(&db).await.unwrap();
            db
        } else {
            db
        };
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap()
            .with_attachments_dir(data.path().into())
            .with_backups();
        let net = Network::start(
            data.path(),
            data.path(),
            Some(core.clone()),
            Settings::default(),
        )
        .await;
        mw_server::create_admin(&core, "admin", "Администратор", "тестовый-пароль")
            .await
            .unwrap();
        let denied = login_for_update(&core, "operator", &[Permission::UsersManage]).await;
        for token in ["", "неверный", &denied] {
            assert!(
                net.check_update(token, UpdateMode::Local).await.is_err(),
                "{label}"
            );
            assert!(
                net.prepare_update(token, UpdateMode::Local).await.is_err(),
                "{label}"
            );
        }
        let revoked = core
            .login("admin", "тестовый-пароль", "подготовка")
            .await
            .unwrap()
            .token;
        net.check_update(&revoked, UpdateMode::Local).await.unwrap();
        core.logout(&revoked).await.unwrap();
        assert!(
            net.prepare_update(&revoked, UpdateMode::Local)
                .await
                .is_err()
        );
        let token = login_for_update(&core, "settings", &[Permission::SettingsManage]).await;
        net.check_update(&token, UpdateMode::Local).await.unwrap();
        let active = core.hold_api_access().await;
        assert!(net.prepare_update(&token, UpdateMode::Local).await.is_err());
        drop(active);
        assert!(!data.path().join("backups").exists());
        if label == "postgres" {
            assert!(net.prepare_update(&token, UpdateMode::Local).await.is_err());
            assert!(core.try_hold_api_access().is_ok());
            assert!(net.change_mode().is_ok());
            continue;
        }
        let guard = net.prepare_update(&token, UpdateMode::Local).await.unwrap();
        let dir = guard.backup.as_deref().unwrap();
        mw_core::backups::RestoreSource::inspect(data.path(), dir)
            .await
            .unwrap();
        assert!(core.try_hold_api_access().is_err());
        assert!(net.change_mode().is_err());
        assert!(net.prepare_update(&token, UpdateMode::Local).await.is_err());
        tokio::time::timeout(std::time::Duration::from_secs(2), net.stop())
            .await
            .unwrap();
        drop(guard);
        assert!(core.try_hold_api_access().is_ok());
        assert!(net.change_mode().is_ok());
    }
}

/// Встроенный сервер использует файловую SQLite. Проверяем настоящую остановку,
/// а затем предзагрузочное восстановление базы и оригинала вложения.
#[tokio::test(flavor = "multi_thread")]
async fn update_open_mode_can_stop_the_server_and_restore_the_verified_copy() {
    for (label, _) in mw_db::testing::all_backends().await {
        if label != "sqlite" {
            continue;
        }
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("мастерская");
        let ui = root.path().join("ui");
        std::fs::create_dir(&ui).unwrap();
        std::fs::write(
            ui.join("index.html"),
            "<!doctype html><title>MyWork</title>",
        )
        .unwrap();
        let running = crate::launch::start(&data, &ui).await.unwrap();
        let core = running.network.core.as_ref().unwrap();
        let admin = mw_core::Actor::unrestricted(mw_api::OPEN_MODE_ACTOR);
        let client = core
            .create_client(
                &admin,
                mw_core::NewClient {
                    full_name: "Тест".into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let file = core
            .add_client_attachment(&admin, client.id, "example.bin", vec![3, 5, 7])
            .await
            .unwrap();
        let original = core
            .attachment_file(&admin, file.id, mw_core::AttachmentVariant::Full)
            .await
            .unwrap();
        running
            .network
            .check_update("", UpdateMode::Local)
            .await
            .unwrap();
        let prepared = running
            .network
            .prepare_update("", UpdateMode::Local)
            .await
            .unwrap();
        let at = core.now();
        tokio::time::timeout(std::time::Duration::from_secs(10), running.shutdown())
            .await
            .unwrap()
            .unwrap();
        assert!(!data.join("mywork.db-wal").exists());
        std::fs::remove_file(original.path).unwrap();
        mw_core::backups::schedule_restore(&data, prepared.backup.as_deref().unwrap(), at, "Тест")
            .await
            .unwrap();
        drop(prepared);
        let restored = crate::launch::start(&data, &ui).await.unwrap();
        let core = restored.network.core.as_ref().unwrap();
        assert!(
            core.backup_overview(&admin)
                .await
                .unwrap()
                .last_restore
                .unwrap()
                .ok
        );
        let path = core
            .attachment_file(&admin, file.id, mw_core::AttachmentVariant::Full)
            .await
            .unwrap()
            .path;
        assert_eq!(std::fs::read(path).unwrap(), [3, 5, 7]);
        restored.shutdown().await.unwrap();
    }
}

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

async fn receive_query(socket: &tokio::net::UdpSocket) {
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        let mut buffer = [0; 128];
        loop {
            let (n, _) = discovery::receive(socket, &mut buffer).await;
            if &buffer[..n] == discovery::QUERY {
                break;
            }
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn discovery_keeps_listening_after_an_oversized_datagram() {
    use tokio::net::UdpSocket;
    let receiver = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let sender = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let address = receiver.local_addr().unwrap();
    sender.send_to(&[1; 1024], address).await.unwrap();
    sender.send_to(discovery::QUERY, address).await.unwrap();
    receive_query(&receiver).await;
}

#[tokio::test]
async fn discovery_keeps_listening_after_a_receive_error() {
    use tokio::net::UdpSocket;
    let receiver = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let sender = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let address = sender.local_addr().unwrap();
    receiver.connect(address).await.unwrap();
    drop(sender);
    receiver.send(&[1]).await.unwrap();
    let sender = UdpSocket::bind(address).await.unwrap();
    let target = receiver.local_addr().unwrap();
    let send = async {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        sender.send_to(discovery::QUERY, target).await.unwrap();
    };
    tokio::join!(receive_query(&receiver), send);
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
fn relay_passes_only_gzip() {
    use axum::{
        body::Body,
        http::{Request, header},
    };
    for (encoding, expected) in [("gzip", true), ("br", false), ("gzip, br", false)] {
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_ENCODING, encoding.parse().unwrap());
        let safe = relay::response_headers(&headers, false);
        assert_eq!(safe.contains_key(header::CONTENT_ENCODING), expected);
        assert!(!relay::response_headers(&headers, true).contains_key(header::CONTENT_ENCODING));
        headers.append(header::CONTENT_ENCODING, "gzip".parse().unwrap());
        assert!(!relay::response_headers(&headers, false).contains_key(header::CONTENT_ENCODING));
    }
    for (path, encoding, websocket, expected) in [
        ("/api/v1/orders", "gzip, deflate, br", false, true),
        ("/api/v1/orders", "br, GZip;q=0.8", false, true),
        ("/api/v1/orders", "br, gzip;q=0", false, false),
        ("/api/v1/orders", "br", false, false),
        ("/api/v1/server-info?x=1", "gzip", false, false),
        ("/api/v1/order-events", "gzip", true, false),
    ] {
        let req = Request::get(path)
            .header(header::ACCEPT_ENCODING, encoding)
            .body(Body::empty())
            .unwrap();
        let safe = relay::request_headers(&req, websocket);
        assert_eq!(
            safe.get(header::ACCEPT_ENCODING)
                .map(|v| v.to_str().unwrap()),
            expected.then_some("gzip")
        );
    }
}

#[test]
fn relay_keeps_only_the_immutable_image_cache_header() {
    use axum::http::header;
    let immutable = "private, max-age=31536000, immutable";
    for (mime, cache, expected) in [
        ("image/jpeg", immutable, true),
        ("image/webp", immutable, true),
        ("application/json", immutable, false),
        ("image/svg+xml", immutable, false),
        ("image/jpeg", "public, max-age=31536000", false),
        ("image/jpeg", "private, no-store", false),
    ] {
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_TYPE, mime.parse().unwrap());
        headers.insert(header::CACHE_CONTROL, cache.parse().unwrap());
        let safe = relay::response_headers(&headers, false);
        assert_eq!(
            safe.get(header::CACHE_CONTROL).map(|v| v.to_str().unwrap()),
            expected.then_some(immutable)
        );
        headers.append(header::CACHE_CONTROL, "no-store".parse().unwrap());
        assert!(!relay::response_headers(&headers, false).contains_key(header::CACHE_CONTROL));
    }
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
async fn relay_reuses_the_connection_for_sequential_requests() {
    use axum::body::Body;
    use axum::http::{Method, Response, header};
    use hyper_util::rt::TokioIo;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[derive(Default)]
    struct Counts {
        connections: AtomicUsize,
        reads: AtomicUsize,
        writes: AtomicUsize,
    }

    let dir = tempfile::tempdir().unwrap();
    let identity = tls::identity(dir.path()).unwrap();
    let host = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let peer = Peer {
        vps: None,
        address: host.local_addr().unwrap().to_string(),
        pin: identity.pin,
    };
    let counts = Arc::new(Counts::default());
    let seen = counts.clone();
    let host = tokio::spawn(async move {
        loop {
            let (socket, _) = host.accept().await.unwrap();
            seen.connections.fetch_add(1, Ordering::SeqCst);
            let tls = identity.acceptor.accept(socket).await.unwrap();
            let seen = seen.clone();
            tokio::spawn(async move {
                let service = hyper::service::service_fn(
                    move |request: hyper::Request<hyper::body::Incoming>| {
                        let seen = seen.clone();
                        async move {
                            let mut response = Response::new(Body::from("ok"));
                            if request.method() == Method::POST {
                                let body = axum::body::to_bytes(Body::new(request.into_body()), 16)
                                    .await
                                    .unwrap();
                                assert_eq!(body, "{}");
                                seen.writes.fetch_add(1, Ordering::SeqCst);
                                // Хост принял запись, но соединение пропало до ответа.
                                return Err(std::io::Error::from(
                                    std::io::ErrorKind::ConnectionAborted,
                                ));
                            }
                            match seen.reads.fetch_add(1, Ordering::SeqCst) {
                                2 => {
                                    response
                                        .headers_mut()
                                        .insert(header::CONNECTION, "close".parse().unwrap());
                                }
                                // Оборвать следующее занятое соединение. GET можно повторить.
                                4 => {
                                    return Err(std::io::Error::from(
                                        std::io::ErrorKind::ConnectionAborted,
                                    ));
                                }
                                _ => {}
                            }
                            Ok(response)
                        }
                    },
                );
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(tls), service)
                    .await;
            });
        }
    });
    let local = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/api/v1/orders", local.local_addr().unwrap());
    let (stop, done) = tokio::sync::oneshot::channel();
    let ui = dir.path().to_owned();
    let server =
        tokio::spawn(
            async move { relay::serve(local, &ui, peer, done, Duration::from_secs(2)).await },
        );
    let _ = tokio_rustls::rustls::crypto::ring::default_provider().install_default();
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    for expected in [1, 1, 1, 2, 3] {
        let response = client.get(&url).send().await.unwrap();
        assert_eq!(response.bytes().await.unwrap(), "ok");
        assert_eq!(counts.connections.load(Ordering::SeqCst), expected);
    }
    let response = client
        .post(&url)
        .header("content-type", "application/json")
        .body("{}")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(counts.writes.load(Ordering::SeqCst), 1);
    stop.send(()).unwrap();
    server.await.unwrap().unwrap();
    host.abort();
}

#[tokio::test]
async fn relay_shutdown_does_not_wait_for_a_silent_host() {
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::time::timeout;

    let dir = tempfile::tempdir().unwrap();
    let identity = tls::identity(dir.path()).unwrap();
    let host = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let peer = Peer {
        vps: None,
        address: host.local_addr().unwrap().to_string(),
        pin: identity.pin,
    };
    let local = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = local.local_addr().unwrap();
    let ui = dir.path().to_owned();
    let (stop, done) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        relay::serve(local, &ui, peer, done, Duration::from_millis(300)).await
    });
    let mut client = tokio::net::TcpStream::connect(address).await.unwrap();
    let request = format!(
        "POST /api/v1/orders/1/files HTTP/1.1\r\nHost: {address}\r\nContent-Type: application/octet-stream\r\nContent-Length: 1\r\n\r\nx"
    );
    client.write_all(request.as_bytes()).await.unwrap();
    let _silent_host = timeout(Duration::from_secs(3), async {
        let (socket, _) = host.accept().await.unwrap();
        let mut tls = identity.acceptor.accept(socket).await.unwrap();
        let mut bytes = vec![];
        while !bytes.ends_with(b"\r\n\r\nx") {
            bytes.push(tls.read_u8().await.unwrap());
        }
        assert!(bytes.starts_with(b"POST /api/v1/orders/1/files "));
        tls
    })
    .await
    .unwrap();
    stop.send(()).unwrap();
    timeout(Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn response_body_fails_when_the_host_falls_silent() {
    use axum::body::{Body, Bytes, to_bytes};
    use futures_util::{StreamExt, stream};
    use std::time::Duration;
    use tokio::time::{sleep, timeout};

    let silence = Duration::from_millis(250);
    let block = || Ok::<_, std::io::Error>(Bytes::from_static(b"x"));
    let paused = Body::from_stream(stream::iter([block()]).chain(stream::pending()));
    let mut data = relay::limit_silence(paused, silence).into_data_stream();
    assert_eq!(data.next().await.unwrap().unwrap(), "x");
    // Задержка до следующего чтения самим окном не расходует срок ответа хоста.
    sleep(silence).await;
    assert!(futures_util::poll!(data.next()).is_pending());
    let (error, events) =
        crate::support::capture(timeout(Duration::from_secs(3), data.next())).await;
    assert!(error.unwrap().unwrap().is_err());
    assert!(events.contains("Передача данных"), "{events}");

    let steady = Body::from_stream(stream::iter(0..5).then(move |_| async move {
        sleep(Duration::from_millis(100)).await;
        block()
    }));
    assert_eq!(
        to_bytes(relay::limit_silence(steady, silence), 16)
            .await
            .unwrap(),
        "xxxxx"
    );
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
            .unwrap()
            .with_attachments_dir(dir.path().into());
        let host = Host::start(&core, dir.path(), dir.path(), 0, true).await;
        assert!(host.is_err());
        mw_server::create_admin(&core, "admin", "Администратор", "тестовый-пароль")
            .await
            .unwrap();
        let host = Host::start(&core, dir.path(), dir.path(), 0, true)
            .await
            .unwrap();
        let peer = Peer {
            vps: None,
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
        // Прошивка через рабочее место уходит на хост и возвращается без преобразования.
        let client = core
            .create_client(
                &mw_core::Actor::unrestricted("Тест"),
                mw_core::NewClient {
                    full_name: "Клиент".into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let bytes = vec![0, 0xFE, 1, 0xFF];
        let req = Request::post(format!(
            "/api/v1/clients/{}/attachments?name=flash.bin",
            client.id
        ))
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/octet-stream")
        .body(Body::from(bytes.clone()))
        .unwrap();
        let response = relay::send(&peer, req).await.unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
        let body = axum::body::to_bytes(response.into_body(), 16384)
            .await
            .unwrap();
        let file: mw_core::Attachment = serde_json::from_slice(&body).unwrap();
        assert_eq!(file.client_id, Some(client.id));
        let req = Request::get(format!("/api/v1/attachments/{}/file", file.id))
            .header("authorization", format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        let response = relay::send(&peer, req).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()["content-type"],
            "application/octet-stream"
        );
        assert_eq!(
            axum::body::to_bytes(response.into_body(), 1024)
                .await
                .unwrap(),
            bytes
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
        let server = tokio::spawn(async move {
            relay::serve(local, &ui, local_peer, done, mw_api::REQUEST_TIMEOUT).await
        });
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
        vps: None,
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
    let key = hex::encode(peer.profile());
    settings.ports.insert("reserved".into(), 20667);
    settings.peer = Some(peer);
    settings.save(&data).unwrap();
    let client = crate::launch::start(&data, &ui).await.unwrap();
    let url = client.url.clone();
    let addr = url.strip_prefix("http://").unwrap().trim_end_matches('/');
    let port = addr.parse::<std::net::SocketAddr>().unwrap().port();
    assert!((20000..=29999).contains(&port), "{port}");
    assert!(![20666, 20667].contains(&port));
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
    // Старое рабочее место сохраняет свой адрес и данные окна.
    let outside = (30000..32768)
        .find(|port| std::net::TcpListener::bind(("127.0.0.1", *port)).is_ok())
        .unwrap();
    settings.ports.insert(key, outside);
    settings.save(&data).unwrap();
    let previous = crate::launch::start(&data, &ui).await.unwrap();
    assert_eq!(previous.url, format!("http://127.0.0.1:{outside}/"));
    previous.shutdown().await.unwrap();
    settings.peer = Some(other);
    settings.save(&data).unwrap();
    assert!(Settings::read(&data).is_err());
}

#[test]
fn an_inactive_workshop_requires_forgetting_its_old_pin_before_a_new_verification() {
    let a = Peer {
        vps: None,
        address: "192.168.10.2:8443".into(),
        pin: "A".repeat(64),
    };
    let b = Peer {
        vps: None,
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
            vps_relay: None,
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

async fn transfer_session(core: Core, data: &Path) -> (Arc<Network>, String) {
    mw_server::create_admin(&core, "admin", "Администратор", "тестовый-пароль")
        .await
        .unwrap();
    let net = Network::start(data, data, Some(core.clone()), Settings::default()).await;
    let token = core
        .login("admin", "тестовый-пароль", "проверка")
        .await
        .unwrap()
        .token;
    (net, token)
}

#[tokio::test]
async fn preparing_a_transfer_does_not_block_shutdown() {
    for (_, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap()
            .with_attachments_dir(data.path().into());
        let (net, token) = transfer_session(core, data.path()).await;
        let mut transfer = Box::pin(net.prepare_transfer(&token, out.path()));
        assert!(futures_util::poll!(&mut transfer).is_pending());
        tokio::time::timeout(std::time::Duration::from_secs(2), net.stop())
            .await
            .unwrap();
        assert!(net.change_mode().is_err());
        let (_, report) = transfer.await.unwrap();
        assert_eq!(report.orders, 0);
        assert!(net.change_mode().is_ok());
    }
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
        let (net, token) = transfer_session(core, data.path()).await;
        assert!(net.prepare_transfer("", out.path()).await.is_err());
        assert_eq!(std::fs::read_dir(out.path()).unwrap().count(), 0);
        let (folder, report) = net.prepare_transfer(&token, out.path()).await.unwrap();
        assert_eq!(report.orders, 0);
        Core::verify_transfer_package(Path::new(&folder))
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn work_folders_require_a_local_session_and_a_known_target() {
    for (_, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap()
            .with_attachments_dir(data.path().into());
        let net = Network::start(
            data.path(),
            data.path(),
            Some(core.clone()),
            Settings::default(),
        )
        .await;
        assert!(net.work_folder("", 1, "").await.is_err());
        let admin = mw_core::Actor::unrestricted(mw_api::OPEN_MODE_ACTOR);
        let id = core
            .create_order(
                &admin,
                mw_core::NewOrder {
                    client: mw_core::ClientRef::New(mw_core::NewClient {
                        full_name: "Тест".into(),
                        phones: vec![mw_core::ClientPhone {
                            phone: "79001111111".into(),
                            ..Default::default()
                        }],
                        ..Default::default()
                    }),
                    device_type: "Телефон".into(),
                    brand: "Тест".into(),
                    model: "Один".into(),
                    malfunction: "Не включается".into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap()
            .id;
        assert!(net.work_folder("недействительный", id, "").await.is_err());
        assert!(!data.path().join("attachments/workfiles").exists());
        let root = net.work_folder("", id, "").await.unwrap().unwrap();
        assert!(root.is_dir());
        std::fs::create_dir(root.join("Схемы")).unwrap();
        std::fs::write(root.join("файл"), b"file").unwrap();
        assert_eq!(
            net.work_folder("", id, "Схемы").await.unwrap(),
            Some(root.join("Схемы"))
        );
        for subfolder in ["../other", "Схемы/..", "файл", "/"] {
            assert!(
                net.work_folder("", id, subfolder).await.is_err(),
                "{subfolder}"
            );
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(data.path(), root.join("alias")).unwrap();
            assert!(net.work_folder("", id, "alias").await.is_err());
        }
        #[cfg(target_os = "macos")]
        {
            std::fs::create_dir(root.join("Example.app")).unwrap();
            assert!(net.work_folder("", id, "Example.app").await.is_err());
        }
        mw_server::create_admin(&core, "admin", "Администратор", "тестовый-пароль")
            .await
            .unwrap();
        assert!(net.work_folder("", id, "").await.is_err());
        let viewer = login_for_update(&core, "observer", &[Permission::ClientsView]).await;
        assert_eq!(net.work_folder(&viewer, id, "").await.unwrap(), None);
        let editor = login_for_update(&core, "editor", &[Permission::OrdersEdit]).await;
        assert_eq!(net.work_folder(&editor, id, "").await.unwrap(), Some(root));
        let switching = net.change_mode().unwrap();
        assert!(net.work_folder(&editor, id, "").await.is_err());
        drop(switching);
        net.state.lock().await.settings.peer = Some(Peer {
            vps: None,
            address: "127.0.0.1:1".into(),
            pin: "a".repeat(64),
        });
        assert!(net.work_folder(&editor, id, "").await.is_err());
    }
    let data = tempfile::tempdir().unwrap();
    let remote = Network::start(data.path(), data.path(), None, Settings::default()).await;
    assert_eq!(remote.work_folder("", 1, "").await.unwrap(), None);
}

#[tokio::test]
async fn vps_transfer_requires_a_session_and_rechecks_before_locking() {
    for (_, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap()
            .with_attachments_dir(data.path().into());
        let net = Network::start(
            data.path(),
            data.path(),
            Some(core.clone()),
            Settings::default(),
        )
        .await;
        assert!(net.vps_local(None, false).await.is_ok());
        assert_eq!(
            net.support_authorized_profile(None).await,
            Some(core.support_scope())
        );
        assert!(net.vps_local(None, true).await.is_err());
        mw_server::create_admin(&core, "admin", "Администратор", "тестовый-пароль")
            .await
            .unwrap();
        assert!(net.vps_local(None, false).await.is_err());
        let denied = login_for_update(&core, "roles", &[Permission::UsersManage]).await;
        assert_eq!(net.support_authorized_profile(None).await, None);
        assert_eq!(net.support_authorized_profile(Some(&denied)).await, None);
        assert!(net.vps_local(Some(&denied), true).await.is_err());
        let admin = core
            .login("admin", "тестовый-пароль", "настройка")
            .await
            .unwrap()
            .token;
        net.vps_local(Some(&admin), true).await.unwrap();
        let previous = core
            .login("admin", "тестовый-пароль", "настройка")
            .await
            .unwrap()
            .token;
        net.vps_access(Some(&previous), true, "").await.unwrap();
        core.logout(&previous).await.unwrap();
        assert!(net.vps_access(Some(&previous), true, "").await.is_err());
        assert!(net.reserve_vps(Some(&previous), true).await.is_err());
        assert_eq!(
            net.support_authorized_profile(Some(&admin)).await,
            Some(core.support_scope())
        );
        let _hold = net.reserve_vps(Some(&admin), true).await.unwrap();
        assert_eq!(net.support_authorized_profile(Some(&admin)).await, None);
        assert!(core.try_hold_api_access().is_err());
        assert!(net.change_mode().is_err());
    }
}

#[tokio::test]
async fn support_reports_the_socket_error_and_requested_port_before_substitution() {
    let active = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = active.local_addr().unwrap();
    let (port, details) = crate::support::capture(async {
        super::ports::find_free(std::net::Ipv4Addr::LOCALHOST, address.port(), &[], None)
    })
    .await;
    assert_eq!(port, None);
    assert!(
        details.contains("bind")
            && details.contains(&address.to_string())
            && details.contains("os error"),
        "{details}"
    );
}

#[tokio::test]
async fn support_reports_a_failed_tcp_connection_before_tls() {
    let address = TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .to_string();
    let (result, events) = crate::support::capture(tls::probe_chain(&address)).await;
    assert!(result.is_err());
    assert!(
        events.contains(&address) && events.contains("TCP"),
        "{events}"
    );
    assert!(!events.contains("сертификат просрочен"));
}

#[test]
fn vps_scope_must_be_a_single_valid_database_id() {
    let id = "11".repeat(16);
    let peer = Peer {
        address: "192.0.2.1:8443".into(),
        pin: "AB".repeat(32),
        vps: Some(Transport::Public {
            install_id: id,
            root: vec![],
        }),
    };
    let mut headers = axum::http::HeaderMap::new();
    let name = "x-mw-support-scope";
    assert!(peer.support_profile(&headers).is_none());
    headers.insert(name, "invalid".parse().unwrap());
    assert!(peer.support_profile(&headers).is_none());
    headers.insert(name, "ab".repeat(16).parse().unwrap());
    assert!(peer.support_profile(&headers).is_some());
    headers.append(name, "cd".repeat(16).parse().unwrap());
    assert!(peer.support_profile(&headers).is_none());
    let filtered = relay::response_headers(&headers, false);
    assert!(filtered.contains_key(name) && peer.support_profile(&filtered).is_none());
}

fn test_vps_acceptor(ca: &crate::vps::identity::Authority, now: i64) -> tokio_rustls::TlsAcceptor {
    use std::net::Ipv4Addr;
    use tokio_rustls::rustls::{
        ServerConfig,
        pki_types::{CertificateDer, PrivatePkcs8KeyDer},
    };
    let root = ca.der().unwrap();
    let key = rcgen::KeyPair::generate().unwrap();
    let csr = rcgen::CertificateParams::default()
        .serialize_request(&key)
        .unwrap();
    let cert = ca.issue(Ipv4Addr::LOCALHOST, now, csr.der()).unwrap();
    let config = ServerConfig::builder_with_provider(Arc::new(
        tokio_rustls::rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![CertificateDer::from(cert.der), CertificateDer::from(root)],
        PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
    )
    .unwrap();
    tokio_rustls::TlsAcceptor::from(Arc::new(config))
}

#[test]
fn host_certificate_is_created_once_without_leftovers() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workshop-tls.json");
    let first = tls::identity(dir.path()).unwrap();
    let data = std::fs::read(&path).unwrap();
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    }
    assert_eq!(tls::identity(dir.path()).unwrap().pin, first.pin);
    assert_eq!(std::fs::read(&path).unwrap(), data);
    std::fs::write(&path, []).unwrap();
    let error = tls::identity(dir.path()).err().unwrap();
    assert!(error.contains("workshop-tls.json"), "{error}");
    assert!(std::fs::read(path).unwrap().is_empty());
}

#[tokio::test]
async fn vps_pinned_root_outside_validity_period_reports_the_date() {
    use crate::vps::identity::Authority;
    use tokio_rustls::rustls::pki_types::UnixTime;
    let now = UnixTime::now().as_secs() as i64;
    for issued in [now - 3651 * 86_400, now + 86_400] {
        let root = Authority::generate(issued).unwrap().der().unwrap();
        let error = tls::connect_root("127.0.0.1:0", &root, &fingerprint(&root))
            .await
            .err()
            .unwrap();
        assert!(!identity_error(&error) && error.contains("дату"), "{error}");
        let wrong_pin = tls::connect_root("127.0.0.1:0", &root, "wrong")
            .await
            .err()
            .unwrap();
        assert_eq!(wrong_pin, CHANGED);
    }
}

#[tokio::test]
async fn vps_handshake_interruption_is_not_a_certificate_change() {
    use crate::vps::identity::Authority;
    use tokio_rustls::rustls::pki_types::UnixTime;

    let now = UnixTime::now().as_secs() as i64;
    let past = now - 400 * 86_400;
    let ca = Authority::generate(past).unwrap();
    let another = Authority::generate(now).unwrap();
    let root = ca.der().unwrap();
    let pin = fingerprint(&root);
    let mut failures = Vec::new();
    for issuer in [None, Some((&another, now)), Some((&ca, past))] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let peer = Peer {
            address: address.clone(),
            pin: pin.clone(),
            vps: Some(Transport::Public {
                install_id: "aa".repeat(16),
                root: root.clone(),
            }),
        };
        let acceptor = issuer.map(|(issuer, time)| test_vps_acceptor(issuer, time));
        let server = tokio::spawn(async move {
            for _ in 0..2 {
                let (socket, _) = listener.accept().await.unwrap();
                if let Some(acceptor) = &acceptor {
                    let _ = acceptor.accept(socket).await;
                }
            }
        });
        let error = tls::connect_root(&address, &root, &pin)
            .await
            .err()
            .unwrap();
        let issue = peer.check_public().await.unwrap_err();
        server.await.unwrap();
        assert_eq!(issue.stage, "tls");
        failures.push((identity_error(&error), error, issue.code));
    }
    assert_eq!(
        failures,
        vec![
            (false, "Проверьте соединение с мастерской".into(), "interrupted".into()),
            (true, CHANGED.into(), "verify".into()),
            (false, "Сертификат мастерской не действует на дату этого компьютера. Проверьте дату и сообщите администратору.".into(), "expired".into()),
        ]
    );
}

#[tokio::test]
async fn vps_workstation_separates_http_refusal_another_workshop_and_valid_identity() {
    use crate::vps::identity::Authority;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio_rustls::rustls::pki_types::UnixTime;
    let now = UnixTime::now().as_secs() as i64;
    let ca = Authority::generate(now).unwrap();
    let root = ca.der().unwrap();
    let acceptor = test_vps_acceptor(&ca, now);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let peer = Peer {
        address,
        pin: fingerprint(&root),
        vps: Some(Transport::Public {
            install_id: "aa".repeat(16),
            root,
        }),
    };
    let server = tokio::spawn(async move {
        for (code, id) in [("403 Forbidden", "bb"), ("200 OK", "bb"), ("200 OK", "aa")] {
            let (socket, _) = listener.accept().await.unwrap();
            let mut socket = acceptor.accept(socket).await.unwrap();
            let mut request = vec![];
            while !request.ends_with(b"\r\n\r\n") {
                request.push(socket.read_u8().await.unwrap());
            }
            assert!(
                !String::from_utf8_lossy(&request)
                    .to_lowercase()
                    .contains("authorization")
            );
            let body=serde_json::json!({"app":"mw","version":"0.2.2","api_version":mw_api::API_VERSION,"auth_required":true,
                "setup_required":false,"server_time":"2026-12-17T09:00:00","has_users":true,"vps_id":id.repeat(16)}).to_string();
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 {code}\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
        }
    });
    let refused = peer.check_public().await.unwrap_err();
    assert_eq!(refused.stage, "http");
    assert_eq!(refused.actual.as_deref(), Some("403"));
    let wrong = peer.check_public().await.unwrap_err();
    assert_eq!(wrong.stage, "identity");
    assert_eq!(wrong.expected, Some("aa".repeat(16)));
    assert_eq!(wrong.actual, Some("bb".repeat(16)));
    peer.check_public().await.unwrap();
    server.await.unwrap();
}

#[tokio::test]
async fn vps_rechecks_root_and_ip_for_every_new_tls_channel() {
    use crate::vps::identity::Authority;
    use std::net::Ipv4Addr;
    use tokio_rustls::{
        TlsAcceptor,
        rustls::{
            ServerConfig,
            pki_types::{CertificateDer, PrivatePkcs8KeyDer, UnixTime},
        },
    };
    let now = UnixTime::now().as_secs() as i64;
    let ca = Authority::generate(now).unwrap();
    let root = ca.der().unwrap();
    let pin = fingerprint(&root);
    for ip in [
        Ipv4Addr::LOCALHOST,
        Ipv4Addr::LOCALHOST,
        Ipv4Addr::new(192, 0, 2, 7),
    ] {
        let key = rcgen::KeyPair::generate().unwrap();
        let csr = rcgen::CertificateParams::default()
            .serialize_request(&key)
            .unwrap();
        let cert = ca.issue(ip, now, csr.der()).unwrap();
        let config = ServerConfig::builder_with_provider(Arc::new(
            tokio_rustls::rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![
                CertificateDer::from(cert.der),
                CertificateDer::from(root.clone()),
            ],
            PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
        )
        .unwrap();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let task = tokio::spawn(async move {
            let tls = TlsAcceptor::from(Arc::new(config));
            for _ in 0..2 {
                let (stream, _) = listener.accept().await.unwrap();
                let _ = tls.accept(stream).await;
            }
        });
        let (leaf, observed) = tls::probe_chain(&address).await.unwrap();
        assert_eq!(observed.as_ref(), Some(&root));
        assert_ne!(leaf, pin);
        assert!(tls::connect_root(&address, &root, &leaf).await.is_err());
        let (result, events) =
            crate::support::capture(tls::connect_root(&address, &root, &pin)).await;
        assert_eq!(result.is_ok(), ip.is_loopback());
        assert!(
            events.contains("TCP") && events.contains(&address),
            "{events}"
        );
        assert!(events.contains("TLS"), "{events}");
        if ip.is_loopback() {
            assert!(events.contains(&leaf), "{events}");
        } else {
            assert!(
                events.contains("192.0.2.7") || events.contains("NotValidForName"),
                "{events}"
            );
        }
        task.await.unwrap();
    }
}

/// Настоящий путь из установленного интерфейса через HTTP на loopback и TLS до хоста.
/// Превышение обычного лимита 1 МиБ разрешено только у чтения и предпросмотра.
#[tokio::test]
async fn stock_load_through_tls_workstation_respects_permissions_and_body_limits() {
    use serde_json::{Value, json};
    use std::time::Duration;
    for (_, db) in mw_db::testing::all_backends().await {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap()
            .with_attachments_dir(dir.path().into());
        mw_server::create_admin(&core, "admin", "Администратор", "тестовый-пароль")
            .await
            .unwrap();
        let reader = login_for_update(&core, "reader", &[Permission::StockView]).await;
        let writer = login_for_update(
            &core,
            "writer",
            &[Permission::StockView, Permission::StockCreate],
        )
        .await;
        let host = Host::start(&core, dir.path(), dir.path(), 0, true)
            .await
            .unwrap();
        let peer = Peer {
            vps: None,
            address: format!("127.0.0.1:{}", host.port),
            pin: host.pin.clone(),
        };
        let local = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/api/v1/stock/load", local.local_addr().unwrap());
        let (stop, done) = tokio::sync::oneshot::channel();
        let ui = dir.path().to_owned();
        let server = tokio::spawn(async move {
            relay::serve(local, &ui, peer, done, mw_api::REQUEST_TIMEOUT).await
        });
        let _ = tokio_rustls::rustls::crypto::ring::default_provider().install_default();
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap();
        let read = |token: &str| {
            client
                .post(format!("{base}/read?format=csv&delimiter=semicolon"))
                .bearer_auth(token)
                .header("content-type", "application/octet-stream")
        };
        let denied = read(&reader).body("Экран;12,50").send().await.unwrap();
        assert_eq!(denied.status(), StatusCode::FORBIDDEN);
        let csv = format!("Экран;12,50;{}", "x".repeat(1 << 20));
        let reply = read(&writer).body(csv).send().await.unwrap();
        assert_eq!(reply.status(), StatusCode::OK);
        let table: Value = serde_json::from_slice(&reply.bytes().await.unwrap()).unwrap();
        let cells = &table["rows"][0]["cells"];
        assert_eq!(cells[2]["text"].as_str().unwrap().len(), 1 << 20);
        let input = json!({
            "options":{"catalog":false,"stock":true,"supplier":"","use_price":true},
            "rows":[{"source_row":1,"name":cells[0]["text"],"price":cells[1]["text"]}]
        });
        let send = |path: &str| {
            client
                .post(format!("{base}/{path}"))
                .bearer_auth(&writer)
                .header("content-type", "application/json")
                .body(format!("{input}{}", " ".repeat(1 << 20)))
                .send()
        };
        let reply = send("preview").await.unwrap();
        assert_eq!(reply.status(), StatusCode::OK);
        let preview: Value = serde_json::from_slice(&reply.bytes().await.unwrap()).unwrap();
        assert_eq!(preview["rows"][0]["item_price"], 1250);
        let reply = send("apply").await.unwrap();
        assert_eq!(reply.status(), StatusCode::PAYLOAD_TOO_LARGE);
        let error: Value = serde_json::from_slice(&reply.bytes().await.unwrap()).unwrap();
        assert_eq!(error["code"], "bad_request");
        stop.send(()).unwrap();
        server.await.unwrap().unwrap();
        host.stop().await;
    }
}

#[tokio::test]
async fn thermal_relay_allows_only_a_manager_to_pair_and_keeps_printing_after_logout() {
    for (_, db) in mw_db::testing::all_backends().await {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap()
            .with_attachments_dir(dir.path().into());
        mw_server::create_admin(&core, "admin", "Администратор", "тестовый-пароль")
            .await
            .unwrap();
        let manager = login_for_update(
            &core,
            "manager",
            &[Permission::SettingsManage, Permission::LabelsManage],
        )
        .await;
        let operator = login_for_update(&core, "operator", &[Permission::LabelsPrint]).await;
        let host = Host::start(&core, dir.path(), dir.path(), 0, true)
            .await
            .unwrap();
        let peer = Peer {
            vps: None,
            address: format!("127.0.0.1:{}", host.port),
            pin: host.pin.clone(),
        };
        let local = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = local.local_addr().unwrap();
        let (stop, done) = tokio::sync::oneshot::channel();
        let ui = dir.path().to_owned();
        let server = tokio::spawn(async move {
            relay::serve(local, &ui, peer, done, mw_api::REQUEST_TIMEOUT).await
        });
        crate::print::thermal::check_remote_worker(
            &core,
            dir.path(),
            &format!("http://{address}/"),
            &manager,
            &operator,
        )
        .await;
        stop.send(()).unwrap();
        server.await.unwrap().unwrap();
        host.stop().await;
    }
}
