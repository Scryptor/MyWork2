//! У хоста MyWork один самоподписанный сертификат с именем localhost.
//! На пробе всегда прерываем рукопожатие. При передаче используем штатную
//! проверку rustls с одним доверенным сертификатом и точное сравнение DER.
use super::{Error, Recipient};
use rustls::{
    ClientConfig, ClientConnection, DigitallySignedStruct, Error as TlsError, RootCertStore,
    SignatureScheme, StreamOwned,
    client::{
        WebPkiServerVerifier,
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    },
    crypto::ring::default_provider,
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use std::{
    io::{self, Read, Write},
    net::{SocketAddr, TcpStream},
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

const CONNECT: Duration = Duration::from_secs(4);
const IDLE: Duration = Duration::from_secs(15);

pub(super) struct TimedSocket {
    socket: TcpStream,
    deadline: Instant,
}

impl TimedSocket {
    fn remaining(&self) -> io::Result<Duration> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(left.min(IDLE))
    }
}

impl Read for TimedSocket {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.socket.set_read_timeout(Some(self.remaining()?))?;
        self.socket.read(buf)
    }
}

impl Write for TimedSocket {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.socket.set_write_timeout(Some(self.remaining()?))?;
        self.socket.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.socket.flush()
    }
}

type Session = StreamOwned<ClientConnection, TimedSocket>;

fn open(address: SocketAddr, config: ClientConfig) -> Result<Session, Error> {
    // Имя используется только для проверки сертификата. Системный DNS и
    // прокси не участвуют даже при первой встрече с адресатом.
    let name = ServerName::try_from("localhost").map_err(|_| Error::Untrusted)?;
    let conn = ClientConnection::new(Arc::new(config), name).map_err(|_| Error::Untrusted)?;
    let deadline = Instant::now() + CONNECT;
    let socket = TcpStream::connect_timeout(&address, CONNECT).map_err(|_| Error::Offline)?;
    let mut tls = Session::new(conn, TimedSocket { socket, deadline });
    while tls.conn.is_handshaking() {
        tls.conn
            .complete_io(&mut tls.sock)
            .map_err(|err| match err.kind() {
                io::ErrorKind::InvalidData => Error::Untrusted,
                _ => Error::Offline,
            })?;
    }
    Ok(tls)
}

fn roots(cert: &CertificateDer<'_>) -> Result<RootCertStore, Error> {
    let mut roots = RootCertStore::empty();
    roots
        .add(cert.clone().into_owned())
        .map_err(|_| Error::Untrusted)?;
    Ok(roots)
}

impl Recipient {
    pub(super) fn connect(&self, timeout: Duration) -> Result<Session, Error> {
        let config = ClientConfig::builder_with_provider(Arc::new(default_provider()))
            .with_safe_default_protocol_versions()
            .map_err(|_| Error::Untrusted)?
            .with_root_certificates(roots(&CertificateDer::from(self.cert.as_slice()))?)
            .with_no_client_auth();
        let mut tls = open(self.socket, config)?;
        if !matches!(tls.conn.peer_certificates(),Some([cert]) if cert.as_ref()==self.cert.as_slice())
        {
            return Err(Error::Untrusted);
        }
        tls.sock.deadline = Instant::now() + timeout;
        Ok(tls)
    }
}

#[derive(Default, Debug)]
struct Probe(OnceLock<CertificateDer<'static>>);

impl ServerCertVerifier for Probe {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        chain: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        if chain.is_empty() && cert.len() <= 16 * 1024 {
            let _ = self.0.set(cert.clone().into_owned());
        }
        Err(TlsError::InvalidCertificate(
            rustls::CertificateError::UnknownIssuer,
        ))
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        Err(TlsError::InvalidCertificate(
            rustls::CertificateError::UnknownIssuer,
        ))
    }
    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        Err(TlsError::InvalidCertificate(
            rustls::CertificateError::UnknownIssuer,
        ))
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

pub(super) fn observe(address: SocketAddr) -> Result<CertificateDer<'static>, Error> {
    let probe = Arc::new(Probe::default());
    let provider = Arc::new(default_provider());
    let config = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|_| Error::Untrusted)?
        .dangerous()
        .with_custom_certificate_verifier(probe.clone())
        .with_no_client_auth();
    let failure = open(address, config).err().ok_or(Error::Untrusted)?;
    let cert = probe.0.get().ok_or(failure)?;
    let verifier = WebPkiServerVerifier::builder_with_provider(Arc::new(roots(cert)?), provider)
        .build()
        .map_err(|_| Error::Untrusted)?;
    let name = ServerName::try_from("localhost").map_err(|_| Error::Untrusted)?;
    verifier
        .verify_server_cert(cert, &[], &name, &[], UnixTime::now())
        .map_err(|_| Error::Untrusted)?;
    Ok(cert.clone())
}
