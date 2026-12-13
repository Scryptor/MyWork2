//! Отдельный центр сертификации мастерской для браузера телефона.
//! На диск попадает только одна пара корня. Ключ сервера живёт до остановки порта.
use chrono::{DateTime, Datelike, Duration, Utc};
use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DnType, ExtendedKeyUsagePurpose,
    GeneralSubtree, IsCa, Issuer, KeyPair, KeyUsagePurpose, NameConstraints, PublicKeyData,
    SanType,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{ErrorKind, Write};
use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::crypto::ring::default_provider;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use tokio_rustls::rustls::server::ParsedCertificate;

const CREATE: &str = "Не удалось создать сертификат для телефона";
const DAMAGED: &str = "Файл phone-ca.json повреждён. Восстановите его из защищённой копии";
const SAVE: &str = "Не удалось сохранить сертификат для телефона в папке данных";
const READ: &str = "Не удалось прочитать файл phone-ca.json в папке данных";
const ROOT_LIFE: Duration = Duration::days(3650);

pub(super) struct Identity {
    pub acceptor: TlsAcceptor,
    /// Для установки на телефон отдаём только публичный DER корня.
    pub certificate: Vec<u8>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Root {
    issued: i64,
    certificate: Vec<u8>,
    key: Vec<u8>,
    checksum: [u8; 32],
}

fn checksum(issued: i64, certificate: &[u8], key: &[u8]) -> [u8; 32] {
    Sha256::new()
        .chain_update(issued.to_be_bytes())
        .chain_update(certificate)
        .chain_update(key)
        .finalize()
        .into()
}

/// При повторном выпуске серверного сертификата имя издателя должно остаться прежним.
fn issuer_params(key: &KeyPair) -> CertificateParams {
    let mut params = CertificateParams::default();
    let short = hex::encode_upper(&params.key_identifier(key)[..6]);
    params
        .distinguished_name
        .push(DnType::CommonName, format!("MyWork {short}"));
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    // ОС может не учитывать ограничения доверенного корня. Адрес дополнительно
    // проверяем сами, а в сертификат сервера вносим только один IP.
    params.name_constraints = Some(NameConstraints {
        permitted_subtrees: vec![
            GeneralSubtree::IpAddress(CidrSubnet::from_v4_prefix([10, 0, 0, 0], 8)),
            GeneralSubtree::IpAddress(CidrSubnet::from_v4_prefix([172, 16, 0, 0], 12)),
            GeneralSubtree::IpAddress(CidrSubnet::from_v4_prefix([192, 168, 0, 0], 16)),
            GeneralSubtree::DnsName("invalid".into()),
        ],
        excluded_subtrees: vec![],
    });
    params
}

impl Root {
    fn open(dir: &Path, start: DateTime<Utc>) -> Result<Self, String> {
        let path = dir.join("phone-ca.json");
        match std::fs::symlink_metadata(&path) {
            Ok(meta) => {
                if !meta.is_file() || meta.len() > 16 * 1024 {
                    return Err(DAMAGED.into());
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    if meta.permissions().mode() & 0o077 != 0 {
                        return Err(
                            "Закройте другим пользователям доступ к файлу phone-ca.json".into()
                        );
                    }
                }
                let bytes = std::fs::read(path).map_err(|_| READ)?;
                let saved: Self = serde_json::from_slice(&bytes).map_err(|_| DAMAGED)?;
                if saved.checksum != checksum(saved.issued, &saved.certificate, &saved.key) {
                    return Err(DAMAGED.into());
                }
                return Ok(saved);
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(_) => return Err(READ.into()),
        }

        let key = KeyPair::generate().map_err(|_| CREATE)?;
        let mut params = issuer_params(&key);
        params.not_before = SystemTime::from(start).into();
        params.not_after = SystemTime::from(start + ROOT_LIFE).into();
        let certificate = params.self_signed(&key).map_err(|_| CREATE)?.der().to_vec();
        let key = key.serialize_der();
        let issued = start.timestamp();
        let saved = Self {
            issued,
            checksum: checksum(issued, &certificate, &key),
            certificate,
            key,
        };
        // На Unix NamedTempFile создаётся с правами 0600. Не заменяем файл, который
        // мог появиться между проверкой и записью, даже при одновременном запуске.
        let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|_| SAVE)?;
        let bytes = serde_json::to_vec(&saved).map_err(|_| SAVE)?;
        temp.write_all(&bytes)
            .and_then(|()| temp.as_file().sync_all())
            .map_err(|_| SAVE)?;
        temp.persist_noclobber(path).map_err(|_| SAVE)?;
        Ok(saved)
    }
}

pub(super) fn identity(dir: &Path, ip: Ipv4Addr, now: DateTime<Utc>) -> Result<Identity, String> {
    if !ip.is_private() {
        return Err("Выберите частный IPv4-адрес этого компьютера".into());
    }
    if !(1971..=9988).contains(&now.year()) {
        return Err("Проверьте системную дату компьютера".into());
    }
    let start = now - Duration::minutes(5);
    let root = Root::open(dir, start)?;
    let issued = DateTime::from_timestamp(root.issued, 0).ok_or(DAMAGED)?;
    if now < issued || now >= issued + ROOT_LIFE {
        return Err(
            "Проверьте системную дату и срок действия корневого сертификата для телефона".into(),
        );
    }
    let ca = KeyPair::try_from(root.key).map_err(|_| DAMAGED)?;
    let der = CertificateDer::from(root.certificate.as_slice());
    let parsed = ParsedCertificate::try_from(&der).map_err(|_| DAMAGED)?;
    if parsed.subject_public_key_info().as_ref() != ca.subject_public_key_info() {
        return Err(DAMAGED.into());
    }
    let issuer = Issuer::new(issuer_params(&ca), ca);
    let mut params = CertificateParams::default();
    params
        .distinguished_name
        .push(DnType::CommonName, format!("MyWork {ip}"));
    params.subject_alt_names = vec![SanType::IpAddress(ip.into())];
    params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    params.use_authority_key_identifier_extension = true;
    params.not_before = SystemTime::from(start.max(issued)).into();
    params.not_after =
        SystemTime::from((start + Duration::days(365)).min(issued + ROOT_LIFE)).into();
    let key = KeyPair::generate().map_err(|_| CREATE)?;
    let certificate = params.signed_by(&key, &issuer).map_err(|_| CREATE)?;
    let config = ServerConfig::builder_with_provider(Arc::new(default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|_| CREATE)?
        .with_no_client_auth()
        .with_single_cert(
            vec![certificate.into()],
            PrivatePkcs8KeyDer::from(key.serialize_der()).into(),
        )
        .map_err(|_| CREATE)?;
    Ok(Identity {
        acceptor: TlsAcceptor::from(Arc::new(config)),
        certificate: root.certificate,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use tokio_rustls::TlsConnector;
    use tokio_rustls::rustls::pki_types::{ServerName, UnixTime};
    use tokio_rustls::rustls::time_provider::TimeProvider;
    use tokio_rustls::rustls::{ClientConfig, RootCertStore};

    #[derive(Debug)]
    struct Clock(DateTime<Utc>);

    impl TimeProvider for Clock {
        fn current_time(&self) -> Option<UnixTime> {
            Some(UnixTime::since_unix_epoch(std::time::Duration::from_secs(
                self.0.timestamp().try_into().ok()?,
            )))
        }
    }

    fn start() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 13, 12, 0, 0).unwrap()
    }

    const OFFICE: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 21);
    const SECOND: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 50);

    /// Штатная проверка цепочки, имени и срока rustls. Данные не выходят в сеть.
    async fn trusted(host: &Identity, ca: &[u8], ip: Ipv4Addr, at: DateTime<Utc>) -> bool {
        let mut roots = RootCertStore::empty();
        roots.add(ca.to_vec().into()).unwrap();
        let config =
            ClientConfig::builder_with_details(Arc::new(default_provider()), Arc::new(Clock(at)))
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_root_certificates(roots)
                .with_no_client_auth();
        let connector = TlsConnector::from(Arc::new(config));
        let (client, server) = tokio::io::duplex(16 * 1024);
        let (connected, accepted) = tokio::join!(
            connector.connect(ServerName::from(ip), client),
            host.acceptor.accept(server),
        );
        connected.is_ok() && accepted.is_ok()
    }

    #[tokio::test]
    async fn one_root_per_workshop_signs_only_the_selected_ip_and_reissues_expired_leaves() {
        let dir = tempfile::tempdir().unwrap();
        let first = identity(dir.path(), OFFICE, start()).unwrap();
        let ca = &first.certificate;
        assert!(trusted(&first, ca, OFFICE, start()).await);
        assert!(!trusted(&first, ca, SECOND, start()).await);
        assert!(!trusted(&first, ca, Ipv4Addr::LOCALHOST, start()).await);
        let other = tempfile::tempdir().unwrap();
        let foreign = identity(other.path(), OFFICE, start()).unwrap();
        assert!(!trusted(&first, &foreign.certificate, OFFICE, start()).await);
        let later = start() + chrono::Duration::days(366);
        assert!(!trusted(&first, ca, OFFICE, later).await);
        let again = identity(dir.path(), OFFICE, later).unwrap();
        assert_eq!(&again.certificate, ca);
        assert!(trusted(&again, ca, OFFICE, later).await);
        let moved = identity(dir.path(), SECOND, later).unwrap();
        assert_eq!(&moved.certificate, ca);
        assert!(trusted(&moved, ca, SECOND, later).await);
        assert!(!trusted(&moved, ca, OFFICE, later).await);
    }

    #[test]
    fn non_private_addresses_never_create_a_root() {
        let dir = tempfile::tempdir().unwrap();
        for ip in [
            Ipv4Addr::UNSPECIFIED,
            Ipv4Addr::LOCALHOST,
            Ipv4Addr::new(203, 0, 113, 1),
        ] {
            assert!(identity(dir.path(), ip, start()).is_err());
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn root_key_stays_private_and_a_damaged_or_expired_root_is_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let first = identity(dir.path(), OFFICE, start()).unwrap();
        let path = dir.path().join("phone-ca.json");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
        let original = std::fs::read(&path).unwrap();
        let saved: serde_json::Value = serde_json::from_slice(&original).unwrap();
        let key: Vec<u8> = serde_json::from_value(saved["key"].clone()).unwrap();
        assert!(!first.certificate.windows(key.len()).any(|part| part == key));
        let expired = start() + chrono::Duration::days(3651);
        assert!(identity(dir.path(), OFFICE, expired).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        for field in ["key", "certificate"] {
            let mut damaged = saved.clone();
            let byte = damaged[field].as_array_mut().unwrap().last_mut().unwrap();
            *byte = (byte.as_u64().unwrap() ^ 1).into();
            let bytes = serde_json::to_vec(&damaged).unwrap();
            std::fs::write(&path, &bytes).unwrap();
            assert!(identity(dir.path(), OFFICE, start()).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
        std::fs::write(&path, "broken").unwrap();
        assert!(identity(dir.path(), OFFICE, start()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"broken");
    }
}
