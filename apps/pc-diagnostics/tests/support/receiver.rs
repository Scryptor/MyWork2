//! Одно соединение на попытку, только 127.0.0.1. Адрес выбранной мастерской
//! служит реквизитом учебного обмена и никогда не передаётся connect().
//! Данные, квитанции и собственный центр сертификации живут до конца теста.
use pcd::{
    Baseline, FORMAT_VERSION, Order, Stage, Uuid,
    delivery::{DeliveryError, PendingSend, Receipt, ReceiptStatus, Transport, Workshop, intent},
    report::{MAX_ARCHIVE_BYTES, ReportError, decode},
};
use rcgen::{BasicConstraints, CertificateParams, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair};
use rustls::{
    ClientConfig, ClientConnection, RootCertStore, ServerConfig, ServerConnection, StreamOwned,
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer},
    server::WebPkiClientVerifier,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Cursor, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

const MAX_HEADER: usize = 4096;
const TIMEOUT: Duration = Duration::from_secs(10);

type Result<T> = std::result::Result<T, DeliveryError>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Hello {
    address: SocketAddr,
    version: u32,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Intent {
    pub version: u32,
    pub address: SocketAddr,
    pub key: Baseline,
    pub sha256: [u8; 32],
    pub stage: Stage,
    pub target_order: Order,
}

impl From<&PendingSend> for Intent {
    fn from(item: &PendingSend) -> Self {
        Self {
            version: FORMAT_VERSION,
            address: item.target.workshop.address,
            key: item.snapshot.key,
            sha256: item.snapshot.sha256,
            stage: item.stage,
            target_order: item.target.target_order.clone(),
        }
    }
}

// Одна квитанция и контрольная сумма реквизитов. В ответе нет содержимого
// отчёта, названий, заказов, клиентов и произвольного текста.
#[derive(Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case", deny_unknown_fields)]
enum Reply {
    Received {
        id: Uuid,
        status: ReceiptStatus,
        binding: [u8; 32],
    },
    // У простой ветки без {} serde пропустил бы лишние поля даже при deny_unknown_fields.
    InvalidIntent {},
    InvalidPayload {},
    ContentConflict {},
    OrderConflict {},
}

impl Intent {
    fn binding(&self) -> [u8; 32] {
        Sha256::digest(serde_json::to_vec(self).unwrap()).into()
    }

    pub fn verify(&self, bytes: &[u8]) -> Result<Receipt> {
        let reply = serde_json::from_slice(bytes).map_err(|_| DeliveryError::Unconfirmed)?;
        match reply {
            Reply::Received {
                id,
                status,
                binding,
            } if !id.is_nil() && binding == self.binding() => Ok(Receipt {
                id,
                status,
                key: self.key,
                sha256: self.sha256,
                address: self.address,
                stage: self.stage,
                target_order: self.target_order.clone(),
            }),
            Reply::Received { .. } => Err(DeliveryError::Unconfirmed),
            Reply::ContentConflict {} => Err(DeliveryError::ContentConflict),
            Reply::OrderConflict {} => Err(DeliveryError::OrderConflict),
            Reply::InvalidIntent {} => Err(DeliveryError::InvalidIntent),
            Reply::InvalidPayload {} => Err(DeliveryError::InvalidPayload),
        }
    }
}

struct Entry {
    bytes: Vec<u8>,
    receipt: Receipt,
}

pub struct Receiver {
    address: SocketAddr,
    pub version: u32,
    records: Mutex<BTreeMap<(Uuid, u32), Entry>>,
    uploads: AtomicUsize,
    lose_reply: AtomicBool,
    keys: Credentials,
}

impl Receiver {
    pub fn new(workshop: Workshop) -> Self {
        assert!(Workshop::manual(&workshop.address.to_string()).is_some());
        Self {
            address: workshop.address,
            version: FORMAT_VERSION,
            records: Mutex::default(),
            uploads: AtomicUsize::new(0),
            lose_reply: AtomicBool::new(false),
            keys: Credentials::new(),
        }
    }

    pub fn transport(&self) -> Client<'_> {
        Client {
            receiver: self,
            address: self.address,
            config: self.keys.client.clone(),
            server_name: self.keys.domain.clone(),
            pinned: self.keys.server.lock().unwrap().leaf.clone(),
        }
    }

    pub fn replace_certificate(&self) {
        let keys = &self.keys;
        *keys.server.lock().unwrap() = Server::issue(&keys.issuer, &keys.domain, &keys.roots);
    }

    pub fn lose_next_reply(&self) {
        self.lose_reply.store(true, Ordering::SeqCst);
    }

    pub fn unique_count(&self) -> usize {
        self.records.lock().unwrap().len()
    }

    pub fn uploads(&self) -> usize {
        self.uploads.load(Ordering::SeqCst)
    }

    pub fn receipt(&self, key: Baseline) -> Option<Receipt> {
        self.records
            .lock()
            .unwrap()
            .get(&(key.report_id, key.revision))
            .map(|row| row.receipt.clone())
    }

    pub fn stored_bytes(&self, key: Baseline) -> Option<Vec<u8>> {
        self.records
            .lock()
            .unwrap()
            .get(&(key.report_id, key.revision))
            .map(|row| row.bytes.clone())
    }

    pub fn decide(&self, id: Uuid, decision: ReceiptStatus) {
        let mut records = self.records.lock().unwrap();
        let entry = records
            .values_mut()
            .find(|row| row.receipt.id == id)
            .unwrap();
        assert_eq!(entry.receipt.status, ReceiptStatus::PendingReview);
        entry.receipt.status = decision;
    }

    pub fn import(&self, path: &Path, order: &Order) -> Result<Receipt> {
        let metadata = fs::symlink_metadata(path).map_err(|_| ReportError::Io)?;
        if !metadata.is_file() {
            return Err(ReportError::Io.into());
        }
        if metadata.len() > MAX_ARCHIVE_BYTES as u64 {
            return Err(ReportError::Limit("archive").into());
        }
        let mut bytes = vec![];
        File::open(path)
            .and_then(|f| f.take(MAX_ARCHIVE_BYTES as u64 + 1).read_to_end(&mut bytes))
            .map_err(|_| ReportError::Io)?;
        self.record(&bytes, order, None)
    }

    pub fn import_bytes(&self, bytes: &[u8], order: &Order) -> Result<Receipt> {
        self.record(bytes, order, None)
    }

    fn record(&self, bytes: &[u8], order: &Order, claim: Option<&Intent>) -> Result<Receipt> {
        if !intent::valid_order(order) {
            return Err(DeliveryError::InvalidIntent);
        }
        let report = decode(Cursor::new(bytes))?;
        let key = Baseline {
            report_id: report.report_id,
            revision: report.revision,
        };
        let sha256: [u8; 32] = Sha256::digest(bytes).into();
        if claim.is_some_and(|c| {
            c.version != self.version
                || c.address != self.address
                || c.key != key
                || c.sha256 != sha256
                || c.stage != report.stage
        }) {
            return Err(DeliveryError::InvalidIntent);
        }
        if report
            .order
            .as_ref()
            .is_some_and(|embedded| embedded != order)
        {
            return Err(DeliveryError::OrderConflict);
        }
        let mut records = self.records.lock().unwrap();
        let index = (key.report_id, key.revision);
        if let Some(old) = records.get(&index) {
            if old.bytes != bytes {
                return Err(DeliveryError::ContentConflict);
            }
            if &old.receipt.target_order != order {
                return Err(DeliveryError::OrderConflict);
            }
            return Ok(old.receipt.clone());
        }
        let receipt = Receipt {
            id: Uuid::new_v4(),
            key,
            sha256,
            address: self.address,
            target_order: order.clone(),
            stage: report.stage,
            status: ReceiptStatus::PendingReview,
        };
        records.insert(
            index,
            Entry {
                bytes: bytes.to_vec(),
                receipt: receipt.clone(),
            },
        );
        Ok(receipt)
    }

    fn serve(&self, socket: TcpStream) -> io::Result<()> {
        let config = self.keys.server.lock().unwrap().config.clone();
        let mut stream = StreamOwned::new(ServerConnection::new(config).unwrap(), socket);
        let hello = Hello {
            address: self.address,
            version: self.version,
        };
        write_frame(&mut stream, &serde_json::to_vec(&hello)?)?;
        let header = read_frame(&mut stream, MAX_HEADER)?;
        self.uploads.fetch_add(1, Ordering::SeqCst);
        let claim: Intent = serde_json::from_slice(&header)?;
        let bytes = read_frame(&mut stream, MAX_ARCHIVE_BYTES)?;
        require_end(&mut stream)?;
        let reply = match self.record(&bytes, &claim.target_order, Some(&claim)) {
            // Снимок уже попал в журнал, ответ ещё не ушёл в сокет.
            Ok(_) if self.lose_reply.swap(false, Ordering::SeqCst) => return Ok(()),
            Ok(receipt) => Reply::Received {
                id: receipt.id,
                status: receipt.status,
                binding: claim.binding(),
            },
            Err(DeliveryError::ContentConflict) => Reply::ContentConflict {},
            Err(DeliveryError::OrderConflict) => Reply::OrderConflict {},
            Err(DeliveryError::InvalidIntent) => Reply::InvalidIntent {},
            Err(_) => Reply::InvalidPayload {},
        };
        write_frame(&mut stream, &serde_json::to_vec(&reply)?)?;
        stream.conn.send_close_notify();
        stream.flush()
    }
}

pub struct Client<'a> {
    receiver: &'a Receiver,
    address: SocketAddr,
    pub config: Arc<ClientConfig>,
    pub server_name: String,
    pinned: CertificateDer<'static>,
}

impl Transport for Client<'_> {
    fn send(&self, item: &PendingSend) -> Result<Receipt> {
        if self.address != item.target.workshop.address {
            return Err(DeliveryError::WrongRecipient);
        }
        let bytes = item.read_verified()?;
        self.submit(&Intent::from(item), &bytes)
    }
}

impl Client<'_> {
    pub fn without_permit(&mut self) {
        self.config = Arc::new(
            ClientConfig::builder()
                .with_root_certificates(self.receiver.keys.roots.clone())
                .with_no_client_auth(),
        );
    }

    pub fn submit(&self, intent: &Intent, bytes: &[u8]) -> Result<Receipt> {
        intent.verify(&self.exchange(intent, bytes)?)
    }

    pub fn exchange(&self, intent: &Intent, bytes: &[u8]) -> Result<Vec<u8>> {
        let (sender, recipient) = local_pair();
        std::thread::scope(|scope| {
            // Отсутствие доверия или отказ до передачи закрывают сокет с другой стороны.
            scope.spawn(move || self.receiver.serve(recipient));
            let name = self
                .server_name
                .clone()
                .try_into()
                .map_err(|_| DeliveryError::Untrusted)?;
            let conn = ClientConnection::new(self.config.clone(), name)
                .map_err(|_| DeliveryError::Untrusted)?;
            let mut stream = StreamOwned::new(conn, sender);
            let hello =
                read_frame(&mut stream, MAX_HEADER).map_err(|_| DeliveryError::Untrusted)?;
            if stream
                .conn
                .peer_certificates()
                .and_then(|chain| chain.first())
                != Some(&self.pinned)
            {
                return Err(DeliveryError::Untrusted);
            }
            let hello: Hello =
                serde_json::from_slice(&hello).map_err(|_| DeliveryError::Untrusted)?;
            if hello.address != self.address {
                return Err(DeliveryError::WrongRecipient);
            }
            if hello.version != FORMAT_VERSION {
                return Err(DeliveryError::Incompatible);
            }
            let unconfirmed = |_| DeliveryError::Unconfirmed;
            write_frame(&mut stream, &serde_json::to_vec(intent).unwrap()).map_err(unconfirmed)?;
            write_frame(&mut stream, bytes).map_err(unconfirmed)?;
            stream.conn.send_close_notify();
            stream.flush().map_err(unconfirmed)?;
            let response = read_frame(&mut stream, MAX_HEADER).map_err(unconfirmed)?;
            require_end(&mut stream).map_err(unconfirmed)?;
            Ok(response)
        })
    }
}

fn local_pair() -> (TcpStream, TcpStream) {
    let host = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let client = TcpStream::connect_timeout(&host.local_addr().unwrap(), TIMEOUT).unwrap();
    let (server, from) = host.accept().unwrap();
    assert_eq!(from, client.local_addr().unwrap());
    for socket in [&client, &server] {
        socket.set_read_timeout(Some(TIMEOUT)).unwrap();
        socket.set_write_timeout(Some(TIMEOUT)).unwrap();
        socket.set_nodelay(true).unwrap();
    }
    (client, server)
}

fn write_frame(out: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    out.write_all(&u32::try_from(bytes.len()).unwrap().to_be_bytes())?;
    out.write_all(bytes)?;
    out.flush()
}

pub fn read_frame(stream: &mut impl Read, max: usize) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    stream.read_exact(&mut length)?;
    let len = u32::from_be_bytes(length) as usize;
    if len > max {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![];
    stream.take(len as u64).read_to_end(&mut bytes)?;
    if bytes.len() != len {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(bytes)
}

fn require_end(stream: &mut impl Read) -> io::Result<()> {
    if stream.read(&mut [0])? == 0 {
        Ok(())
    } else {
        Err(io::ErrorKind::InvalidData.into())
    }
}

struct Credentials {
    issuer: Issuer<'static, KeyPair>,
    roots: Arc<RootCertStore>,
    domain: String,
    server: Mutex<Server>,
    client: Arc<ClientConfig>,
}

struct Server {
    config: Arc<ServerConfig>,
    leaf: CertificateDer<'static>,
}

impl Credentials {
    fn new() -> Self {
        let mut ca = CertificateParams::default();
        ca.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        let key = KeyPair::generate().unwrap();
        let mut roots = RootCertStore::empty();
        roots
            .add(ca.self_signed(&key).unwrap().der().clone())
            .unwrap();
        let roots = Arc::new(roots);
        let issuer = Issuer::new(ca, key);
        let domain = format!("{}.example.invalid", Uuid::new_v4());
        let server = Mutex::new(Server::issue(&issuer, &domain, &roots));
        let (leaf, key) = identity(&issuer, vec![], ExtendedKeyUsagePurpose::ClientAuth);
        let client = ClientConfig::builder()
            .with_root_certificates(roots.clone())
            .with_client_auth_cert(vec![leaf], key)
            .unwrap();
        Self {
            issuer,
            roots,
            domain,
            server,
            client: Arc::new(client),
        }
    }
}

impl Server {
    fn issue(issuer: &Issuer<'_, KeyPair>, name: &str, roots: &Arc<RootCertStore>) -> Self {
        let (leaf, key) = identity(
            issuer,
            vec![name.into()],
            ExtendedKeyUsagePurpose::ServerAuth,
        );
        let verifier = WebPkiClientVerifier::builder(roots.clone())
            .build()
            .unwrap();
        let config = ServerConfig::builder()
            .with_client_cert_verifier(verifier)
            .with_single_cert(vec![leaf.clone()], key)
            .unwrap();
        Self {
            config: Arc::new(config),
            leaf,
        }
    }
}

fn identity(
    issuer: &Issuer<'_, KeyPair>,
    names: Vec<String>,
    usage: ExtendedKeyUsagePurpose,
) -> (CertificateDer<'static>, PrivateKeyDer<'static>) {
    let key = KeyPair::generate().unwrap();
    let mut params = CertificateParams::new(names).unwrap();
    params.extended_key_usages.push(usage);
    let cert = params.signed_by(&key, issuer).unwrap();
    (
        cert.der().clone(),
        PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
    )
}
