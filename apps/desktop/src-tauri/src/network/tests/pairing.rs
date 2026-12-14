//! Два рабочих места с отдельными настройками и настоящим TLS на loopback.
use super::*;
use crate::network::pairing;
use axum::{body::Body, http::Request};
use chrono::Duration;
use mw_core::FixedClock;

async fn start_host(core: &Core, path: &Path) -> (Arc<Network>, String, Peer) {
    let net = Network::start(path, path, Some(core.clone()), Settings::default()).await;
    let token = login_for_update(
        core,
        "manager",
        &[Permission::SettingsManage, Permission::UsersManage],
    )
    .await;
    let host = Host::start(core, path, path, 0, true).await.unwrap();
    let peer = Peer {
        vps: None,
        address: format!("127.0.0.1:{}", host.port),
        pin: host.pin.clone(),
    };
    net.state.lock().await.host = Some(host);
    (net, token, peer)
}

fn post(bytes: Vec<u8>) -> Request<Body> {
    Request::post("/desktop-pairing/v1")
        .header("content-type", "application/octet-stream")
        .body(Body::from(bytes))
        .unwrap()
}

#[tokio::test]
async fn dormant_desktop_endpoint_refuses_proofs_without_issuing_a_session() {
    for (_, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let (host, _, peer) = start_host(&core, data.path()).await;
        let response = relay::send(&peer, post(vec![0; 33])).await.unwrap();
        assert_eq!(response.status(), StatusCode::GONE);
        let req = Request::get("/api/v1/auth/me").body(Body::empty()).unwrap();
        assert_eq!(
            relay::send(&peer, req).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        host.stop().await;
    }
}

#[tokio::test]
async fn only_a_local_manager_with_an_active_host_can_issue_watch_or_revoke() {
    for (_, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let (host, token, peer) = start_host(&core, data.path()).await;
        let users = login_for_update(&core, "users", &[Permission::UsersManage]).await;
        let settings = login_for_update(&core, "settings", &[Permission::SettingsManage]).await;
        let ticket = host.start_pairing(&token).await.unwrap();
        assert_eq!(ticket.pin.len(), 6);
        assert!(ticket.pin.bytes().all(|n| n.is_ascii_digit()));
        assert_eq!(ticket.ttl_seconds, 90);
        for bad in ["", "invalid", &users, &settings] {
            assert!(host.start_pairing(bad).await.is_err());
            assert!(host.pairing_active(bad, &ticket.id).await.is_err());
            assert!(host.cancel_pairing(bad, &ticket.id).await.is_err());
        }
        let new = host.start_pairing(&token).await.unwrap();
        assert!(!host.pairing_active(&token, &ticket.id).await.unwrap());
        host.cancel_pairing(&token, &ticket.id).await.unwrap();
        assert!(host.pairing_active(&token, &new.id).await.unwrap());
        host.cancel_pairing(&token, &new.id).await.unwrap();
        assert!(!host.pairing_active(&token, &new.id).await.unwrap());
        assert!(pairing::verify(&peer, &new.pin).await.is_err());
        assert!(!data.path().join(FILE).exists());
        host.stop().await;
        assert!(host.start_pairing(&token).await.is_err());
    }
}

#[tokio::test]
async fn signing_out_invalidates_the_ticket_even_after_a_new_login_by_the_same_manager() {
    let mut accepted = Vec::new();
    for (backend, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let (host, token, peer) = start_host(&core, data.path()).await;
        let ticket = host.start_pairing(&token).await.unwrap();
        core.logout(&token).await.unwrap();
        assert!(host.cancel_pairing("", &ticket.id).await.is_err());
        let next = core
            .login("manager", "тестовый-пароль", "повторный вход")
            .await
            .unwrap()
            .token;
        let visible = host.pairing_active(&next, &ticket.id).await.unwrap();
        if pairing::verify(&peer, &ticket.pin).await.is_ok() || visible {
            accepted.push(backend);
        }
        let fresh = host.start_pairing(&next).await.unwrap();
        pairing::verify(&peer, &fresh.pin).await.unwrap();
        host.stop().await;
    }
    assert!(
        accepted.is_empty(),
        "Принят код отозванной сессии на {accepted:?}"
    );
}

#[tokio::test]
async fn expiry_is_enforced_by_host_at_ninety_seconds() {
    for (_, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let clock = Arc::new(FixedClock::new("2026-12-14T12:00:00Z".parse().unwrap()));
        let core = Core::open(db, clock.clone(), "UTC").await.unwrap();
        let (host, token, peer) = start_host(&core, data.path()).await;
        let ticket = host.start_pairing(&token).await.unwrap();
        clock.advance(Duration::seconds(89));
        assert!(host.pairing_active(&token, &ticket.id).await.unwrap());
        clock.advance(Duration::seconds(1));
        assert!(pairing::verify(&peer, &ticket.pin).await.is_err());
        assert!(!host.pairing_active(&token, &ticket.id).await.unwrap());
        host.stop().await;
    }
}

#[tokio::test]
async fn concurrent_workstations_can_only_use_the_pin_once() {
    for (_, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let (host, token, peer) = start_host(&core, data.path()).await;
        let ticket = host.start_pairing(&token).await.unwrap();
        let (a, b) = tokio::join!(
            pairing::verify(&peer, &ticket.pin),
            pairing::verify(&peer, &ticket.pin)
        );
        assert_ne!(a.is_ok(), b.is_ok());
        assert!(!host.pairing_active(&token, &ticket.id).await.unwrap());
        assert!(pairing::verify(&peer, &ticket.pin).await.is_err());
        let req = Request::get("/api/v1/auth/me").body(Body::empty()).unwrap();
        assert_eq!(
            relay::send(&peer, req).await.unwrap().status(),
            StatusCode::UNAUTHORIZED
        );
        host.stop().await;
    }
}

#[tokio::test]
async fn only_a_matching_proof_persists_the_inspected_tls_fingerprint() {
    for (_, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let (host, token, peer) = start_host(&core, data.path()).await;
        let dir = tempfile::tempdir().unwrap();
        let client = Network::start(dir.path(), dir.path(), None, Settings::default()).await;
        let observed = vps::inspect(&peer.address).await.unwrap();
        let chosen = client.state.lock().await.inspect(observed).unwrap();
        assert!(!chosen.vps && !chosen.changed && !chosen.known);
        let ticket = host.start_pairing(&token).await.unwrap();
        let pin = Some(ticket.pin.as_str());
        let address = chosen.address.as_str();
        let code = chosen.code.as_str();
        for (addr, fingerprint, digits, manual) in [
            (address, code, None, false),
            (address, code, pin, true),
            (address, code, Some(""), false),
            (address, code, Some("12345"), false),
            (address, code, Some("01234x"), false),
            ("127.0.0.1:1", code, pin, false),
            (address, "wrong", pin, false),
        ] {
            assert!(
                client
                    .select_workshop(addr, fingerprint, digits, manual)
                    .await
                    .is_err()
            );
            assert!(host.pairing_active(&token, &ticket.id).await.unwrap());
        }
        let wrong = if ticket.pin == "000000" {
            "000001"
        } else {
            "000000"
        };
        assert!(
            client
                .select_workshop(address, code, Some(wrong), false)
                .await
                .is_err()
        );
        assert!(!host.pairing_active(&token, &ticket.id).await.unwrap());
        assert!(
            client
                .select_workshop(address, code, pin, false)
                .await
                .is_err()
        );
        assert!(!dir.path().join(FILE).exists());
        let new = host.start_pairing(&token).await.unwrap();
        client
            .select_workshop(address, code, Some(&new.pin), false)
            .await
            .unwrap();
        let saved = Settings::read(dir.path()).unwrap();
        assert_eq!(saved.pins[address], peer.pin);
        assert_eq!(saved.peer.unwrap().pin, peer.pin);
        assert!(client.state.lock().await.pending.is_none());
        host.stop().await;
    }
}

#[tokio::test]
async fn a_changed_certificate_and_an_archived_database_block_selection_even_with_a_valid_pin() {
    for (_, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let (host, token, peer) = start_host(&core, data.path()).await;
        let dir = tempfile::tempdir().unwrap();
        let client = Network::start(dir.path(), dir.path(), None, Settings::default()).await;
        let ticket = host.start_pairing(&token).await.unwrap();
        let address = &peer.address;
        let code = tls::code(&peer.pin);
        let pin = Some(ticket.pin.as_str());
        // Совпадают только первые 16 символов, которые видит человек.
        let mut other = peer.clone();
        let suffix = if peer.pin.ends_with('0') { "1" } else { "0" };
        other.pin.replace_range(63.., suffix);
        client.state.lock().await.inspect(other.clone()).unwrap();
        assert_eq!(
            client
                .select_workshop(address, &code, pin, false)
                .await
                .unwrap_err(),
            "certificate_changed"
        );
        assert!(client.state.lock().await.pending.is_none());
        {
            let mut state = client.state.lock().await;
            state.settings.pins.insert(address.clone(), other.pin);
            assert!(state.inspect(peer.clone()).unwrap().changed);
        }
        assert!(
            client
                .select_workshop(address, &code, pin, false)
                .await
                .is_err()
        );
        assert!(
            client
                .select_workshop(address, &code, None, true)
                .await
                .is_err()
        );
        {
            let mut state = client.state.lock().await;
            state.settings.pins.clear();
            state.inspect(peer.clone()).unwrap();
            state.settings.archived = Some("old".into());
        }
        assert!(
            client
                .select_workshop(address, &code, pin, false)
                .await
                .is_err()
        );
        assert!(host.pairing_active(&token, &ticket.id).await.unwrap());
        assert!(!dir.path().join(FILE).exists());
        host.stop().await;
    }
}

#[tokio::test]
async fn explicit_manual_and_known_connections_still_work_without_a_ticket() {
    for (_, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let (host, _, peer) = start_host(&core, data.path()).await;
        let dir = tempfile::tempdir().unwrap();
        let client = Network::start(dir.path(), dir.path(), None, Settings::default()).await;
        let candidate = client.state.lock().await.inspect(peer.clone()).unwrap();
        client
            .select_workshop(&candidate.address, &candidate.code, None, true)
            .await
            .unwrap();
        let known = client.state.lock().await.inspect(peer).unwrap();
        assert!(known.known);
        client
            .select_workshop(&known.address, &known.code, None, false)
            .await
            .unwrap();
        host.stop().await;
    }
}

#[tokio::test]
async fn non_binary_oversized_and_phone_requests_cannot_spend_the_code() {
    use std::net::Ipv4Addr;
    for (_, db) in mw_db::testing::all_backends().await {
        let data = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(mw_core::SystemClock), "UTC")
            .await
            .unwrap();
        let (host, token, peer) = start_host(&core, data.path()).await;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let phone = listener.local_addr().unwrap();
        let ready = PreparedPhone::plain(listener, Ipv4Addr::BROADCAST, false).unwrap();
        host.state
            .lock()
            .await
            .host
            .as_mut()
            .unwrap()
            .attach(&core, ready);
        let ticket = host.start_pairing(&token).await.unwrap();
        let mut plain = post(vec![0; 33]);
        plain
            .headers_mut()
            .insert("content-type", "text/plain".parse().unwrap());
        let mut authorized = post(vec![0; 33]);
        authorized
            .headers_mut()
            .insert("authorization", "Bearer invalid".parse().unwrap());
        for req in [plain, authorized, post(vec![0; 34]), post(vec![0; 32])] {
            assert!(
                relay::send(&peer, req)
                    .await
                    .unwrap()
                    .status()
                    .is_client_error()
            );
        }
        let _ = tokio_rustls::rustls::crypto::ring::default_provider().install_default();
        let response = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .post(format!("http://{phone}/desktop-pairing/v1"))
            .header("content-type", "application/octet-stream")
            .body(vec![0; 33])
            .send()
            .await
            .unwrap();
        assert!(response.status().is_client_error());
        assert!(host.pairing_active(&token, &ticket.id).await.unwrap());
        // Сообщение протокола правильной длины с неверной ролью уже является попыткой.
        assert!(
            relay::send(&peer, post(vec![0; 33]))
                .await
                .unwrap()
                .status()
                .is_client_error()
        );
        assert!(!host.pairing_active(&token, &ticket.id).await.unwrap());
        host.stop().await;
    }
}
