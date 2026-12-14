//! Для сетевых тестов слушаем только случайный порт на loopback.
//! Выбор интерфейса и границы подсети проверяем отдельно на вымышленных адресах.
use super::*;
use crate::network::lan::{Address, CustomCertificate, authority};
use axum::http::StatusCode;
use std::net::Ipv4Addr;
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;

#[test]
fn http_must_bind_one_present_private_address_and_use_a_separate_port() {
    let nic = if_addrs::Ifv4Addr {
        ip: Ipv4Addr::new(192, 168, 1, 150),
        netmask: Ipv4Addr::new(255, 255, 255, 128),
        prefixlen: 25,
        broadcast: None,
    };
    let config = Address {
        ip: nic.ip,
        port: 80,
    };
    let interfaces = std::slice::from_ref(&nic);
    assert_eq!(config.netmask(8443, interfaces).unwrap(), nic.netmask);
    assert_eq!(authority("192.168.1.150", 80, false), "192.168.1.150");
    assert_eq!(authority("192.168.1.150", 88, false), "192.168.1.150:88");
    for port in [0, 8443] {
        assert!(
            Address { port, ..config }
                .netmask(8443, interfaces)
                .is_err()
        );
    }
    assert!(config.netmask(8443, &[]).is_err());
    for ip in ["0.0.0.0", "127.0.0.1", "169.254.1.2", "203.0.113.1"] {
        let ip = ip.parse().unwrap();
        let other = if_addrs::Ifv4Addr { ip, ..nic.clone() };
        assert!(Address { ip, ..config }.netmask(8443, &[other]).is_err());
    }
    assert!(config.allows_peer(nic.netmask, [192, 168, 1, 140].into()));
    for peer in [
        [192, 168, 1, 30],
        [10, 0, 0, 2],
        [127, 0, 0, 1],
        [203, 0, 113, 1],
    ] {
        assert!(!config.allows_peer(nic.netmask, peer.into()));
    }
}

#[tokio::test]
async fn only_signed_in_managers_can_change_http_on_an_active_host() {
    for (_, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let net = Network::start(
            data.path(),
            data.path(),
            Some(core.clone()),
            Settings::default(),
        )
        .await;
        let token = login_for_update(
            &core,
            "chief",
            &[Permission::SettingsManage, Permission::UsersManage],
        )
        .await;
        let denied = login_for_update(&core, "operator", &[Permission::SettingsManage]).await;
        assert!(net.configure_http(&token, None).await.is_err());
        let host = Host::start(&core, data.path(), data.path(), 0, true)
            .await
            .unwrap();
        net.state.lock().await.host = Some(host);
        for bad in ["", "неверный", &denied] {
            assert!(net.configure_http(bad, None).await.is_err());
        }
        let config = LanHttp {
            ip: Ipv4Addr::LOCALHOST,
            port: 80,
            photos_only: false,
        };
        assert!(net.configure_http(&token, Some(config)).await.is_err());
        let replacement = core.reserve_replacement().unwrap();
        assert!(net.configure_http(&token, None).await.is_err());
        drop(replacement);
        assert!(matches!(
            net.configure_http(&token, None).await,
            Ok(Status::Host { http: None, .. })
        ));
        assert!(!data.path().join(FILE).exists());
        net.stop().await;
    }
}

async fn start_http(host: &mut Host, core: &Core, photos_only: bool) -> LanHttp {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let ready = PreparedPhone::plain(listener, Ipv4Addr::BROADCAST, photos_only).unwrap();
    host.attach(core, ready);
    host.http_config().unwrap()
}

#[tokio::test]
async fn photo_port_accepts_only_camera_exchange_and_upload_and_keeps_https_alive() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    for (_, db) in mw_db::testing::all_backends().await {
        let dir = tempfile::tempdir().unwrap();
        let ui = dir.path().join("ui");
        std::fs::create_dir(&ui).unwrap();
        std::fs::write(ui.join("index.html"), "<title>MyWork</title>").unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap()
            .with_attachments_dir(dir.path().into());
        mw_server::create_admin(&core, "admin", "Администратор", "тестовый-пароль")
            .await
            .unwrap();
        let owner = core
            .login("admin", "тестовый-пароль", "Приём")
            .await
            .unwrap()
            .token;
        let mut host = Host::start(&core, dir.path(), &ui, 0, true).await.unwrap();
        let peer = Peer {
            vps: None,
            address: format!("127.0.0.1:{}", host.port),
            pin: host.pin.clone(),
        };
        assert!(host.http_config().is_none());
        let http = start_http(&mut host, &core, true).await;
        let base = format!("http://{}:{}", http.ip, http.port);
        let _ = tokio_rustls::rustls::crypto::ring::default_provider().install_default();
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let response = client.get(format!("{base}/capture")).send().await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        for path in [
            "/orders",
            "/pair",
            "/api/v1/auth/me",
            "/api/v1/orders",
            "/api/v1/orders/events",
        ] {
            let response = client
                .get(format!("{base}{path}"))
                .bearer_auth(&owner)
                .send()
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
        }
        let post = |path: &str| {
            client
                .post(format!("{base}/api/v1/{path}"))
                .header("origin", &base)
                .header("content-type", "application/json")
        };
        for path in [
            "auth/login",
            "mobile/login",
            "mobile/tickets",
            "mobile/status",
        ] {
            assert_eq!(
                post(path)
                    .bearer_auth(&owner)
                    .body("{}")
                    .send()
                    .await
                    .unwrap()
                    .status(),
                StatusCode::FORBIDDEN
            );
        }
        let ticket = core
            .issue_mobile_ticket(
                &owner,
                mw_core::MobileTarget::Draft {
                    draft_key: "test".into(),
                },
            )
            .await
            .unwrap();
        let payload = serde_json::json!({"code":ticket.code}).to_string();
        let opened = post("mobile/camera").body(payload).send().await.unwrap();
        assert_eq!(opened.status(), StatusCode::OK);
        let camera: mw_core::MobileCamera =
            serde_json::from_slice(&opened.bytes().await.unwrap()).unwrap();
        let upload = |mime: &str| {
            client
                .post(format!("{base}/api/v1/mobile/photos"))
                .header("origin", &base)
                .header("content-type", mime)
                .bearer_auth(&camera.token)
        };
        assert_eq!(
            upload("multipart/form-data").send().await.unwrap().status(),
            StatusCode::UNSUPPORTED_MEDIA_TYPE
        );
        let png = STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=").unwrap();
        let photo = upload("application/octet-stream")
            .body(png)
            .send()
            .await
            .unwrap();
        assert_eq!(photo.status(), StatusCode::CREATED);
        core.revoke_mobile_ticket(&owner, &ticket.code)
            .await
            .unwrap();
        assert_eq!(
            upload("application/octet-stream")
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::UNAUTHORIZED
        );

        host.stop_phone().await;
        assert!(TcpStream::connect((http.ip, http.port)).await.is_err());
        relay::verify(&peer).await.unwrap();
        let http = start_http(&mut host, &core, false).await;
        let base = format!("http://{}:{}", http.ip, http.port);
        let me = format!("{base}/api/v1/auth/me");
        assert_eq!(
            client.get(&me).send().await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        let response = client
            .get(&me)
            .bearer_auth(&owner)
            .header("origin", &base)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        for (header, value) in [
            ("origin", "http://example.test"),
            ("origin", "null"),
            ("host", "example.test"),
            ("x-forwarded-for", "127.0.0.1"),
        ] {
            let denied = client
                .get(&me)
                .bearer_auth(&owner)
                .header(header, value)
                .send()
                .await
                .unwrap();
            assert_eq!(denied.status(), StatusCode::FORBIDDEN);
            assert!(!denied.headers().contains_key("access-control-allow-origin"));
        }
        let preflight = client
            .request(reqwest::Method::OPTIONS, &me)
            .header("origin", "http://example.test")
            .header("access-control-request-method", "POST")
            .send()
            .await
            .unwrap();
        assert_eq!(preflight.status(), StatusCode::FORBIDDEN);
        assert!(
            !preflight
                .headers()
                .contains_key("access-control-allow-origin")
        );
        let events = "/api/v1/orders/events";
        let ticket = client
            .post(format!("{base}{events}"))
            .bearer_auth(&owner)
            .header("origin", &base)
            .header("content-type", "application/json")
            .send()
            .await
            .unwrap();
        let ticket: String = serde_json::from_slice(&ticket.bytes().await.unwrap()).unwrap();
        use futures_util::StreamExt;
        use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};
        let upgrade = |origin: &str| {
            let mut req = format!("ws://{}:{}{events}", http.ip, http.port)
                .into_client_request()
                .unwrap();
            req.headers_mut()
                .insert("sec-websocket-protocol", ticket.parse().unwrap());
            req.headers_mut().insert("origin", origin.parse().unwrap());
            tokio_tungstenite::connect_async(req)
        };
        assert!(upgrade("https://example.test").await.is_err());
        let (mut socket, _) = upgrade(&base).await.unwrap();
        let limit = Duration::from_secs(5);
        assert_eq!(
            timeout(limit, socket.next())
                .await
                .unwrap()
                .unwrap()
                .unwrap(),
            Message::text("ready")
        );
        timeout(limit, host.stop()).await.unwrap();
        assert!(matches!(
            timeout(limit, socket.next()).await.unwrap(),
            None | Some(Err(_)) | Some(Ok(Message::Close(_)))
        ));
        assert!(TcpStream::connect((http.ip, http.port)).await.is_err());
        // ОС может сразу отдать освободившийся порт другому тесту.
        // Проверяем именно остановленный хост по закреплённому сертификату.
        assert!(relay::verify(&peer).await.is_err());
    }
}

#[test]
fn phone_https_is_the_only_saved_phone_mode_and_old_settings_still_load() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    std::fs::write(&path, br#"{"host":8443}"#).unwrap();
    let mut settings = Settings::read(dir.path()).unwrap();
    assert!(settings.phone.is_none());
    let phone = PhoneHttps {
        ip: Ipv4Addr::new(192, 168, 10, 10),
        port: 9443,
        custom: None,
    };
    settings.phone = Some(phone.clone());
    settings.save(dir.path()).unwrap();
    assert!(Settings::read(dir.path()).unwrap().phone == Some(phone));
    assert!(!std::fs::read_to_string(path).unwrap().contains("http"));
}

#[tokio::test]
async fn phone_https_keeps_desktop_pin_and_exports_only_public_root_to_a_new_file() {
    for (_, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let owner = login_for_update(
            &core,
            "chief",
            &[Permission::SettingsManage, Permission::UsersManage],
        )
        .await;
        let net = Network::start(
            data.path(),
            data.path(),
            Some(core.clone()),
            Settings::default(),
        )
        .await;
        let mut host = Host::start(&core, data.path(), data.path(), 0, true)
            .await
            .unwrap();
        let pin = host.pin.clone();
        let ip = Ipv4Addr::new(192, 168, 0, 10);
        let identity = phone_tls::identity(data.path(), ip, core.now_utc()).unwrap();
        let der = identity.certificate.clone();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let ready =
            PreparedPhone::secure(listener, Ipv4Addr::BROADCAST, identity, ip.to_string()).unwrap();
        host.attach(&core, ready);
        assert_eq!(pin, host.pin);
        net.state.lock().await.host = Some(host);
        assert!(net.export_phone_ca("неверный", out.path()).await.is_err());
        let name = net.export_phone_ca(&owner, out.path()).await.unwrap();
        let cert = std::fs::read(out.path().join(&name)).unwrap();
        assert_eq!(cert, der);
        // Телефон доверяет только тому, что пользователь получил из экспорта.
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio_rustls::TlsConnector;
        use tokio_rustls::rustls::{
            ClientConfig, RootCertStore, crypto::ring::default_provider, pki_types::ServerName,
        };
        let mut roots = RootCertStore::empty();
        roots.add(cert.clone().into()).unwrap();
        let client = ClientConfig::builder_with_provider(Arc::new(default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        timeout(Duration::from_secs(5), async {
            let tcp = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.unwrap();
            let mut tls = TlsConnector::from(Arc::new(client))
                .connect(ServerName::from(ip), tcp).await.unwrap();
            let request = format!("GET /api/v1/auth/me HTTP/1.1\r\nHost: {ip}:{port}\r\nOrigin: https://{ip}:{port}\r\nConnection: close\r\n\r\n");
            tls.write_all(request.as_bytes()).await.unwrap();
            let mut status = [0; 12];
            tls.read_exact(&mut status).await.unwrap();
            assert_eq!(&status, b"HTTP/1.1 401");
        }).await.unwrap();
        let hash = hex::encode_upper(Sha256::digest(&cert));
        assert_eq!(name, format!("MyWork-{}.cer", &hash[..12]));
        assert!(net.export_phone_ca(&owner, out.path()).await.is_err());
        let state = net.state.lock().await;
        let Status::Host {
            phone: Some(phone),
            http: None,
            ..
        } = state.status()
        else {
            panic!()
        };
        assert_eq!(phone.fingerprint, Some(hash));
        drop(state);
        assert!(
            net.configure_http(
                &owner,
                Some(LanHttp {
                    ip,
                    port: 80,
                    photos_only: true
                })
            )
            .await
            .is_err()
        );
        assert!(matches!(
            net.configure_https(&owner, None).await,
            Ok(Status::Host { phone: None, .. })
        ));
        assert!(
            TcpStream::connect((Ipv4Addr::LOCALHOST, port))
                .await
                .is_err()
        );
        assert!(net.export_phone_ca(&owner, out.path()).await.is_err());
        net.stop().await;
    }
}

#[test]
fn own_certificate_uses_a_hostname_or_the_interface_ip_but_never_an_arbitrary_url() {
    let custom = |name: &str| PhoneHttps {
        ip: Ipv4Addr::new(192, 168, 0, 10),
        port: 9443,
        custom: Some(CustomCertificate {
            hostname: name.into(),
            chain: "cert.pem".into(),
            key: "key.pem".into(),
        }),
    };
    assert_eq!(custom("Shop.example").hostname().unwrap(), "shop.example");
    assert_eq!(custom("").hostname().unwrap(), "192.168.0.10");
    for name in [
        "localhost",
        "a.localhost",
        "127.0.0.1",
        "10.0.0.1",
        "https://shop.example",
        "shop.example:443",
        "user@shop.example",
        "shop.example/foo",
        "shop.example#secret",
        "a b",
        "*.example",
    ] {
        assert!(custom(name).hostname().is_err(), "{name}");
    }
}

#[tokio::test]
async fn bad_phone_configuration_leaves_no_partially_started_host_or_saved_settings() {
    for (_, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let token = login_for_update(
            &core,
            "chief",
            &[Permission::SettingsManage, Permission::UsersManage],
        )
        .await;
        let net = Network::start(data.path(), data.path(), Some(core), Settings::default()).await;
        let ip = Ipv4Addr::LOCALHOST;
        let first = LanHttp {
            ip,
            port: 80,
            photos_only: true,
        };
        let second = PhoneHttps {
            ip,
            port: 9443,
            custom: None,
        };
        assert!(
            net.configure_host(&token, Some(8443), Some(first), Some(second))
                .await
                .is_err()
        );
        // Даже при конфликте основного порта ошибку адреса нужно выявить до запуска хоста.
        let reserved = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = reserved.local_addr().unwrap().port();
        assert!(
            matches!(net.configure_host(&token, Some(port), Some(first), None).await,
            Err(e) if e.contains("IPv4"))
        );
        assert!(!data.path().join("workshop-tls.json").exists());
        assert!(!data.path().join(FILE).exists());
        assert_eq!(net.update_mode().await, UpdateMode::Local);
    }
}

#[tokio::test]
async fn dropped_host_stops_both_ports_even_if_mode_change_is_cancelled() {
    for (_, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        mw_server::create_admin(&core, "chief", "Администратор", "тестовый-пароль")
            .await
            .unwrap();
        let mut host = Host::start(&core, data.path(), data.path(), 0, true)
            .await
            .unwrap();
        let http = start_http(&mut host, &core, true).await;
        let port = host.port;
        drop(host);
        // На Windows отказ в соединении с закрытым портом может занять несколько
        // секунд. Проверяем, что оба порта можно снова занять после остановки.
        let rebind = |port| async move {
            loop {
                match TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
                    Ok(listener) => return listener,
                    Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                        tokio::time::sleep(Duration::from_millis(25)).await;
                    }
                    Err(e) => panic!("Не удалось занять порт {port}: {e}"),
                }
            }
        };
        let (_desktop, _phone) = timeout(Duration::from_secs(2), async {
            tokio::join!(rebind(port), rebind(http.port))
        })
        .await
        .expect("Порты хоста не освободились");
    }
}
