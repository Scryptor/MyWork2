//! Запрашиваемый набор не изменяем при частичном отказе.
use super::{Hardware, LimitEvidence, resolve_limit};
use crate::{
    report::{MAX_WINDOW_MS, fields},
    telemetry::{Adapter, Match, Metric, bind_adapters, valid_reading},
    *,
};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

pub const MAX_AGE_MS: u64 = 3_000;
pub const BASE_PHASES: [u32; 3] = [120, 600, 180];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum Refusal {
    #[error("Проверьте выбранные устройства и длительность фаз")]
    Profile,
    #[error("Дождитесь подтверждения остановки предыдущей проверки")]
    Busy,
    #[error("Запись отчёта не удалась. Проверьте папку или подтвердите риск потери данных")]
    ReportWrite,
    #[error("Не удалось подтвердить доступность устройства")]
    Device,
    #[error("Не удалось однозначно связать устройство и датчик")]
    Mapping,
    #[error("Нет проверенного правила определения рабочего предела для этого датчика")]
    Rule,
    #[error("Нет свежего подтверждённого измерения")]
    Sensor,
    #[error("Достигнут порог остановки")]
    Temperature,
    #[error("Источник питания не определён")]
    Power,
    #[error("Сократите состав нагрузки. Обязательные каналы не помещаются в запись")]
    TooManyRequired,
    #[error(
        "Сохраните текущую запись и начните новый связанный осмотр. Изменились каналы или исчерпан лимит осмотра"
    )]
    NewRecording,
    #[error("Недостаточно свободной памяти для безопасного старта")]
    Memory,
}

pub struct Selection {
    pub channels: Vec<Channel>,
    pub excluded: usize,
}

pub fn select_channels(
    available: &[Channel],
    required: &[Channel],
    chosen: &[Channel],
) -> Result<Selection, Refusal> {
    let lookup: BTreeMap<_, _> = available.iter().map(|c| (&c.id, c)).collect();
    if lookup.len() != available.len() {
        return Err(Refusal::Mapping);
    }
    let mut ids = BTreeSet::new();
    let mut channels = vec![];
    for (index, c) in required.iter().chain(chosen).chain(available).enumerate() {
        if lookup.get(&c.id) != Some(&c) {
            return Err(Refusal::Mapping);
        }
        if !ids.insert(&c.id) {
            continue;
        }
        if channels.len() < MAX_CHANNELS {
            channels.push(c.clone());
        } else if index < required.len() {
            return Err(Refusal::TooManyRequired);
        }
    }
    Ok(Selection {
        excluded: available.len() - channels.len(),
        channels,
    })
}

#[derive(Clone, Debug)]
pub struct Recording {
    pub start_ms: u64,
    pub channels: Vec<Channel>,
    pub monitoring: bool,
}

impl Recording {
    pub fn from_report(r: &Report) -> Option<Self> {
        Some(Self {
            start_ms: r.run.phases.first()?.start_ms,
            channels: r.channels.clone(),
            monitoring: r.run.mode == RunMode::Monitor && r.run.state == RunState::Running,
        })
    }

    fn accepts(&self, now: u64, duration: u64, controls: &[Channel]) -> bool {
        self.monitoring
            && now
                .checked_sub(self.start_ms)
                .is_some_and(|used| used <= MAX_WINDOW_MS - duration)
            && controls.iter().all(|c| self.channels.contains(c))
    }
}

/// Метка времени физического отсчёта по монотонным часам осмотра. Номер
/// пакета и время его доставки не являются ни меткой, ни номером измерения.
#[derive(Clone, Debug)]
pub struct ControlSample {
    pub channel: Channel,
    pub generation: u64,
    pub sequence: u64,
    pub measured_ms: u64,
    pub value: f64,
}

pub struct Capabilities<A = Hardware> {
    pub now_ms: u64,
    pub generation: u64,
    pub power: Power,
    pub devices: Vec<Device>,
    pub adapters: Vec<Adapter>,
    pub samples: Vec<ControlSample>,
    pub evidence: Vec<LimitEvidence<A>>,
    pub recording: Option<Recording>,
}

/// Нельзя создать из профиля или десериализовать. Метка источника входит
/// в тип, поэтому разрешение имитатора не подходит рабочему исполнителю.
/// ```compile_fail
/// use pcd::load::ApprovedRun;
/// let _:ApprovedRun = serde_json::from_str("{}").unwrap();
/// ```
/// ```compile_fail
/// use pcd::load::ApprovedRun;
/// fn launch(_:ApprovedRun){}
/// fn simulated(run:ApprovedRun<()>) { launch(run); }
/// ```
#[derive(Debug)]
pub struct ApprovedRun<A = Hardware> {
    profile: Profile,
    adapter: Option<Adapter>,
    required: Vec<Channel>,
    samples: Vec<ControlSample>,
    power: Power,
    approved_ms: u64,
    authority: std::marker::PhantomData<fn(A) -> A>,
    #[cfg(windows)]
    pub(crate) origin: Option<std::time::Instant>,
    pub(crate) controls: Option<std::sync::mpsc::Receiver<ControlSample>>,
}

impl<A> ApprovedRun<A> {
    pub fn profile(&self) -> &Profile {
        &self.profile
    }
    pub fn adapter(&self) -> Option<Adapter> {
        self.adapter
    }
    pub fn required(&self) -> &[Channel] {
        &self.required
    }
    pub fn samples(&self) -> &[ControlSample] {
        &self.samples
    }
    pub fn power(&self) -> Power {
        self.power
    }
    pub fn approved_ms(&self) -> u64 {
        self.approved_ms
    }
}

fn sample<A>(caps: &Capabilities<A>, channel: &Channel) -> Result<ControlSample, Refusal> {
    let mut found = caps.samples.iter().filter(|s| s.channel.id == channel.id);
    let s = found.next().ok_or(Refusal::Sensor)?;
    if found.next().is_some()
        || &s.channel != channel
        || s.generation != caps.generation
        || s.sequence == 0
        || !valid_reading(channel.unit, s.value)
        || caps
            .now_ms
            .checked_sub(s.measured_ms)
            .is_none_or(|age| age > MAX_AGE_MS)
    {
        return Err(Refusal::Sensor);
    }
    Ok(s.clone())
}

fn exact_adapter(
    target: &Device,
    adapters: &[Adapter],
    devices: &[Device],
) -> Result<Adapter, Refusal> {
    let bindings = bind_adapters(adapters, devices);
    let mut matches = adapters
        .iter()
        .zip(bindings)
        .filter(|(_, m)| matches!(m,Match::Unique(id) if *id==target.id));
    let (a, _) = matches.next().ok_or(Refusal::Mapping)?;
    if matches.next().is_some()
        || a.luid == 0
        || adapters.iter().filter(|b| b.luid == a.luid).count() != 1
        || a.location.is_none()
        || a.location.map(|addr| addr.to_string()) != target.location
        || target
            .driver
            .as_ref()
            .is_some_and(|d| d.basic_display == Some(true))
    {
        return Err(Refusal::Mapping);
    }
    Ok(*a)
}

pub fn admit<A>(
    request: &ProfileRequest,
    capabilities: &Capabilities<A>,
) -> Result<ApprovedRun<A>, Refusal> {
    let caps = capabilities;
    let duration =
        (u64::from(request.idle_s) + u64::from(request.load_s) + u64::from(request.cooldown_s))
            * 1000;
    if request.load_s == 0
        || duration > MAX_WINDOW_MS
        || caps.now_ms.checked_add(duration).is_none()
        || !fields::local_id(&request.algorithm)
        || request.requested.is_empty()
        || request
            .requested
            .iter()
            .enumerate()
            .any(|(i, w)| request.requested[..i].contains(w))
        || request.targets.is_empty()
        || request.targets.iter().collect::<BTreeSet<_>>().len() != request.targets.len()
    {
        return Err(Refusal::Profile);
    }
    if caps.power == Power::Unknown {
        return Err(Refusal::Power);
    }
    let cpu = request.requested.contains(&Workload::Cpu);
    let gpu = request.requested.contains(&Workload::Gpu);
    let memory = request.requested.contains(&Workload::Memory);
    let mut cpu_count = 0;
    let mut adapter = None;
    let mut controls = vec![];
    let mut profile = request.clone().into_profile();
    for id in &request.targets {
        let target = caps
            .devices
            .iter()
            .find(|d| d.id == *id && d.present == Some(true) && d.origin == Origin::Detected)
            .ok_or(Refusal::Device)?;
        match target.kind.as_str() {
            "gpu" if gpu && adapter.is_none() => {
                adapter = Some(exact_adapter(target, &caps.adapters, &caps.devices)?)
            }
            "cpu" if cpu || memory => cpu_count += 1,
            "memory" if memory => (),
            _ => return Err(Refusal::Profile),
        }
    }
    if gpu != adapter.is_some() || (cpu && cpu_count == 0) {
        return Err(Refusal::Profile);
    }
    // Пока нет подтверждённой привязки потоков к сокетам, контролируем все
    // процессоры для любых вычислений CPU и проверки ОЗУ.
    let mut cpus = 0;
    for target in &caps.devices {
        let check = match target.kind.as_str() {
            "gpu" => request.targets.contains(&target.id),
            "cpu" if (cpu || memory) && target.present != Some(false) => {
                cpus += 1;
                true
            }
            _ => false,
        };
        if !check {
            continue;
        }
        if caps
            .evidence
            .iter()
            .any(|e| e.channel.device == target.id && e.generation != caps.generation)
        {
            return Err(Refusal::Mapping);
        }
        let verified = resolve_limit(target, &caps.evidence)?;
        let reading = sample(caps, &verified.channel)?;
        if reading.value >= verified.limit.max_degc {
            return Err(Refusal::Temperature);
        }
        profile.limits.push(verified.limit);
        controls.push(reading);
    }
    if (cpu || memory) && (cpus == 0 || cpu && cpus != cpu_count) {
        return Err(Refusal::Mapping);
    }
    if memory {
        let mut ram = caps.devices.iter().filter(|d| {
            d.kind == "memory" && d.present == Some(true) && d.origin == Origin::Detected
        });
        let id = &ram.next().ok_or(Refusal::Memory)?.id;
        if ram.next().is_some() {
            return Err(Refusal::Mapping);
        }
        let available = sample(caps, &Metric::MemoryAvailable.channel(id))?;
        if available.value <= 2_147_483_648. {
            return Err(Refusal::Memory);
        }
        controls.push(available);
    }
    let required: Vec<_> = controls.iter().map(|c| c.channel.clone()).collect();
    if required.is_empty()
        || required
            .iter()
            .map(|c| &c.id)
            .collect::<BTreeSet<_>>()
            .len()
            != required.len()
    {
        return Err(Refusal::Mapping);
    }
    if required.len() > MAX_CHANNELS {
        return Err(Refusal::TooManyRequired);
    }
    if caps
        .recording
        .as_ref()
        .is_some_and(|r| !r.accepts(caps.now_ms, duration, &required))
    {
        return Err(Refusal::NewRecording);
    }
    Ok(ApprovedRun {
        profile,
        adapter,
        required,
        samples: controls,
        power: caps.power,
        approved_ms: caps.now_ms,
        authority: std::marker::PhantomData,
        #[cfg(windows)]
        origin: None,
        controls: None,
    })
}
