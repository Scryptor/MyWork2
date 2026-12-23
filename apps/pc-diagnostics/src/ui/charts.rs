//! Пока мастер просматривает показания, они не меняют осмотр. При старте
//! записи фиксируются конкретные экземпляры, метрики, источники и порядок.
mod conditions;
pub(super) mod draw;
mod profile;
use super::*;
use crate::{
    load::{GuardEvent, Signals},
    report::CheckpointTrigger,
    telemetry::*,
    *,
};
pub(super) use draw::{draw, pages};
pub use profile::{CheckedLoad, LoadPlan};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChartAction {
    Select(usize),
    Toggle(usize),
    Record,
    ShowLive,
    ShowGraph,
    Profile,
    Review(usize),
    Confirm(Uuid),
    PreviousCondition(Uuid),
    EditProfile,
    Target(usize),
    Duration(PhaseKind, bool),
}

pub struct SensorGroup {
    pub device: FoundDevice,
    pub mapped: bool,
    pub adapter: Option<Adapter>,
    pub observations: Vec<Observation>,
}

impl SensorGroup {
    pub fn new(device: FoundDevice, observations: Vec<Observation>) -> Self {
        Self {
            device,
            mapped: true,
            adapter: None,
            observations,
        }
    }
}

pub struct ChartFrame {
    pub report_id: Uuid,
    pub at_ms: u64,
    pub power: Power,
    pub groups: Vec<SensorGroup>,
}

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
struct SensorKey {
    device: DeviceKey,
    metric: Metric,
}

struct Live {
    key: SensorKey,
    group: usize,
    observation: Observation,
}

struct Binding {
    key: SensorKey,
    adapter: Option<Adapter>,
}

#[derive(Default)]
pub(super) struct ChartState {
    frame: Option<ChartFrame>,
    live: Vec<Live>,
    pub(super) action_base: usize,
    bindings: Vec<Option<Binding>>,
    unselected: BTreeSet<SensorKey>,
    preferred: Vec<SensorKey>,
    consumed: Option<u64>,
    settle_ms: u64,
    power: Option<Power>,
    placed_ms: Option<u64>,
    gap_through: Option<u64>,
    phases: usize,
    pub(super) expired: bool,
    live_mode: bool,
    index: usize,
    profile: bool,
    draft: profile::Draft,
    pub(super) review: Option<profile::Review>,
    pub(super) refusal: Option<crate::load::Refusal>,
    pub(super) signals: Option<Signals>,
}

impl ChartState {
    fn available(&self, line: &Live) -> bool {
        self.frame
            .as_ref()
            .is_some_and(|f| f.groups[line.group].mapped)
            && line.observation.value.is_some()
            && matches!(
                line.observation.status,
                ReadingStatus::Measured | ReadingStatus::DisplayOnly
            )
    }

    fn selected(&self) -> Vec<usize> {
        let mut positions = Vec::new();
        for key in &self.preferred {
            if let Some(i) = self
                .live
                .iter()
                .position(|l| &l.key == key && self.available(l))
            {
                positions.push(i);
            }
        }
        let preferred = positions.iter().copied().collect::<BTreeSet<_>>();
        for (i, line) in self.live.iter().enumerate() {
            if self.available(line)
                && !self.unselected.contains(&line.key)
                && !preferred.contains(&i)
            {
                positions.push(i);
            }
        }
        positions.truncate(MAX_CHANNELS);
        positions
    }

    fn update(&mut self, mut frame: ChartFrame, session: &Session, complete_gpu_list: bool) {
        if self
            .frame
            .as_ref()
            .is_some_and(|old| old.at_ms >= frame.at_ms)
        {
            return;
        }
        let previous = self.live.get(self.index).map(|l| l.key.clone());
        let mut seen = BTreeMap::<SensorKey, usize>::new();
        let mut live = Vec::<Live>::new();
        // Пропуск всего опроса может быть скрыт фазой таймера между
        // двумя одинаково свежими пакетами. Сравниваем именно соседние
        // ответы, а не только те, которые попали на сетку отчёта.
        if let (Some(old), Some(last)) = (&self.frame, self.placed_ms) {
            // До 100 мс на сдвиг таймера. Уже опубликованные пустые и
            // целиком пропущенные строки входят в этот же промежуток.
            let elapsed = frame.at_ms - old.at_ms;
            let lost = (elapsed.saturating_add(100) / 1000).saturating_sub(1);
            if lost > 0 {
                let end = last.saturating_add(lost * 1000);
                self.gap_through = Some(self.gap_through.unwrap_or_default().max(end));
            }
        }
        for (i, g) in frame.groups.iter_mut().enumerate() {
            if g.device.key == DeviceKey::new("cpu:aggregate")
                && let Some(key) = session.single_processor_key()
            {
                g.device.key = key.clone();
            }
            if let Some(id) = session.device_id(&g.device.key)
                && let Some(d) = session.view().devices.iter().find(|d| d.id == *id)
            {
                g.mapped &= d.present == Some(true) && d.kind == g.device.device.kind;
                g.device.device.name = d.name.clone();
                g.device.device.id = id.clone();
            }
            for o in &mut g.observations {
                if !matches!(
                    o.status,
                    ReadingStatus::Measured | ReadingStatus::DisplayOnly
                ) {
                    o.value = None;
                }
                if o.value.is_some_and(|v| !valid_reading(o.metric.unit(), v)) {
                    *o = o.metric.unavailable(ReadingStatus::Error);
                }
                let key = SensorKey {
                    device: g.device.key.clone(),
                    metric: o.metric,
                };
                if let Some(&prior) = seen.get(&key) {
                    *o = o.metric.unavailable(ReadingStatus::Ambiguous);
                    live[prior].observation = *o;
                    continue;
                }
                seen.insert(key.clone(), live.len());
                live.push(Live {
                    key,
                    group: i,
                    observation: *o,
                });
            }
        }
        // WM_TIMER может обновить список между нажатием и отпусканием
        // кнопки мыши. Выдаём новый диапазон действий только при смене
        // состава или привязки. Обычное обновление значений сохраняет Tab.
        if let Some(old) = &self.frame
            && (old.groups.len() != frame.groups.len()
                || old.groups.iter().zip(&frame.groups).any(|(a, b)| {
                    a.device.key != b.device.key
                        || a.device.device.id != b.device.device.id
                        || a.mapped != b.mapped
                        || a.adapter != b.adapter
                        || !a
                            .observations
                            .iter()
                            .map(|o| o.metric)
                            .eq(b.observations.iter().map(|o| o.metric))
                }))
        {
            self.action_base = self
                .action_base
                .wrapping_add(self.live.len().max(old.groups.len() + self.draft.count()) + 1);
        }
        if let Some(review) = &self.review
            && (review.base != self.action_base || review.power != frame.power)
        {
            self.refusal = Some(if review.power != frame.power {
                crate::load::Refusal::Power
            } else {
                crate::load::Refusal::Mapping
            });
            self.review = None;
        }
        self.live = live;
        if self.live_mode {
            self.index = previous
                .and_then(|key| self.live.iter().position(|l| l.key == key))
                .unwrap_or_default();
        }
        if let Some(signals) = &self.signals {
            signals.send(GuardEvent::Power(frame.power));
            if let Some((id, adapter)) = signals.adapter() {
                let mut confirmed = 0;
                let conflict = frame.groups.iter().any(|g| {
                    let same = session.device_id(&g.device.key) == Some(id);
                    let same_luid = g.adapter.is_some_and(|a| a.luid == adapter.luid);
                    if !same && !same_luid {
                        return false;
                    }
                    if same && g.mapped && g.adapter == Some(*adapter) {
                        confirmed += 1;
                        return confirmed > 1;
                    }
                    // На неполном опросе различаем явную перепривязку
                    // и отсутствие сведений из-за сбоя PnP либо DXGI.
                    complete_gpu_list || (g.mapped && g.adapter.is_some())
                });
                if conflict || complete_gpu_list && confirmed != 1 {
                    signals.send(GuardEvent::BindingLost(id.clone()));
                }
            }
        }
        self.expired = false;
        self.frame = Some(frame);
    }

    fn expire(&mut self, now: u64) {
        let Some(frame) = &mut self.frame else { return };
        // Одна секунда до следующего опроса, до 650 мс на источники
        // и запас на получение ответа окном.
        if self.expired || now.saturating_sub(frame.at_ms) < 1900 {
            return;
        }
        self.expired = true;
        frame.power = Power::Unknown;
        for g in &mut frame.groups {
            for o in &mut g.observations {
                *o = o.metric.unavailable(ReadingStatus::Timeout);
            }
        }
        for item in &mut self.live {
            item.observation = item.key.metric.unavailable(ReadingStatus::Timeout);
        }
    }

    fn record_pending(&mut self, session: &mut Session, t_ms: u64) -> Result<bool, SessionError> {
        let now = session.elapsed_ms();
        let frame = self.frame.as_ref().filter(|frame| {
            self.consumed != Some(frame.at_ms) && frame.at_ms <= now && now - frame.at_ms < 1000
        });
        let through = session.recording_through();
        if t_ms > through || frame.is_some_and(|f| f.at_ms > through) {
            return Ok(false);
        }
        let mut values = vec![None; session.view().channels.len()];
        let mut statuses = vec![ReadingStatus::Timeout; values.len()];
        // Начало записи и опроса могут сдвинуться друг относительно друга.
        // Пока возможен свежий ответ для этой секунды, оставляем её
        // открытой. Старую строку не исправляем, ответ берём только раз.
        if frame.is_none() && now - t_ms < self.settle_ms {
            return Ok(false);
        }
        let missing = self.gap_through.is_some_and(|end| t_ms <= end);
        let Some(frame) = frame.filter(|_| !missing) else {
            session.record_observation(Sample { t_ms, values }, &statuses, None)?;
            return Ok(true);
        };
        // При прямом запуске профиля каналы уже выбраны при допуске.
        // Связываем их один раз по реестру. Данные окна не поступают в защиту.
        for (binding, channel) in self.bindings.iter_mut().zip(&session.view().channels) {
            if binding.is_none()
                && let Some(line) = self.live.iter().find(|line| {
                    session.device_id(&line.key.device) == Some(&channel.device)
                        && Metric::from_channel(channel) == Some(line.key.metric)
                        && frame.groups[line.group].mapped
                })
            {
                *binding = Some(Binding {
                    key: line.key.clone(),
                    adapter: frame.groups[line.group].adapter,
                });
            }
        }
        self.consumed = Some(frame.at_ms);
        self.placed_ms = Some(t_ms);
        let lookup: BTreeMap<_, _> = self.live.iter().map(|line| (&line.key, line)).collect();
        for (((slot, status), binding), channel) in values
            .iter_mut()
            .zip(&mut statuses)
            .zip(&self.bindings)
            .zip(&session.view().channels)
        {
            let Some(binding) = binding else {
                *status = ReadingStatus::Absent;
                continue;
            };
            let Some(line) = lookup.get(&binding.key) else {
                *status = ReadingStatus::Absent;
                continue;
            };
            let group = &frame.groups[line.group];
            *status = ReadingStatus::Ambiguous;
            if group.adapter != binding.adapter
                || !group.mapped
                || session.device_id(&binding.key.device) != Some(&channel.device)
                || Metric::from_channel(channel) != Some(binding.key.metric)
            {
                continue;
            }
            *status = line.observation.status;
            *slot = line.observation.value;
        }
        let previous = self.power.unwrap_or(session.view().run.power);
        session.record_observation(
            Sample { t_ms, values },
            &statuses,
            (previous != frame.power).then_some(frame.power),
        )?;
        self.power = Some(frame.power);
        Ok(true)
    }
}

impl ViewState {
    pub fn monitor_requested(&self) -> bool {
        self.running()
            && (self.page == Page::Charts
                || self
                    .report()
                    .is_some_and(|r| r.run.state == RunState::Running))
    }

    /// Канал надзора предоставляет владелец исполнителей. Окно не выдаёт разрешения.
    pub fn connect_supervisor(&mut self, signals: Signals) {
        if let Some(session) = &mut self.live
            && session.view().run.mode == RunMode::Stress
        {
            session.attach_supervisor(signals.clone());
            if self.charts.bindings.is_empty() {
                self.charts
                    .bindings
                    .resize_with(session.view().channels.len(), || None);
                self.charts.settle_ms = 900;
            }
            self.charts.profile = false;
            self.charts.live_mode = false;
            self.charts.index = 0;
            self.page_number = 0;
        }
        self.charts.signals = Some(signals);
    }

    pub(super) fn chart_open(&mut self) {
        if self.live.is_none() && self.opened.is_none() {
            self.live = Some(Session::start(
                Uuid::new_v4(),
                self.now,
                CollectionMode::Selected,
            ));
        }
        self.charts.live_mode =
            self.running() && self.report().is_some_and(|r| r.run.mode == RunMode::None);
        self.charts.profile = false;
        self.charts.index = 0;
        self.go(Page::Charts);
    }

    pub(super) fn chart_update(&mut self, frame: ChartFrame, complete_gpu_list: bool) {
        if self.monitor_requested()
            && self
                .report()
                .is_some_and(|r| r.report_id == frame.report_id)
        {
            self.charts
                .update(frame, self.live.as_ref().unwrap(), complete_gpu_list);
            self.bind_repeat();
        }
    }

    pub(super) fn chart_action(
        &mut self,
        action: ChartAction,
        effects: &mut Vec<Effect>,
    ) -> Result<(), String> {
        use ChartAction::*;
        if !matches!(action, Confirm(_) | Review(_) | PreviousCondition(_)) {
            self.charts.review = None;
            self.charts.refusal = None;
        }
        let editable = self.running() && self.report().unwrap().run.mode == RunMode::None;
        match action {
            Select(token) if self.charts.live_mode => {
                if let Some(i) = token
                    .checked_sub(self.charts.action_base)
                    .filter(|i| *i < self.charts.live.len())
                {
                    self.charts.index = i;
                }
            }
            Select(i) if self.report().is_some_and(|r| i < r.channels.len()) => {
                self.charts.index = i
            }
            Toggle(token) if editable => {
                let Some(i) = token.checked_sub(self.charts.action_base) else {
                    return Ok(());
                };
                let Some(line) = self.charts.live.get(i) else {
                    return Ok(());
                };
                if !self.charts.available(line) {
                    return Ok(());
                }
                let enabled = self.charts.selected().contains(&i);
                let key = line.key.clone();
                self.charts.preferred.retain(|p| p != &key);
                if enabled {
                    self.charts.unselected.insert(key);
                } else {
                    self.charts.unselected.remove(&key);
                    self.charts.preferred.insert(0, key);
                    self.charts.preferred.truncate(MAX_CHANNELS);
                }
            }
            Record if editable && self.charts.live_mode => {
                self.recording_start()?;
                self.checkpoint(CheckpointTrigger::PhaseChanged, effects);
            }
            ShowLive if self.running() => {
                self.charts.live_mode = true;
                self.charts.profile = false;
                self.charts.index = 0;
                self.page_number = 0;
            }
            ShowGraph if self.report().is_some_and(|r| !r.channels.is_empty()) => {
                self.charts.live_mode = false;
                self.charts.profile = false;
                self.charts.index = 0;
                self.page_number = 0;
            }
            Target(token) if self.running() && self.charts.profile => {
                let Some(index) = token.checked_sub(self.charts.action_base) else {
                    return Ok(());
                };
                let targets = self
                    .charts
                    .draft
                    .targets(self.charts.frame.as_ref(), self.live.as_ref().unwrap());
                if let Some(item) = targets.into_iter().nth(index) {
                    self.charts.draft.edited = true;
                    self.charts.draft.toggle(item);
                }
            }
            Duration(phase, up) if self.running() && self.charts.profile => {
                if let Some(next) = self.charts.draft.adjusted(phase, up) {
                    self.charts.draft.edited = true;
                    self.charts.draft.durations = next;
                }
            }
            Review(base) if self.running() && self.charts.profile => {
                if let Err(reason) = self.review_load(base) {
                    self.refuse_load(reason);
                }
            }
            PreviousCondition(token) if self.running() && self.charts.profile => {
                if let Some(review) = self.charts.review.as_mut()
                    && review.token == token
                    && !review.pending()
                    && let Some(view) = &mut review.conditions
                    && view.previous()
                {
                    review.token = Uuid::new_v4();
                }
            }
            Confirm(token) if self.running() && self.charts.profile => {
                match self.confirm_load(token) {
                    Ok(Some(plan)) => effects.push(Effect::CheckLoad(Box::new(plan))),
                    Ok(None) => (),
                    Err(reason) => self.refuse_load(reason),
                }
            }
            Profile if self.running() => {
                self.charts.profile = !self.charts.profile;
                self.page_number = 0;
            }
            _ => (),
        }
        Ok(())
    }

    fn recording_start(&mut self) -> Result<(), String> {
        let live = self.live.as_mut().unwrap();
        let now = live.elapsed_ms();
        let frame = self
            .charts
            .frame
            .as_ref()
            .filter(|f| f.at_ms <= now && now - f.at_ms < 1900)
            .ok_or("Дождитесь следующего измерения.")?;
        let selected = self.charts.selected();
        if selected.is_empty() {
            return Err("Выберите хотя бы один доступный канал.".into());
        }
        let mut channels = vec![];
        let mut bindings = vec![];
        for i in selected {
            let item = &self.charts.live[i];
            let g = &frame.groups[item.group];
            let id = match live.device_id(&item.key.device).cloned() {
                Some(id) => id,
                None => live
                    .register_instance(g.device.clone())
                    .map_err(|e| e.to_string())?,
            };
            let channel = item.key.metric.channel(&id);
            if !live.view().devices.iter().any(|d| {
                d.id == id
                    && d.present == Some(true)
                    && report::fields::channel_metric(&channel, &d.kind).is_some()
            }) {
                return Err(
                    "Не удалось подтвердить связь датчика с устройством. Обновите список.".into(),
                );
            }
            channels.push(channel);
            bindings.push(Some(Binding {
                key: item.key.clone(),
                adapter: g.adapter,
            }));
        }
        live.apply(Event::RunStarted {
            profile: None,
            power: frame.power,
            channels,
        })
        .map_err(|e| e.to_string())?;
        // При синхронном опросе результат известен на самой границе.
        // Для независимого таймера учитываем задержку поставщика и окна.
        self.charts.settle_ms = if frame.at_ms == now { 0 } else { 900 };
        self.charts.bindings = bindings;
        self.charts
            .record_pending(live, now)
            .map_err(|e| e.to_string())?;
        self.charts.index = 0;
        self.charts.live_mode = false;
        self.page_number = 0;
        Ok(())
    }

    pub(super) fn sync_guard(&mut self) -> Result<(), String> {
        let Some(signals) = self.charts.signals.as_ref() else {
            return Ok(());
        };
        let outcome = signals.outcome();
        let Some(live) = self.live.as_mut() else {
            return Ok(());
        };
        if live.view().run.state != RunState::Running {
            return Ok(());
        }
        let at_ms = outcome.map_or_else(|| live.elapsed_ms(), |o| o.at_ms);
        if let Some(delta) = at_ms.checked_sub(live.elapsed_ms()).filter(|n| *n > 0) {
            self.now = live.timestamp();
            self.now.monotonic_ms = self.now.monotonic_ms.saturating_add(delta);
            self.now.utc = self
                .now
                .utc
                .checked_add_signed(chrono::TimeDelta::milliseconds(
                    delta.min(i64::MAX as u64) as i64
                ))
                .unwrap_or(self.now.utc);
            live.apply(Event::Tick(self.now))
                .map_err(|e| e.to_string())?;
        }
        live.sync_supervised().map_err(|e| e.to_string())
    }

    pub(super) fn chart_tick(&mut self, effects: &mut Vec<Effect>) -> Result<(), String> {
        self.sync_guard()?;
        if self.charts.signals.is_some()
            && let Some(r) = self.report()
            && r.run.mode == RunMode::Stress
            && r.run.state == RunState::Running
            && self.charts.phases != r.run.phases.len()
        {
            self.charts.phases = r.run.phases.len();
            self.checkpoint(CheckpointTrigger::PhaseChanged, effects);
        }
        let Some(live) = self.live.as_mut() else {
            return Ok(());
        };
        let now = live.elapsed_ms();
        self.charts.expire(now);
        if self
            .charts
            .review
            .as_ref()
            .is_some_and(|review| review.overdue(now))
        {
            self.charts.review = None;
            self.charts.refusal = Some(crate::load::Refusal::Sensor);
        }
        if live.view().run.state != RunState::Running || self.charts.bindings.is_empty() {
            return Ok(());
        }
        let start = live.view().run.phases[0].start_ms;
        let t_ms = start + (now - start) / 1000 * 1000;
        if live.view().samples.last().is_some_and(|s| s.t_ms >= t_ms) {
            return Ok(());
        }
        if self
            .charts
            .record_pending(live, t_ms)
            .map_err(|e| e.to_string())?
        {
            self.checkpoint(CheckpointTrigger::Change, effects);
        }
        Ok(())
    }
}
