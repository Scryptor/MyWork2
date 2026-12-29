use crate::{
    Page, Result,
    catalog::TABLES,
    electronics,
    forms::Fields,
    series::{self, check_len, compiled, fmt, number, split},
};
use chrono::{Days, Months, NaiveDate};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

static THREADS: LazyLock<Regex> = LazyLock::new(|| {
    compiled(r"^[MmМм]?([0-9]+(?:[.,][0-9]+)?)[-–—][MmМм]?([0-9]+(?:[.,][0-9]+)?)$")
});
static TIMES: LazyLock<Regex> = LazyLock::new(|| compiled(r"\s*[xXХх×*]\s*"));

fn join(a: &str, b: &str) -> String {
    [a.trim(), b.trim()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

fn fasteners(single: bool, v: &Value) -> Result<Vec<Page>> {
    let kind = &TABLES["fasteners"][v.s("kind")];
    let mut out = vec![];
    let mut add = |raw: &str, parts: &[&str]| -> Result<()> {
        check_len(out.len() + 1)?;
        if parts.len() > 4 {
            return Err("Для метиза укажите размер, стандарт, материал и пометку".into());
        }
        let fallback = |i: usize, key: &str| {
            parts
                .get(i)
                .copied()
                .filter(|s| !s.is_empty())
                .unwrap_or(v.s(key).trim())
        };
        let standard = match fallback(1, "standard") {
            "" => kind.s("standard"),
            s => s,
        };
        let mut size = TIMES.replace_all(raw.trim(), "×").to_string();
        if let Some(tail) = size.strip_prefix(['m', 'M', 'м', 'М']) {
            size = format!("M{}", tail.trim_start())
        }
        if size.is_empty() {
            return Err("Введите размер метиза".into());
        }
        if kind.flag("threaded") && size.starts_with(|c: char| c.is_ascii_digit()) {
            size.insert(0, 'M')
        }
        if !kind.flag("threaded")
            && size
                .strip_prefix('M')
                .is_some_and(|t| t.starts_with(|c: char| c.is_ascii_digit()))
        {
            size.remove(0);
        }
        let title = if v.flag("show_title") {
            kind.s("short")
        } else {
            ""
        };
        let mut page = Page::text([
            size,
            format!("{title} {standard}").trim().to_string(),
            join(fallback(2, "material"), fallback(3, "note")),
        ]);
        if v.flag("show_icon") {
            page = page.icon(&format!("fx:{}", kind.s("pictogram")));
            let drive = match v.s("drive") {
                "auto" => kind.s("drive"),
                "none" => "",
                other => other,
            };
            if !drive.is_empty() {
                page = page.icon(&format!("fx:{drive}"));
            }
        }
        out.push(page);
        Ok(())
    };
    if single {
        add(v.s("size"), &[])?
    } else {
        for line in v
            .s("sizes")
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if line.contains([';', '\t']) {
                let parts: Vec<_> = line.split([';', '\t']).map(str::trim).collect();
                add(parts[0], &parts)?;
            } else if let Some((base, sizes)) = line.split_once(':') {
                if base.trim().is_empty() || sizes.trim().is_empty() {
                    return Err("Пропущен диаметр или длина метиза".into());
                }
                for n in sizes
                    .split(|c: char| c == ',' || c.is_whitespace())
                    .filter(|s| !s.is_empty())
                {
                    add(&format!("{base}×{n}"), &[])?;
                }
            } else {
                for s in split(&TIMES.replace_all(line, "×")) {
                    add(&s, &[])?
                }
            }
        }
    }
    Ok(out)
}

fn thread(v: &Value, raw: &str) -> Result<Page> {
    let input = TIMES.replace_all(raw, "×");
    let (name, step, drill) = if let Some(g) = input.strip_prefix(['g', 'G', 'Г', 'г']) {
        let drill = TABLES["pipe"][g][1]
            .as_f64()
            .ok_or("Трубной резьбы нет в таблице")?;
        (format!("G{g}"), String::new(), drill)
    } else {
        let raw = input.strip_prefix(['m', 'M', 'м', 'М']).unwrap_or(&input);
        let (val, pitch) = raw.split_once('×').unwrap_or((raw, ""));
        let d = number(val)?;
        let row = &TABLES["metric"][d.to_string()];
        let coarse = row[0]
            .as_f64()
            .ok_or("Размер резьбы отсутствует в таблице")?;
        let pitch = if pitch.is_empty() {
            coarse
        } else {
            number(pitch)?
        };
        if pitch <= 0. || pitch >= d / 2. {
            return Err("Проверьте шаг резьбы".into());
        }
        let mut name = format!("M{}", fmt(d));
        let drill = if pitch == coarse {
            row[1].as_f64().ok_or("Для резьбы нет сверла")?
        } else {
            name.push_str(&format!("×{}", fmt(pitch)));
            ((d - pitch) * 10. + 1e-9).round() / 10.
        };
        (name, format!("шаг {}", fmt(pitch)), drill)
    };
    let (title, icon) = match v.s("tool") {
        "tap" => ("Метчик", "fx:tap"),
        "die" => ("Плашка", "fx:die"),
        _ => ("Метчик + плашка", "fx:tap_die"),
    };
    let mut hint = String::new();
    if v.flag("show_drill") && v["tool"] != "die" {
        hint = format!("сверло Ø{}", fmt(drill));
        if drill.fract() == 0. {
            hint.push_str(",0")
        }
    }
    Ok(
        Page::text([name, join(title, &step), join(&hint, v.s("note"))])
            .icon(if v.flag("show_icon") { icon } else { "" }),
    )
}

fn threads(v: &Value) -> Result<Vec<Page>> {
    let mut pages = vec![];
    for item in split(v.s("sizes")) {
        if let Some(range) = THREADS.captures(&item) {
            let (lo, hi) = (number(&range[1])?, number(&range[2])?);
            let before = pages.len();
            for d in TABLES["first"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_f64)
            {
                if (lo..=hi).contains(&d) {
                    pages.push(thread(v, &fmt(d))?);
                }
            }
            if pages.len() == before {
                return Err("В диапазоне нет размеров резьбы".into());
            }
        } else {
            pages.push(thread(v, &item)?);
        }
        check_len(pages.len())?;
    }
    Ok(pages)
}

fn sockets(v: &Value) -> Result<Vec<Page>> {
    let kind = &TABLES["tools"][v.s("tool")];
    let hex = kind["ref"] == "912";
    let drive = if kind.flag("drive") && v["drive"] != "none" {
        format!("{}″", v.s("drive"))
    } else {
        String::new()
    };
    let mut name = join(&drive, kind.s("short"));
    if let Some(c) = name.chars().next() {
        name.replace_range(..c.len_utf8(), &c.to_uppercase().to_string());
    }
    Ok(series::expand(v.s("sizes"))?
        .into_iter()
        .map(|mut size| {
            if size.ends_with(['\'', '"', '″']) {
                size = format!("{}″", size.trim_end_matches(['\'', '"', '″']))
            }
            let mut hint = String::new();
            if v.flag("show_ref")
                && let Ok(n) = number(&size)
                && let Some(m) = TABLES[if hex { "hex" } else { "bolts" }][n.to_string()].as_str()
            {
                hint = if hex {
                    format!("винт {m} DIN 912")
                } else {
                    format!("под {m}")
                };
            }
            let page = Page::text([size, name.clone(), join(&hint, v.s("note"))]);
            if v.flag("show_icon") {
                page.icon(&format!("fx:{}", kind.s("pictogram")))
            } else {
                page
            }
        })
        .collect())
}

fn due(date: NaiveDate, n: u32, unit: &str) -> Result<String> {
    if n == 0 || unit == "none" {
        return Ok(String::new());
    }
    if matches!(unit, "hours" | "km") {
        let suffix = if unit == "km" {
            "км"
        } else {
            match (n % 10, n % 100) {
                (1, d) if d != 11 => "моточас",
                (2..=4, d) if !(12..=14).contains(&d) => "моточаса",
                _ => "моточасов",
            }
        };
        return Ok(format!(
            "+{} {suffix}",
            mw_domain::money::group_digits(&n.to_string(), ' ')
        ));
    }
    let next = match unit {
        "days" => date.checked_add_days(Days::new(n.into())),
        "weeks" => date.checked_add_days(Days::new(u64::from(n) * 7)),
        "months" => date.checked_add_months(Months::new(n)),
        "years" => date.checked_add_months(Months::new(n * 12)),
        _ => None,
    }
    .ok_or("Следующая дата вне допустимых границ")?;
    Ok(next.format("%d.%m.%Y").to_string())
}

pub(crate) fn pages(template: &str, v: &Value) -> Result<Vec<Page>> {
    match template {
        "fastener" | "fastener_set" => fasteners(template == "fastener", v),
        "threads" => threads(v),
        "sockets" => sockets(v),
        "electronics" => electronics::pages(v),
        "series" => Ok(series::expand(v.s("values"))?
            .into_iter()
            .map(|val| {
                let name = format!("{}{} {}", v.s("prefix"), val, v.s("unit"))
                    .trim()
                    .to_owned();
                Page::text([name, v.s("caption").to_string(), v.s("note").to_string()])
                    .icon(v.s("icon"))
            })
            .collect()),
        "maintenance" => {
            let d = v
                .s("done")
                .parse::<NaiveDate>()
                .map_err(|_| "Проверьте дату работ")?;
            let next = due(d, v.num("every") as u32, v.s("unit"))?;
            let mut date = d.format("%d.%m.%Y").to_string();
            if !next.is_empty() {
                date.push_str(&format!(" → {next}"));
            }
            let (obj, task) = if v.s("object").trim().is_empty() {
                (v.s("task"), "")
            } else {
                (v.s("object"), v.s("task"))
            };
            if obj.trim().is_empty() {
                return Err("Укажите объект или выполненную работу".into());
            }
            Ok(vec![
                Page::text([obj.to_string(), join(task, v.s("note")), date]).icon(v.s("icon")),
            ])
        }
        "chemicals" => {
            let mut when = String::new();
            if v.s("name").trim().is_empty() {
                return Err("Введите название".into());
            }
            if v.flag("show_date") {
                let d = v
                    .s("opened")
                    .parse::<NaiveDate>()
                    .map_err(|_| "Проверьте дату вскрытия")?;
                let until = due(d, v.num("shelf") as u32, "months")?;
                when = format!("вскрыто {}", d.format("%d.%m.%Y"));
                if !until.is_empty() {
                    when.push_str(&format!(" · до {until}"));
                }
            }
            let mut p = Page::text([v.s("name").into(), v.s("note").into(), when]);
            for k in v["hazards"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                p = p.icon(&format!(
                    "fx:ghs_{}",
                    if k == "flammable" { "flame" } else { k }
                ));
            }
            Ok(vec![p])
        }
        _ => Err("Неизвестная форма".into()),
    }
}
