use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    net::SocketAddr,
    sync::Arc,
};

use chrono::{DateTime, Utc};
use thiserror::Error;
use uuid::Uuid;

use crate::{
    delivery::{Consent, SendRequest, on_milestone},
    devices::{
        DeviceChange, DeviceId, DeviceKey, DeviceRegistry, FoundDevice, InventoryLimit, Origin,
    },
    inventory::{self, ProbeResult},
    model::*,
};

mod recording;

pub const POLL_TIMEOUT_MS: u64 = 15_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Timestamp {
    pub utc: DateTime<Utc>,
    pub monotonic_ms: u64,
}

/// Опрос одного источника. Поздний ответ нельзя привязать к другому сеансу или повтору.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Poll {
    pub report_id: Uuid,
    pub group: Group,
    pub generation: u64,
    pub started_ms: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Milestone {
    InventoryReady,
    RunEnded,
    InspectionCompleted,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub status: CheckStatus,
    pub details: CheckDetails,
    pub note: String,
}

#[derive(Debug)]
pub enum Event {
    Tick(Timestamp),
    BeginFullInspection,
    Refresh(Group),
    GroupFinished {
        poll: Poll,
        state: GroupState,
    },
    RegisterDevice {
        kind: String,
        name: String,
    },
    RecordCheck {
        id: CheckId,
        device: Option<DeviceId>,
        method: Method,
        outcome: Outcome,
    },
    UpdateCheck {
        id: CheckId,
        device: Option<DeviceId>,
        attempt: u32,
        outcome: Outcome,
    },
    RunStarted {
        profile: Option<Profile>,
        power: Power,
        channels: Vec<Channel>,
    },
    RunStopped(StopReason),
    RunFinished,
    SetOrder(Option<Order>),
    SetStage(Stage),
    SetNote(String),
    SetDestination(Option<SocketAddr>),
    SetConsent(Option<Milestone>),
    Complete,
    Interrupt(InterruptReason),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Error)]
pub enum SessionError {
    #[error("Осмотр уже закрыт")]
    Closed,
    #[error("Монотонное время не может идти назад")]
    ClockRegression,
    #[error("Действие недоступно в текущем состоянии")]
    InvalidTransition,
    #[error("Устройство не зарегистрировано в этом осмотре")]
    UnknownDevice,
    #[error("Указан неверный номер заказа или штрихкод")]
    InvalidOrder,
    #[error("Превышено ограничение формата отчёта")]
    Limit,
    #[error("Для автоматической отправки выберите получателя, заказ и предстоящее событие")]
    InvalidConsent,
    #[error("Параметры прогона не согласованы с устройствами и каналами")]
    InvalidRun,
}

/// Только этот объект изменяет открытый осмотр. Выбор мастерской в файл не попадает.
pub struct Session {
    report: Arc<Report>,
    dirty: bool,
    frozen_inputs: Option<(Option<Order>, Stage, String)>,
    clock: Timestamp,
    started_ms: u64,
    polls: BTreeMap<Group, Poll>,
    deferred_refresh: BTreeSet<Group>,
    generation: u64,
    registry: DeviceRegistry,
    supervisor: Option<crate::load::Signals>,
    milestones: VecDeque<(Milestone, Arc<Report>, Option<SendRequest>)>,
    destination: Option<SocketAddr>,
    consent: Consent,
}

impl Session {
    pub fn start(id: Uuid, now: Timestamp, mode: CollectionMode) -> Session {
        let groups = Group::ALL
            .into_iter()
            .map(|g| (g, GroupState::NotRequested))
            .collect();
        let report = Report {
            format_version: FORMAT_VERSION,
            app_version: env!("CARGO_PKG_VERSION").into(),
            report_id: id,
            revision: 0,
            baseline: None,
            stage: if mode == CollectionMode::Full {
                Stage::Before
            } else {
                Stage::Standalone
            },
            order: None,
            started_at: now.utc,
            captured_at: now.utc,
            elapsed_ms: 0,
            state: State::Running,
            stop_reason: None,
            collection: Collection {
                mode,
                auto_at_ms: None,
                groups,
            },
            history: Vec::new(),
            machine: Machine::default(),
            inventory: Vec::new(),
            devices: Vec::new(),
            checks: Vec::new(),
            run: Run::default(),
            channels: Vec::new(),
            events: Vec::new(),
            note: String::new(),
            samples: Vec::new(),
        };
        let mut session = Self {
            report: Arc::new(report),
            dirty: true,
            frozen_inputs: None,
            clock: now,
            started_ms: now.monotonic_ms,
            polls: BTreeMap::new(),
            deferred_refresh: BTreeSet::new(),
            generation: 0,
            registry: DeviceRegistry::new(id),
            supervisor: None,
            milestones: VecDeque::new(),
            destination: None,
            consent: Consent::default(),
        };
        if mode == CollectionMode::Full {
            session.begin_full();
        }
        session
    }

    /// Текущее содержимое для окна. Публичная редакция выделяется только snapshot.
    pub fn view(&self) -> &Report {
        &self.report
    }

    pub(crate) fn single_processor_key(&self) -> Option<&DeviceKey> {
        self.registry.only_detected_key("cpu")
    }

    pub fn device_id(&self, key: &DeviceKey) -> Option<&DeviceId> {
        self.registry.lookup(key)
    }

    /// При открытии инструмента ещё неизвестен выбранный источник. После
    /// выбора привязываем только эту попытку и заново считаем номер по узлу.
    pub(crate) fn bind_check(
        &mut self,
        index: usize,
        target: DeviceId,
    ) -> Result<(), SessionError> {
        let current = self
            .report
            .checks
            .get(index)
            .ok_or(SessionError::InvalidTransition)?;
        if self.report.state != State::Running
            || current.device.is_some()
            || current.status != CheckStatus::Running
            || !self.report.devices.iter().any(|d| {
                d.id == target
                    && (d.present == Some(true)
                        || d.origin == Origin::Manual && d.present.is_none())
                    && crate::report::fields::check_device(current.id, &d.kind)
            })
        {
            return Err(SessionError::InvalidTransition);
        }
        let last = self
            .report
            .checks
            .iter()
            .enumerate()
            .rev()
            .find(|(_, c)| c.id == current.id && c.device.as_ref() == Some(&target));
        if last.is_some_and(|(i, c)| i >= index || c.status.unfinished()) {
            return Err(SessionError::InvalidTransition);
        }
        let attempt = last.map_or(1, |(_, c)| c.attempt + 1);
        let check = &mut self.change().checks[index];
        check.device = Some(target);
        check.attempt = attempt;
        Ok(())
    }

    pub(crate) fn selected_source(&mut self, group: Group) {
        if self.report.state == State::Running
            && self.report.collection.mode == CollectionMode::Selected
            && self.report.collection.groups[&group] == GroupState::NotRequested
        {
            self.change()
                .collection
                .groups
                .insert(group, GroupState::Partial);
        }
    }

    pub fn unmatched_gpu_temperatures(&self) -> &[inventory::GpuAvailability] {
        self.registry.unmatched_gpu_temperatures()
    }

    pub fn register_instance(&mut self, device: FoundDevice) -> Result<DeviceId, SessionError> {
        self.register_instance_with_loss(device, |_| {})
    }

    /// Повторный выбор во время проверки или прогона должен закрыть прежний
    /// поток точно так же, как при замене устройства во время полного осмотра.
    pub fn register_instance_with_loss(
        &mut self,
        device: FoundDevice,
        lost: impl FnMut(&DeviceId),
    ) -> Result<DeviceId, SessionError> {
        self.prepare_inventory()?;
        self.generation += 1;
        let (id, mut changes) = self.registry.select(device, self.generation);
        if !changes.is_empty() || self.report.devices.len() != self.registry.devices().len() {
            self.publish_changes(&mut changes, true, lost)?;
        }
        id.ok_or(SessionError::Limit)
    }

    /// Вызывать после Tick перед обработкой ответов опроса. Ключи только
    /// для текущего осмотра. Одновременный возврат потребует свежего ответа.
    pub fn disconnect_instances(
        &mut self,
        keys: impl IntoIterator<Item = DeviceKey>,
        lost: impl FnMut(&DeviceId),
    ) -> Result<Vec<DeviceChange>, SessionError> {
        self.prepare_inventory()?;
        let first = self.polls.values().map(|p| p.generation).min();
        let mut changes = self.registry.disconnect(keys, first, self.generation);
        if !changes.is_empty() {
            self.publish_changes(&mut changes, true, lost)?;
        } else if self
            .report
            .inventory
            .iter()
            .any(|entry| self.registry.retired_gpu_field(entry))
        {
            self.copy_registry();
        }
        Ok(changes)
    }

    pub fn register_port(&mut self, location: &str) -> Result<DeviceId, SessionError> {
        self.register_manual("port", location)
    }

    pub(crate) fn register_manual(
        &mut self,
        kind: &str,
        location: &str,
    ) -> Result<DeviceId, SessionError> {
        if !matches!(kind, "port" | "touchpad" | "mouse" | "display") || location.trim().is_empty()
        {
            return Err(SessionError::InvalidTransition);
        }
        if self.report.state != State::Running {
            return Err(SessionError::Closed);
        }
        if self.report.devices.len() >= MAX_DEVICES || !crate::report::fields::device_name(location)
        {
            return Err(SessionError::Limit);
        }
        self.registry
            .register(kind.into(), location.into(), Origin::Manual);
        // Позиция, добавленная мастером, не означает даже частичного опроса PnP.
        let row = self.registry.devices().last().unwrap().clone();
        let id = row.id.clone();
        self.change().devices.push(row);
        Ok(id)
    }

    fn copy_registry(&mut self) {
        self.dirty = true;
        let report = Arc::make_mut(&mut self.report);
        report.devices = self.registry.devices().to_vec();
        report
            .inventory
            .retain(|entry| entry.scope == "system" && !self.registry.retired_gpu_field(entry));
        report.inventory.extend(self.registry.entries().cloned());
        if report.collection.mode == CollectionMode::Selected {
            report
                .collection
                .groups
                .insert(Group::Pnp, GroupState::Partial);
        }
    }

    /// Обработчик потери устройства отзывает разрешение исполнителя или
    /// закрывает поток до публикации результатов. Его нельзя блокировать.
    pub fn merge_probe(
        &mut self,
        poll: Poll,
        result: ProbeResult,
        lost: impl FnMut(&DeviceId),
    ) -> Result<Vec<DeviceChange>, SessionError> {
        if self.poll(poll.group) != Some(poll) {
            return Ok(vec![]);
        }
        if result.group != poll.group
            || result.state.waiting()
            || result.state == GroupState::NotRequested
        {
            return Err(SessionError::InvalidTransition);
        }
        self.prepare_inventory()?;
        let at_ms = self.elapsed_ms();
        let emit_added = self.report.collection.auto_at_ms.is_some();
        let report = Arc::make_mut(&mut self.report);
        let (mut state, mut changes) = inventory::merge(
            &mut self.registry,
            &mut report.inventory,
            &mut report.machine,
            &mut report.history,
            poll,
            result,
        );
        self.publish_changes(&mut changes, emit_added, lost)?;
        if changes
            .iter()
            .any(|change| matches!(change, DeviceChange::Limit(_)))
        {
            state = GroupState::Partial;
        }
        self.finish_poll(poll.group, state, at_ms);
        Ok(changes)
    }

    fn prepare_inventory(&mut self) -> Result<(), SessionError> {
        if self.report.state != State::Running {
            return Err(SessionError::Closed);
        }
        if self.report.revision >= i32::MAX as u32 {
            return Err(SessionError::Limit);
        }
        let report = &self.report;
        // Запас для системных полей, истории Windows и причины остановки.
        // Остальное занято уже известными результатами мастера и событиями.
        let other = serde_json::to_vec(&(
            &report.checks,
            &report.events,
            &report.run,
            &report.channels,
            &report.note,
        ))
        .map_err(|_| SessionError::Limit)?
        .len();
        self.registry.budget = crate::report::MAX_REPORT_BYTES.saturating_sub(other + 128 * 1024);
        Ok(())
    }

    fn publish_changes(
        &mut self,
        changes: &mut Vec<DeviceChange>,
        emit_added: bool,
        mut lost: impl FnMut(&DeviceId),
    ) -> Result<(), SessionError> {
        let report = &self.report;
        let mut stop = false;
        for change in changes.iter() {
            if let DeviceChange::Removed(id) = change {
                lost(id);
                if report.run.state == RunState::Running
                    && let Some(profile) = &report.run.profile
                {
                    stop |= profile.targets.contains(id)
                        || report.channels.iter().any(|c| {
                            c.device == *id && profile.limits.iter().any(|l| l.channel == c.id)
                        });
                }
            }
        }
        self.record_device_changes(changes, emit_added);
        if stop {
            self.apply(Event::RunStopped(StopReason::DeviceLost))?;
        }
        Ok(())
    }

    fn record_device_changes(&mut self, changes: &mut Vec<DeviceChange>, emit_added: bool) {
        let at_ms = self.elapsed_ms();
        self.copy_registry();
        let report = Arc::make_mut(&mut self.report);
        let mut limited = None;
        let mut remaining = self
            .registry
            .budget
            .saturating_sub(self.registry.bytes_used());
        for change in changes.iter() {
            let (kind, target) = match change {
                DeviceChange::Removed(target) => {
                    for check in &mut report.checks {
                        if check.device.as_ref() == Some(target)
                            && check.status == CheckStatus::Running
                        {
                            check.status = CheckStatus::Interrupted;
                            check.details.reason = Some(CheckReason::DeviceLost);
                            check.at_ms = at_ms;
                        }
                    }
                    ("device_removed", target)
                }
                DeviceChange::Added(target) if emit_added => ("device_added", target),
                _ => continue,
            };
            if report.events.len() >= crate::report::MAX_EVENTS - 2 {
                limited = Some(InventoryLimit::Events);
                continue;
            }
            if remaining < 192 {
                limited = Some(InventoryLimit::ReportBytes);
                continue;
            }
            remaining -= 192;
            report.events.push(ReportEvent {
                at_ms,
                kind: kind.into(),
                target: Some(target.as_str().into()),
                code: None,
                cause: None,
                value: None,
            });
        }
        if let Some(limit) = limited {
            changes.push(DeviceChange::Limit(limit));
        }
    }

    pub fn poll(&self, group: Group) -> Option<Poll> {
        self.polls.get(&group).copied()
    }

    pub fn destination(&self) -> Option<SocketAddr> {
        self.destination
    }

    pub fn consent(&self) -> Option<Milestone> {
        self.consent.event()
    }

    pub fn take_milestone(&mut self) -> Option<(Milestone, Arc<Report>)> {
        self.take_milestone_with_request()
            .map(|(event, snapshot, _)| (event, snapshot))
    }

    /// Отдельный получатель открывается только при явном согласии.
    pub fn take_milestone_with_request(
        &mut self,
    ) -> Option<(Milestone, Arc<Report>, Option<SendRequest>)> {
        self.milestones.pop_front()
    }

    pub fn register_device(&mut self, kind: &str, name: &str) -> Result<DeviceId, SessionError> {
        self.apply(Event::RegisterDevice {
            kind: kind.into(),
            name: name.into(),
        })?;
        Ok(self.report.devices.last().unwrap().id.clone())
    }

    pub fn elapsed_ms(&self) -> u64 {
        self.clock.monotonic_ms - self.started_ms
    }

    pub(crate) fn timestamp(&self) -> Timestamp {
        self.clock
    }

    fn change(&mut self) -> &mut Report {
        self.dirty = true;
        Arc::make_mut(&mut self.report)
    }

    fn begin_full(&mut self) {
        self.change().collection.mode = CollectionMode::Full;
        for group in Group::ALL {
            self.begin_poll(group);
        }
    }

    fn begin_poll(&mut self, group: Group) {
        self.generation += 1;
        let poll = Poll {
            report_id: self.report.report_id,
            group,
            generation: self.generation,
            started_ms: self.elapsed_ms(),
        };
        self.registry.begin_poll(poll);
        self.polls.insert(group, poll);
        self.change()
            .collection
            .groups
            .insert(group, GroupState::Running);
    }

    /// Временное представление для окна. Номер публичной редакции
    /// не расходуется и старый номер не приписывается новым данным.
    pub(crate) fn preview(&self) -> Arc<Report> {
        if !self.has_changes() {
            return self.report.clone();
        }
        let mut draft = (*self.report).clone();
        draft.revision = 0;
        draft.elapsed_ms = self.elapsed_ms();
        draft.captured_at = self.clock.utc;
        Arc::new(draft)
    }

    /// Привязка только по явной команде мастера. Никогда не переписываем
    /// чужое содержимое, не переносим номер заказа или прежнее согласие.
    pub(crate) fn link(&mut self, previous: &Report) -> Result<(), SessionError> {
        let baseline = crate::report::compare::key(previous);
        if self.report.state != State::Running
            || self.report.revision >= i32::MAX as u32
            || self.report.run.mode == RunMode::Stress
            || previous.report_id == self.report.report_id
            || previous
                .baseline
                .is_some_and(|k| k.report_id == self.report.report_id)
            || !(1..=i32::MAX as u32).contains(&baseline.revision)
            || self.report.baseline.is_some_and(|k| k != baseline)
        {
            return Err(SessionError::InvalidTransition);
        }
        if self.report.baseline.is_none() {
            self.change().baseline = Some(baseline);
            self.consent = Consent::default();
        }
        Ok(())
    }

    pub fn snapshot(&mut self, now: Timestamp) -> Arc<Report> {
        if self.report.state == State::Running
            && self.report.revision < i32::MAX as u32
            && now.monotonic_ms >= self.clock.monotonic_ms
        {
            let _ = self.advance(now);
        }
        self.freeze()
    }

    /// Рабочая точка на момент последнего Tick. Не выдаёт номер публичной редакции.
    pub fn checkpoint(
        &self,
        first_row: usize,
    ) -> Result<crate::report::CheckpointDelta, crate::report::SaveError> {
        let mut delta = crate::report::CheckpointDelta::from_report(&self.report, first_row)?;
        delta.set_time(self.clock.utc, self.elapsed_ms());
        Ok(delta)
    }

    /// Редактирование с последующей отменой не меняет время и номер снимка.
    pub fn has_changes(&self) -> bool {
        self.dirty
            || self
                .frozen_inputs
                .as_ref()
                .is_none_or(|(order, stage, note)| {
                    *order != self.report.order
                        || *stage != self.report.stage
                        || *note != self.report.note
                })
    }

    fn freeze(&mut self) -> Arc<Report> {
        if self.has_changes() {
            let elapsed_ms = self.elapsed_ms();
            let report = Arc::make_mut(&mut self.report);
            report.revision += 1;
            report.captured_at = self.clock.utc;
            report.elapsed_ms = elapsed_ms;
            self.frozen_inputs = Some((report.order.clone(), report.stage, report.note.clone()));
            self.dirty = false;
        }
        Arc::clone(&self.report)
    }

    fn emit(&mut self, milestone: Milestone) {
        let snapshot = self.freeze();
        let request = on_milestone(milestone, &mut self.consent);
        self.milestones.push_back((milestone, snapshot, request));
    }

    /// Отметку времени передают через Tick перед очередной серией одновременных действий.
    pub fn apply(&mut self, event: Event) -> Result<(), SessionError> {
        if self.report.state != State::Running {
            return Err(SessionError::Closed);
        }
        if self.report.revision == i32::MAX as u32 {
            return Err(SessionError::Limit);
        }
        match event {
            Event::Tick(now) => {
                if now.monotonic_ms < self.clock.monotonic_ms {
                    return Err(SessionError::ClockRegression);
                }
                self.advance(now)?;
            }
            Event::BeginFullInspection => {
                if self.report.collection.mode == CollectionMode::Selected {
                    self.begin_full();
                }
            }
            Event::Refresh(group) => {
                if self.report.collection.mode != CollectionMode::Full {
                    return Err(SessionError::InvalidTransition);
                }
                // Обновление не должно изменить состав или сроки первой сводки.
                if self.report.collection.auto_at_ms.is_none() || self.polls.contains_key(&group) {
                    self.deferred_refresh.insert(group);
                } else {
                    self.begin_poll(group);
                }
            }
            Event::GroupFinished { poll, state } => {
                if self.poll(poll.group) != Some(poll) {
                    return Ok(());
                }
                if state.waiting() || state == GroupState::NotRequested {
                    return Err(SessionError::InvalidTransition);
                }
                self.finish_poll(poll.group, state, self.elapsed_ms());
            }
            Event::RegisterDevice { kind, name } => {
                if self.report.devices.len() >= MAX_DEVICES
                    || kind.chars().count() > MAX_NAME_CHARS
                    || name.chars().count() > MAX_NAME_CHARS
                {
                    return Err(SessionError::Limit);
                }
                self.registry.register(kind, name, Origin::Detected);
                self.copy_registry();
            }
            Event::RecordCheck {
                id,
                device,
                method,
                outcome,
            } => self.record_check(id, device, method, outcome)?,
            Event::UpdateCheck {
                id,
                device,
                attempt,
                outcome,
            } => self.update_check(id, device, attempt, outcome)?,
            Event::RunStarted {
                profile,
                power,
                channels,
            } => self.start_run(profile, power, channels)?,
            Event::RunStopped(reason) => self.protect_at(self.elapsed_ms(), reason)?,
            Event::RunFinished => self.finish_run_at(self.elapsed_ms())?,
            Event::SetOrder(order) => self.set_order(order)?,
            Event::SetStage(stage) => {
                if self.report.stage != stage {
                    Arc::make_mut(&mut self.report).stage = stage;
                    self.consent = Consent::default();
                }
            }
            Event::SetNote(note) => {
                if note.chars().count() > MAX_NOTE_CHARS {
                    return Err(SessionError::Limit);
                }
                if self.report.note != note {
                    Arc::make_mut(&mut self.report).note = note;
                }
            }
            Event::SetDestination(address) => {
                if self.destination != address {
                    self.destination = address;
                    self.consent = Consent::default();
                }
            }
            Event::SetConsent(target) => {
                if let Some(event) = target {
                    let available = match event {
                        Milestone::InspectionCompleted => true,
                        Milestone::InventoryReady => {
                            self.report.collection.mode == CollectionMode::Full
                                && self.report.collection.auto_at_ms.is_none()
                        }
                        Milestone::RunEnded => false,
                    };
                    if !available || self.destination.is_none() || self.report.order.is_none() {
                        return Err(SessionError::InvalidConsent);
                    }
                }
                self.consent = target
                    .zip(self.destination)
                    .and_then(|(event, address)| Consent::new(event, address))
                    .unwrap_or_default();
            }
            Event::Complete => self.close(None)?,
            Event::Interrupt(reason) => self.close(Some(reason))?,
        }
        Ok(())
    }

    fn set_order(&mut self, mut order: Option<Order>) -> Result<(), SessionError> {
        if let Some(Order::Barcode(value)) = &mut order
            && let Some(code) = value
                .strip_suffix("\r\n")
                .or_else(|| value.strip_suffix(['\n', '\r']))
        {
            value.truncate(code.len());
        }
        if order
            .as_ref()
            .is_some_and(|o| !crate::delivery::intent::valid_order(o))
        {
            return Err(SessionError::InvalidOrder);
        }
        if self.report.order != order {
            Arc::make_mut(&mut self.report).order = order;
            self.consent = Consent::default();
        }
        Ok(())
    }

    fn advance(&mut self, now: Timestamp) -> Result<(), SessionError> {
        self.clock = now;
        let elapsed_ms = self.elapsed_ms();
        if self.supervisor.is_some() {
            self.sync_supervised()?;
        } else {
            self.check_recording_window(elapsed_ms);
        }
        for group in Group::ALL {
            if let Some(poll) = self.poll(group)
                && elapsed_ms - poll.started_ms >= POLL_TIMEOUT_MS
            {
                self.finish_poll(
                    group,
                    GroupState::Timeout,
                    poll.started_ms + POLL_TIMEOUT_MS,
                );
            }
        }
        Ok(())
    }

    // У тайм-аута и закрытия нет ProbeResult. Отложены только строки уже
    // отключённых устройств, поэтому публикация не создаёт повторной потери.
    fn finish_unconfirmed_disks(&mut self, generation: u64) {
        if self.registry.needs_storage() && self.prepare_inventory().is_err() {
            self.registry.budget = self.registry.bytes_used();
        }
        let mut changes = vec![];
        self.registry.finish_storage(generation, &mut changes);
        if !changes.is_empty() {
            self.record_device_changes(&mut changes, self.report.collection.auto_at_ms.is_some());
            if changes
                .iter()
                .any(|change| matches!(change, DeviceChange::Limit(_)))
            {
                self.change()
                    .collection
                    .groups
                    .insert(Group::Pnp, GroupState::Partial);
            }
        }
    }

    fn finish_poll(&mut self, group: Group, state: GroupState, at_ms: u64) {
        if let Some(poll) = self.polls.remove(&group)
            && group == Group::Storage
        {
            self.finish_unconfirmed_disks(poll.generation);
        }
        self.change().collection.groups.insert(group, state);
        if self.registry.needs_storage() && !self.polls.contains_key(&Group::Storage) {
            self.deferred_refresh.remove(&Group::Storage);
            self.begin_poll(Group::Storage);
        }
        if self.polls.is_empty() && self.report.collection.auto_at_ms.is_none() {
            self.change().collection.auto_at_ms = Some(at_ms);
            self.emit(Milestone::InventoryReady);
            for group in std::mem::take(&mut self.deferred_refresh) {
                self.begin_poll(group);
            }
        } else if self.report.collection.auto_at_ms.is_some()
            && self.deferred_refresh.remove(&group)
        {
            self.begin_poll(group);
        }
    }

    fn has_device(&self, id: &DeviceId) -> bool {
        self.report.devices.iter().any(|d| d.id == *id)
    }

    fn record_check(
        &mut self,
        id: CheckId,
        device: Option<DeviceId>,
        method: Method,
        outcome: Outcome,
    ) -> Result<(), SessionError> {
        if self.report.checks.len() >= MAX_CHECKS || outcome.note.chars().count() > MAX_NOTE_CHARS {
            return Err(SessionError::Limit);
        }
        if device.as_ref().is_some_and(|d| !self.has_device(d)) {
            return Err(SessionError::UnknownDevice);
        }
        if id == CheckId::KeyboardKeys && (device.is_some() || method != Method::Manual) {
            return Err(SessionError::InvalidTransition);
        }
        let previous = self
            .report
            .checks
            .iter()
            .rev()
            .find(|c| c.id == id && c.device == device);
        if previous.is_some_and(|c| c.status.unfinished()) {
            return Err(SessionError::InvalidTransition);
        }
        let check = Check {
            attempt: previous.map_or(1, |c| c.attempt + 1),
            method,
            at_ms: self.elapsed_ms(),
            ..crate::checks::manual::record_attempt(device, id, outcome)
        };
        self.change().checks.push(check);
        Ok(())
    }

    fn update_check(
        &mut self,
        id: CheckId,
        device: Option<DeviceId>,
        attempt: u32,
        outcome: Outcome,
    ) -> Result<(), SessionError> {
        if outcome.note.chars().count() > MAX_NOTE_CHARS {
            return Err(SessionError::Limit);
        }
        let index = self
            .report
            .checks
            .iter()
            .rposition(|c| c.id == id && c.device == device && c.attempt == attempt)
            .ok_or(SessionError::InvalidTransition)?;
        let current = &self.report.checks[index];
        if !current.status.unfinished() || outcome.status == CheckStatus::Pending {
            return Err(SessionError::InvalidTransition);
        }
        if current.status != outcome.status
            || current.details != outcome.details
            || current.note != outcome.note
        {
            let at_ms = self.elapsed_ms();
            let check = &mut self.change().checks[index];
            check.at_ms = at_ms;
            check.status = outcome.status;
            check.details = outcome.details;
            check.note = outcome.note;
        }
        Ok(())
    }

    fn start_run(
        &mut self,
        profile: Option<Profile>,
        power: Power,
        channels: Vec<Channel>,
    ) -> Result<(), SessionError> {
        if self.report.run.state != RunState::NotStarted {
            return Err(SessionError::InvalidTransition);
        }
        if channels.len() > MAX_CHANNELS {
            return Err(SessionError::Limit);
        }
        if channels.iter().any(|c| !self.has_device(&c.device)) {
            return Err(SessionError::UnknownDevice);
        }
        let mut ids = BTreeSet::from(["system"]);
        ids.extend(self.report.devices.iter().map(|d| d.id.as_str()));
        if channels
            .iter()
            .any(|c| c.id.is_empty() || !ids.insert(&c.id))
        {
            return Err(SessionError::InvalidRun);
        }
        let (mode, phase) = if let Some(p) = &profile {
            if p.targets.iter().any(|id| !self.has_device(id)) {
                return Err(SessionError::UnknownDevice);
            }
            if p.load_s == 0
                || u64::from(p.idle_s) + u64::from(p.load_s) + u64::from(p.cooldown_s) > 14_400
                || p.started.iter().any(|kind| !p.requested.contains(kind))
                || p.limits.iter().any(|limit| {
                    !channels
                        .iter()
                        .any(|channel| channel.id == limit.channel && channel.unit == Unit::DegC)
                })
            {
                return Err(SessionError::InvalidRun);
            }
            (
                RunMode::Stress,
                if p.idle_s > 0 {
                    PhaseKind::Idle
                } else {
                    PhaseKind::Load
                },
            )
        } else {
            (RunMode::Monitor, PhaseKind::Observe)
        };
        let start_ms = self.elapsed_ms();
        let report = self.change();
        report.run = Run {
            mode,
            state: RunState::Running,
            power,
            profile,
            phases: vec![Phase {
                phase,
                start_ms,
                end_ms: None,
            }],
            ..Run::default()
        };
        report.channels = channels;
        let ids: Vec<_> = report
            .channels
            .iter()
            .map(|channel| channel.id.clone())
            .collect();
        if report.collection.mode == CollectionMode::Selected {
            report
                .collection
                .groups
                .insert(Group::Sensors, GroupState::Partial);
        }
        for id in ids {
            self.registry.reserve(&id);
        }
        Ok(())
    }

    pub(crate) fn finish_run_at(&mut self, at_ms: u64) -> Result<(), SessionError> {
        self.end_run(RunState::Completed, None, at_ms)?;
        self.emit(Milestone::RunEnded);
        Ok(())
    }

    fn end_run(
        &mut self,
        state: RunState,
        reason: Option<StopReason>,
        at_ms: u64,
    ) -> Result<(), SessionError> {
        if self.report.run.state != RunState::Running
            || at_ms > self.elapsed_ms()
            || self
                .report
                .run
                .phases
                .last()
                .is_none_or(|p| p.start_ms > at_ms)
            || self.report.samples.last().is_some_and(|s| s.t_ms > at_ms)
        {
            return Err(SessionError::InvalidTransition);
        }
        let active = &self.report.run;
        if state == RunState::Completed
            && active.mode == RunMode::Stress
            && (active.profile.as_ref().is_none_or(|p| p.started.is_empty())
                || !active.phases.iter().enumerate().any(|(i, phase)| {
                    let end = if i + 1 == active.phases.len() {
                        at_ms
                    } else {
                        phase.end_ms.unwrap_or(phase.start_ms)
                    };
                    phase.phase == PhaseKind::Load && end > phase.start_ms
                }))
        {
            return Err(SessionError::InvalidTransition);
        }
        let run = &mut self.change().run;
        run.state = state;
        run.stop_reason = reason;
        run.stopped_at_ms = reason.map(|_| at_ms);
        if let Some(phase) = run.phases.last_mut() {
            phase.end_ms = Some(at_ms);
        }
        Ok(())
    }

    fn close(&mut self, reason: Option<InterruptReason>) -> Result<(), SessionError> {
        if self.report.run.state == RunState::Running {
            let (state, cause) = match reason {
                Some(InterruptReason::Crash) => (RunState::Interrupted, StopReason::Crash),
                Some(InterruptReason::Manual) => (RunState::Interrupted, StopReason::Manual),
                None => (RunState::Stopped, StopReason::Manual),
            };
            self.end_run(state, Some(cause), self.elapsed_ms())?;
        }
        if self.registry.needs_storage() {
            self.finish_unconfirmed_disks(self.generation);
        }
        self.polls.clear();
        self.deferred_refresh.clear();
        let at_ms = self.elapsed_ms();
        let report = self.change();
        for state in report
            .collection
            .groups
            .values_mut()
            .filter(|s| s.waiting())
        {
            *state = GroupState::Interrupted;
        }
        for check in report.checks.iter_mut().filter(|c| match reason {
            Some(InterruptReason::Crash) => c.status.unfinished(),
            _ => c.status == CheckStatus::Running,
        }) {
            check.status = CheckStatus::Interrupted;
            check.at_ms = at_ms;
        }
        report.stop_reason = reason;
        if reason.is_some() {
            report.state = State::Interrupted;
            self.consent = Consent::default();
        } else {
            report.state = State::Completed;
            self.emit(Milestone::InspectionCompleted);
        }
        Ok(())
    }
}
