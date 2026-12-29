use crate::{MAX_LABELS, Result};
use regex::Regex;
use std::sync::LazyLock;

pub(crate) fn compiled(s: &str) -> Regex {
    Regex::new(s).unwrap_or_else(|e| panic!("Ошибка в шаблоне разбора: {e}"))
}

static RANGE: LazyLock<Regex> = LazyLock::new(|| {
    compiled(
        r"(?i)^([0-9]+(?:[.,][0-9]+)?)\s*[-–—]\s*([0-9]+(?:[.,][0-9]+)?)(?:\s*(?:шаг|step|через)\s*([0-9]+(?:[.,][0-9]+)?))?$",
    )
});
pub(crate) fn number(text: &str) -> Result<f64> {
    text.replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && n.abs() <= 1e12)
        .ok_or_else(|| "Проверьте число".into())
}
pub(crate) fn fmt(x: f64) -> String {
    format!("{x:.6}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .replace('.', ",")
}
pub(crate) fn split(line: &str) -> Vec<String> {
    const MULT: [char; 6] = ['×', 'x', 'х', 'X', 'Х', '*'];
    let mut result = vec![];
    let mut current = String::new();
    for (i, c) in line.char_indices() {
        let decimal = c == ','
            && current.ends_with(|ch: char| ch.is_ascii_digit())
            && line[i + 1..].starts_with(|ch: char| ch.is_ascii_digit())
            && (!current.contains(MULT)
                || !line[i + 1..]
                    .trim_start_matches(|ch: char| ch.is_ascii_digit())
                    .starts_with(MULT));
        if c.is_whitespace() || (c == ',' && !decimal) {
            if !current.is_empty() {
                result.push(std::mem::take(&mut current));
            }
        } else {
            current.push(c);
        }
    }
    if !current.is_empty() {
        result.push(current);
    }
    result
}
pub(crate) fn check_len(len: usize) -> Result<()> {
    if len > MAX_LABELS {
        return Err(format!("В серии допустимо не более {MAX_LABELS} этикеток"));
    }
    Ok(())
}

pub(crate) fn expand(text: &str) -> Result<Vec<String>> {
    let mut out = vec![];
    for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let parts = if RANGE.is_match(line) {
            vec![line.to_string()]
        } else {
            split(line)
        };
        for part in parts {
            if let Some(c) = RANGE.captures(&part) {
                // Считаем целыми миллионными, чтобы последний шаг не пропал из-за округления.
                let fixed = |s: &str| -> Result<i64> {
                    if s.split_once([',', '.']).is_some_and(|(_, f)| f.len() > 6) {
                        return Err("Допускается до шести знаков после запятой".into());
                    }
                    Ok((number(s)? * 1e6).round() as i64)
                };
                let (a, b, step) = (
                    fixed(&c[1])?,
                    fixed(&c[2])?,
                    fixed(c.get(3).map_or("1", |s| s.as_str()))?,
                );
                if b < a || step <= 0 {
                    return Err("Укажите ряд по возрастанию и положительный шаг".into());
                }
                let count = (b - a) / step + 1;
                if count > MAX_LABELS as i64 {
                    return Err("Слишком длинный ряд, предел 500".into());
                }
                check_len(out.len() + count as usize)?;
                out.extend((0..count).map(|i| fmt((a + step * i) as f64 / 1e6)));
            } else {
                out.push(part);
                check_len(out.len())?;
            }
        }
    }
    Ok(out)
}
