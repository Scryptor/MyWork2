//! Справочные сведения о типе устройства по первым восьми цифрам IMEI.
use crate::{Actor, Core, CoreError};
use chrono::NaiveDate;
use mw_domain::{permission::Permission, validation::FieldError};
use serde::{Deserialize, Serialize};

/// Ровно восемь цифр TAC, включая начальные нули.
#[derive(Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TacQuery {
    #[schema(pattern = "^[0-9]{8}$")]
    pub tac: String,
}

#[derive(Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct TacSource {
    pub name: String,
    pub date: NaiveDate,
}

/// Если марка не определена, в model исходная подпись для ручной сверки.
#[derive(Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct TacDevice {
    pub brand: String,
    pub model: String,
    #[schema(required = true)]
    pub manufacturer: Option<String>,
    pub sources: Vec<TacSource>,
}

/// Несколько вариантов означают расхождение, пустой список — неизвестный TAC.
#[derive(Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct TacResult {
    pub devices: Vec<TacDevice>,
}

impl Core {
    pub fn lookup_tac(&self, actor: &Actor, query: TacQuery) -> Result<TacResult, CoreError> {
        actor.require(Permission::OrdersCreate)?;
        let tac = query.tac.as_bytes();
        if tac.len() != 8 || !tac.iter().all(u8::is_ascii_digit) {
            return Err(CoreError::Validation(vec![FieldError::with_message(
                "tac",
                "invalid",
                "Для поиска нужны первые восемь цифр IMEI",
            )]));
        }
        let code = tac
            .iter()
            .fold(0, |n, digit| n * 10 + u32::from(digit - b'0'));
        let devices = lookup(CATALOG, code)
            .ok_or_else(|| CoreError::Internal("Повреждён справочник TAC".into()))?;
        Ok(TacResult { devices })
    }
}

// Формат TAC1 описан в tac/README.md. Файл входит в сервер, чтения с диска и
// распаковки всего справочника при вводе номера нет.
const CATALOG: &[u8] = include_bytes!("catalog.bin");

fn parts(data: &[u8]) -> Option<(&[[u8; 8]], &[u8])> {
    if !data.starts_with(b"TAC1") {
        return None;
    }
    let count = u32::from_be_bytes(data.get(4..8)?.try_into().ok()?) as usize;
    let (index, strings) = data.get(24..)?.split_at_checked(count.checked_mul(8)?)?;
    Some((index.as_chunks::<8>().0, strings))
}

fn key(entry: &[u8; 8]) -> u32 {
    u32::from_be_bytes([entry[0], entry[1], entry[2], entry[3]])
}

fn lookup(data: &[u8], tac: u32) -> Option<Vec<TacDevice>> {
    let (index, strings) = parts(data)?;
    let Ok(pos) = index.binary_search_by_key(&tac, key) else {
        return Some(Vec::new());
    };
    let offset = u32::from_be_bytes(index[pos][4..].try_into().ok()?) as usize;
    let tail = strings.get(offset..)?;
    let end = tail.iter().position(|b| *b == 0)?;
    let records = str::from_utf8(&tail[..end]).ok()?;
    let source = |name: &str, stamp: &[u8]| {
        Some(TacSource {
            name: name.to_owned(),
            date: NaiveDate::parse_from_str(str::from_utf8(stamp).ok()?, "%Y%m%d").ok()?,
        })
    };
    records
        .split('\n')
        .map(|record| {
            let mut fields = record.split('\t');
            let sources = match fields.next()? {
                "O" => vec![source("Optus", &data[8..16])?],
                "M" => vec![source("MoazEb", &data[16..24])?],
                "B" => vec![
                    source("Optus", &data[8..16])?,
                    source("MoazEb", &data[16..24])?,
                ],
                _ => return None,
            };
            let brand = fields.next()?;
            let model = fields.next()?;
            let manufacturer = fields.next()?;
            if model.is_empty() || fields.next().is_some() {
                return None;
            }
            Some(TacDevice {
                brand: brand.into(),
                model: model.into(),
                manufacturer: (!manufacturer.is_empty()).then(|| manufacturer.into()),
                sources,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn invalid_catalog_is_not_a_miss() {
        for invalid in [
            &b""[..],
            b"TAC1",
            &CATALOG[..30],
            &CATALOG[..CATALOG.len() / 5],
        ] {
            assert!(lookup(invalid, 35004084).is_none());
        }
    }

    #[test]
    fn every_tac_is_an_exact_sorted_key_with_sources() {
        let (index, _) = parts(CATALOG).unwrap();
        assert!(index.len() > 250_000);
        let mut previous = None;
        for row in index {
            let code = key(row);
            assert!(previous.is_none_or(|last| last < code) && code < 100_000_000);
            let matches = lookup(CATALOG, code).unwrap();
            assert!(!matches.is_empty());
            for device in matches {
                assert!(!device.model.trim().is_empty() && !device.sources.is_empty());
                assert!(device.sources.iter().all(|s| !s.name.is_empty()));
            }
            previous = Some(code);
        }
    }
}
