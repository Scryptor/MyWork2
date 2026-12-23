//! Сценарии ответов локального хоста. Все соединения остаются на loopback.
use pcd::{Uuid, delivery::wire::*};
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

pub const ADDRESS: &str = "192.168.248.19:19095";

pub fn identity(name: &str, expired: bool) -> (String, Arc<ServerConfig>) {
    let mut params = rcgen::CertificateParams::new(vec![name.into()]).unwrap();
    if expired {
        params.not_after = rcgen::date_time_ymd(2010, 1, 1);
    }
    with_key(&params, &rcgen::KeyPair::generate().unwrap())
}

pub fn with_key(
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

pub fn socket() -> (TcpListener, SocketAddr) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    (listener, addr)
}

pub type Session = StreamOwned<ServerConnection, TcpStream>;
pub fn accept(listener: &TcpListener, config: &Arc<ServerConfig>) -> Session {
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

pub fn probe(mut tls: Session) {
    let mut b = [0; 512];
    let application_bytes_before_confirmation = tls.read(&mut b).unwrap_or_default();
    assert_eq!(application_bytes_before_confirmation, 0);
    assert!(tls.conn.is_handshaking());
}

pub fn read(tls: &mut Session, path: &str, grant: Option<Uuid>) -> Vec<u8> {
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

pub fn reply(tls: &mut Session, code: u16, payload: &impl serde::Serialize) {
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

pub fn offer(mut tls: Session) -> Uuid {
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
