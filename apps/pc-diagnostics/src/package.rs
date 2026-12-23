//! Состав сборщика v1. Закрепляются байты каждого файла, включая
//! управляемые зависимости и конфигурацию среды исполнения .NET.
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub const PROBE: &str = "ProbeHost.exe";

/// SHA-256 текста в формате sha256sum, UTF-8 без BOM, LF после каждой строки.
/// Сортировка по точному ASCII-имени, дубликаты с иным регистром запрещены.
pub fn package_hash(files: &[(String, [u8; 32])]) -> Option<[u8; 32]> {
    let mut names = BTreeSet::new();
    let mut sorted = BTreeMap::new();
    for (name, hash) in files {
        if name.len() > 255
            || name.starts_with('.')
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
            || !(name == PROBE
                || name == "createdump.exe"
                || name.ends_with(".dll")
                || name.ends_with(".json"))
            || !names.insert(name.to_ascii_lowercase())
        {
            return None;
        }
        sorted.insert(name.as_str(), hash);
    }
    if !sorted.contains_key(PROBE) {
        return None;
    }
    let mut digest = Sha256::new();
    for (name, hash) in sorted {
        digest.update(format!("{}  {name}\n", hex(*hash)));
    }
    Some(digest.finalize().into())
}

fn hex(bytes: [u8; 32]) -> String {
    use std::fmt::Write;
    let mut result = String::with_capacity(64);
    for n in bytes {
        write!(result, "{n:02x}").unwrap();
    }
    result
}

pub(crate) fn publisher_matches(expected: &str, signer: [u8; 32]) -> bool {
    expected.eq_ignore_ascii_case(&hex(signer))
}

pub fn pins_match(
    publisher: Option<&str>,
    package: Option<&str>,
    ui_signer: [u8; 32],
    probe_signer: [u8; 32],
    payload: [u8; 32],
) -> bool {
    ui_signer == probe_signer
        && publisher.is_some_and(|p| publisher_matches(p, ui_signer))
        && package.is_some_and(|p| p.eq_ignore_ascii_case(&hex(payload)))
}

/// Один список для упаковщика, окна и повторной проверки изолированной копии.
pub const PROBE_FILES: &str = include_str!("../packaging/probe-win-x64.txt");

pub fn probe_hash(files: &[(String, [u8; 32])]) -> Option<[u8; 32]> {
    let names: BTreeSet<_> = files.iter().map(|(name, _)| name.as_str()).collect();
    if !names.into_iter().eq(PROBE_FILES.lines()) {
        return None;
    }
    package_hash(files)
}

/// Подписанное окно содержит сумму списка выпуска, включая уведомления.
/// Само окно и производный SHA256SUMS в расчёт не входят.
pub fn layout_matches(
    marker: Option<&str>,
    files: &[(String, [u8; 32])],
    bootstrap: [u8; 32],
    worker: [u8; 32],
    notices: [u8; 32],
) -> bool {
    let Some(marker) = marker else { return false };
    let mut entries = BTreeMap::from([
        ("components/probe-bootstrap.exe".to_owned(), bootstrap),
        ("components/load-worker.exe".to_owned(), worker),
        ("notices/THIRD-PARTY.txt".to_owned(), notices),
    ]);
    for (name, hash) in files {
        if entries
            .insert(format!("components/probe/{name}"), *hash)
            .is_some()
        {
            return false;
        }
    }
    let mut digest = Sha256::new();
    for (name, hash) in entries {
        digest.update(format!("{}  {name}\n", hex(hash)));
    }
    marker == format!("MWDIAG-layout-v1={}", hex(digest.finalize().into()))
}

#[derive(Clone, Copy, Debug)]
pub struct BootstrapStart {
    pub session: uuid::Uuid,
    pub owner: u32,
}

impl BootstrapStart {
    pub fn parse<'a>(args: impl IntoIterator<Item = &'a str>) -> Option<Self> {
        let mut args = args.into_iter();
        let id = args.next()?;
        let pid = args.next()?;
        let session = uuid::Uuid::try_parse(id).ok()?;
        let owner: u32 = pid.parse().ok()?;
        (args.next().is_none()
            && owner > 0
            && owner <= i32::MAX as u32
            && owner.to_string() == pid
            && session.get_version() == Some(uuid::Version::Random)
            && session.get_variant() == uuid::Variant::RFC4122
            && session.to_string() == id)
            .then_some(Self { session, owner })
    }
}
