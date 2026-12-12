//! У каждого хоста своя пара ключей. Доверяем ровно одному сохранённому
//! сертификату, проверку подписи рукопожатия выполняет rustls.
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;
use tokio_rustls::rustls::client::danger::{
    HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier,
};
use tokio_rustls::rustls::crypto::{self, ring::default_provider};
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use tokio_rustls::rustls::{
    ClientConfig, DigitallySignedStruct, Error, ServerConfig, SignatureScheme,
};
use tokio_rustls::{TlsAcceptor, TlsConnector};

pub(super) struct Identity {
    pub acceptor: TlsAcceptor,
    pub pin: String,
}

fn fingerprint(cert: &[u8]) -> String {
    hex::encode_upper(Sha256::digest(cert))
}

pub(super) fn code(pin: &str) -> String {
    pin.as_bytes()
        .chunks(4)
        .take(4)
        .map(String::from_utf8_lossy)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Секретный ключ лежит отдельно от настроек, базы и папок, передаваемых в копию.
pub(super) fn identity(dir: &Path) -> Result<Identity, String> {
    let path = dir.join("workshop-tls.json");
    let (cert, key): (Vec<u8>, Vec<u8>) = match std::fs::read(&path) {
        Ok(data) => serde_json::from_slice(&data)
            .map_err(|_| "Не удалось прочитать сертификат мастерской")?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let names = super::discovery::addresses()
                .into_iter()
                .map(|a| a.ip.to_string())
                .chain(std::iter::once("localhost".into()))
                .collect::<Vec<_>>();
            let pair = rcgen::generate_simple_self_signed(names)
                .map_err(|_| "Не удалось создать сертификат мастерской")?;
            let data = (pair.cert.der().to_vec(), pair.signing_key.serialize_der());
            let bytes = serde_json::to_vec(&data)
                .map_err(|_| "Не удалось записать сертификат мастерской")?;
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options
                .open(&path)
                .map_err(|e| format!("Не удалось создать файл сертификата: {e}"))?;
            if let Err(e) = file.write_all(&bytes).and_then(|()| file.sync_all()) {
                drop(file);
                let _ = std::fs::remove_file(&path);
                return Err(format!("Не удалось сохранить сертификат: {e}"));
            }
            data
        }
        Err(e) => return Err(format!("Не удалось открыть сертификат мастерской: {e}")),
    };
    let pin = fingerprint(&cert);
    let config = ServerConfig::builder_with_provider(Arc::new(default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|_| "Не удалось настроить HTTPS")?
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(cert)],
            PrivatePkcs8KeyDer::from(key).into(),
        )
        .map_err(|_| "Сертификат или ключ мастерской повреждён")?;
    Ok(Identity {
        pin,
        acceptor: TlsAcceptor::from(Arc::new(config)),
    })
}

#[derive(Debug)]
struct Verifier {
    expected: Option<String>,
    observed: OnceLock<String>,
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let pin = self.observed.get_or_init(|| fingerprint(cert.as_ref()));
        if self.expected.as_ref() == Some(pin) {
            Ok(ServerCertVerified::assertion())
        } else {
            // До первого подтверждения прерываем TLS. Даже запрос без токена не уходит.
            Err(Error::InvalidCertificate(
                tokio_rustls::rustls::CertificateError::UnknownIssuer,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        sig: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        crypto::verify_tls12_signature(
            message,
            cert,
            sig,
            &default_provider().signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        sig: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        crypto::verify_tls13_signature(
            message,
            cert,
            sig,
            &default_provider().signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

async fn handshake(address: &str, verifier: Arc<Verifier>) -> Result<TlsStream<TcpStream>, String> {
    let host = address
        .rsplit_once(':')
        .map(|(name, _)| name.trim_matches(['[', ']']))
        .unwrap_or_default();
    let name = ServerName::try_from(host.to_string()).map_err(|_| "Проверьте имя сервера")?;
    let config = ClientConfig::builder_with_provider(Arc::new(default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|_| "Не удалось настроить HTTPS")?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    tokio::time::timeout(Duration::from_secs(6), async {
        let tcp = TcpStream::connect(address).await?;
        TlsConnector::from(Arc::new(config))
            .connect(name, tcp)
            .await
    })
    .await
    .map_err(|_| "Мастерская не отвечает. Проверьте адрес и включён ли хост")?
    .map_err(|_| "Не удалось подключиться по HTTPS. Проверьте адрес и включён ли хост".into())
}

pub(super) async fn probe(address: &str) -> Result<String, String> {
    let verifier = Arc::new(Verifier {
        expected: None,
        observed: OnceLock::new(),
    });
    let result = handshake(address, verifier.clone()).await;
    verifier.observed.get().cloned().ok_or_else(|| {
        result
            .err()
            .unwrap_or_else(|| "Сервер не передал сертификат".into())
    })
}

pub(super) async fn connect(address: &str, pin: &str) -> Result<TlsStream<TcpStream>, String> {
    let verifier = Arc::new(Verifier {
        expected: Some(pin.into()),
        observed: OnceLock::new(),
    });
    let result = handshake(address, verifier.clone()).await;
    if verifier.observed.get().is_some_and(|got| got != pin) {
        return Err(super::CHANGED.into());
    }
    result
}
