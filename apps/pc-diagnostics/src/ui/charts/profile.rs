//! Выбор мастера живёт в текущем осмотре. Сам по себе он ничего
//! не запускает и не изменяет ранее записанные графики.
use super::*;
use crate::load::{BASE_PHASES, Refusal};

#[derive(Clone)]
pub(super) struct Target {
    key: DeviceKey,
    device: Option<DeviceId>,
    adapter: Option<Adapter>,
    work: Workload,
    pub name: String,
    pub reason: &'static str,
}

pub(super) struct Draft {
    pub durations: [u32; 3],
    selected: Vec<Target>,
    pub(super) repeating: Option<Arc<Report>>,
    pub(super) edited: bool,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            durations: BASE_PHASES,
            selected: vec![],
            repeating: None,
            edited: false,
        }
    }
}

impl Draft {
    /// Ручной выбор отменяет автоматическую привязку, но история остаётся
    /// для сверки условий перед повтором.
    pub fn binding(&self) -> Option<&Report> {
        self.repeating.as_deref().filter(|_| !self.edited)
    }

    pub fn count(&self) -> usize {
        self.selected.len()
    }
    pub fn selected(&self, item: &Target) -> bool {
        self.selected.iter().any(|t| t.key == item.key)
    }
    pub fn toggle(&mut self, item: Target) {
        if self.selected(&item) {
            self.selected.retain(|t| t.key != item.key);
        } else {
            if item.work == Workload::Gpu {
                self.selected.retain(|t| t.work != Workload::Gpu);
            }
            self.selected.push(item);
        }
    }

    pub fn adjusted(&self, phase: PhaseKind, up: bool) -> Option<[u32; 3]> {
        let i = match phase {
            PhaseKind::Idle => 0,
            PhaseKind::Load => 1,
            PhaseKind::Cooldown => 2,
            PhaseKind::Observe => return None,
        };
        let mut seconds = self.durations;
        seconds[i] = if up {
            seconds[i] + 60
        } else {
            seconds[i].checked_sub(60)?
        };
        (seconds[1] > 0 && total(seconds) <= report::MAX_WINDOW_MS).then_some(seconds)
    }

    pub fn needs_recording(&self, s: &Session) -> bool {
        let run = &s.view().run;
        run.mode == RunMode::Stress
            || run.mode == RunMode::Monitor
                && (run.state != RunState::Running
                    || s.elapsed_ms().saturating_sub(run.phases[0].start_ms)
                        > report::MAX_WINDOW_MS - total(self.durations))
    }

    pub fn targets(&self, frame: Option<&ChartFrame>, session: &Session) -> Vec<Target> {
        let mut targets = vec![];
        for g in frame.into_iter().flat_map(|f| &f.groups) {
            let d = &g.device.device;
            let work = match d.kind.as_str() {
                "cpu" => Workload::Cpu,
                "gpu" => Workload::Gpu,
                "memory" => Workload::Memory,
                _ => continue,
            };
            let key = g.device.key.clone();
            let device = session.device_id(&key).cloned();
            let reason = if self.selected.iter().any(|old| {
                old.key == key
                    && (old.adapter != g.adapter || old.device.is_some() && old.device != device)
            }) {
                "Привязка изменилась. Выберите устройство заново"
            } else if !g.mapped {
                "Источник не сопоставлен с устройством"
            } else if work == Workload::Memory {
                "Нужны контроль температуры CPU и свободная ОЗУ"
            } else if !g
                .observations
                .iter()
                .any(|o| o.metric.unit() == Unit::DegC && o.value.is_some())
            {
                "Нет температуры для контроля нагрузки"
            } else {
                "Не подтверждены давность показания и правило рабочего предела"
            };
            targets.push(Target {
                key,
                device,
                adapter: g.adapter,
                work,
                name: caption(g),
                reason,
            });
        }
        for missing in &self.selected {
            if !targets.iter().any(|t| t.key == missing.key) {
                targets.push(Target {
                    reason: "Устройство не подключено или не отвечает",
                    ..missing.clone()
                });
            }
        }
        targets
    }
}

fn total(seconds: [u32; 3]) -> u64 {
    seconds.into_iter().map(u64::from).sum::<u64>() * 1000
}

pub(super) fn caption(g: &SensorGroup) -> String {
    let d = &g.device.device;
    let location = d
        .location
        .as_deref()
        .and_then(|loc| loc.strip_prefix("pci:"));
    if let Some(address) = location
        && d.kind == "gpu"
    {
        format!("PCI {address} · {}", d.name)
    } else {
        d.name.clone()
    }
}

impl ViewState {
    /// Перед отдельным прогоном владелец сверяет и регистрирует
    /// только выбранные узлы. Сам просмотр не изменяет реестр осмотра.
    pub fn profile_devices(&self) -> Result<Vec<FoundDevice>, Refusal> {
        let session = self
            .session()
            .filter(|_| self.running())
            .ok_or(Refusal::Profile)?;
        let draft = &self.charts.draft;
        if draft.selected.is_empty() {
            return Err(Refusal::Profile);
        }
        if draft.needs_recording(session) || !session.fits_profile(draft.count()) {
            return Err(Refusal::NewRecording);
        }
        let frame = self
            .charts
            .frame
            .as_ref()
            .filter(|_| !self.charts.expired)
            .ok_or(Refusal::Device)?;
        draft
            .selected
            .iter()
            .map(|target| {
                let mut matching = frame.groups.iter().filter(|g| g.device.key == target.key);
                let group = matching.next().ok_or(Refusal::Device)?;
                if matching.next().is_some()
                    || !group.mapped
                    || group.adapter != target.adapter
                    || target
                        .device
                        .as_ref()
                        .is_some_and(|earlier| Some(earlier) != session.device_id(&target.key))
                {
                    return Err(Refusal::Mapping);
                }
                Ok(group.device.clone())
            })
            .collect()
    }

    /// Только пожелание для последующей независимой проверки admit.
    /// При потере цели или смене привязки не сокращаем состав.
    pub fn requested_profile(&self, algorithm: &str) -> Result<ProfileRequest, Refusal> {
        if !report::fields::local_id(algorithm) {
            return Err(Refusal::Profile);
        }
        let session = self.session().ok_or(Refusal::Profile)?;
        let draft = &self.charts.draft;
        let mut requested = vec![];
        let mut targets = vec![];
        for (target, device) in draft.selected.iter().zip(self.profile_devices()?) {
            targets.push(
                session
                    .device_id(&device.key)
                    .ok_or(Refusal::Device)?
                    .clone(),
            );
            if !requested.contains(&target.work) {
                requested.push(target.work);
            }
        }
        let [idle_s, load_s, cooldown_s] = draft.durations;
        let mut request = ProfileRequest {
            algorithm: algorithm.into(),
            targets,
            requested,
            idle_s,
            load_s,
            cooldown_s,
        };
        if let Some(source) = draft.binding() {
            let expected = report::compare::mapped_request(source, session.view())?;
            // Состав и цели в файле записаны независимо. Сохраняем
            // исходный порядок нагрузок после проверки полного набора.
            if expected.requested.len() == request.requested.len()
                && expected
                    .requested
                    .iter()
                    .all(|w| request.requested.contains(w))
            {
                request.requested.clone_from(&expected.requested);
            }
            if expected != request {
                return Err(Refusal::Mapping);
            }
        }
        Ok(request)
    }

    pub(in crate::ui) fn prepare_repeat(&mut self, source: Arc<Report>) {
        let request = report::repeat_profile(&source);
        self.chart_open();
        self.charts.profile = true;
        self.charts.draft = Draft {
            durations: [request.idle_s, request.load_s, request.cooldown_s],
            repeating: Some(source),
            edited: false,
            selected: vec![],
        };
        self.charts.refusal = None;
        self.bind_repeat();
    }

    pub(super) fn bind_repeat(&mut self) {
        let draft = &mut self.charts.draft;
        let (Some(source), Some(session), Some(frame)) =
            (draft.binding(), &self.live, &self.charts.frame)
        else {
            return;
        };
        if !draft.selected.is_empty() || !self.charts.profile || self.charts.expired {
            return;
        }
        let Ok(request) = report::compare::mapped_request(source, session.view()) else {
            return;
        };
        let items = draft.targets(Some(frame), session);
        let mut selected = vec![];
        for id in request.targets {
            let mut found = items.iter().filter(|t| t.device.as_ref() == Some(&id));
            let Some(item) = found.next() else {
                return;
            };
            if found.next().is_some() || !request.requested.contains(&item.work) {
                return;
            }
            selected.push(item.clone());
        }
        if request
            .requested
            .iter()
            .all(|w| selected.iter().any(|t| t.work == *w))
        {
            draft.selected = selected;
        }
    }
}

use crate::load::{
    ApprovedRun, Capabilities, ControlSample, Hardware, LimitEvidence, Recording, admit,
};

/// Запрос для повторного чтения. Не даёт права запускать процесс.
#[derive(Clone)]
pub struct LoadPlan {
    pub token: Uuid,
    pub request: ProfileRequest,
    pub power: Power,
    pub adapter: Option<Adapter>,
    pub gpu_key: Option<DeviceKey>,
    pub devices: Vec<Device>,
    pub checked_at: u64,
}

/// У измерений своё время источника. Время получения ответа окном применяется
/// только для проверки их давности, в том числе после задержки очереди.
pub struct CheckedLoad<A = Hardware> {
    pub generation: u64,
    pub power: Power,
    pub adapters: Vec<Adapter>,
    pub samples: Vec<ControlSample>,
    pub evidence: Vec<LimitEvidence<A>>,
    pub controls: Option<std::sync::mpsc::Receiver<ControlSample>>,
}

pub(in crate::ui) struct Review {
    pub token: Uuid,
    pub base: usize,
    pub power: Power,
    pending: Option<LoadPlan>,
    pub(super) conditions: Option<conditions::Comparison>,
}

impl Review {
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }
    pub fn overdue(&self, now: u64) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|p| now.saturating_sub(p.checked_at) > crate::load::MAX_AGE_MS)
    }
}

impl Draft {
    pub fn names(&self) -> String {
        self.selected
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>()
            .join("   ·   ")
    }
}

impl ViewState {
    pub(super) fn review_load(&mut self, base: usize) -> Result<(), Refusal> {
        if self.disk_busy() || self.stress_busy() {
            return Err(Refusal::Busy);
        }
        if self.charts.action_base != base || self.charts.review.is_some() {
            return Err(Refusal::Mapping);
        }
        if self.charts.draft.binding().is_some() {
            self.requested_profile(crate::load::ALGORITHM)?;
        } else {
            self.profile_devices()?;
        }
        let power = self.charts.frame.as_ref().ok_or(Refusal::Device)?.power;
        if power == Power::Unknown {
            return Err(Refusal::Power);
        }
        self.charts.refusal = None;
        self.charts.review = Some(Review {
            token: Uuid::new_v4(),
            base,
            power,
            pending: None,
            conditions: None,
        });
        Ok(())
    }

    pub(super) fn confirm_load(&mut self, token: Uuid) -> Result<Option<LoadPlan>, Refusal> {
        if self.disk_busy() || self.stress_busy() {
            return Err(Refusal::Busy);
        }
        let Some(review) = self
            .charts
            .review
            .as_mut()
            .filter(|r| r.token == token && !r.pending())
        else {
            return Ok(None);
        };
        if let Some(conditions) = &mut review.conditions
            && conditions.next()
        {
            review.token = Uuid::new_v4();
            return Ok(None);
        }
        let (base, power) = (review.base, review.power);
        let mut selected = self.profile_devices()?;
        let frame = self.charts.frame.as_ref().ok_or(Refusal::Device)?;
        if base != self.charts.action_base {
            return Err(Refusal::Mapping);
        }
        if frame.power != power {
            return Err(Refusal::Power);
        }
        let memory = self
            .charts
            .draft
            .selected
            .iter()
            .any(|t| t.work == Workload::Memory);
        // Для одной памяти также предъявляем все необходимые процессоры.
        if memory {
            for group in frame
                .groups
                .iter()
                .filter(|g| g.device.device.kind == "cpu")
            {
                if !group.mapped {
                    return Err(Refusal::Mapping);
                }
                if !selected.iter().any(|d| d.key == group.device.key) {
                    selected.push(group.device.clone());
                }
            }
        }
        let live = self.live.as_mut().ok_or(Refusal::Device)?;
        for found in selected {
            if live.device_id(&found.key).is_none() {
                live.register_instance(found).map_err(|_| Refusal::Device)?;
            }
        }
        for group in &mut self.charts.frame.as_mut().unwrap().groups {
            if let Some(id) = live.device_id(&group.device.key) {
                group.device.device.id = id.clone();
            }
        }
        let request = self.requested_profile(crate::load::ALGORITHM)?;
        let adapter = self
            .charts
            .draft
            .selected
            .iter()
            .find(|t| t.work == Workload::Gpu)
            .and_then(|t| t.adapter);
        if request.requested.contains(&Workload::Gpu) && adapter.is_none() {
            return Err(Refusal::Mapping);
        }
        let live = self.live.as_ref().unwrap();
        let devices = live
            .view()
            .devices
            .iter()
            .filter(|d| {
                request.targets.contains(&d.id)
                    || d.kind == "cpu" && (memory || request.requested.contains(&Workload::Cpu))
                    || d.kind == "gpu" && adapter.is_some()
            })
            .cloned()
            .collect();
        let gpu_key = self
            .charts
            .draft
            .selected
            .iter()
            .find(|t| t.work == Workload::Gpu)
            .map(|t| t.key.clone());
        let plan = LoadPlan {
            token,
            request,
            power,
            adapter,
            gpu_key,
            devices,
            checked_at: live.elapsed_ms(),
        };
        self.charts.review.as_mut().unwrap().pending = Some(plan.clone());
        Ok(Some(plan))
    }

    pub(crate) fn checked_load<A>(
        &mut self,
        token: Uuid,
        result: Result<CheckedLoad<A>, Refusal>,
    ) -> Result<Option<ApprovedRun<A>>, Refusal> {
        if !self
            .charts
            .review
            .as_ref()
            .is_some_and(|r| r.token == token && r.pending())
        {
            return Ok(None);
        }
        let mut review = self.charts.review.take().unwrap();
        let plan = review.pending.take().unwrap();
        if self.page != Page::Charts
            || self.panel.is_some()
            || !self.charts.profile
            || !self.running()
        {
            return Ok(None);
        }
        if self.disk_busy() || self.stress_busy() {
            return Err(Refusal::Busy);
        }
        let checked = result?;
        let request = self.requested_profile(crate::load::ALGORITHM)?;
        let live = self.live.as_mut().unwrap();
        if request != plan.request
            || review.base != self.charts.action_base
            || plan
                .devices
                .iter()
                .any(|old| !live.view().devices.contains(old))
            || live.elapsed_ms().saturating_sub(plan.checked_at) > crate::load::MAX_AGE_MS
        {
            return Err(Refusal::Device);
        }
        if plan.power != checked.power
            || self
                .charts
                .frame
                .as_ref()
                .is_none_or(|f| f.power != checked.power)
        {
            return Err(Refusal::Power);
        }
        let caps = Capabilities {
            now_ms: live.elapsed_ms(),
            generation: checked.generation,
            power: checked.power,
            devices: live.view().devices.clone(),
            adapters: checked.adapters,
            samples: checked.samples,
            evidence: checked.evidence,
            recording: Recording::from_report(live.view()),
        };
        let mut run = admit(&request, &caps)?;
        run.controls = checked.controls;
        if run.adapter() != plan.adapter {
            return Err(Refusal::Mapping);
        }
        // Допуск, показанный для сверки, не сохраняем. После команды
        // запуска заново получаем показания и проверяем именно их.
        if let Some(source) = self.charts.draft.repeating.as_deref()
            && let Some(diff) = conditions::Comparison::required(
                source,
                live.view(),
                &run,
                &plan,
                review.conditions.as_ref(),
            )
        {
            review.token = Uuid::new_v4();
            review.conditions = Some(diff);
            self.charts.review = Some(review);
            return Ok(None);
        }
        let mut overview = vec![];
        if caps.recording.is_none() {
            for i in self.charts.selected() {
                let item = &self.charts.live[i];
                let Some(id) = live.device_id(&item.key.device) else {
                    continue;
                };
                if !plan.devices.iter().any(|d| d.id == *id) {
                    continue;
                }
                let channel = item.key.metric.channel(id);
                if !overview.contains(&channel) {
                    overview.push(channel);
                }
            }
        }
        live.begin_profile(&run, &overview)
            .map_err(|_| Refusal::Profile)?;
        Ok(Some(run))
    }

    pub(in crate::ui) fn refuse_load(&mut self, reason: Refusal) {
        self.charts.review = None;
        self.charts.refusal = Some(reason);
        self.error = Some(reason.to_string());
    }
}

#[cfg(test)]
mod tests;
