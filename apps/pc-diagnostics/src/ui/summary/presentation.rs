//! Представление проверенного отчёта без создания окна, запуска осмотра и
//! обращения к устройствам. Общие подписи для программы Windows и MyWork.
use super::*;
use crate::ui::charts::draw;
use crate::{
    PhaseKind, Power, Unit,
    report::compare::{Comparison, Issue, Refusal},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tone {
    Neutral,
    Muted,
    Info,
    Good,
    Warning,
    Problem,
}

pub(in crate::ui) fn tone(color: Color) -> Tone {
    match color {
        GREEN => Tone::Good,
        AMBER => Tone::Warning,
        RED => Tone::Problem,
        AQUA => Tone::Info,
        MUTED => Tone::Muted,
        _ => Tone::Neutral,
    }
}

pub struct Line {
    pub label: String,
    pub value: String,
    pub tone: Tone,
}

fn line(row: Row) -> Line {
    Line {
        label: row.label,
        value: row.value,
        tone: tone(row.color),
    }
}

pub fn highlights(r: &Report) -> Vec<Line> {
    overview(None, r)
        .into_iter()
        .filter(|row| matches!(row.color, RED | AMBER))
        .map(line)
        .collect()
}

pub fn group_result(group_id: Group, status: GroupState) -> Line {
    let (value, color) = group_status(status);
    Line {
        label: group(group_id).to_owned(),
        value: value.to_owned(),
        tone: tone(color),
    }
}

pub fn device(r: &Report, d: &Device) -> (String, Tone) {
    let (label, color) = device_status(r, d);
    (label, tone(color))
}

pub fn property(r: &Report, entry: &InventoryEntry) -> (String, String) {
    (key(&entry.key).to_owned(), value(r, entry))
}

pub fn check(c: &Check) -> Line {
    let (status, color) = check_status(c.status);
    Line {
        label: check_name(c.id).to_owned(),
        value: status.to_owned(),
        tone: tone(color),
    }
}

pub fn details(c: &Check) -> Vec<Line> {
    let mut rows = Vec::new();
    observations(&mut rows, c);
    rows.into_iter().map(line).collect()
}

/// Для пропущенного повтора отдельно отмечаем предыдущую завершённую попытку.
pub fn attempt_flags(r: &Report) -> Vec<(bool, bool)> {
    let mut flags = vec![(false, false); r.checks.len()];
    for group in attempts(r).into_values() {
        flags[group.latest].0 = true;
        if let Some(i) = group.confirmed {
            flags[i].1 = true;
        }
    }
    flags
}

pub fn history(kind: HistoryKind) -> &'static str {
    match kind {
        HistoryKind::Whea => "WHEA",
        HistoryKind::DisplayReset => "Перезапуск видеодрайвера",
        HistoryKind::Disk => "Ошибка диска",
        HistoryKind::UnexpectedRestart => "Нештатная перезагрузка",
    }
}

pub fn signature(signature: Signature) -> &'static str {
    match signature {
        Signature::Signed => "Подписан",
        Signature::Unsigned => "Без подписи",
        Signature::Invalid => "Недействительная подпись",
        Signature::Unknown => "Нет сведений о подписи",
    }
}

pub fn method(method: Method) -> &'static str {
    match method {
        Method::Manual => "Мастер",
        Method::Assisted => "Вместе с мастером",
        Method::Automatic => "Автоматически",
    }
}

pub fn progress(r: &Report) -> &'static str {
    run(r)
}
pub fn phase(kind: PhaseKind) -> &'static str {
    draw::phase(kind)
}
pub fn power(power: Power) -> &'static str {
    draw::power(power)
}
pub fn source(source: &str) -> &str {
    draw::source(source)
}
/// Без перевода в ГиБ. Исходные значения в файле записаны в байтах.
pub fn raw_unit(unit: Unit) -> &'static str {
    if unit == Unit::Bytes {
        "байт"
    } else {
        draw::unit(unit)
    }
}

pub struct Change {
    pub title: String,
    pub before: String,
    pub after: String,
    pub note: String,
    pub tone: Tone,
}

pub struct Tables {
    pub conditions: Vec<Change>,
    pub devices: Vec<Change>,
    pub checks: Vec<Change>,
    pub smart: Vec<Change>,
}

pub fn reason(issue: Issue) -> &'static str {
    compare::explain(issue)
}

/// Обе стороны и расчёт берём вместе, чтобы номера строк всегда относились к своей паре.
pub fn comparison(a: &Report, b: &Report) -> Result<(Comparison, Tables), Refusal> {
    let result = crate::report::compare(a, b);
    if let Some(reason) = result.refusal {
        return Err(reason);
    }
    let tables = compare::export(a, b, &result);
    Ok((result, tables))
}
