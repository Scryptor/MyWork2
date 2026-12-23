//! Источник поставляет границу с проверенным правилом для конкретной метрики.
//! В файле остаётся лишь результат расчёта. Обратного пути из Limit нет.
use super::Refusal;
use crate::{Channel, Device, Limit, LimitSource, Origin, Unit, report::fields, telemetry::Metric};

/// Создание ключа закрыто внутри этого модуля до проверки источника на
/// физических стендах. Не реализует Default, Clone и Deserialize.
#[derive(Debug)]
pub struct Hardware {
    _private: (),
}

#[derive(Debug, Clone)]
pub enum Boundary {
    Device,
    Manufacturer { hardware_id: String },
    EmergencyShutdown,
    Report,
}

#[derive(Debug, Clone)]
pub struct LimitEvidence<A = Hardware> {
    pub authority: A,
    pub channel: Channel,
    pub generation: u64,
    pub source: Boundary,
    pub metric: Metric,
    pub rule: String,
    pub boundary_degc: f64,
    pub margin_degc: f64,
}

#[derive(Debug)]
pub struct VerifiedLimit {
    pub channel: Channel,
    pub limit: Limit,
}

fn specification(target: &Device, id: &str) -> bool {
    // Только точный технический идентификатор с ревизией. Одно торговое
    // название, код семейства или префикс ID для выбора не годятся.
    id.split('&').any(|part| {
        part.strip_prefix("REV_")
            .is_some_and(|rev| !rev.is_empty() && rev.bytes().all(|b| b.is_ascii_hexdigit()))
    }) && target
        .hardware_ids
        .iter()
        .any(|a| a.eq_ignore_ascii_case(id))
}

pub fn resolve_limit<A>(
    target: &Device,
    evidence: &[LimitEvidence<A>],
) -> Result<VerifiedLimit, Refusal> {
    if target.origin != Origin::Detected
        || target.present != Some(true)
        || target.problem_code.is_some_and(|c| c != 0)
    {
        return Err(Refusal::Device);
    }
    let mut best: Option<VerifiedLimit> = None;
    for e in evidence.iter().filter(|e| e.channel.device == target.id) {
        let channel = &e.channel;
        let source = match &e.source {
            Boundary::Device => LimitSource::Device,
            Boundary::Manufacturer { hardware_id } if specification(target, hardware_id) => {
                LimitSource::ManufacturerSpec
            }
            _ => continue,
        };
        if channel.unit != Unit::DegC
            || channel.source == "demo"
            || fields::channel_metric(channel, &target.kind) != Some(e.metric)
            || !fields::local_id(&channel.id)
            || !fields::local_id(&e.rule)
            || !matches!(
                e.metric,
                Metric::PackageTemperature
                    | Metric::WmiPackageTemperature
                    | Metric::TdieTemperature
                    | Metric::WmiTdieTemperature
                    | Metric::GpuTemperature
            )
        {
            return Err(Refusal::Rule);
        }
        let max_degc = e.boundary_degc - e.margin_degc;
        if !max_degc.is_finite()
            || !(0.0..e.boundary_degc).contains(&max_degc)
            || max_degc <= 0.
            || !crate::telemetry::valid_reading(Unit::DegC, e.boundary_degc)
        {
            return Err(Refusal::Rule);
        }
        if let Some(old) = &best {
            if old.channel != *channel {
                return Err(Refusal::Mapping);
            }
            if max_degc > old.limit.max_degc
                || max_degc == old.limit.max_degc && old.limit.source == LimitSource::Device
            {
                continue;
            }
        }
        best = Some(VerifiedLimit {
            channel: channel.clone(),
            limit: Limit {
                channel: channel.id.clone(),
                max_degc,
                source,
                rule: e.rule.clone(),
            },
        });
    }
    best.ok_or(Refusal::Rule)
}
