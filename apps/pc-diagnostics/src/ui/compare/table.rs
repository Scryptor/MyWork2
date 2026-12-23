use super::*;
use crate::{
    Baseline, CollectionMode, Device, Group, InventoryEntry, PhaseKind, Profile,
    report::compare::{CheckChange, DeviceStatus, DriverChange, PositionStatus, interval},
    ui::{
        charts::draw::{clock, phase, power},
        scene::*,
    },
};
use std::collections::HashMap;

pub(super) fn reason(issue: Issue) -> &'static str {
    use Issue::*;
    match issue {
        SameInspection => "Редакции одного осмотра",
        Order => "Сверьте заказ или штрихкод",
        Baseline => "Указан другой исходный снимок",
        Model => "Модель не совпала или неизвестна",
        Serial => "Серийный номер не подтверждён",
        Board => "Различаются данные платы",
        Selected => "Только отдельные проверки",
        Inventory => "Неполный опрос",
        Power => "Питание различается или неизвестно",
        Algorithm => "Разные алгоритмы",
        Profile => "Параметры нагрузки различаются",
        Targets => "Разные или неподтверждённые цели",
        Phases => "Разные или неполные фазы",
        EarlyStop => "Прогон не завершён штатно",
        Controls => "Различаются контрольные каналы или пределы",
        TimeGrid => "Разное время или шаг измерений",
        Unconfirmed => "Остановка не подтверждена",
        Device => "Узел не сопоставлен",
        Source => "Разные источники",
        Unit => "Разные единицы",
        Metric => "Разные показатели",
        Missing => "Нет пары",
        Ambiguous => "Нужна сверка",
        Gaps => "Есть пропуски",
        Unavailable => "Недостаточно данных",
    }
}

pub(super) struct Row {
    pub title: String,
    pub before: String,
    pub after: String,
    pub note: String,
    pub tone: Color,
}

impl Row {
    fn new(
        title: impl Into<String>,
        before: String,
        after: String,
        note: impl Into<String>,
        tone: Color,
    ) -> Self {
        Self {
            title: title.into(),
            before,
            after,
            note: note.into(),
            tone,
        }
    }
    fn property(title: impl Into<String>, before: String, after: String) -> Self {
        let (note, color) = if before == "—" || after == "—" {
            ("—", MUTED)
        } else if before == after {
            ("Совпадает", SOFT)
        } else {
            ("Различается", AMBER)
        };
        Self::new(title, before, after, note, color)
    }
}

pub(super) struct Tables {
    metrics: Vec<Row>,
    conditions: Vec<Row>,
    devices: Vec<Row>,
    checks: Vec<Row>,
    smart: Vec<Row>,
}

impl Tables {
    pub(super) fn rows(&self, tab: CompareTab) -> &[Row] {
        match tab {
            CompareTab::Conditions => &self.conditions,
            CompareTab::Devices => &self.devices,
            CompareTab::Checks => &self.checks,
            CompareTab::Smart => &self.smart,
            CompareTab::Graph => &self.metrics,
        }
    }

    pub(super) fn new(a: &Report, b: &Report, result: &Comparison) -> Self {
        let (left, right) = (Index::new(a), Index::new(b));
        let mut devices = vec![];
        let mut checks = vec![];
        let mut smart = vec![];
        for pair in &result.devices {
            let from = pair.before.map(|i| &a.devices[i]);
            let to = pair.after.map(|j| &b.devices[j]);
            let (note, color) = match pair.status {
                DeviceStatus::Missing => ("Перестало определяться", RED),
                DeviceStatus::Added => ("Появилось", AQUA),
                DeviceStatus::Unknown
                    if pair.reason == Some(Issue::Ambiguous) && from.is_some() && to.is_some() =>
                {
                    ("Экземпляр не подтверждён", AMBER)
                }
                DeviceStatus::Unknown => (reason(pair.reason.unwrap_or(Issue::Device)), AMBER),
                DeviceStatus::Matched => match pair.driver {
                    DriverChange::Problem => ("Новая проблема", RED),
                    DriverChange::Remaining => ("Проблема осталась", RED),
                    DriverChange::Installed => ("Драйвер установлен", AQUA),
                    DriverChange::Changed => ("Драйвер изменился", AMBER),
                    DriverChange::Unchanged => ("Без изменений", SOFT),
                    DriverChange::Unknown => ("Узел сопоставлен", SOFT),
                },
            };
            let d = from.or(to).unwrap();
            let title = format!(
                "{}{}",
                d.name,
                d.location
                    .as_ref()
                    .map(|s| format!(" · {s}"))
                    .unwrap_or_default()
            );
            devices.push(Row::new(
                title,
                device(&left, pair.before),
                device(&right, pair.after),
                note,
                color,
            ));
            // Сведения о пакете этой модели не подтверждают, что мастер
            // повторно проверил именно тот же экземпляр периферии.
            if pair.status == DeviceStatus::Unknown && pair.driver == DriverChange::Installed {
                let package = to.and_then(|d| d.driver.as_ref());
                devices.push(Row::new(
                    format!("Драйвер модели · {}", d.name),
                    "Нет драйвера".into(),
                    package
                        .and_then(|p| p.version.clone())
                        .unwrap_or_else(|| "Назначен".into()),
                    "Драйвер установлен",
                    AQUA,
                ));
            }
            if d.kind == "gpu" {
                let key = "gpu_temperature_available";
                let x = from.and_then(|d| left.value(d.id.as_str(), key));
                let y = to.and_then(|d| right.value(d.id.as_str(), key));
                if x.is_some() || y.is_some() {
                    let mut row = Row::property(
                        format!("Температура · {}", placement(d)),
                        x.unwrap_or_else(|| "—".into()),
                        y.unwrap_or_else(|| "—".into()),
                    );
                    if let Some(issue) = pair.reason {
                        row.note = reason(issue).into();
                        row.tone = AMBER;
                    }
                    devices.push(row);
                }
            }
        }
        for pair in &result.checks {
            let check = pair
                .before
                .map(|i| &a.checks[i])
                .or_else(|| pair.after.map(|i| &b.checks[i]))
                .unwrap();
            let (text, tone) = verdict(pair.change);
            checks.push(Row::new(
                summary::check_name(check.id),
                attempt(&left, pair.before, pair.before_confirmed),
                attempt(&right, pair.after, pair.after_confirmed),
                text,
                tone,
            ));
        }
        for part in &result.positions {
            let parent = result.checks[part.check];
            let (source, check) = if let Some(i) = part.before_check {
                (a, &a.checks[i])
            } else {
                (b, &b.checks[part.after_check.unwrap()])
            };
            let keyboard = check.id == crate::CheckId::KeyboardKeys;
            let position = if keyboard {
                crate::checks::key_catalog::position(&part.id)
                    .map_or("Неизвестная клавиша", |p| p.label)
            } else {
                ports::feature_name(&part.id)
            };
            let (note, color) = if part.before.is_some_and(PositionStatus::defect)
                && matches!(part.change, CheckChange::Unknown | CheckChange::Skipped)
            {
                ("Не перепроверено", AMBER)
            } else {
                verdict(part.change)
            };
            checks.push(Row::new(
                format!("{position} · {}", summary::check_title(source, check)),
                position_text(part.before, keyboard, part.before_check != parent.before),
                position_text(part.after, keyboard, part.after_check != parent.after),
                note,
                color,
            ));
        }
        for pair in &result.smart {
            let entry = pair
                .before
                .map(|i| &a.inventory[i])
                .or_else(|| pair.after.map(|i| &b.inventory[i]))
                .unwrap();
            let (note, color) = if let Some(d) = pair.delta {
                (
                    format!("{}{}", signed(d), suffix(entry)),
                    if d == 0. { SOFT } else { AQUA },
                )
            } else if matches!(entry.key.as_str(), "critical_flags" | "health")
                && pair.reason == Some(Issue::Metric)
            {
                ("Без вычитания".into(), MUTED)
            } else {
                (
                    reason(pair.reason.unwrap_or(Issue::Unavailable)).into(),
                    AMBER,
                )
            };
            smart.push(Row::new(
                summary::key(&entry.key),
                reading(&left, pair.before),
                reading(&right, pair.after),
                note,
                color,
            ));
        }
        for rows in [&mut devices, &mut checks] {
            rows.sort_by_key(|r| match r.tone {
                RED => 0,
                AMBER => 1,
                GREEN => 2,
                AQUA => 3,
                _ => 4,
            });
        }
        Self {
            metrics: result
                .metrics
                .iter()
                .map(|m| graph::details(a, b, m))
                .collect(),
            devices,
            checks,
            smart,
            conditions: conditions(a, b, result),
        }
    }
}

fn verdict(change: CheckChange) -> (&'static str, Color) {
    match change {
        CheckChange::Fixed => ("Исправлено", GREEN),
        CheckChange::Remaining => ("Дефект остался", RED),
        CheckChange::New => ("Новый дефект", RED),
        CheckChange::Failed => ("Обнаружен дефект", RED),
        CheckChange::Passed => ("Проверка пройдена", AQUA),
        CheckChange::Skipped => ("Нет нового итога", AMBER),
        CheckChange::Unknown => ("Нет сравнения", MUTED),
    }
}

fn position_text(status: Option<PositionStatus>, keyboard: bool, earlier: bool) -> String {
    use PositionStatus::*;
    let text = match status {
        Some(Failed) if keyboard => "Нет отклика",
        Some(Failed) => "Сбой",
        Some(Stuck) => "Залипает",
        Some(Passed) => "Работает",
        Some(Observed) => "Сигнал получен",
        Some(Excluded) => "Нет на клавиатуре",
        Some(Untested) | None => "Не проверено",
    };
    if earlier && status.is_some() {
        format!("Ранее · {text}")
    } else {
        text.into()
    }
}

struct Index<'a> {
    report: &'a Report,
    devices: HashMap<&'a str, (usize, &'a Device)>,
    fields: HashMap<(&'a str, &'a str), &'a InventoryEntry>,
}
impl<'a> Index<'a> {
    fn new(report: &'a Report) -> Self {
        Self {
            report,
            devices: report
                .devices
                .iter()
                .enumerate()
                .map(|(i, d)| (d.id.as_str(), (i, d)))
                .collect(),
            fields: report
                .inventory
                .iter()
                .map(|e| ((e.scope.as_str(), e.key.as_str()), e))
                .collect(),
        }
    }

    fn value(&self, scope: &str, key: &str) -> Option<String> {
        self.fields
            .get(&(scope, key))
            .map(|e| summary::value(self.report, e))
    }
}

pub(super) fn placement(d: &Device) -> String {
    match d.location.as_deref() {
        Some(p) if p.starts_with("pci:") => format!("PCI {}", &p[4..]),
        Some(p) => p.into(),
        None => d.name.clone(),
    }
}

fn device(side: &Index, index: Option<usize>) -> String {
    let r = side.report;
    let Some(i) = index else {
        return "—".into();
    };
    let d = &r.devices[i];
    let status = summary::device_status(r, d).0;
    let serial = side
        .value(d.id.as_str(), "serial")
        .map(|s| format!(" · {s}"))
        .unwrap_or_default();
    format!("{status} · №{} {}{serial}", i + 1, d.name)
}

fn attempt(side: &Index, index: Option<usize>, confirmed: Option<usize>) -> String {
    let r = side.report;
    let Some(i) = index else {
        return "—".into();
    };
    let c = &r.checks[i];
    let mut line = summary::check_status(c.status).0.to_owned();
    if let Some(old) = confirmed.filter(|j| *j != i) {
        line.push_str(&format!(
            " · ранее «{}»",
            summary::check_status(r.checks[old].status).0
        ));
    }
    if let Some((device, d)) = c
        .device
        .as_ref()
        .and_then(|id| side.devices.get(id.as_str()))
    {
        line.push_str(&format!(" · {}", summary::device_label(device + 1, d)));
    }
    line.push_str(&format!(" · попытка {}", c.attempt));
    if let Some(place) = &c.details.location {
        line.push_str(&format!(" · {place}"));
    }
    if !c.note.is_empty() {
        line.push_str(&format!(" · {}", c.note));
    }
    line
}

fn suffix(e: &InventoryEntry) -> &str {
    match e.unit.as_deref() {
        Some("h") => " ч",
        Some("degC") => " °C",
        Some("percent") => " п. п.",
        Some("bytes") => " байт",
        _ => "",
    }
}

pub(super) fn signed(n: f64) -> String {
    let sign = if n > 0. {
        "+"
    } else if n < 0. {
        "−"
    } else {
        ""
    };
    let magnitude = n.abs();
    let value = if magnitude >= 1e12 || magnitude != 0. && magnitude < 0.001 {
        format!("{magnitude:.3e}")
    } else {
        format!("{magnitude:.3}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .into()
    };
    format!("{sign}{}", value.replace('.', ","))
}

fn reading(side: &Index, index: Option<usize>) -> String {
    let r = side.report;
    let Some(i) = index else {
        return "—".into();
    };
    let entry = &r.inventory[i];
    let serial = side
        .value(&entry.scope, "serial")
        .unwrap_or_else(|| "—".into());
    let name = side
        .devices
        .get(entry.scope.as_str())
        .map(|(_, d)| d.name.as_str())
        .unwrap_or("—");
    format!(
        "{} · {serial} · {name} · {}",
        summary::value(r, entry),
        entry.source
    )
}

fn property(r: &Report, scope: &str, key: &str) -> String {
    r.inventory
        .iter()
        .find(|e| e.scope == scope && e.key == key)
        .map(|e| summary::value(r, e))
        .unwrap_or_else(|| "—".into())
}

pub(super) fn revision(r: &Report) -> String {
    if r.revision == 0 {
        "Текущие данные".into()
    } else {
        format!("Ред. {}", r.revision)
    }
}

fn reference(key: Option<Baseline>) -> String {
    key.map(|k| format!("{} · ред. {}", k.report_id, k.revision))
        .unwrap_or_else(|| "—".into())
}

fn targets(r: &Report) -> String {
    let Some(profile) = &r.run.profile else {
        return "—".into();
    };
    profile
        .targets
        .iter()
        .filter_map(|id| r.devices.iter().find(|d| &d.id == id))
        .map(|d| {
            let place = d.location.as_deref().unwrap_or("");
            format!("{} {place}", d.name)
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn field(r: &Report, read: fn(&Profile) -> String) -> String {
    r.run
        .profile
        .as_ref()
        .map(read)
        .unwrap_or_else(|| "—".into())
}

pub(super) fn precise_time(ms: u64) -> String {
    if ms.is_multiple_of(1000) {
        clock(ms)
    } else {
        format!("{},{:03}", clock(ms), ms % 1000)
    }
}

fn conditions(a: &Report, b: &Report, result: &Comparison) -> Vec<Row> {
    let mut rows = vec![];
    for (name, x, y, issue, warning) in [
        (
            "Модель",
            &a.machine.model,
            &b.machine.model,
            Issue::Model,
            "Не подтверждена",
        ),
        (
            "Серийный номер",
            &a.machine.serial,
            &b.machine.serial,
            Issue::Serial,
            "Не подтверждён",
        ),
    ] {
        let show = |s: &Option<String>| s.clone().unwrap_or_else(|| "—".into());
        let mut row = Row::property(name, show(x), show(y));
        if result.issues.contains(&issue) {
            row.note = warning.into();
            row.tone = AMBER;
        }
        rows.push(row);
    }
    let mut add =
        |name: &str, get: fn(&Report) -> String| rows.push(Row::property(name, get(a), get(b)));
    add("Заказ", summary::order);
    add("Снимок", revision);
    add("Этап", |r| start::stage(r.stage).into());
    add("ID осмотра", |r| r.report_id.to_string());
    add("Исходный снимок", |r| reference(r.baseline));
    add("Сохранён", |r| {
        r.captured_at.format("%d.%m.%Y %H:%M:%S UTC").to_string()
    });
    add("Осмотр", |r| {
        if r.collection.mode == CollectionMode::Full {
            "Полный".into()
        } else {
            "Отдельные проверки".into()
        }
    });
    add("Прогон", |r| summary::run(r).into());
    add("Момент остановки", |r| {
        r.run.stopped_at_ms.map(clock).unwrap_or_else(|| "—".into())
    });
    add("Питание", |r| power(r.run.power).into());
    add("Алгоритм", |r| field(r, |p| p.algorithm.clone()));
    add("Устройства", targets);
    add("Запрошено", |r| {
        field(r, |p| repeat::work(&p.requested))
    });
    add("Запущено", |r| {
        field(r, |p| repeat::work(&p.started))
    });
    add("Потоки", |r| field(r, |p| p.threads.to_string()));
    add("ОЗУ", |r| {
        field(r, |p| format!("{} байт", p.memory_bytes))
    });
    add("План фаз", |r| {
        field(r, |p| {
            format!("{} / {} / {} с", p.idle_s, p.load_s, p.cooldown_s)
        })
    });
    for phase_kind in [
        PhaseKind::Observe,
        PhaseKind::Idle,
        PhaseKind::Load,
        PhaseKind::Cooldown,
    ] {
        let times = |r: &Report| {
            let Some(p) = r.run.phases.iter().find(|p| p.phase == phase_kind) else {
                return "—".into();
            };
            let zero = interval(r).map(|i| i.0).unwrap_or(0);
            let time = |ms: u64| {
                if ms < zero {
                    format!("−{}", precise_time(zero - ms))
                } else {
                    precise_time(ms - zero)
                }
            };
            format!(
                "{} – {}",
                time(p.start_ms),
                p.end_ms.map(time).unwrap_or_else(|| "…".into())
            )
        };
        rows.push(Row::property(phase(phase_kind), times(a), times(b)));
    }
    for k in [
        "board_manufacturer",
        "board_model",
        "board_serial",
        "board_revision",
        "power",
        "cpu_temperature_available",
        "gpu_temperature_available",
        "memory_status_available",
    ] {
        rows.push(Row::property(
            summary::key(k),
            property(a, "system", k),
            property(b, "system", k),
        ));
    }
    for g in Group::ALL {
        let label = |r: &Report| summary::group_status(r.collection.groups[&g]).0.to_string();
        rows.push(Row::property(summary::group(g), label(a), label(b)));
    }
    for issue in &result.issues {
        rows.push(Row::new(
            "Условия",
            String::new(),
            String::new(),
            reason(*issue),
            AMBER,
        ));
    }
    rows
}
