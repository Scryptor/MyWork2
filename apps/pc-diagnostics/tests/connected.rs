//! Реальный клиент заходит только на временный TLS-сокет процесса.
use pcd::{
    Order, Uuid,
    delivery::{wire::*, *},
    report::SavedRevision,
};
use rustls::{
    ServerConfig, ServerConnection, StreamOwned, crypto::ring::default_provider,
    pki_types::PrivatePkcs8KeyDer,
};
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

const ORIGINAL: &[u8] = include_bytes!("fixtures/v1/03-keyboard.mwdiag");
const ADDRESS: &str = "192.168.248.19:19095";
const SECOND: &str = "192.168.248.21:19095";

fn item(address: &str) -> (tempfile::TempDir, PendingSend) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("осмотр.mwdiag");
    std::fs::write(&path, ORIGINAL).unwrap();
    let item = prepare(
        SavedRevision::open(&path).unwrap(),
        Destination {
            workshop: Workshop::manual(address).unwrap(),
            target_order: Order::Number("1050".into()),
        },
    )
    .unwrap();
    (dir, item)
}

fn identity(name: &str, expired: bool) -> (String, Arc<ServerConfig>) {
    let mut params = rcgen::CertificateParams::new(vec![name.into()]).unwrap();
    if expired {
        params.not_after = rcgen::date_time_ymd(2010, 1, 1);
    }
    with_key(&params, &rcgen::KeyPair::generate().unwrap())
}

fn with_key(
    params: &rcgen::CertificateParams,
    key: &rcgen::KeyPair,
) -> (String, Arc<ServerConfig>) {
    let cert = params.self_signed(key).unwrap();
    let hash: String = Sha256::digest(cert.der())
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect();
    let config = ServerConfig::builder_with_provider(Arc::new(default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.der().clone()],
            PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
        )
        .unwrap();
    (hash, Arc::new(config))
}

fn socket() -> (TcpListener, SocketAddr) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    (listener, addr)
}

type Session = StreamOwned<ServerConnection, TcpStream>;
fn accept(listener: &TcpListener, config: &Arc<ServerConfig>) -> Session {
    listener.set_nonblocking(true).unwrap();
    let start = Instant::now();
    loop {
        if let Ok((sock, _)) = listener.accept() {
            sock.set_nonblocking(false).unwrap();
            sock.set_read_timeout(Some(Duration::from_secs(8))).unwrap();
            return StreamOwned::new(ServerConnection::new(config.clone()).unwrap(), sock);
        }
        assert!(
            start.elapsed() < Duration::from_secs(12),
            "Клиент не подключился"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn probe(mut tls: Session) {
    let mut b = [0; 512];
    let application_bytes_before_confirmation = tls.read(&mut b).unwrap_or_default();
    assert_eq!(application_bytes_before_confirmation, 0);
    assert!(tls.conn.is_handshaking());
}

fn read(tls: &mut Session, path: &str, grant: Option<Uuid>) -> Vec<u8> {
    let mut input = BufReader::new(tls);
    let mut line = String::new();
    input.read_line(&mut line).unwrap();
    assert_eq!(line, format!("POST {path} HTTP/1.1\r\n"));
    let mut length = None;
    let mut host = false;
    let mut issued = None;
    let mut mime = None;
    loop {
        line.clear();
        assert_ne!(input.read_line(&mut line).unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        let (key, value) = line.trim().split_once(": ").unwrap();
        match key.to_lowercase().as_str() {
            "content-length" => length = Some(value.parse::<usize>().unwrap()),
            "host" => {
                assert_eq!(value, ADDRESS);
                host = true;
            }
            GRANT_HEADER => issued = Some(Uuid::parse_str(value).unwrap()),
            "content-type" => mime = Some(value.to_string()),
            "connection" => assert_eq!(value, "close"),
            _ => panic!("Лишний заголовок {key}"),
        }
    }
    assert!(host);
    assert_eq!(issued, grant);
    assert_eq!(
        mime.as_deref(),
        Some(if grant.is_some() {
            "application/octet-stream"
        } else {
            "application/json"
        })
    );
    let mut bytes = vec![0; length.unwrap()];
    input.read_exact(&mut bytes).unwrap();
    bytes
}

fn reply(tls: &mut Session, code: u16, payload: &impl serde::Serialize) {
    let body = serde_json::to_vec(payload).unwrap();
    write!(
        tls,
        "HTTP/1.1 {code} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )
    .unwrap();
    tls.write_all(&body).unwrap();
    tls.flush().unwrap();
}

fn offer(mut tls: Session) -> Uuid {
    let request = read(&mut tls, OFFER, None);
    assert_eq!(
        serde_json::from_slice::<Offer>(&request).unwrap(),
        Offer::current()
    );
    let id = Uuid::new_v4();
    reply(
        &mut tls,
        200,
        &Grant {
            offer: Offer::current(),
            id,
        },
    );
    id
}

fn upload(tls: &mut Session, grant: Uuid) -> Reply {
    let bytes = read(tls, UPLOAD, Some(grant));
    let (meta, body) = unpack(&bytes).unwrap();
    assert_eq!(body, ORIGINAL);
    assert_eq!(meta.report.sha256, <[u8; 32]>::from(Sha256::digest(body)));
    assert_eq!(meta.report.target_order, Order::Number("1050".into()));
    Reply {
        offer: Offer::current(),
        id: Uuid::new_v4(),
        report: meta.report,
        status: ReceiptStatus::PendingReview,
    }
}

fn inspect(at: SocketAddr) -> Recipient {
    inspect_loopback(ADDRESS.parse().unwrap(), at).unwrap()
}

#[test]
fn connected_tls() {
    let (dir, pending) = item(ADDRESS);
    let (other_dir, other) = item(SECOND);
    let (hash, config) = identity("localhost", false);
    let (listener, at) = socket();
    let server = thread::spawn(move || {
        probe(accept(&listener, &config));
        let grant = offer(accept(&listener, &config));
        let mut channel = accept(&listener, &config);
        let mut received = upload(&mut channel, grant);
        reply(&mut channel, 200, &received);
        for status in [
            ReceiptStatus::Accepted,
            ReceiptStatus::PendingReview,
            ReceiptStatus::Rejected,
        ] {
            let mut query = accept(&listener, &config);
            let proof: Proof = serde_json::from_slice(&read(&mut query, STATUS, None)).unwrap();
            assert_eq!(proof, received.proof());
            received.status = status;
            reply(&mut query, 200, &received);
        }
        let mut query = accept(&listener, &config);
        read(&mut query, STATUS, None);
        received.id = Uuid::new_v4();
        reply(&mut query, 200, &received);
    });
    let recipient = inspect(at);
    assert_eq!(recipient.fingerprint(), hash);
    assert_eq!(
        recipient.code(),
        format!(
            "{} {} {} {}",
            &hash[..4],
            &hash[4..8],
            &hash[8..12],
            &hash[12..16]
        )
    );
    assert!(matches!(
        recipient.send(&other),
        Err(DeliveryError::WrongRecipient)
    ));
    let receipt = recipient.send(&pending).unwrap();
    assert_eq!(receipt.status, ReceiptStatus::PendingReview);
    assert_eq!(
        reconcile(&DeliveryState::pending(&pending), receipt.clone()),
        DeliveryState::Received(receipt.clone())
    );
    let mut wrong = receipt.clone();
    wrong.address = other.target.workshop.address;
    assert!(matches!(
        recipient.status(&wrong),
        Err(DeliveryError::WrongRecipient)
    ));
    let accepted = recipient.status(&receipt).unwrap();
    assert_eq!(accepted.status, ReceiptStatus::Accepted);
    assert!(recipient.status(&accepted).is_err());
    assert!(recipient.status(&accepted).is_err());
    assert!(matches!(
        recipient.status(&receipt),
        Err(DeliveryError::Unconfirmed)
    ));
    server.join().unwrap();
    drop((dir, other_dir));
}

#[test]
fn reject_invalid_address_certificate_or_change_even_after_offer() {
    for address in [
        "127.0.0.1:80",
        "[::1]:90",
        "198.51.100.5:19095",
        "10.1.1.3:0",
        "224.0.0.4:443",
    ] {
        assert!(matches!(
            inspect_recipient(address.parse().unwrap()),
            Err(DeliveryError::WrongRecipient)
        ));
    }
    for (name, expired) in [("localhost", true), ("other.example", false)] {
        let (_, config) = identity(name, expired);
        let (listener, at) = socket();
        let server = thread::spawn(move || probe(accept(&listener, &config)));
        assert!(matches!(
            inspect_loopback(ADDRESS.parse().unwrap(), at),
            Err(DeliveryError::Untrusted)
        ));
        server.join().unwrap();
    }
    for after_offer in [false, true] {
        let (_dir, pending) = item(ADDRESS);
        let (_, first) = identity("localhost", false);
        let (_, second) = identity("localhost", false);
        let (listener, at) = socket();
        let server = thread::spawn(move || {
            probe(accept(&listener, &first));
            if after_offer {
                offer(accept(&listener, &first));
            }
            probe(accept(&listener, &second));
        });
        let err = inspect(at).send(&pending).unwrap_err();
        assert!(matches!(err, DeliveryError::Untrusted), "{err}");
        server.join().unwrap();
    }
}

#[test]
fn no_archive_on_error_or_changed_file() {
    let (_dir, pending) = item(ADDRESS);
    let (_, config) = identity("localhost", false);
    let (listener, at) = socket();
    let server = thread::spawn(move || {
        probe(accept(&listener, &config));
        for mode in 0..6 {
            let mut tls = accept(&listener, &config);
            read(&mut tls, OFFER, None);
            let mut grant = Grant {
                offer: Offer::current(),
                id: Uuid::new_v4(),
            };
            match mode {
                0=>{grant.offer.format+=1;reply(&mut tls,200,&grant);}
                1=>{grant.id=Uuid::nil();reply(&mut tls,200,&grant);}
                2=>reply(&mut tls,307,&grant),
                3=>write!(tls,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 8192\r\n\r\n").unwrap(),
                4=>reply(&mut tls,429,&Failure{error:Rejection::Busy}),
                _=>reply(&mut tls,403,&Failure{error:Rejection::Denied}),
            }
        }
    });
    let recipient = inspect(at);
    assert!(matches!(
        recipient.send(&pending),
        Err(DeliveryError::Incompatible)
    ));
    for _ in 0..3 {
        assert!(recipient.send(&pending).is_err());
    }
    assert!(matches!(recipient.send(&pending), Err(DeliveryError::Busy)));
    assert!(matches!(
        recipient.send(&pending),
        Err(DeliveryError::Denied)
    ));
    server.join().unwrap();
    std::fs::write(&pending.snapshot.path, b"invalid").unwrap();
    assert!(matches!(
        recipient.send(&pending),
        Err(DeliveryError::Queue(_))
    ));
}

#[test]
fn only_exact_receipt_confirms_delivery() {
    let (_dir, pending) = item(ADDRESS);
    let (_, config) = identity("localhost", false);
    let (listener, at) = socket();
    let server = thread::spawn(move || {
        probe(accept(&listener, &config));
        for mode in 0..9 {
            let grant = offer(accept(&listener, &config));
            let mut tls = accept(&listener, &config);
            let mut response = upload(&mut tls, grant);
            match mode {
                0 => continue,
                1 => response.id = Uuid::nil(),
                2 => response.report.key.revision += 1,
                3 => response.report.sha256[0] ^= 1,
                4 => response.offer.protocol += 1,
                5 => response.report.target_order = Order::Number("1051".into()),
                6 => {
                    reply(&mut tls, 302, &response);
                    continue;
                }
                7 => {
                    reply(
                        &mut tls,
                        409,
                        &Failure {
                            error: Rejection::OrderConflict,
                        },
                    );
                    continue;
                }
                _ => {
                    reply(
                        &mut tls,
                        429,
                        &Failure {
                            error: Rejection::Full,
                        },
                    );
                    continue;
                }
            }
            reply(&mut tls, 200, &response);
        }
    });
    let recipient = inspect(at);
    for _ in 0..7 {
        assert!(matches!(
            recipient.send(&pending),
            Err(DeliveryError::Unconfirmed)
        ));
    }
    assert!(matches!(
        recipient.send(&pending),
        Err(DeliveryError::OrderConflict)
    ));
    assert!(matches!(recipient.send(&pending), Err(DeliveryError::Full)));
    server.join().unwrap();
}

#[test]
fn renewed_certificate_with_same_key_still_requires_confirmation() {
    let (_dir, pending) = item(ADDRESS);
    let key = rcgen::KeyPair::generate().unwrap();
    let mut params = rcgen::CertificateParams::new(vec!["localhost".to_owned()]).unwrap();
    params.serial_number = Some(1u64.into());
    let (pin, old) = with_key(&params, &key);
    params.serial_number = Some(2u64.into());
    let (renewed, new) = with_key(&params, &key);
    assert_ne!(pin, renewed);
    let (listener, at) = socket();
    let server = thread::spawn(move || {
        probe(accept(&listener, &old));
        let mut renewed = accept(&listener, &new);
        let mut bytes = [0; 512];
        assert_eq!(renewed.read(&mut bytes).unwrap_or_default(), 0);
    });
    let recipient = inspect(at);
    assert_eq!(recipient.fingerprint(), pin);
    assert!(matches!(
        recipient.send(&pending),
        Err(DeliveryError::Untrusted)
    ));
    server.join().unwrap();
}

#[test]
fn idle_tls_probe_has_a_deadline() {
    let (listener, at) = socket();
    let start = Instant::now();
    let stalled = thread::spawn(move || {
        let (mut client, _) = listener.accept().unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(12)))
            .unwrap();
        let mut data = [0; 2048];
        while let Ok(1..) = client.read(&mut data) {}
    });
    assert!(inspect_loopback(ADDRESS.parse().unwrap(), at).is_err());
    assert!(start.elapsed() < Duration::from_secs(10));
    stalled.join().unwrap();
}
