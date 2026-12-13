//! Сертификат мастерской и его ключ остаются в выбранных администратором файлах.
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::client::verify_server_name;
use tokio_rustls::rustls::crypto::ring::default_provider;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, pem::PemObject};
use tokio_rustls::rustls::server::ParsedCertificate;

const CHAIN: &str = "Выберите цепочку сертификатов PEM. Первым должен быть сертификат сервера";
const KEY: &str = "Выберите файл PEM с одним закрытым ключом без пароля";

fn read_pem(path: &Path, failure: &str) -> Result<Vec<u8>, String> {
    const LIMIT: u64 = 1024 * 1024;
    if !path.is_file() {
        return Err(failure.into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|_| failure)?;
    if bytes.len() as u64 > LIMIT {
        return Err("Размер файла PEM не должен превышать 1 МБ".into());
    }
    Ok(bytes)
}

/// Проверяем имя в SAN и соответствие ключа. Доверие к издателю проверяет браузер
/// телефона. Содержимое строк PEM не включаем в сообщение даже при ошибке разбора.
pub(super) fn acceptor(chain: &Path, key: &Path, hostname: &str) -> Result<TlsAcceptor, String> {
    let chain = read_pem(chain, "Не удалось прочитать файл цепочки сертификатов")?;
    let certificates = CertificateDer::pem_slice_iter(&chain)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| CHAIN)?;
    let (leaf, issuers) = certificates.split_first().ok_or(CHAIN)?;
    let parsed = ParsedCertificate::try_from(leaf).map_err(|_| CHAIN)?;
    let name = ServerName::try_from(hostname).map_err(|_| "Проверьте имя или IP-адрес сервера")?;
    verify_server_name(&parsed, &name)
        .map_err(|_| "Сертификат не подходит для указанного имени или IP-адреса сервера")?;
    for certificate in issuers {
        ParsedCertificate::try_from(certificate).map_err(|_| CHAIN)?;
    }

    let key = read_pem(key, "Не удалось прочитать файл закрытого ключа")?;
    let mut keys = PrivateKeyDer::pem_slice_iter(&key);
    let Some(Ok(private)) = keys.next() else {
        return Err(KEY.into());
    };
    if keys.next().is_some() {
        return Err(KEY.into());
    }
    let config = ServerConfig::builder_with_provider(Arc::new(default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|_| "Не удалось настроить HTTPS")?
        .with_no_client_auth()
        .with_single_cert(certificates, private)
        .map_err(|_| "Закрытый ключ повреждён или не соответствует сертификату сервера")?;
    Ok(TlsAcceptor::from(Arc::new(config)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, DnType, IsCa, KeyPair};
    use tokio_rustls::TlsConnector;
    use tokio_rustls::rustls::{ClientConfig, RootCertStore};

    fn pem(kind: &str, der: &[u8]) -> String {
        format!(
            "-----BEGIN {kind}-----\n{}\n-----END {kind}-----\n",
            STANDARD.encode(der)
        )
    }

    #[tokio::test]
    async fn serves_the_pem_chain_for_dns_and_ip_names_in_the_leaf() {
        let dir = tempfile::tempdir().unwrap();
        let chain = dir.path().join("chain.pem");
        let key = dir.path().join("key.pem");
        let mut ca = CertificateParams::default();
        ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        ca.distinguished_name.push(DnType::CommonName, "Root");
        let root = CertifiedIssuer::self_signed(ca.clone(), KeyPair::generate().unwrap()).unwrap();
        ca.distinguished_name.push(DnType::CommonName, "Issuer");
        let issuer = CertifiedIssuer::signed_by(ca, KeyPair::generate().unwrap(), &root).unwrap();
        let pair = KeyPair::generate().unwrap();
        let mut leaf =
            CertificateParams::new(vec!["workshop.example".into(), "192.168.10.2".into()]).unwrap();
        leaf.distinguished_name
            .push(DnType::CommonName, "wrong.example");
        let cert = leaf.signed_by(&pair, &issuer).unwrap();
        let certificates = pem("CERTIFICATE", cert.der()) + &pem("CERTIFICATE", issuer.der());
        std::fs::write(&chain, &certificates).unwrap();
        std::fs::write(&key, pem("PRIVATE KEY", &pair.serialize_der())).unwrap();

        assert!(acceptor(&chain, &key, "wrong.example").is_err());
        assert!(acceptor(&chain, &key, "192.168.10.20").is_err());
        assert!(acceptor(&chain, &key, "192.168.10.2").is_ok());
        let host = acceptor(&chain, &key, "workshop.example").unwrap();
        let mut roots = RootCertStore::empty();
        roots.add(root.der().clone()).unwrap();
        let client = ClientConfig::builder_with_provider(Arc::new(default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let connector = TlsConnector::from(Arc::new(client));
        let (client, server) = tokio::io::duplex(16 * 1024);
        let (connected, accepted) = tokio::join!(
            connector.connect(ServerName::try_from("workshop.example").unwrap(), client),
            host.accept(server),
        );
        assert!(connected.is_ok() && accepted.is_ok());
        std::fs::write(&chain, certificates + &pem("CERTIFICATE", b"broken")).unwrap();
        assert!(acceptor(&chain, &key, "workshop.example").is_err());
    }

    #[test]
    fn refuses_missing_encrypted_ambiguous_and_mismatched_keys_without_disclosing_their_contents() {
        let dir = tempfile::tempdir().unwrap();
        let chain = dir.path().join("chain.pem");
        let key = dir.path().join("key.pem");
        let name = "workshop.example";
        let site = rcgen::generate_simple_self_signed(vec![name.into()]).unwrap();
        let private = pem("PRIVATE KEY", &site.signing_key.serialize_der());
        std::fs::write(&chain, pem("CERTIFICATE", site.cert.der())).unwrap();
        assert!(acceptor(&chain, &key, name).is_err());
        for data in [
            pem("PRIVATE KEY", &KeyPair::generate().unwrap().serialize_der()),
            pem("ENCRYPTED PRIVATE KEY", b"test"),
            format!("{private}{private}"),
            "-----BEGIN PRIVATE KEY SECRET".to_string(),
        ] {
            std::fs::write(&key, &data).unwrap();
            let error = acceptor(&chain, &key, name).err().unwrap();
            assert!(!error.contains("SECRET") && !error.contains(&data));
        }
        std::fs::write(&key, private).unwrap();
        for path in [&key, &chain] {
            let bytes = std::fs::read(path).unwrap();
            std::fs::OpenOptions::new()
                .append(true)
                .open(path)
                .unwrap()
                .set_len(1024 * 1024 + 1)
                .unwrap();
            assert!(acceptor(&chain, &key, name).is_err());
            std::fs::write(path, bytes).unwrap();
        }
        std::fs::write(&chain, "").unwrap();
        assert!(acceptor(&chain, &key, name).is_err());
    }
}
