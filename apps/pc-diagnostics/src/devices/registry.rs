//! Ключи Windows остаются внутри процесса. Между осмотрами реестр не переносится.
use std::collections::{BTreeMap, BTreeSet};

use super::{Device, DeviceId, Driver, Origin};
use crate::{
    Group, GroupState, InventoryEntry, MAX_DEVICES, MAX_NAME_CHARS, Poll, Uuid,
    inventory::{Value, field},
    report::{MAX_ID_CHARS, MAX_REPORT_BYTES, fields},
};

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct DeviceKey {
    instance: String,
    function: String,
}

impl DeviceKey {
    pub fn new(instance: &str) -> Self {
        Self {
            instance: instance.trim().to_ascii_uppercase(),
            function: String::new(),
        }
    }

    pub fn function(mut self, function: &str) -> Self {
        self.function = function.to_ascii_uppercase();
        self
    }
}

#[derive(Clone)]
pub struct FoundDevice {
    pub key: DeviceKey,
    pub device: Device,
    pub parent: Option<DeviceKey>,
    /// Независимое подтверждение того же экземпляра после физического отключения.
    pub witness: Option<String>,
    pub fields: Vec<InventoryEntry>,
}

impl FoundDevice {
    pub fn new(instance: &str, kind: &str, name: &str) -> Self {
        Self {
            key: DeviceKey::new(instance),
            device: Device::detected(DeviceId(String::new()), kind.into(), name.into()),
            parent: None,
            witness: None,
            fields: Vec::new(),
        }
    }

    pub fn function(mut self, function: &str) -> Self {
        self.key = self.key.function(function);
        self
    }

    pub fn set(&mut self, key: &str, source: &str, value: Value) {
        self.fields
            .push(field(&self.device.kind, key, source, value));
    }
}

pub struct GroupScan {
    pub poll: Poll,
    pub state: GroupState,
    pub devices: Vec<FoundDevice>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum InventoryLimit {
    Devices,
    Events,
    History,
    ReportBytes,
    Source,
}

impl InventoryLimit {
    pub fn label(self) -> &'static str {
        match self {
            Self::Devices => "Достигнут предел числа устройств. Список неполный.",
            Self::Events => "Достигнут предел числа событий. История неполная.",
            Self::History => "Слишком много групп событий Windows. Сводка неполная.",
            Self::ReportBytes => "Не все данные поместились в отчёт.",
            Self::Source => "Источник вернул слишком много данных. Сводка неполная.",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceChange {
    Added(DeviceId),
    Updated(DeviceId),
    Removed(DeviceId),
    NeedsReview(DeviceId),
    Limit(InventoryLimit),
}

struct Binding {
    index: usize,
    owner: Option<Group>,
    witnesses: BTreeMap<Option<Group>, String>,
    replaced_at: Option<u64>,
    parent: Option<DeviceKey>,
    bytes: usize,
}

pub struct DeviceRegistry {
    report_id: Uuid,
    devices: Vec<Device>,
    keys: BTreeMap<DeviceKey, Binding>,
    generations: BTreeMap<Group, u64>,
    fields: BTreeMap<DeviceId, BTreeMap<String, InventoryEntry>>,
    reserved: BTreeSet<String>,
    next_id: usize,
    bytes: usize,
    pub(crate) budget: usize,
}

impl DeviceRegistry {
    pub fn new(report_id: Uuid) -> Self {
        Self {
            report_id,
            devices: vec![],
            keys: BTreeMap::new(),
            generations: BTreeMap::new(),
            fields: BTreeMap::new(),
            reserved: BTreeSet::new(),
            next_id: 0,
            bytes: 0,
            budget: MAX_REPORT_BYTES,
        }
    }
    pub fn devices(&self) -> &[Device] {
        &self.devices
    }
    pub(crate) fn bytes_used(&self) -> usize {
        self.bytes
    }
    pub fn gpus(&self) -> impl Iterator<Item = &Device> {
        self.devices
            .iter()
            .filter(|d| d.kind == "gpu" && d.present == Some(true))
    }
    pub fn lookup(&self, key: &DeviceKey) -> Option<&DeviceId> {
        let record = self.keys.get(key)?;
        Some(&self.devices[record.index].id)
    }
    pub(crate) fn entries(&self) -> impl Iterator<Item = &InventoryEntry> {
        self.fields.values().flat_map(|fields| fields.values())
    }
    pub(crate) fn reserve(&mut self, channel: &str) {
        self.reserved.insert(channel.to_owned());
    }
    fn allocate(&mut self) -> DeviceId {
        loop {
            let id = DeviceId::local(self.report_id, self.next_id);
            self.next_id += 1;
            if !self.reserved.contains(id.as_str()) {
                return id;
            }
        }
    }
    pub(crate) fn register(&mut self, kind: String, name: String, origin: Origin) {
        let mut row = Device::detected(self.allocate(), kind, name);
        row.origin = origin;
        if origin == Origin::Manual {
            row.present = None;
        }
        self.bytes += serialized_bytes(&row);
        self.devices.push(row);
    }
    pub(crate) fn select(&mut self, device: FoundDevice) -> Option<DeviceId> {
        let key = device.key.clone();
        let mut changes = Vec::new();
        if !self.upsert(None, 0, device, true, &mut changes) {
            return None;
        }
        self.link_parents();
        self.lookup(&key).cloned()
    }
    fn link_parents(&mut self) {
        for binding in self.keys.values() {
            // Историческая функция остаётся привязана к прежнему экземпляру,
            // даже если Windows повторно использовала тот же адрес USB.
            let current = &self.devices[binding.index];
            if current.present == Some(false) && current.parent.is_some() {
                continue;
            }
            let Some(parent) = binding.parent.as_ref() else {
                continue;
            };
            let Some(parent_id) = self.lookup(parent).cloned() else {
                continue;
            };
            let child = &self.devices[binding.index].id;
            if child == &parent_id {
                continue;
            }
            let mut cursor = self.keys.get(parent);
            let mut depth = 0;
            while let Some(node) = cursor {
                if node.index == binding.index || depth >= self.devices.len() {
                    break;
                }
                cursor = node.parent.as_ref().and_then(|k| self.keys.get(k));
                depth += 1;
            }
            if cursor.is_none() {
                self.devices[binding.index].parent = Some(parent_id);
            }
        }
    }

    fn remove_functions(&mut self, changes: &mut Vec<DeviceChange>) {
        let mut removed: Vec<_> = changes
            .iter()
            .filter_map(|change| match change {
                DeviceChange::Removed(id) => Some(id.clone()),
                _ => None,
            })
            .collect();
        if removed.is_empty() {
            return;
        }
        // Отдельно выбранные функции составного устройства могут не иметь
        // собственных узлов в списке PnP. При потере родителя они тоже недоступны.
        let mut functions = BTreeMap::<DeviceId, Vec<usize>>::new();
        for binding in self.keys.values().filter(|b| b.owner.is_none()) {
            let device = &self.devices[binding.index];
            if device.present == Some(true)
                && let Some(parent) = &device.parent
            {
                functions
                    .entry(parent.clone())
                    .or_default()
                    .push(binding.index);
            }
        }
        while let Some(parent) = removed.pop() {
            if let Some(children) = functions.remove(&parent) {
                for index in children {
                    let child = &mut self.devices[index];
                    mark_removed(child, changes);
                    removed.push(child.id.clone());
                }
            }
        }
    }

    /// Разные источники могут дополнять один узел. Полный PnP отвечает за
    /// физическое присутствие своих строк. Опрос томов не удаляет видеокарты.
    fn upsert(
        &mut self,
        group: Option<Group>,
        generation: u64,
        mut found: FoundDevice,
        partial: bool,
        changes: &mut Vec<DeviceChange>,
    ) -> bool {
        let FoundDevice {
            key,
            mut device,
            parent,
            witness,
            ..
        } = found;
        if key.instance.is_empty() || !fields::DEVICE_KINDS.contains(&device.kind.as_str()) {
            return false;
        }
        if device.problem_code == Some(45) {
            device.present = Some(false);
        }
        if device.problem_code == Some(28) {
            device.driver = None;
        }
        let existing = self.keys.get(&key);
        let old = existing.map(|b| &self.devices[b.index]);
        let supplemental =
            existing.is_some_and(|b| b.owner == Some(Group::Pnp) && group != Some(Group::Pnp));
        // Серийный номер накопителя и стабильный ID PnP подтверждают
        // экземпляр каждый в своём пространстве, сравнивать их между собой нельзя.
        let prior_witness = existing.and_then(|b| b.witnesses.get(&group));
        let changed_witness = prior_witness
            .zip(witness.as_ref())
            .is_some_and(|(a, b)| a != b);
        let reconnect =
            old.is_some_and(|d| d.present == Some(false)) && device.present == Some(true);
        let confirmed = witness
            .as_ref()
            .is_some_and(|v| !v.is_empty() && prior_witness == Some(v));
        let replacement = !supplemental && (changed_witness || (reconnect && !confirmed));
        if supplemental
            && (reconnect
                || changed_witness
                || group.is_some()
                    && existing
                        .and_then(|b| b.replaced_at)
                        .is_some_and(|n| generation < n))
        {
            return false;
        }
        let mut previous_bytes = 0;
        let mut row_fields = BTreeMap::new();
        let mut owner = group;
        let mut parent = parent;
        let mut witnesses = BTreeMap::new();
        let mut replaced_at = replacement.then_some(generation);
        let mut was_present = None;
        let mut previous_parent = None;
        let index = if let (Some(b), Some(previous)) = (existing, old)
            && !replacement
        {
            owner = if group == Some(Group::Pnp) {
                group
            } else {
                b.owner.or(group)
            };
            witnesses = b.witnesses.clone();
            replaced_at = b.replaced_at;
            previous_bytes = b.bytes;
            was_present = previous.present;
            previous_parent = previous.parent.clone();
            device.id = previous.id.clone();
            row_fields = self.fields.get(&device.id).cloned().unwrap_or_default();
            if b.owner.is_some() && b.owner != group && group != Some(Group::Pnp) {
                let specific = previous.kind == "network"
                    && matches!(device.kind.as_str(), "wifi" | "ethernet");
                let refinement = specific.then_some(device.kind);
                device = previous.clone();
                if let Some(kind) = refinement {
                    device.kind = kind;
                }
                parent = b.parent.clone();
            } else {
                if device.kind != previous.kind {
                    // Поля и прежние попытки всегда должны соответствовать виду узла.
                    device.kind = previous.kind.clone();
                }
                if partial {
                    parent = parent.or_else(|| b.parent.clone());
                    merge_missing(&mut device, previous);
                }
            }
            b.index
        } else {
            if self.devices.len() >= MAX_DEVICES {
                limit(changes, InventoryLimit::Devices);
                return false;
            }
            device.id = self.allocate();
            self.devices.len()
        };
        sanitize(&mut device, index);
        if !replacement && device.present == Some(false) {
            device.parent = previous_parent;
        }
        if replacement {
            found.fields.push(field(
                &device.kind,
                "identity_uncertain",
                "win32",
                Ok(crate::Scalar::Flag(true)),
            ));
        }
        for mut entry in found.fields {
            if fields::inventory(&entry, &device.kind).is_err() {
                continue;
            }
            entry.scope = device.id.as_str().into();
            row_fields.insert(entry.key.clone(), entry);
        }
        // Верхняя оценка включает родителя, который мог встретиться позже.
        let bytes = serialized_bytes(&device)
            + if parent.is_some() { 64 } else { 0 }
            + row_fields.values().map(serialized_bytes).sum::<usize>();
        if self.bytes.saturating_sub(previous_bytes) + bytes > self.budget {
            limit(changes, InventoryLimit::ReportBytes);
            return false;
        }
        self.bytes = self.bytes.saturating_sub(previous_bytes) + bytes;
        let id = device.id.clone();
        if index == self.devices.len() {
            if replacement {
                let previous = &mut self.devices[self.keys[&key].index];
                mark_removed(previous, changes);
                changes.push(DeviceChange::NeedsReview(id.clone()));
            }
            if device.present == Some(true) {
                changes.push(DeviceChange::Added(id.clone()));
            }
            self.devices.push(device);
        } else {
            if device.present == Some(false) && was_present == Some(true) {
                changes.push(DeviceChange::Removed(id.clone()));
            } else if device.present == Some(true) && was_present == Some(false) {
                changes.push(DeviceChange::Added(id.clone()));
            } else if self.devices[index] != device || self.fields.get(&id) != Some(&row_fields) {
                changes.push(DeviceChange::Updated(id.clone()));
            }
            self.devices[index] = device;
        }
        self.fields.insert(id, row_fields);
        if let Some(witness) = witness {
            witnesses.insert(group, witness);
        }
        self.keys.insert(
            key,
            Binding {
                index,
                owner,
                witnesses,
                replaced_at,
                parent,
                bytes,
            },
        );
        true
    }
}

fn serialized_bytes(row: &impl serde::Serialize) -> usize {
    serde_json::to_vec(row).map_or(MAX_REPORT_BYTES, |v| v.len() + 1)
}

fn merge_missing(device: &mut Device, previous: &Device) {
    if device.hardware_ids.is_empty() {
        device.hardware_ids = previous.hardware_ids.clone();
    }
    if device.compatible_ids.is_empty() {
        device.compatible_ids = previous.compatible_ids.clone();
    }
    if device.local_packages.is_empty() {
        device.local_packages = previous.local_packages.clone();
    }
    device.present = device.present.or(previous.present);
    if device.problem_code != Some(28) && device.driver.is_none() {
        device.driver = previous.driver.clone();
    }
    device.bus = device.bus.take().or_else(|| previous.bus.clone());
    device.service = device.service.take().or_else(|| previous.service.clone());
    device.location = device.location.take().or_else(|| previous.location.clone());
    device.started = device.started.or(previous.started);
}

fn mark_removed(row: &mut Device, changes: &mut Vec<DeviceChange>) {
    if row.present == Some(true) {
        row.present = Some(false);
        changes.push(DeviceChange::Removed(row.id.clone()));
    }
}

fn limit(changes: &mut Vec<DeviceChange>, reason: InventoryLimit) {
    let change = DeviceChange::Limit(reason);
    if !changes.contains(&change) {
        changes.push(change);
    }
}

pub fn reconcile_devices(current: &mut DeviceRegistry, scan: GroupScan) -> Vec<DeviceChange> {
    reconcile_scan(current, scan).0
}

pub(crate) fn reconcile_scan(
    current: &mut DeviceRegistry,
    scan: GroupScan,
) -> (Vec<DeviceChange>, bool) {
    let GroupScan {
        poll,
        state,
        devices,
    } = scan;
    let group = poll.group;
    if poll.report_id != current.report_id
        || current
            .generations
            .get(&group)
            .is_some_and(|n| poll.generation <= *n)
        || state.waiting()
        || state == GroupState::NotRequested
    {
        return (vec![], false);
    }
    current.generations.insert(group, poll.generation);
    let mut changes = Vec::new();
    let mut complete = state == GroupState::Complete;
    let present: BTreeSet<_> = devices
        .iter()
        .filter(|d| d.device.present == Some(true))
        .map(|d| d.key.clone())
        .collect();
    let mut seen = BTreeSet::new();
    for device in devices {
        if device.device.present != Some(true) && present.contains(&device.key) {
            continue;
        }
        if !seen.insert(device.key.clone()) {
            continue;
        }
        if !current.upsert(
            Some(group),
            poll.generation,
            device,
            !complete,
            &mut changes,
        ) {
            complete = false;
        }
    }
    if complete {
        for (key, binding) in &current.keys {
            if binding.owner == Some(group) && !seen.contains(key) {
                mark_removed(&mut current.devices[binding.index], &mut changes);
            }
        }
    }
    current.remove_functions(&mut changes);
    current.link_parents();
    (changes, complete)
}

fn sanitize_driver(driver: &mut Driver) {
    for s in [&mut driver.provider, &mut driver.signer] {
        s.take_if(|s| !fields::device_name(s) || s.contains('/'));
    }
    driver.version.take_if(|s| !fields::version(s));
    driver.inf.take_if(|s| {
        !fields::safe_text(s, MAX_ID_CHARS)
            || s.contains(['/', ':'])
            || !s.to_ascii_lowercase().ends_with(".inf")
    });
}

fn sanitize(device: &mut Device, index: usize) {
    device.origin = Origin::Detected;
    device.parent = None;
    device.hardware_ids.retain(|s| fields::hardware_id(s));
    device.compatible_ids.retain(|s| fields::hardware_id(s));
    for field in [&mut device.bus, &mut device.service] {
        field.take_if(|s| !fields::device_name(s) || s.contains('/'));
    }
    device.location.take_if(|s| !fields::device_location(s));
    for driver in device.driver.iter_mut().chain(&mut device.local_packages) {
        sanitize_driver(driver);
    }
    if let Some(driver) = &mut device.driver {
        device
            .local_packages
            .retain(|candidate| !crate::inventory::same_package(candidate, driver));
        if device.kind == "gpu" {
            let basic = device
                .service
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case("BasicDisplay"))
                || driver
                    .inf
                    .as_deref()
                    .is_some_and(|s| s.eq_ignore_ascii_case("basicdisplay.inf"));
            if basic {
                driver.basic_display = Some(true);
            } else if driver.inf.is_some() && driver.basic_display.is_none() {
                driver.basic_display = Some(false);
            }
        }
    }
    let generic = match device.kind.as_str() {
        "headphones" => Some("Наушники"),
        "speaker" => Some("Динамики"),
        "microphone" => Some("Микрофон"),
        "bluetooth" => Some("Bluetooth"),
        "audio" => Some("Звук"),
        _ => None,
    };
    if generic.is_some()
        || !fields::device_name(&device.name)
        || device.name.contains('/')
        || device.name.chars().count() > MAX_NAME_CHARS
    {
        device.name = format!("{} {}", generic.unwrap_or("Устройство"), index + 1);
    }
}
