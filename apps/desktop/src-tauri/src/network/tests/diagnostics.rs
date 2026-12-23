//! Настоящий HTTPS только на loopback, роли адаптера и отправителя вымышлены.
use super::{login_for_update, *};
use crate::network::diagnostics::Subnet;
use axum::http::StatusCode;
use chrono::Duration;
use mw_core::{Actor, DiagnosticDecision, DiagnosticFilter, DiagnosticSource, FixedClock};
use pcd::{
    Order, Uuid,
    delivery::{
        Destination, PendingSend, ReceiptStatus, Transport as _, Workshop, inspect_loopback,
        prepare, wire::*,
    },
    report::SavedRevision,
};
use std::net::{Ipv4Addr, SocketAddr};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const BYTES: &[u8] =
    include_bytes!("../../../../../pc-diagnostics/tests/fixtures/v1/03-keyboard.mwdiag");
const LAN: Ipv4Addr = Ipv4Addr::new(192, 168, 248, 19);
const MASK: Ipv4Addr = Ipv4Addr::new(255, 255, 255, 0);

fn local(host: &Host) -> SocketAddr {
    (Ipv4Addr::LOCALHOST, host.port).into()
}
fn chosen(host: &Host) -> SocketAddr {
    (LAN, host.port).into()
}
fn enable(host: &Host) {
    host.diagnostics
        .configure(Some(Subnet::isolated(LAN, MASK)));
}

async fn start(core: &Core, dir: &Path) -> Host {
    login_for_update(
        core,
        "мастер",
        &[Permission::UsersManage, Permission::SettingsManage],
    )
    .await;
    Host::start(core, dir, dir, 0, true).await.unwrap()
}

fn queued(dir: &Path, addr: SocketAddr, order_id: i64) -> PendingSend {
    let path = dir.join("Тест.mwdiag");
    std::fs::write(&path, BYTES).unwrap();
    prepare(
        SavedRevision::open(&path).unwrap(),
        Destination {
            workshop: Workshop::manual(&addr.to_string()).unwrap(),
            target_order: Order::Number(order_id.to_string()),
        },
    )
    .unwrap()
}

fn payload(item: &PendingSend) -> Vec<u8> {
    let mut data = Submission {
        report: Descriptor {
            key: item.snapshot.key,
            sha256: item.snapshot.sha256,
            target_order: item.target.target_order.clone(),
            stage: item.stage,
        },
        offer: Offer::current(),
        size: BYTES.len() as u64,
    }
    .prefix()
    .unwrap();
    data.extend_from_slice(BYTES);
    data
}

async fn raw(
    host: &Host,
    path: &str,
    mime: &str,
    headers: &str,
    bytes: &[u8],
    len: usize,
) -> (StatusCode, Vec<u8>) {
    let mut connection = tls::connect(&local(host).to_string(), &host.pin)
        .await
        .unwrap();
    let head = format!(
        "POST {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Type: {mime}\r\n{headers}Content-Length: {len}\r\n\r\n",
        chosen(host)
    );
    connection.write_all(head.as_bytes()).await.unwrap();
    if !bytes.is_empty() {
        connection.write_all(bytes).await.unwrap();
    }
    let mut response = vec![];
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        connection.read_to_end(&mut response),
    )
    .await
    .unwrap();
    if let Err(e) = result {
        assert!(matches!(
            e.kind(),
            std::io::ErrorKind::UnexpectedEof | std::io::ErrorKind::ConnectionReset
        ));
    }
    let end = response.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
    let headers = std::str::from_utf8(&response[..end])
        .unwrap()
        .to_lowercase();
    assert!(!headers.contains("set-cookie"));
    assert!(!headers.contains("access-control-allow-origin"));
    assert!(headers.contains("cache-control: no-store"));
    (
        StatusCode::from_bytes(&response[9..12]).unwrap(),
        response[end..].to_vec(),
    )
}

async fn offer(host: &Host) -> Grant {
    let data = serde_json::to_vec(&Offer::current()).unwrap();
    let (code, body) = raw(host, OFFER, "application/json", "", &data, data.len()).await;
    assert_eq!(code, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let grant: Grant = serde_json::from_slice(&body).unwrap();
    assert!(grant.valid());
    grant
}

async fn submit(host: &Host, grant: Grant, bytes: &[u8]) -> (StatusCode, Vec<u8>) {
    raw(
        host,
        UPLOAD,
        "application/octet-stream",
        &format!("{GRANT_HEADER}: {}\r\n", grant.id),
        bytes,
        bytes.len(),
    )
    .await
}

async fn card(core: &Core, admin: &Actor) -> i64 {
    core.create_order(
        admin,
        mw_core::NewOrder {
            client: mw_core::ClientRef::New(mw_core::NewClient {
                full_name: "Тест".into(),
                phones: vec![mw_core::ClientPhone {
                    phone: "79001111111".into(),
                    ..Default::default()
                }],
                ..Default::default()
            }),
            device_type: "Ноутбук".into(),
            brand: "Тест".into(),
            model: "Стенд".into(),
            malfunction: "Клавиатура".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap()
    .id
}

#[tokio::test]
async fn diagnostics_receiver_recovers_lost_reply_and_reconciles_file() {
    for (_, db) in mw_db::testing::all_backends().await {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let host = start(&core, dir.path()).await;
        let admin = Actor::unrestricted("Тест");
        let order = card(&core, &admin).await;
        let item = queued(dir.path(), chosen(&host), order);
        let target = chosen(&host);
        let endpoint = local(&host);
        let recipient = tokio::task::spawn_blocking(move || inspect_loopback(target, endpoint))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(recipient.fingerprint(), host.pin);
        assert_eq!(recipient.code(), code(&host.pin));
        let client = recipient.clone();
        let pending = item.clone();
        let disabled = tokio::task::spawn_blocking(move || client.send(&pending))
            .await
            .unwrap();
        assert!(matches!(
            disabled,
            Err(pcd::delivery::DeliveryError::Denied)
        ));
        enable(&host);
        // Первая передача записана. Отправитель не сохранил ответ.
        let grant = offer(&host).await;
        let archive = payload(&item);
        let (status, response) = submit(&host, grant, &archive).await;
        assert_eq!(status, StatusCode::OK);
        let remote: Reply = serde_json::from_slice(&response).unwrap();
        assert_eq!(remote.status, ReceiptStatus::PendingReview);
        assert_eq!(
            submit(&host, grant, &archive).await.0,
            StatusCode::FORBIDDEN
        );
        let client = recipient.clone();
        let retry = tokio::task::spawn_blocking(move || client.send(&item))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(remote.id, retry.id);
        let manual = core
            .import_diagnostic(&admin, Some(order), BYTES.to_vec())
            .await
            .unwrap();
        let incoming = core
            .diagnostics(&admin, DiagnosticFilter::default())
            .await
            .unwrap();
        assert_eq!(incoming.total, 1);
        assert_eq!(incoming.items[0].receipt.id, manual.id);
        assert_eq!(incoming.items[0].receipt.source, DiagnosticSource::Lan);
        assert_eq!(
            core.diagnostic_original(&admin, manual.id).await.unwrap(),
            BYTES
        );
        let view = core
            .diagnostic_target(&admin, manual.id, Some(order))
            .await
            .unwrap();
        core.decide_diagnostic(
            &admin,
            manual.id,
            DiagnosticDecision::Accept {
                order_id: order,
                order_version: view.selected.unwrap().version,
                version: view.receipt.version,
                note: "Проверено".into(),
                reviewed: view.warnings,
            },
        )
        .await
        .unwrap();
        let reply = tokio::task::spawn_blocking(move || recipient.status(&retry))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(reply.status, ReceiptStatus::Accepted);
        assert_eq!(reply.id, remote.id);
        let mut wrong = reply.proof();
        wrong.id = Uuid::new_v4();
        let json = serde_json::to_vec(&wrong).unwrap();
        let (status, body) = raw(&host, STATUS, "application/json", "", &json, json.len()).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(
            serde_json::from_slice::<Failure>(&body).unwrap().error,
            Rejection::Unknown
        );
        let old = offer(&host).await;
        host.stop().await;
        let next = Host::start(&core, dir.path(), dir.path(), endpoint.port(), true)
            .await
            .unwrap();
        enable(&next);
        assert_eq!(submit(&next, old, &archive).await.0, StatusCode::FORBIDDEN);
        let (code, body) = submit(&next, offer(&next).await, &archive).await;
        assert_eq!(code, StatusCode::OK);
        assert_eq!(
            serde_json::from_slice::<Reply>(&body).unwrap().id,
            remote.id
        );
        next.stop().await;
    }
}

#[tokio::test]
async fn checks_before_body_revocation_expiration_and_database_change() {
    for (_, db) in mw_db::testing::all_backends().await {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(FixedClock::new("2026-12-14T12:00:00Z".parse().unwrap()));
        let core = Core::open(db, clock.clone(), "UTC").await.unwrap();
        let host = start(&core, dir.path()).await;
        enable(&host);
        let payload = payload(&queued(dir.path(), chosen(&host), 23));
        for (path, mime, extra, size) in [
            (OFFER, "text/plain", "", 50),
            (OFFER, "application/json", "", MAX_METADATA + 1),
            (
                OFFER,
                "application/json",
                "Origin: http://example.test\r\n",
                20,
            ),
            (OFFER, "application/json", "Cookie: session=none\r\n", 20),
            (
                OFFER,
                "application/json",
                "Authorization: Bearer none\r\n",
                20,
            ),
            (OFFER, "application/json", "Content-Encoding: gzip\r\n", 20),
            (
                OFFER,
                "application/json",
                "X-Forwarded-For: 192.168.248.7\r\n",
                20,
            ),
            (UPLOAD, "application/octet-stream", "", MAX_UPLOAD),
            (UPLOAD, "application/octet-stream", "", MAX_UPLOAD + 1),
        ] {
            // Длина заявлена, байты ещё не отправлены. Отказ должен прийти сразу.
            let (code, _) = raw(&host, path, mime, extra, &[], size).await;
            assert!(code.is_client_error(), "{code} {extra}");
        }
        let mut unsupported = Offer::current();
        unsupported.protocol += 1;
        let data = serde_json::to_vec(&unsupported).unwrap();
        let (_, body) = raw(&host, OFFER, "application/json", "", &data, data.len()).await;
        assert_eq!(
            serde_json::from_slice::<Failure>(&body).unwrap().error,
            Rejection::Version
        );
        let expired = offer(&host).await;
        clock.advance(Duration::seconds(120));
        assert_eq!(
            submit(&host, expired, &payload).await.0,
            StatusCode::FORBIDDEN
        );
        let revoked = offer(&host).await;
        host.diagnostics.configure(None);
        enable(&host);
        assert_eq!(
            submit(&host, revoked, &payload).await.0,
            StatusCode::FORBIDDEN
        );
        let grant = offer(&host).await;
        let access = core.reserve_replacement().unwrap();
        let (_, busy) = submit(&host, grant, &payload).await;
        assert_eq!(
            serde_json::from_slice::<Failure>(&busy).unwrap().error,
            Rejection::Busy
        );
        drop(access);
        let malformed = offer(&host).await;
        assert!(
            submit(&host, malformed, b"not a report")
                .await
                .0
                .is_client_error()
        );
        assert_eq!(
            submit(&host, malformed, &payload).await.0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            core.diagnostics(&Actor::unrestricted("Тест"), Default::default())
                .await
                .unwrap()
                .total,
            0
        );
        host.stop().await;
    }
}

#[tokio::test]
async fn only_main_https_accepts_diagnostics() {
    let _ = tokio_rustls::rustls::crypto::ring::default_provider().install_default();
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .unwrap();
    for (_, db) in mw_db::testing::all_backends().await {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let mut host = start(&core, dir.path()).await;
        enable(&host);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        host.attach(
            &core,
            PreparedPhone::plain(listener, Ipv4Addr::BROADCAST, false).unwrap(),
        );
        for path in [OFFER, UPLOAD, STATUS] {
            let reply = client
                .post(format!("http://127.0.0.1:{port}{path}"))
                .header("Content-Type", "application/json")
                .body(serde_json::to_vec(&Offer::current()).unwrap())
                .send()
                .await
                .unwrap();
            assert!(!reply.status().is_success());
        }
        assert!(offer(&host).await.valid());
        host.stop().await;
    }
}

#[test]
fn adapter_is_exact_and_mask_changes_disable_it() {
    let mut nic = if_addrs::Ifv4Addr {
        ip: LAN,
        netmask: MASK,
        prefixlen: 24,
        broadcast: None,
    };
    let scope = Subnet::find(LAN, std::slice::from_ref(&nic)).unwrap();
    assert!(scope.allows(LAN, Ipv4Addr::new(192, 168, 248, 7)));
    for ip in [
        Ipv4Addr::LOCALHOST,
        Ipv4Addr::new(192, 168, 249, 7),
        Ipv4Addr::new(203, 0, 113, 3),
    ] {
        assert!(!scope.allows(LAN, ip));
        assert!(!scope.allows(ip, LAN));
    }
    assert!(scope.present(std::slice::from_ref(&nic)));
    nic.netmask = Ipv4Addr::new(255, 255, 255, 128);
    assert!(!scope.present(std::slice::from_ref(&nic)));
    assert!(Subnet::find(Ipv4Addr::LOCALHOST, &[]).is_none());
    nic.netmask = Ipv4Addr::new(255, 0, 255, 0);
    assert!(Subnet::find(LAN, &[nic]).is_none());
}

#[tokio::test]
async fn at_most_two_uploads_recheck_service_before_accepting_the_rest() {
    for (_, db) in mw_db::testing::all_backends().await {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let host = start(&core, dir.path()).await;
        enable(&host);
        let payload = payload(&queued(dir.path(), chosen(&host), 23));
        let mut uploads = Vec::new();
        for _ in 0..2 {
            let grant = offer(&host).await;
            let mut connection = tls::connect(&local(&host).to_string(), &host.pin)
                .await
                .unwrap();
            let header = format!(
                "POST {UPLOAD} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\nContent-Type: application/octet-stream\r\n{GRANT_HEADER}: {}\r\nContent-Length: {}\r\n\r\n",
                chosen(&host),
                grant.id,
                payload.len()
            );
            connection.write_all(header.as_bytes()).await.unwrap();
            connection.write_all(&payload[..1]).await.unwrap();
            uploads.push(connection);
        }
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while host.diagnostics.available() != 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let (status, response) = submit(&host, offer(&host).await, &payload).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(
            serde_json::from_slice::<Failure>(&response).unwrap().error,
            Rejection::Busy
        );
        host.diagnostics.configure(None);
        enable(&host);
        for mut connection in uploads {
            let _ = connection.write_all(&payload[1..]).await;
            let mut buf = vec![];
            let _ = tokio::time::timeout(
                std::time::Duration::from_secs(3),
                connection.read_to_end(&mut buf),
            )
            .await
            .unwrap();
            assert!(!buf.starts_with(b"HTTP/1.1 200"));
        }
        assert_eq!(
            core.diagnostics(&Actor::unrestricted("Тест"), Default::default())
                .await
                .unwrap()
                .total,
            0
        );
        assert_eq!(host.diagnostics.available(), 2);
        host.stop().await;
    }
}

#[path = "diagnostics/page.rs"]
mod diagnostics_page;

#[path = "diagnostics/settings.rs"]
mod diagnostics_settings;
