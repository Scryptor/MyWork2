//! Ключи Windows остаются внутри процесса. Между осмотрами реестр не переносится.
use std::collections::{BTreeMap, BTreeSet};

use super::{Device, DeviceId, Driver, Origin};
use crate::{
    Group, GroupState, InventoryEntry, MAX_DEVICES, MAX_NAME_CHARS, Poll, Uuid,
    inventory::{GpuAvailability, Value, field, keep_confirmed},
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
    last_presence: u64,
    parent: Option<DeviceKey>,
    bytes: usize,
}

impl Binding {
    fn accepts(&self, generation: u64) -> bool {
        self.replaced_at.is_none_or(|first| generation >= first)
    }

    // Сведения о драйвере и серии могут дополнять друг друга в любом
    // порядке. Более раннее отсутствие не отменяет позднее присутствие.
    fn accepts_removal(&self, generation: u64) -> bool {
        self.accepts(generation) && generation >= self.last_presence
    }
}

struct PendingDisk {
    generation: u64,
    partial: bool,
    pnp: FoundDevice,
}

#[derive(PartialEq, Eq)]
enum Observation {
    Applied,
    Skipped,
    Incomplete,
}

const GPU_AVAILABILITY: &str = "gpu_temperature_available";

pub struct DeviceRegistry {
    report_id: Uuid,
    devices: Vec<Device>,
    keys: BTreeMap<DeviceKey, Binding>,
    generations: BTreeMap<Group, u64>,
    removed_through: BTreeMap<String, u64>,
    pending_disks: BTreeMap<DeviceKey, PendingDisk>,
    last_started: u64,
    storage_completed_through: u64,
    gpu_sources: Vec<GpuAvailability>,
    gpu_generation: u64,
    gpu_valid_from: u64,
    unmatched_gpu: Vec<GpuAvailability>,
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
            removed_through: BTreeMap::new(),
            pending_disks: BTreeMap::new(),
            last_started: 0,
            storage_completed_through: 0,
            gpu_sources: Vec::new(),
            gpu_generation: 0,
            gpu_valid_from: 0,
            unmatched_gpu: Vec::new(),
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

    pub fn unmatched_gpu_temperatures(&self) -> &[GpuAvailability] {
        &self.unmatched_gpu
    }

    pub(crate) fn retired_gpu_field(&self, entry: &InventoryEntry) -> bool {
        self.gpu_generation < self.gpu_valid_from
            && entry.scope == "system"
            && entry.key == GPU_AVAILABILITY
    }

    /// DXGI и PnP опрашиваются параллельно. Повторяем сопоставление после
    /// каждой из этих групп, сохраняя исходные LUID только в памяти.
    pub(crate) fn match_gpu_temperatures(
        &mut self,
        poll: Poll,
        readings: Vec<GpuAvailability>,
        changes: &mut Vec<DeviceChange>,
    ) -> bool {
        use crate::telemetry::{Match, bind_adapters};
        match poll.group {
            Group::Sensors if poll.generation < self.gpu_valid_from => return false,
            Group::Sensors => {
                self.gpu_generation = poll.generation;
                self.gpu_sources = readings;
            }
            Group::Pnp if self.gpu_generation != 0 => {}
            _ => return true,
        }
        let adapters: Vec<_> = self
            .gpu_sources
            .iter()
            .map(|(adapter, _)| *adapter)
            .collect();
        let matches = bind_adapters(&adapters, &self.devices);
        self.unmatched_gpu.clear();
        let mut assigned = BTreeMap::new();
        for (binding, reading) in matches.into_iter().zip(&self.gpu_sources) {
            if let Match::Unique(id) = binding {
                assigned.insert(id, *reading);
            } else {
                self.unmatched_gpu.push(*reading);
            }
        }
        for binding in self.keys.values_mut() {
            let device = &self.devices[binding.index];
            if device.kind != "gpu" || device.present != Some(true) {
                continue;
            }
            let mut next = assigned.remove(&device.id);
            if !binding.accepts(self.gpu_generation)
                && let Some(source) = next.take()
            {
                self.unmatched_gpu.push(source);
            }
            let fields = self.fields.entry(device.id.clone()).or_default();
            let status = next.map(|(_, result)| {
                let mut entry = field(
                    "gpu",
                    GPU_AVAILABILITY,
                    "win32",
                    result.map(|_| crate::Scalar::Flag(true)),
                );
                entry.scope = device.id.as_str().into();
                entry
            });
            let current = fields.get(GPU_AVAILABILITY);
            if current == status.as_ref() {
                continue;
            }
            let previous = current.map_or(0, serialized_bytes);
            let bytes = status.as_ref().map_or(0, serialized_bytes);
            if self.bytes.saturating_sub(previous) + bytes > self.budget && bytes > previous {
                limit(changes, InventoryLimit::ReportBytes);
                continue;
            }
            self.bytes = self.bytes.saturating_sub(previous) + bytes;
            binding.bytes = binding.bytes.saturating_sub(previous) + bytes;
            if let Some(entry) = status {
                fields.insert(GPU_AVAILABILITY.into(), entry);
            } else {
                fields.remove(GPU_AVAILABILITY);
            }
            let already_changed = changes.iter().any(|change| match change {
                DeviceChange::Added(id) | DeviceChange::Updated(id) => *id == device.id,
                _ => false,
            });
            if !already_changed {
                changes.push(DeviceChange::Updated(device.id.clone()));
            }
        }
        true
    }

    pub fn lookup(&self, key: &DeviceKey) -> Option<&DeviceId> {
        let record = self.keys.get(key)?;
        Some(&self.devices[record.index].id)
    }
    pub(crate) fn only_detected_key(&self, kind: &str) -> Option<&DeviceKey> {
        let mut active = self.devices.iter().enumerate().filter(|(_, d)| {
            d.kind == kind && d.origin == Origin::Detected && d.present == Some(true)
        });
        let (index, _) = active.next()?;
        if active.next().is_some() {
            return None;
        }
        self.keys
            .iter()
            .find(|(_, b)| b.index == index)
            .map(|(key, _)| key)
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
    pub(crate) fn select(
        &mut self,
        device: FoundDevice,
        generation: u64,
    ) -> (Option<DeviceId>, Vec<DeviceChange>) {
        let key = device.key.clone();
        let mut changes = Vec::new();
        let accepted = self.upsert(None, generation, device, true, &mut changes);
        self.handle_losses(&mut changes);
        self.link_parents();
        let id = self
            .lookup(&key)
            .filter(|_| accepted == Observation::Applied)
            .cloned();
        (id, changes)
    }

    /// Подтверждённое отключение хранит границу всех уже начатых опросов.
    /// Их пришедшие позже ответы не могут воскресить прежнюю строку.
    pub(crate) fn disconnect(
        &mut self,
        keys: impl IntoIterator<Item = DeviceKey>,
        first_pending: Option<u64>,
        generation: u64,
    ) -> Vec<DeviceChange> {
        self.removed_through
            .retain(|_, last| first_pending.is_some_and(|first| first <= *last));
        let mut instances = BTreeSet::new();
        let mut changes = vec![];
        for key in keys {
            if instances.len() >= MAX_DEVICES {
                limit(&mut changes, InventoryLimit::Source);
                break;
            }
            if !key.instance.is_empty() {
                instances.insert(key.instance);
            }
        }
        let mut unidentified: BTreeSet<_> = instances.iter().map(String::as_str).collect();
        for (key, binding) in &mut self.keys {
            if instances.contains(&key.instance) {
                if !matches!(
                    self.devices[binding.index].kind.as_str(),
                    "unknown" | "other"
                ) {
                    unidentified.remove(key.instance.as_str());
                }
                self.pending_disks.remove(key);
                binding.replaced_at = Some(generation.saturating_add(1));
                mark_removed(&mut self.devices[binding.index], &mut changes);
            }
        }
        // Первичный PnP мог ещё не назвать класс отключённого узла.
        // Нельзя переносить несопоставленные данные на следующую карту.
        if !unidentified.is_empty()
            && (!self.unmatched_gpu.is_empty() || !self.generations.contains_key(&Group::Pnp))
        {
            self.retire_gpu_sources();
        }
        if first_pending.is_some() {
            for instance in instances {
                if self.removed_through.len() >= MAX_DEVICES {
                    limit(&mut changes, InventoryLimit::Source);
                    break;
                }
                self.removed_through.insert(instance, generation);
            }
        }
        self.handle_losses(&mut changes);
        changes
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

    fn retire_gpu_sources(&mut self) {
        // Пока перечислялись узлы, уже могли начаться и даже завершиться
        // новые чтения датчиков. Нужен опрос, запущенный после самой потери.
        self.gpu_valid_from = self.last_started.saturating_add(1);
        self.gpu_sources.clear();
        self.unmatched_gpu.clear();
        self.gpu_generation = 0;
    }

    fn handle_losses(&mut self, changes: &mut Vec<DeviceChange>) {
        let mut removed: BTreeSet<_> = changes
            .iter()
            .filter_map(|change| match change {
                DeviceChange::Removed(id) => Some(id.clone()),
                _ => None,
            })
            .collect();
        if removed.is_empty() {
            return;
        }
        // Даже при прежнем адресе PCI результат DXGI до отключения не
        // подтверждает другую карту. Изменение состава также может превратить
        // неоднозначное старое совпадение в ложное «единственное». Для
        // нераспознанного узла исключить такую связь тоже нельзя.
        let mut gpu_removed = self.devices.iter().any(|d| {
            matches!(d.kind.as_str(), "gpu" | "other" | "unknown") && removed.contains(&d.id)
        });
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
        while let Some(parent) = removed.pop_first() {
            if let Some(children) = functions.remove(&parent) {
                for index in children {
                    let child = &mut self.devices[index];
                    gpu_removed |= matches!(child.kind.as_str(), "gpu" | "other" | "unknown");
                    mark_removed(child, changes);
                    removed.insert(child.id.clone());
                }
            }
        }
        if gpu_removed {
            self.retire_gpu_sources();
        }
    }

    pub(crate) fn begin_poll(&mut self, poll: Poll) {
        self.last_started = self.last_started.max(poll.generation);
        if poll.group == Group::Storage {
            self.storage_completed_through = 0;
        }
    }

    pub(crate) fn needs_storage(&self) -> bool {
        !self.pending_disks.is_empty()
    }

    // Пока проверяется серия диска, PnP подтверждает только подключение
    // переходника. Не выдаём временный ID, к которому можно привязать попытку.
    fn wait_for_serial(&self, poll: Poll, row: &FoundDevice) -> bool {
        let Some(binding) = self.keys.get(&row.key) else {
            return false;
        };
        // Учитываем ответ Storage только при пересечении с данным PnP.
        // Даже при одинаковом времени Tick между опросами мог вернуться диск.
        let checked = self.storage_completed_through >= poll.generation
            && self
                .generations
                .get(&Group::Storage)
                .is_some_and(|last| binding.accepts(*last));
        poll.group == Group::Pnp
            && !checked
            && binding.accepts(poll.generation)
            && self.devices[binding.index].present == Some(false)
            && row.device.present == Some(true)
            && row.device.problem_code != Some(45)
            && binding.witnesses.contains_key(&Some(Group::Storage))
            && binding
                .witnesses
                .get(&Some(Group::Pnp))
                .zip(row.witness.as_ref())
                .is_none_or(|(old, new)| old == new)
    }

    // Свежий Storage уже применил подтверждённую серию. Если источник не
    // ответил, обычная сверка PnP оставит старую строку и отметит новую.
    pub(crate) fn finish_storage(
        &mut self,
        generation: u64,
        changes: &mut Vec<DeviceChange>,
    ) -> bool {
        if self
            .generations
            .get(&Group::Storage)
            .is_some_and(|last| *last >= generation)
        {
            return true;
        }
        self.generations.insert(Group::Storage, generation);
        self.storage_completed_through = self.last_started;
        if self.pending_disks.is_empty() {
            return true;
        }
        let mut complete = true;
        for (key, pending) in std::mem::take(&mut self.pending_disks) {
            let binding = &self.keys[&key];
            if !binding.accepts(pending.generation) {
                continue;
            }
            if !binding.accepts(generation) {
                self.pending_disks.insert(key, pending);
                continue;
            }
            complete &= self.upsert(
                Some(Group::Pnp),
                pending.generation,
                pending.pnp,
                pending.partial,
                changes,
            ) == Observation::Applied;
        }
        self.link_parents();
        complete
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
    ) -> Observation {
        let FoundDevice {
            key,
            mut device,
            parent,
            witness,
            ..
        } = found;
        if key.instance.is_empty() || !fields::DEVICE_KINDS.contains(&device.kind.as_str()) {
            return Observation::Incomplete;
        }
        if group.is_some()
            && self
                .removed_through
                .get(&key.instance)
                .is_some_and(|n| generation <= *n)
        {
            return Observation::Skipped;
        }
        if device.problem_code == Some(45) {
            device.present = Some(false);
        }
        if device.problem_code == Some(28) {
            device.driver = None;
        }
        let existing = self.keys.get(&key);
        if existing.is_some_and(|b| {
            if device.present == Some(false) {
                !b.accepts_removal(generation)
            } else {
                !b.accepts(generation)
            }
        }) {
            return Observation::Skipped;
        }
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
        let bridge = group == Some(Group::Pnp)
            && existing.is_some_and(|b| b.witnesses.contains_key(&Some(Group::Storage)));
        let confirmed = !bridge
            && witness
                .as_ref()
                .is_some_and(|v| !v.is_empty() && prior_witness == Some(v));
        // Идентификатор USB-переходника не подтверждает личность находящегося
        // за ним диска. Новый серийный номер из свежего опроса — смена диска.
        let replacement = changed_witness || (reconnect && !confirmed);
        if supplemental
            && reconnect
            && group.is_some()
            && !(group == Some(Group::Storage) && (witness.is_some() || prior_witness.is_some()))
        {
            return Observation::Skipped;
        }
        let mut previous_bytes = 0;
        let mut row_fields = BTreeMap::new();
        let mut owner = if supplemental {
            Some(Group::Pnp)
        } else {
            group
        };
        let mut parent = parent;
        let mut witnesses = BTreeMap::new();
        // Уведомление об отключении уже отделило старые опросы от новых.
        // Оба новых ответа PnP и Storage допустимы в любой очерёдности.
        let boundary = if reconnect {
            existing.and_then(|b| b.replaced_at).unwrap_or(generation)
        } else {
            generation
        };
        let mut replaced_at = replacement.then_some(boundary);
        let mut last_presence = if device.present == Some(true) {
            generation
        } else {
            0
        };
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
            last_presence = last_presence.max(b.last_presence);
            previous_bytes = b.bytes;
            was_present = previous.present;
            previous_parent = previous.parent.clone();
            device.id = previous.id.clone();
            row_fields = self.fields.get(&device.id).cloned().unwrap_or_default();
            if reconnect {
                row_fields.remove(GPU_AVAILABILITY);
            }
            if b.owner.is_some() && b.owner != group && group != Some(Group::Pnp) {
                let specific = previous.kind == "network"
                    && matches!(device.kind.as_str(), "wifi" | "ethernet");
                let refinement = specific.then_some(device.kind);
                device = previous.clone();
                if reconnect {
                    device.present = Some(true);
                    if device.problem_code == Some(45) {
                        device.problem_code = None;
                        device.started = None;
                    }
                }
                if let Some(kind) = refinement {
                    device.kind = kind;
                }
                parent = b.parent.clone();
            } else {
                let refined = group == Some(Group::Pnp)
                    && matches!(previous.kind.as_str(), "unknown" | "other")
                    && !matches!(device.kind.as_str(), "unknown" | "other");
                if refined {
                    row_fields.retain(|_, entry| fields::inventory(entry, &device.kind).is_ok());
                } else if device.kind != previous.kind {
                    // Поля и прежние попытки всегда должны соответствовать виду узла.
                    device.kind = previous.kind.clone();
                }
                if partial {
                    parent = parent.or_else(|| b.parent.clone());
                    merge_missing(&mut device, previous, &found.fields);
                }
            }
            b.index
        } else {
            // Сигнал потери не зависит от того, поместится ли новая строка.
            if replacement && let Some(previous) = self.keys.get_mut(&key) {
                previous.replaced_at = Some(boundary);
                mark_removed(&mut self.devices[previous.index], changes);
            }
            if self.devices.len() >= MAX_DEVICES {
                limit(changes, InventoryLimit::Devices);
                return Observation::Incomplete;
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
            if row_fields
                .get(&entry.key)
                .is_some_and(|old| keep_confirmed(partial, old, &entry))
            {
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
            return Observation::Incomplete;
        }
        self.bytes = self.bytes.saturating_sub(previous_bytes) + bytes;
        let id = device.id.clone();
        if index == self.devices.len() {
            if replacement {
                changes.push(DeviceChange::NeedsReview(id.clone()));
            }
            if device.present == Some(true) {
                changes.push(DeviceChange::Added(id.clone()));
            }
            self.devices.push(device);
        } else {
            if device.present == Some(false) {
                replaced_at = Some(self.last_started.max(generation).saturating_add(1));
            }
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
        if group != Some(Group::Storage) {
            self.pending_disks.remove(&key);
        }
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
                last_presence,
                parent,
                bytes,
            },
        );
        Observation::Applied
    }
}

fn serialized_bytes(row: &impl serde::Serialize) -> usize {
    serde_json::to_vec(row).map_or(MAX_REPORT_BYTES, |v| v.len() + 1)
}

fn merge_missing(device: &mut Device, previous: &Device, fields: &[InventoryEntry]) {
    let confirmed = |key: &str, expected: bool| {
        fields
            .iter()
            .any(|e| e.key == key && e.value == Some(crate::Scalar::Flag(expected)))
    };
    if device.hardware_ids.is_empty() {
        device.hardware_ids = previous.hardware_ids.clone();
    }
    if device.compatible_ids.is_empty() {
        device.compatible_ids = previous.compatible_ids.clone();
    }
    if device.local_packages.is_empty() && !confirmed("local_packages_available", true) {
        device.local_packages = previous.local_packages.clone();
    }
    device.present = device.present.or(previous.present);
    // Успешный CM_Get_DevNode_Status всегда задаёт started, в том числе
    // при нулевом коде. Отсутствие обоих полей означает, что ответа не было.
    if device.started.is_none()
        && device.problem_code.is_none()
        && previous.problem_code != Some(45)
        && !(previous.problem_code == Some(28) && device.driver.is_some())
    {
        device.problem_code = previous.problem_code;
    }
    if device.problem_code != Some(28)
        && device.driver.is_none()
        && !confirmed("driver_bound", false)
    {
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
    // Вне Session (combine, reconcile_devices) запрос и ответ передают вместе.
    current.last_started = current.last_started.max(poll.generation);
    let mut changes = Vec::new();
    let mut complete = state == GroupState::Complete;
    let mut skipped = false;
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
        if current.wait_for_serial(poll, &device) {
            current.pending_disks.insert(
                device.key.clone(),
                PendingDisk {
                    generation: poll.generation,
                    partial: !complete,
                    pnp: device,
                },
            );
            continue;
        }
        match current.upsert(
            Some(group),
            poll.generation,
            device,
            !complete,
            &mut changes,
        ) {
            Observation::Applied => {}
            Observation::Skipped => skipped = true,
            Observation::Incomplete => complete = false,
        }
    }
    if group == Group::Storage {
        complete &= current.finish_storage(poll.generation, &mut changes);
    } else {
        current.generations.insert(group, poll.generation);
    }
    // Пропуск устаревшей строки касается только её ключа. Лимит или
    // неполная выдача всего источника запрещают делать выводы об отсутствии.
    if complete {
        for (key, binding) in &mut current.keys {
            if binding.owner == Some(group) && !seen.contains(key) {
                if !binding.accepts_removal(poll.generation) {
                    skipped = true;
                    continue;
                }
                current.pending_disks.remove(key);
                binding.replaced_at = Some(current.last_started.saturating_add(1));
                mark_removed(&mut current.devices[binding.index], &mut changes);
            }
        }
    }
    current.handle_losses(&mut changes);
    current.link_parents();
    (changes, complete && !skipped)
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
