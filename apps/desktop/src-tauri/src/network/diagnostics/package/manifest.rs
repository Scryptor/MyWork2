//! Опись заверяет точный ZIP и имя файла в выпусках MyWork.
//! Она не меняет статус подписи издателя программы для Windows.
use super::{PackageInfo, trial};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::Deserialize;

pub(super) const LIMIT: u64 = 16 * 1024;
const INVALID: &str = "Не удалось проверить подпись или содержимое описи MyWork Diagnostics.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    payload: String,
    signature: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    kind: String,
    version: String,
    size: u64,
    sha256: String,
    signed: bool,
    tag: String,
    name: String,
}

// Serde принимает структуру и в виде последовательности. Требуем объект,
// а повторяющиеся поля проверяем при разборе исходных байтов в структуру.
fn object<'de, T: Deserialize<'de>>(bytes: &'de [u8]) -> Result<T, String> {
    if !bytes.trim_ascii_start().starts_with(b"{") {
        return Err(INVALID.into());
    }
    serde_json::from_slice(bytes).map_err(|_| INVALID.into())
}

fn version(value: &str) -> Result<Version, String> {
    let v = Version::parse(value).map_err(|_| INVALID)?;
    if !v.pre.is_empty() || !v.build.is_empty() {
        return Err(INVALID.into());
    }
    Ok(v)
}

pub(super) fn parse(text: &str) -> Result<(PackageInfo, String), String> {
    let p: Payload = object(text.as_bytes())?;
    let tag = p.tag.strip_prefix('v').ok_or(INVALID)?;
    let info = PackageInfo {
        version: p.version,
        size: p.size,
        sha256: p.sha256,
        signed: p.signed,
    };
    if p.kind != "mywork-diagnostics-v1"
        || version(&info.version)? < version(trial::VERSION)?
        || version(tag)? < Version::new(3, 0, 1)
        || info.signed
        || p.name != info.filename()
        || !(1..=128 * 1024 * 1024).contains(&info.size)
        || info.sha256.len() != 64
        || !info
            .sha256
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        || (info.version == trial::VERSION && info != PackageInfo::trial())
    {
        return Err(INVALID.into());
    }
    Ok((info, p.tag))
}

pub(super) struct Manifest {
    pub info: PackageInfo,
    tag: String,
    pub envelope: Vec<u8>,
}

impl Manifest {
    pub fn verify(bytes: &[u8], key: &str) -> Result<Self, String> {
        if bytes.len() as u64 > LIMIT {
            return Err(INVALID.into());
        }
        let signed: Envelope = object(bytes)?;
        let decode = |raw: &str| {
            let bytes = STANDARD.decode(raw.trim()).map_err(|_| INVALID)?;
            String::from_utf8(bytes).map_err(|_| INVALID)
        };
        let public = PublicKey::decode(&decode(key)?).map_err(|_| INVALID)?;
        let signature = Signature::decode(&decode(&signed.signature)?).map_err(|_| INVALID)?;
        public
            .verify(signed.payload.as_bytes(), &signature, false)
            .map_err(|_| INVALID)?;
        let (info, tag) = parse(&signed.payload)?;
        let fields = signature.trusted_comment().split('\t');
        if !fields
            .clone()
            .filter_map(|s| s.strip_prefix("file:"))
            .eq(["diagnostics-manifest.json"])
            || !fields
                .filter_map(|s| s.strip_prefix("version:"))
                .eq([&info.version])
        {
            return Err(INVALID.into());
        }
        Ok(Self {
            info,
            tag,
            envelope: bytes.to_vec(),
        })
    }

    pub fn url(&self) -> String {
        format!(
            "https://github.com/Scryptor/MyWork2/releases/download/{}/{}",
            self.tag,
            self.info.filename()
        )
    }
}
