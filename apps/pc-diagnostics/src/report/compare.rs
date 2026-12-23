//! Сравниваем только два явно выбранных снимка. Номера строк относятся к
//! своему отчёту, а не к устройству, файлу на диске или соседнему снимку.
use crate::{
    load::{self, Series},
    *,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("Отчёты ссылаются друг на друга. Выберите другую пару.")]
    Cycle,
    #[error("Дважды выбрана одна редакция. Выберите другой снимок.")]
    Duplicate,
    #[error("Одному осмотру и редакции соответствуют разные данные. Проверьте источники.")]
    Conflict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Issue {
    SameInspection,
    Baseline,
    Order,
    Model,
    Serial,
    Board,
    Selected,
    Inventory,
    Power,
    Algorithm,
    Profile,
    Targets,
    Phases,
    EarlyStop,
    Controls,
    TimeGrid,
    Unconfirmed,
    Device,
    Source,
    Unit,
    Metric,
    Missing,
    Ambiguous,
    Gaps,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceStatus {
    Matched,
    Missing,
    Added,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriverChange {
    Unchanged,
    Installed,
    Changed,
    Problem,
    Remaining,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DevicePair {
    pub before: Option<usize>,
    pub after: Option<usize>,
    pub status: DeviceStatus,
    pub reason: Option<Issue>,
    pub driver: DriverChange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckChange {
    Fixed,
    Remaining,
    New,
    Failed,
    Passed,
    Skipped,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckPair {
    pub before: Option<usize>,
    pub after: Option<usize>,
    /// Последние подтверждённые попытки на том же месте проверки.
    pub before_confirmed: Option<usize>,
    pub after_confirmed: Option<usize>,
    pub change: CheckChange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PositionStatus {
    Passed,
    Failed,
    Stuck,
    Untested,
    Excluded,
    Observed,
}

impl PositionStatus {
    pub fn defect(self) -> bool {
        matches!(self, Self::Failed | Self::Stuck)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionPair {
    /// Номер строки в Comparison::checks, общий для обеих сторон.
    pub check: usize,
    pub id: String,
    /// Индексы попыток, откуда взяты состояния этой позиции в каждом отчёте.
    pub before_check: Option<usize>,
    pub after_check: Option<usize>,
    pub before: Option<PositionStatus>,
    pub after: Option<PositionStatus>,
    pub change: CheckChange,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Coverage {
    pub start_ms: u64,
    pub duration_ms: u64,
    pub valid: usize,
    pub gaps: usize,
    pub min: Option<f64>,
    pub mean: Option<f64>,
    pub max: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MetricPair {
    pub before: Option<usize>,
    pub after: Option<usize>,
    pub left: Option<Coverage>,
    pub right: Option<Coverage>,
    /// Разность пиков по исходным значениям.
    pub delta: Option<f64>,
    pub reason: Option<Issue>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SmartPair {
    pub before: Option<usize>,
    pub after: Option<usize>,
    pub delta: Option<f64>,
    pub reason: Option<Issue>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Comparison {
    pub refusal: Option<Refusal>,
    pub issues: Vec<Issue>,
    pub needs_confirmation: bool,
    pub devices: Vec<DevicePair>,
    pub checks: Vec<CheckPair>,
    pub positions: Vec<PositionPair>,
    pub metrics: Vec<MetricPair>,
    pub smart: Vec<SmartPair>,
}

mod checks;
mod nodes;
mod profile;
pub(crate) use checks::attempts;
pub use profile::{aligned_series, interval};

type Pairs<'a> = std::collections::HashMap<&'a DeviceId, &'a DeviceId>;

pub fn key(r: &Report) -> Baseline {
    Baseline {
        report_id: r.report_id,
        revision: r.revision,
    }
}

fn identify<'a>(a: &'a Report, b: &'a Report, result: &mut Comparison) -> Pairs<'a> {
    let points_to = |x: &Report, y: &Report| x.baseline.is_some_and(|k| k.report_id == y.report_id);
    if points_to(a, a) || points_to(b, b) || points_to(a, b) && points_to(b, a) {
        result.refusal = Some(Refusal::Cycle);
        return Pairs::new();
    }
    if key(a) == key(b) {
        result.refusal = Some(if a == b {
            Refusal::Duplicate
        } else {
            Refusal::Conflict
        });
        return Pairs::new();
    }
    if a.report_id == b.report_id {
        result.issues.push(Issue::SameInspection);
    } else if b.baseline.is_some_and(|k| k != key(a)) || points_to(a, b) {
        result.issues.push(Issue::Baseline);
    }
    if a.order != b.order {
        result.issues.push(Issue::Order);
    }
    nodes::devices(a, b, result);
    result.needs_confirmation = result
        .issues
        .iter()
        .any(|issue| *issue != Issue::SameInspection);
    result
        .devices
        .iter()
        .filter(|p| p.status == DeviceStatus::Matched)
        .filter_map(|p| Some((&a.devices[p.before?].id, &b.devices[p.after?].id)))
        .collect()
}

pub fn compare(before: &Report, after: &Report) -> Comparison {
    let mut result = Comparison::default();
    let pairs = identify(before, after, &mut result);
    if result.refusal.is_none() {
        checks::compare_checks(before, after, &pairs, &mut result);
        nodes::smart(before, after, &mut result);
        profile::conditions(before, after, &pairs, &mut result.issues);
        profile::metrics(before, after, &pairs, &mut result);
    }
    result
}

/// Имена локальных устройств из файла недействительны в новом осмотре.
/// Для отчёта без профиля возвращается пустой запрос, непригодный для допуска.
pub fn repeat_profile(report: &Report) -> ProfileRequest {
    let p = report.run.profile.as_ref();
    ProfileRequest {
        algorithm: p.map(|p| p.algorithm.clone()).unwrap_or_default(),
        requested: p.map(|p| p.requested.clone()).unwrap_or_default(),
        targets: Vec::new(),
        idle_s: p.map_or(0, |p| p.idle_s),
        load_s: p.map_or(0, |p| p.load_s),
        cooldown_s: p.map_or(0, |p| p.cooldown_s),
    }
}

/// Сопоставление перед выбором параметров. Даже полный результат требует
/// новой проверки текущих измерений и ограничений через load::admit.
pub fn mapped_request(before: &Report, current: &Report) -> Result<ProfileRequest, load::Refusal> {
    repeat_mapping(before, current).request
}

pub(crate) struct RepeatMapping<'a> {
    pub request: Result<ProfileRequest, load::Refusal>,
    pub devices: Pairs<'a>,
}

/// Контроль может охватывать устройства вне целей профиля. Например,
/// при нагрузке только ОЗУ проверяем температуру каждого процессора.
pub(crate) fn repeat_mapping<'a>(before: &'a Report, current: &'a Report) -> RepeatMapping<'a> {
    let mut result = Comparison::default();
    let devices = identify(before, current, &mut result);
    RepeatMapping {
        request: map_targets(before, current, &result, &devices),
        devices,
    }
}

fn map_targets(
    before: &Report,
    current: &Report,
    result: &Comparison,
    pairs: &Pairs,
) -> Result<ProfileRequest, load::Refusal> {
    let p = before.run.profile.as_ref().ok_or(load::Refusal::Profile)?;
    if result.refusal.is_some()
        || !profile::same_modules(before, current, &p.requested, pairs)
        || result.issues.iter().any(|issue| {
            *issue != Issue::Order || current.order.is_some() && before.order.is_some()
        })
    {
        return Err(load::Refusal::Mapping);
    }
    let mut request = repeat_profile(before);
    for id in &p.targets {
        request
            .targets
            .push((*pairs.get(id).ok_or(load::Refusal::Mapping)?).clone());
    }
    Ok(request)
}
