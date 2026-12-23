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
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            durations: BASE_PHASES,
            selected: vec![],
        }
    }
}

impl Draft {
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
        if draft.needs_recording(session) {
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
        Ok(ProfileRequest {
            algorithm: algorithm.into(),
            targets,
            requested,
            idle_s,
            load_s,
            cooldown_s,
        })
    }
}
