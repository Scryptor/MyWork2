//! Связь живых показаний с узлами осмотра. Служебные метки не входят в отчёт.
use crate::{Channel, Device, DeviceId, Origin, Uuid};
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

mod counters;
pub use counters::*;
mod metrics;
mod protocol;
pub use metrics::*;
pub use protocol::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PciAddress {
    bus: u32,
    device: u32,
    function: u32,
}
impl PciAddress {
    #[cfg(windows)]
    pub(crate) fn encoded(self) -> u64 {
        u64::from(self.bus << 8 | self.device << 3 | self.function)
    }

    pub fn new(bus: u32, device: u32, function: u32) -> Option<Self> {
        (bus < 256 && device < 32 && function < 8).then_some(Self {
            bus,
            device,
            function,
        })
    }
}

/// LUID имеет смысл только в текущем запуске. Не сериализуется.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Adapter {
    pub luid: u64,
    pub vendor_id: u32,
    pub device_id: u32,
    pub subsystem_id: Option<u32>,
    pub location: Option<PciAddress>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Match {
    Unique(DeviceId),
    Ambiguous,
    Missing,
}

impl std::fmt::Display for PciAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "pci:{}:{}:{}", self.bus, self.device, self.function)
    }
}

fn model_matches(adapter: &Adapter, device: &Device) -> bool {
    if device.kind != "gpu" || device.origin != Origin::Detected || device.present != Some(true) {
        return false;
    }
    let id = format!(
        r"PCI\VEN_{:04X}&DEV_{:04X}",
        adapter.vendor_id, adapter.device_id
    );
    let mut matched = false;
    for hardware in &device.hardware_ids {
        let upper = hardware.to_ascii_uppercase();
        let Some(rest) = upper.strip_prefix(&id) else {
            continue;
        };
        if !rest.is_empty() && !rest.starts_with('&') {
            continue;
        }
        matched = true;
        if let Some(expected) = adapter.subsystem_id {
            for field in rest.split('&').filter_map(|s| s.strip_prefix("SUBSYS_")) {
                if field.len() != 8 || u32::from_str_radix(field, 16) != Ok(expected) {
                    return false;
                }
            }
        }
    }
    matched
}

/// Только для текущего перечисления. Имя устройства и порядковый номер ничего не доказывают.
pub fn match_adapter(adapter: &Adapter, candidates: &[Device]) -> Match {
    let location = adapter.location.map(|addr| addr.to_string());
    let mut matches = candidates.iter().filter(|d| model_matches(adapter, d));
    let mut exact = matches
        .clone()
        .filter(|d| location.is_some() && d.location == location);
    if let Some(device) = exact.next() {
        return if exact.next().is_none() {
            Match::Unique(device.id.clone())
        } else {
            Match::Ambiguous
        };
    }
    match (matches.next(), matches.next()) {
        (None, _) => Match::Missing,
        (Some(device), None) => {
            if location.is_some() && device.location.is_some() {
                Match::Missing
            } else {
                Match::Unique(device.id.clone())
            }
        }
        _ if location.is_some()
            && candidates
                .iter()
                .filter(|d| model_matches(adapter, d))
                .all(|d| d.location.is_some()) =>
        {
            Match::Missing
        }
        _ => Match::Ambiguous,
    }
}

/// Сопоставление должно быть взаимно однозначным даже при неполном списке PnP.
pub fn bind_adapters(adapters: &[Adapter], candidates: &[Device]) -> Vec<Match> {
    let mut bindings: Vec<_> = adapters
        .iter()
        .map(|a| match_adapter(a, candidates))
        .collect();
    let mut ids = BTreeSet::new();
    let mut duplicates = BTreeSet::new();
    for m in &bindings {
        if let Match::Unique(id) = m
            && !ids.insert(id.clone())
        {
            duplicates.insert(id.clone());
        }
    }
    for m in &mut bindings {
        if let Match::Unique(id) = m
            && duplicates.contains(id)
        {
            *m = Match::Ambiguous;
        }
    }
    bindings
}

#[derive(Clone, Debug, PartialEq)]
pub struct SampleBatch {
    pub session: Uuid,
    pub seq: u64,
    pub readings: Vec<Reading>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub channel: Channel,
    pub value: Option<f64>,
    pub sample_id: Option<u64>,
    pub age_ms: Option<u64>,
    pub status: ReadingStatus,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadingStatus {
    Measured,
    Cached,
    DisplayOnly,
    Absent,
    Denied,
    Unsupported,
    Timeout,
    Error,
    Ambiguous,
    Unverified,
    NoDriver,
    WarmingUp,
}

impl ReadingStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Measured => "Измерено",
            Self::Cached => "Старое измерение",
            Self::DisplayOnly => "Только наблюдение · давность не подтверждена",
            Self::Absent => "Нет показания",
            Self::Denied => "Нет доступа",
            Self::Unsupported => "Источник не поддерживается",
            Self::Timeout => "Нет ответа",
            Self::Error => "Ошибка чтения",
            Self::Ambiguous => "Источник не сопоставлен",
            Self::Unverified => "Источник не проверен на стенде",
            Self::NoDriver => "Драйвер датчика недоступен",
            Self::WarmingUp => "Нужен следующий замер",
        }
    }
}

pub trait SensorSource {
    fn read(&mut self) -> Result<SampleBatch, ProbeError>;
}

#[derive(Clone, Copy, Debug, Error, Eq, PartialEq)]
pub enum ProbeError {
    #[error("Источник ответил для другого сеанса")]
    Session,
    #[error("Повторный или устаревший пакет")]
    Replay,
    #[error("Источник не ответил вовремя")]
    Timeout,
    #[error("Неверные данные датчика")]
    Invalid,
    #[error("Связь со сборщиком потеряна")]
    Disconnected,
    #[error("Не удалось подтвердить корректное завершение сборщика")]
    Shutdown,
    #[error("Не удалось подтвердить процесс сборщика и сеанс Windows")]
    Peer,
    #[error("Источник недоступен")]
    Unavailable,
}

pub const RESPONSE_TIMEOUT_MS: u64 = 2_000;

#[derive(Clone, Copy)]
struct Stamp {
    sample_id: u64,
    received_ms: u64,
    age_ms: u64,
    value: f64,
}

impl Stamp {
    fn age(self, now_ms: u64) -> Option<u64> {
        Some(
            self.age_ms
                .saturating_add(now_ms.checked_sub(self.received_ms)?),
        )
    }
}

/// Отдельный экземпляр на один запуск источника. Время в одной монотонной шкале клиента.
pub struct SampleTracker {
    session: Uuid,
    last_seq: u64,
    received_ms: u64,
    channels: BTreeMap<String, Channel>,
    stamps: BTreeMap<String, Stamp>,
}

impl SampleTracker {
    pub fn new(session: Uuid) -> Self {
        Self {
            session,
            last_seq: 0,
            received_ms: 0,
            channels: BTreeMap::new(),
            stamps: BTreeMap::new(),
        }
    }

    /// Отбрасывает пакет целиком до обновления меток, если хотя бы один канал подменён.
    pub fn accept(
        &mut self,
        mut batch: SampleBatch,
        started_ms: u64,
        received_ms: u64,
    ) -> Result<SampleBatch, ProbeError> {
        if batch.session != self.session {
            return Err(ProbeError::Session);
        }
        if batch.seq <= self.last_seq || started_ms < self.received_ms {
            return Err(ProbeError::Replay);
        }
        let delay = received_ms
            .checked_sub(started_ms)
            .ok_or(ProbeError::Invalid)?;
        if delay > RESPONSE_TIMEOUT_MS {
            return Err(ProbeError::Timeout);
        }
        let mut ids = BTreeSet::new();
        let mut updates = Vec::new();
        for r in &mut batch.readings {
            let id = &r.channel.id;
            if id.is_empty()
                || !ids.insert(id)
                || self.channels.get(id).is_some_and(|c| c != &r.channel)
            {
                return Err(ProbeError::Invalid);
            }

            if r.value.is_some_and(|v| !valid_reading(r.channel.unit, v)) {
                r.status = ReadingStatus::Error;
                r.value = None;
                r.sample_id = None;
                r.age_ms = None;
            }
            match (r.status, r.value, r.sample_id, r.age_ms) {
                (
                    ReadingStatus::Measured | ReadingStatus::Cached,
                    Some(value),
                    Some(sample_id),
                    Some(age),
                ) => {
                    let mut age_ms = age.saturating_add(delay);
                    let old = self.stamps.get(id);
                    if let Some(previous) = old
                        && sample_id <= previous.sample_id
                    {
                        if sample_id != previous.sample_id || value != previous.value {
                            return Err(ProbeError::Replay);
                        }
                        age_ms = age_ms.max(previous.age(received_ms).ok_or(ProbeError::Invalid)?);
                        r.status = ReadingStatus::Cached;
                    } else if r.status == ReadingStatus::Cached {
                        return Err(ProbeError::Invalid);
                    }
                    r.age_ms = Some(age_ms);
                    updates.push((
                        id.clone(),
                        Stamp {
                            sample_id,
                            value,
                            received_ms,
                            age_ms,
                        },
                    ));
                }
                (ReadingStatus::DisplayOnly, Some(_), None, None) => {}
                (
                    ReadingStatus::Absent
                    | ReadingStatus::Denied
                    | ReadingStatus::Unsupported
                    | ReadingStatus::Timeout
                    | ReadingStatus::Error
                    | ReadingStatus::Ambiguous
                    | ReadingStatus::Unverified
                    | ReadingStatus::NoDriver
                    | ReadingStatus::WarmingUp,
                    None,
                    None,
                    None,
                ) => {}
                _ => return Err(ProbeError::Invalid),
            }
        }
        for r in &batch.readings {
            self.channels
                .entry(r.channel.id.clone())
                .or_insert_with(|| r.channel.clone());
        }
        self.stamps.extend(updates);
        self.last_seq = batch.seq;
        self.received_ms = received_ms;
        Ok(batch)
    }

    /// Возраст последнего подтверждённого измерения. Сам по себе не даёт разрешения на нагрузку.
    pub fn age_ms(&self, channel: &str, now_ms: u64) -> Option<u64> {
        self.stamps.get(channel)?.age(now_ms)
    }
}
