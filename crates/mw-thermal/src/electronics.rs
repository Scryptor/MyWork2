use crate::{
    Page, Result,
    catalog::TABLES,
    forms::Fields,
    series::{check_len, compiled, fmt, number, split},
};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

static VALUE: LazyLock<Regex> = LazyLock::new(|| {
    compiled(r"^([0-9]*\.?[0-9]*)(мк|[pnumkKMGRrVvAАВпнмкКМГ])?([0-9]*)([^0-9]*)$")
});
static RATING: LazyLock<Regex> =
    LazyLock::new(|| compiled(r"^([0-9]+(?:\.[0-9]+)?)(Вт|V|В|W|A|А|%)$"));
static RANGE: LazyLock<Regex> =
    LazyLock::new(|| compiled(r"(?i)^(E3|E6|E12|E24)\s*:\s*(\S+?)\s*[-–—]\s*(\S+)$"));

fn rating(s: &str) -> Result<String> {
    let Some(c) = RATING.captures(s) else {
        return Ok(s.replace('.', ","));
    };
    let unit = match &c[2] {
        "V" | "В" => "В",
        "A" | "А" => "А",
        "W" | "Вт" => "Вт",
        _ => "%",
    };
    Ok(format!("{} {unit}", fmt(number(&c[1])?)))
}

fn value(input: &str, unit: &str) -> Result<(f64, String)> {
    let raw = input
        .replace(char::is_whitespace, "")
        .replace(',', ".")
        .replace(['µ', 'μ'], "u");
    let (s, extra) = raw.split_once('/').unwrap_or((&raw, ""));
    let note = rating(extra)?;
    if unit == "Ф"
        && s.len() == 3
        && s.bytes().all(|b| b.is_ascii_digit())
        && matches!(s.as_bytes()[2], b'1'..=b'6')
    {
        let exp = i32::from(s.as_bytes()[2] - b'0') - 12;
        return Ok((number(&s[..2])? * 10f64.powi(exp), note));
    }
    let c = VALUE.captures(s).ok_or("Проверьте запись номинала")?;
    let (a, mark, b, word) = (&c[1], c.get(2).map_or("", |m| m.as_str()), &c[3], &c[4]);
    let expected = match word {
        "" => unit,
        "Ом" | "ом" | "Ohm" | "ohm" | "Ω" => "Ом",
        "Ф" | "ф" | "F" | "f" => "Ф",
        "Гн" | "гн" | "H" => "Гн",
        "Гц" | "гц" | "Hz" | "hz" => "Гц",
        "А" | "а" | "A" | "a" => "А",
        "В" | "в" | "V" | "v" => "В",
        _ => "",
    };
    // Буква Г входит и в название единицы, и в приставку «гига».
    let (mark, expected) = match (mark, word) {
        ("Г", "н") => ("", "Гн"),
        ("Г", "ц") => ("", "Гц"),
        _ => (mark, expected),
    };
    let correct = match mark {
        "R" | "r" => unit == "Ом",
        "V" | "v" | "В" => unit == "В",
        "A" | "А" => unit == "А",
        _ => true,
    };
    if expected != unit || !correct {
        return Err(format!("Ожидается единица {unit}"));
    }
    let num = if b.is_empty() {
        number(a)?
    } else {
        if mark.is_empty() || a.contains('.') {
            return Err("В числе два десятичных разделителя".into());
        }
        number(&format!("{a}.{b}"))?
    };
    let exp = match mark {
        "p" | "п" => -12,
        "n" | "н" => -9,
        "u" | "мк" => -6,
        "m" | "м" => -3,
        "k" | "K" | "к" | "К" => 3,
        "M" | "М" => 6,
        "G" | "Г" => 9,
        "" if unit == "Ф" && word.is_empty() => -12,
        _ => 0,
    };
    Ok((num * 10f64.powi(exp), note))
}

fn code(x: f64, digits: i32, limit: i32) -> String {
    for e in (-15..=12).rev() {
        let m = x / 10f64.powi(e);
        let rounded = m.round();
        if (10f64.powi(digits - 1)..10f64.powi(digits)).contains(&rounded)
            && (m - rounded).abs() <= 1e-6 * rounded
        {
            if (0..=limit).contains(&e) {
                return format!("{rounded}{e}");
            }
            if e < 0 && digits + e >= 0 {
                let mut text = rounded.to_string();
                text.insert((digits + e) as usize, 'R');
                return text;
            }
        }
    }
    String::new()
}

fn codes(kind: &str, val: f64) -> String {
    let mut out = vec![];
    match kind {
        "resistor" if val == 0. => return "000".into(),
        "resistor" => out.extend([code(val, 2, 9), code(val, 3, 9)]),
        "pot" => return code(val, 2, 9),
        "capacitor" => {
            let pf = val * 1e12;
            if (9999.99..999999.).contains(&pf) {
                out.push(format!("{} мкФ", fmt(pf / 1e6)))
            } else if (999.999..9999.99).contains(&pf) {
                out.push(format!("{} пФ", fmt(pf)))
            }
            out.push(code(pf, 2, 6));
        }
        _ => {}
    }
    out.into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

fn display(x: f64, unit: &str, kind: &str) -> Result<String> {
    if kind == "electrolytic" {
        return Ok(format!("{} мкФ", fmt(x / 1e-6)));
    }
    let scales = TABLES["scale"][unit]
        .as_array()
        .ok_or("Неизвестная единица")?;
    for (i, scale) in scales.iter().enumerate() {
        let factor = scale[0].as_f64().ok_or("Некорректная шкала")?;
        if x >= factor * 0.999999 || i + 1 == scales.len() {
            let n = fmt(x / factor);
            if x > 0. && n == "0" {
                return Err("Слишком малое значение".into());
            }
            return Ok(format!("{n} {}", scale[1].as_str().unwrap_or_default()));
        }
    }
    Err("Проверьте номинал".into())
}

fn tokens(line: &str, unit: &str) -> Vec<String> {
    if unit.is_empty() {
        return line
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
            .collect();
    }
    let mut tokens: Vec<String> = vec![];
    for t in split(line) {
        if let Some(last) = tokens.last_mut()
            && (t.starts_with('/') || !t.contains(|c: char| c.is_ascii_digit()))
        {
            last.push_str(&t);
        } else {
            tokens.push(t);
        }
    }
    tokens
}

pub(crate) fn pages(v: &Value) -> Result<Vec<Page>> {
    let kind = v.s("kind");
    let part = &TABLES["parts"][kind];
    let unit = part.s("unit");
    let mut pages = vec![];
    for (i, line) in v.s("values").lines().map(str::trim).enumerate() {
        if line.is_empty() {
            continue;
        }
        let fields: Vec<_> = line.split(';').map(str::trim).collect();
        if fields.len() > 3 {
            return Err(format!(
                "Строка {}. Укажите номинал, корпус и пометку",
                i + 1
            ));
        }
        let fallback = |idx: usize, key: &str| {
            fields
                .get(idx)
                .copied()
                .filter(|s| !s.is_empty())
                .unwrap_or(v.s(key).trim())
        };
        let mut push = |name: &str, val: f64, rating: &str| -> Result<()> {
            check_len(pages.len() + 1)?;
            let name = if unit.is_empty() {
                name.to_string()
            } else {
                display(val, unit, kind)?
            };
            if name.is_empty() {
                return Err("Нужна маркировка детали".into());
            }
            let title = if v.flag("show_title") {
                part.s("short")
            } else {
                ""
            };
            let package = format!("{} {}", title, fallback(1, "package"))
                .trim()
                .to_owned();
            let smd = if v.flag("show_codes") {
                codes(kind, val)
            } else {
                String::new()
            };
            let line = [smd.as_str(), rating, fallback(2, "note")]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            let mut page = Page::text([name, package, line]);
            if v.flag("show_symbol") {
                page = page.icon(&format!("fx:{}", part.s("symbol")));
            }
            pages.push(page);
            Ok(())
        };
        let parse = |token: &str| {
            value(token, unit).map_err(|e| {
                format!(
                    "Строка {}, «{}». {e}",
                    i + 1,
                    token.chars().take(48).collect::<String>()
                )
            })
        };
        if let Some(c) = RANGE.captures(fields[0])
            && !unit.is_empty()
        {
            let (lo, hi) = (parse(&c[2])?.0, parse(&c[3])?.0);
            let group = &TABLES["series"][c[1].to_ascii_uppercase()];
            let mut found = false;
            for exp in -13..10 {
                for m in group.as_array().ok_or("Укажите E3, E6, E12 или E24")? {
                    let val = m.as_f64().unwrap_or_default() * 10f64.powi(exp);
                    if val >= lo * (1. - 1e-9) && val <= hi * (1. + 1e-9) {
                        push("", val, "")?;
                        found = true;
                    }
                }
            }
            if !found {
                return Err(format!(
                    "Строка {}. В этих границах нет номиналов ряда",
                    i + 1
                ));
            }
        } else {
            let items = if fields.len() > 1 {
                vec![fields[0].to_string()]
            } else {
                tokens(line, unit)
            };
            for t in items {
                if unit.is_empty() {
                    push(&t, 0., "")?
                } else {
                    let (n, rating) = parse(&t)?;
                    push("", n, &rating)?;
                }
            }
        }
    }
    Ok(pages)
}
