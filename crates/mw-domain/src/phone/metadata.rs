use regex::Regex;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::{LazyLock, OnceLock};

#[derive(Deserialize)]
struct Metadata {
    regions: BTreeMap<String, Region>,
    codes: BTreeMap<String, (Vec<usize>, Vec<Format>)>,
}

#[derive(Deserialize)]
struct Region(String, Vec<usize>, String, #[serde(skip)] OnceLock<Regex>);

impl Region {
    fn prefix(&self) -> Option<&Regex> {
        (!self.2.is_empty()).then(|| self.3.get_or_init(|| pattern(&format!("^(?:{})", self.2))))
    }
}

/// Дополнительное начало для поиска во время набора, например, «8029» → «29»
/// в Беларуси. Для сохранения номера такой неполный разбор не годится.
pub fn national_start<'a>(digits: &'a str, country: &str) -> Option<&'a str> {
    let end = DATA.regions.get(country)?.prefix()?.find(digits)?.end();
    (end > 0 && end < digits.len()).then(|| &digits[end..])
}

#[derive(Deserialize)]
struct Format(
    String,
    String,
    String,
    #[serde(skip)] OnceLock<(Regex, Regex)>,
);

fn pattern(s: &str) -> Regex {
    Regex::new(s).unwrap_or_else(|e| panic!("Некорректный шаблон справочника телефонов: {e}"))
}

impl Format {
    fn patterns(&self) -> &(Regex, Regex) {
        self.3.get_or_init(|| {
            (
                pattern(&format!("^(?:{})", self.0)),
                pattern(&format!("^{}$", self.1)),
            )
        })
    }
}

// Версия и источник указаны в apps/ui/scripts/phone-metadata.mjs и в уведомлениях о лицензиях.
static DATA: LazyLock<Metadata> = LazyLock::new(|| {
    serde_json::from_str(include_str!("metadata.json"))
        .unwrap_or_else(|e| panic!("Некорректный справочник телефонов: {e}"))
});

pub fn calling_code(country: &str) -> Option<&'static str> {
    DATA.regions.get(country).map(|region| region.0.as_str())
}

pub fn split_code(digits: &str) -> Option<(&str, &str)> {
    (1..=3).find_map(|len| {
        digits
            .split_at_checked(len)
            .filter(|(code, _)| DATA.codes.contains_key(*code))
    })
}

/// Только структурная проверка. Номер может принадлежать ещё не внесённому в справочник оператору.
pub fn valid_number(digits: &str, country: &str) -> bool {
    if !digits.bytes().all(|n| n.is_ascii_digit()) {
        return false;
    }
    match country {
        "none" => digits.len() >= 5,
        "intl" => split_code(digits).is_some_and(|(code, n)| DATA.codes[code].0.contains(&n.len())),
        _ => DATA
            .regions
            .get(country)
            .is_some_and(|Region(code, lengths, ..)| {
                digits
                    .strip_prefix(code.as_str())
                    .is_some_and(|n| lengths.contains(&n.len()))
            }),
    }
}

pub(super) fn international(digits: &str) -> String {
    let Some((code, n)) = split_code(digits) else {
        return format!("+{digits}");
    };
    if code == "7" && n.len() == 10 {
        return super::format_phone(n);
    }
    if code == "1" && n.len() == 10 {
        return format!("+1 {} {}-{}", &n[..3], &n[3..6], &n[6..]);
    }
    for format in &DATA.codes[code].1 {
        let (lead, groups) = format.patterns();
        if lead.is_match(n) && groups.is_match(n) {
            let grouped = groups.replace(n, format.2.as_str());
            if super::normalize_phone(&grouped) == n {
                return format!("+{code} {grouped}");
            }
        }
    }
    format!("+{code} {n}")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_phone_regions_and_patterns_are_readable() {
        for (code, (_, formats)) in &DATA.codes {
            assert_eq!(split_code(code), Some((code.as_str(), "")));
            for format in formats {
                format.patterns();
            }
        }
        for region in DATA.regions.values() {
            let _ = region.prefix();
            assert!(
                region
                    .1
                    .iter()
                    .all(|len| DATA.codes[&region.0].0.contains(len))
            );
        }
    }
}
