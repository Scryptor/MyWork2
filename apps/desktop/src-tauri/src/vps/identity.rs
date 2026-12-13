//! Один центр на установку. Закрытый ключ сервера остаётся на VPS, ключ центра — у владельца.
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use rcgen::{
    BasicConstraints, CertificateParams, CertificateSigningRequestParams, DnType,
    ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair, KeyUsagePurpose, SanType,
};
use serde::{Deserialize, Serialize};
use std::net::{Ipv4Addr, SocketAddrV4};
use time::OffsetDateTime;
use zeroize::Zeroize;

const ERROR: &str = "publish_failed";
const DAY: i64 = 86400;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Authority {
    issued: i64,
    key: String,
    certificate: String,
}

impl Drop for Authority {
    fn drop(&mut self) {
        self.key.zeroize();
    }
}

pub(crate) struct Certificate {
    pub der: Vec<u8>,
    pub expires: i64,
}

fn params(key: &KeyPair, issued: i64) -> Result<CertificateParams, String> {
    let mut params = CertificateParams::default();
    let name = format!(
        "MyWork VPS {}",
        hex::encode_upper(&params.key_identifier(key)[..8])
    );
    params.distinguished_name.push(DnType::CommonName, name);
    params.not_before = date(issued)?;
    params.not_after = date(issued + 3650 * DAY)?;
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    Ok(params)
}
fn date(ts: i64) -> Result<OffsetDateTime, String> {
    OffsetDateTime::from_unix_timestamp(ts).map_err(|_| ERROR.into())
}

impl Authority {
    pub fn generate(now: i64) -> Result<Self, String> {
        let issued = now - 300;
        let key = KeyPair::generate().map_err(|_| ERROR)?;
        let cert = params(&key, issued)?.self_signed(&key).map_err(|_| ERROR)?;
        Ok(Self {
            issued,
            key: STANDARD.encode(key.serialize_der()),
            certificate: STANDARD.encode(cert.der()),
        })
    }

    pub fn der(&self) -> Result<Vec<u8>, String> {
        STANDARD.decode(&self.certificate).map_err(|_| ERROR.into())
    }

    pub fn issue(&self, ip: Ipv4Addr, now: i64, csr: &[u8]) -> Result<Certificate, String> {
        if csr.len() > 8192 || self.issued > now || self.issued < now - 3650 * DAY + DAY {
            return Err(ERROR.into());
        }
        let mut req = CertificateSigningRequestParams::from_der(&csr.into()).map_err(|_| ERROR)?;
        let key =
            KeyPair::try_from(STANDARD.decode(&self.key).map_err(|_| ERROR)?).map_err(|_| ERROR)?;
        let issuer = Issuer::new(params(&key, self.issued)?, key);
        // Параметры запроса не используются. VPS не может попросить полномочия центра или чужой адрес.
        let mut leaf = CertificateParams::default();
        leaf.distinguished_name
            .push(DnType::CommonName, format!("MyWork {ip}"));
        leaf.subject_alt_names = vec![SanType::IpAddress(ip.into())];
        leaf.key_usages = vec![KeyUsagePurpose::DigitalSignature];
        leaf.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        leaf.use_authority_key_identifier_extension = true;
        leaf.not_before = date((now - 300).max(self.issued))?;
        let expires = (now + 365 * DAY - 300).min(self.issued + 3650 * DAY);
        leaf.not_after = date(expires)?;
        req.params = leaf;
        let der = req.signed_by(&issuer).map_err(|_| ERROR)?.der().to_vec();
        Ok(Certificate { der, expires })
    }
}

pub(super) fn pem(data: &[u8]) -> String {
    let mut out = "-----BEGIN CERTIFICATE-----\n".to_owned();
    for line in STANDARD.encode(data).as_bytes().chunks(64) {
        out.push_str(&String::from_utf8_lossy(line));
        out.push('\n');
    }
    out.push_str("-----END CERTIFICATE-----\n");
    out
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Invitation {
    v: u8,
    ip: Ipv4Addr,
    port: u16,
    pub install_id: String,
    pub root_sha256: String,
}
impl Invitation {
    pub fn address(&self) -> String {
        format!("{}:{}", self.ip, self.port)
    }
    fn valid(&self) -> bool {
        self.v == 1
            && matches!(self.port, 8443 | 18443..=18452)
            && !self.ip.is_loopback()
            && !self.ip.is_unspecified()
            && super::valid_id(&self.install_id)
            && self.root_sha256.len() == 64
            && self.root_sha256.bytes().all(|c| c.is_ascii_hexdigit())
    }
}

pub(super) fn invite(id: &str, address: &str, pin: &str) -> Result<String, String> {
    let addr: SocketAddrV4 = address.parse().map_err(|_| ERROR)?;
    let value = Invitation {
        v: 1,
        ip: *addr.ip(),
        port: addr.port(),
        install_id: id.into(),
        root_sha256: pin.into(),
    };
    if !value.valid() {
        return Err(ERROR.into());
    }
    Ok(format!(
        "MW1.{}",
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(&value).map_err(|_| ERROR)?)
    ))
}

pub(crate) fn invitation(text: &str) -> Result<Invitation, String> {
    const BAD: &str = "Проверьте приглашение. Скопируйте его целиком с компьютера владельца.";
    let payload = text
        .strip_prefix("MW1.")
        .filter(|s| s.len() <= 1024)
        .ok_or(BAD)?;
    let value: Invitation =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).map_err(|_| BAD)?)
            .map_err(|_| BAD)?;
    if !value.valid() {
        return Err(BAD.into());
    }
    Ok(value)
}
