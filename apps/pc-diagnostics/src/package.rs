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
