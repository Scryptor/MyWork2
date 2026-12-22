//! Одноразовые опросы с ограничением времени. Ни окно, ни реестр не ждут
//! синхронного завершения вызова стороннего драйвера.
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        mpsc::{self, Receiver, TryRecvError},
    },
    time::{Duration, Instant},
};

use crate::{
    Device, DeviceChange, DeviceId, DeviceRegistry, Event, FoundDevice, Group, GroupScan,
    GroupState, HistoryEntry, InventoryEntry, InventoryLimit, Machine, MissingReason,
    POLL_TIMEOUT_MS, Poll, Scalar, Session, SessionError, State, Timestamp, Uuid, reconcile_scan,
    report::fields,
};

pub type Value = Result<Scalar, MissingReason>;
/// Привязка живёт только в сеансе. В сохранённой записи остаются локальный ID
/// и доступность показания, но не LUID или параметры адаптера.
pub type GpuAvailability = (crate::telemetry::Adapter, Result<(), MissingReason>);

pub(crate) fn keep_confirmed(partial: bool, old: &InventoryEntry, next: &InventoryEntry) -> bool {
    partial
        && old.value.is_some()
        && next.reason.is_some()
        && !next.key.ends_with("_available")
        && next.key != "driver_bound"
}

pub fn text(value: &str) -> Value {
    let value = value.trim();
    if value.is_empty() {
        return Err(MissingReason::Absent);
    }
    if value.contains(['\\', '/']) {
        return Err(MissingReason::Error);
    }
    Ok(Scalar::Text(value.to_owned()))
}

pub fn firmware(value: &str) -> Value {
    let normalized: String = value
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if normalized.is_empty()
        || matches!(
            normalized.as_str(),
            "tobefilledbyoem"
                | "defaultstring"
                | "systemserialnumber"
                | "systemproductname"
                | "notspecified"
                | "notapplicable"
                | "none"
                | "unknown"
                | "na"
                | "oem"
                | "123456789"
                | "0123456789"
        )
        || normalized.bytes().all(|c| c == b'0')
        || normalized.bytes().all(|c| c == b'f')
    {
        return Err(MissingReason::Absent);
    }
    text(value)
}

/// Отсутствие значения не стирает единицу измерения и источник.
pub fn field(kind: &str, key: &str, source: &str, value: Value) -> InventoryEntry {
    let unit = fields::inventory_field(kind, key)
        .and_then(|f| f.unit)
        .map(str::to_owned);
    let (value, reason) = match value {
        Ok(value) => (Some(value), None),
        Err(reason) => (None, Some(reason)),
    };
    let mut entry = InventoryEntry {
        scope: kind.into(),
        key: key.into(),
        source: source.into(),
        unit,
        value,
        reason,
    };
    if fields::inventory(&entry, kind).is_err() {
        entry.value = None;
        entry.reason = Some(MissingReason::Error);
    }
    entry
}

pub struct ProbeResult {
    pub group: Group,
    pub state: GroupState,
    pub devices: Vec<FoundDevice>,
    pub system: Vec<InventoryEntry>,
    pub history: Vec<HistoryEntry>,
    pub limits: Vec<InventoryLimit>,
    gpu_sources: Vec<GpuAvailability>,
}

impl ProbeResult {
    pub fn devices(group: Group, state: GroupState, devices: Vec<FoundDevice>) -> Self {
        Self {
            group,
            state,
            devices,
            system: Vec::new(),
            history: Vec::new(),
            limits: Vec::new(),
            gpu_sources: Vec::new(),
        }
    }

    pub fn empty(group: Group, state: GroupState) -> Self {
        Self::devices(group, state, Vec::new())
    }

    pub fn system_field(&mut self, key: &str, source: &str, value: Value) {
        self.system.push(field("system", key, source, value));
    }

    pub fn gpu_temperatures(&mut self, mut readings: Vec<GpuAvailability>) {
        if self.group != Group::Sensors {
            return;
        }
        if readings.len() > crate::MAX_DEVICES {
            self.limited(InventoryLimit::Source);
            // Усечённый список мог бы ошибочно превратить неоднозначную пару
            // в единственное совпадение.
            readings.clear();
        }
        if readings.is_empty() || readings.iter().any(|(_, v)| v.is_err()) {
            self.partial();
        }
        let available = if readings.iter().any(|(_, v)| v.is_ok()) {
            Ok(Scalar::Flag(true))
        } else {
            use MissingReason::*;
            let reason = [Denied, Timeout, Error, Unsupported]
                .into_iter()
                .find(|why| readings.iter().any(|(_, v)| *v == Err(*why)))
                .unwrap_or(Absent);
            Err(reason)
        };
        self.system
            .retain(|entry| entry.key != "gpu_temperature_available");
        self.system_field("gpu_temperature_available", "win32", available);
        self.gpu_sources = readings;
    }

    pub fn protected_pages(&mut self, pages: [Result<bool, MissingReason>; 3]) {
        if self.group != Group::System {
            return;
        }
        for (property, value) in crate::telemetry::ProtectedField::ALL.into_iter().zip(pages) {
            let key = property.key();
            let source = if property == crate::telemetry::ProtectedField::SecureBoot {
                "registry"
            } else {
                "wmi"
            };
            let entry = field("system", key, source, value.map(Scalar::Flag));
            if let Some(native) = self.system.iter_mut().find(|e| e.key == key) {
                if native.value.is_none() {
                    *native = entry;
                }
            } else {
                self.system.push(entry);
            }
        }
        if self.system.iter().any(|entry| entry.reason.is_some()) {
            self.partial();
        }
    }

    pub fn partial(&mut self) {
        if self.state == GroupState::Complete {
            self.state = GroupState::Partial;
        }
    }

    pub fn limited(&mut self, limit: InventoryLimit) {
        self.partial();
        if !self.limits.contains(&limit) {
            self.limits.push(limit);
        }
    }
}

pub struct Inventory {
    pub machine: Machine,
    pub devices: Vec<Device>,
    pub entries: Vec<InventoryEntry>,
    pub history: Vec<HistoryEntry>,
    pub groups: BTreeMap<Group, GroupState>,
    pub limits: Vec<InventoryLimit>,
    pub unmatched_gpu_temperatures: Vec<GpuAvailability>,
}

pub fn combine(results: Vec<ProbeResult>) -> Inventory {
    let id = Uuid::new_v4();
    let mut registry = DeviceRegistry::new(id);
    let mut inventory = Inventory {
        machine: Machine::default(),
        devices: vec![],
        entries: vec![],
        history: vec![],
        groups: BTreeMap::new(),
        limits: vec![],
        unmatched_gpu_temperatures: vec![],
    };
    for (generation, result) in results.into_iter().enumerate() {
        let poll = Poll {
            report_id: id,
            group: result.group,
            generation: generation as u64 + 1,
            started_ms: 0,
        };
        let (state, changes) = merge(
            &mut registry,
            &mut inventory.entries,
            &mut inventory.machine,
            &mut inventory.history,
            poll,
            result,
        );
        inventory.groups.insert(poll.group, state);
        inventory
            .limits
            .extend(changes.into_iter().filter_map(|change| match change {
                DeviceChange::Limit(limit) => Some(limit),
                _ => None,
            }));
    }
    inventory.devices = registry.devices().to_vec();
    inventory.entries.extend(registry.entries().cloned());
    inventory.unmatched_gpu_temperatures = registry.unmatched_gpu_temperatures().to_vec();
    inventory
}

pub(crate) fn merge(
    registry: &mut DeviceRegistry,
    entries: &mut Vec<InventoryEntry>,
    machine: &mut Machine,
    history: &mut Vec<HistoryEntry>,
    poll: Poll,
    mut result: ProbeResult,
) -> (GroupState, Vec<DeviceChange>) {
    if poll.group == Group::Events {
        if result.state == GroupState::Complete {
            history.clear();
        }
        for item in std::mem::take(&mut result.history) {
            if let Some(old) = history.iter_mut().find(|old| {
                old.period == item.period && old.kind == item.kind && old.code == item.code
            }) {
                if result.state == GroupState::Complete || item.last_at >= old.last_at {
                    *old = item;
                }
            } else if history.len() < crate::report::MAX_HISTORY {
                history.push(item);
            } else {
                result.limited(InventoryLimit::History);
                break;
            }
        }
    }
    entries.retain(|entry| entry.scope == "system");
    for entry in result.system {
        if entry.scope != "system" || fields::inventory(&entry, "system").is_err() {
            continue;
        }
        if entries.iter().any(|old| {
            old.key == entry.key
                && keep_confirmed(result.state != GroupState::Complete, old, &entry)
        }) {
            continue;
        }
        let text = match &entry.value {
            Some(Scalar::Text(v)) => Some(v.clone()),
            _ => None,
        };
        let target = match entry.key.as_str() {
            "model" => Some(&mut machine.model),
            "serial" => Some(&mut machine.serial),
            _ => None,
        };
        if let Some(target) = target
            && (text.is_some() || result.state == GroupState::Complete)
        {
            *target = text;
        }
        entries.retain(|existing| existing.key != entry.key);
        entries.push(entry);
    }
    let (mut changes, mut complete) = reconcile_scan(
        registry,
        GroupScan {
            poll,
            state: result.state,
            devices: result.devices,
        },
    );
    complete &= registry.match_gpu_temperatures(poll, result.gpu_sources, &mut changes);
    entries.retain(|entry| !registry.retired_gpu_field(entry));
    changes.extend(result.limits.into_iter().map(DeviceChange::Limit));
    let limited = changes
        .iter()
        .any(|change| matches!(change, DeviceChange::Limit(_)));
    (
        if limited || !complete && result.state == GroupState::Complete {
            GroupState::Partial
        } else {
            result.state
        },
        changes,
    )
}

pub trait Probe: Send + Sync + 'static {
    fn collect(&self, deadline: Instant) -> ProbeResult;
}

impl<F: Fn(Instant) -> ProbeResult + Send + Sync + 'static> Probe for F {
    fn collect(&self, deadline: Instant) -> ProbeResult {
        self(deadline)
    }
}

struct Worker {
    poll: Poll,
    receiver: Receiver<ProbeResult>,
}

/// Одна фоновая операция на источник. Если Windows не вернула управление
/// после срока, повтор не размножает потоки за тем же зависшим провайдером.
#[derive(Default)]
pub struct Collector {
    probes: BTreeMap<Group, Arc<dyn Probe>>,
    workers: BTreeMap<Group, Worker>,
    last_history: Option<(Uuid, u64)>,
}

impl Collector {
    pub fn set(&mut self, group: Group, probe: impl Probe) {
        self.probes.insert(group, Arc::new(probe));
    }

    pub fn update(
        &mut self,
        session: &mut Session,
        now: Timestamp,
        mut lost: impl FnMut(&DeviceId),
    ) -> Result<Vec<DeviceChange>, SessionError> {
        if session.view().state != State::Running {
            return Ok(vec![]);
        }
        session.apply(Event::Tick(now))?;
        // Новые события могут появиться и после первичного сбора. В отличие от
        // телеметрии журнал достаточно перечитывать раз в минуту.
        if let Some((id, last_ms)) = self.last_history
            && session.view().report_id == id
            && session.view().collection.auto_at_ms.is_some()
            && session.elapsed_ms().saturating_sub(last_ms) >= 60_000
            && session.poll(Group::Events).is_none()
            && !self.workers.contains_key(&Group::Events)
        {
            session.apply(Event::Refresh(Group::Events))?;
        }
        let mut changes = vec![];
        for group in Group::ALL {
            if let Some(worker) = self.workers.get(&group) {
                let poll = worker.poll;
                let result = match worker.receiver.try_recv() {
                    Ok(result) if result.group == group => result,
                    Ok(_) | Err(TryRecvError::Disconnected) => {
                        ProbeResult::empty(group, GroupState::Error)
                    }
                    Err(TryRecvError::Empty) => continue,
                };
                self.workers.remove(&group);
                changes.extend(session.merge_probe(poll, result, &mut lost)?);
            }
            if let Some(poll) = session.poll(group) {
                let Some(probe) = self.probes.get(&group).cloned() else {
                    session.apply(Event::GroupFinished {
                        poll,
                        state: GroupState::Unsupported,
                    })?;
                    continue;
                };
                if group == Group::Events {
                    self.last_history = Some((poll.report_id, poll.started_ms));
                }
                let remaining = POLL_TIMEOUT_MS
                    .saturating_sub(session.elapsed_ms().saturating_sub(poll.started_ms));
                let deadline = Instant::now() + Duration::from_millis(remaining);
                let (sender, receiver) = mpsc::sync_channel(1);
                let started = std::thread::Builder::new()
                    .name(format!("inventory-{group:?}"))
                    .spawn(move || {
                        let result = probe.collect(deadline);
                        let result = if Instant::now() >= deadline {
                            ProbeResult::empty(group, GroupState::Timeout)
                        } else {
                            result
                        };
                        let _ = sender.send(result);
                    });
                if started.is_err() {
                    session.apply(Event::GroupFinished {
                        poll,
                        state: GroupState::Error,
                    })?;
                } else {
                    self.workers.insert(group, Worker { poll, receiver });
                }
            }
        }
        Ok(changes)
    }
}

/// Регистрируем обработчик только если сумеем корректно снять подписку.
pub fn notification_pair<R, U>(register: Option<R>, unregister: Option<U>) -> Option<(R, U)> {
    register.zip(unregister)
}

mod translate;
pub use translate::*;
