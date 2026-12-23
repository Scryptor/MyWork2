use super::*;
use crate::{
    load::{ApprovedRun, select_channels},
    report::{MAX_EVENTS, MAX_SAMPLE_ROWS, MAX_WINDOW_MS},
    telemetry::{ReadingStatus, valid_reading},
};

fn event(at_ms: u64, kind: &str) -> ReportEvent {
    ReportEvent {
        at_ms,
        kind: kind.into(),
        target: None,
        code: None,
        cause: None,
        value: None,
    }
}

impl Session {
    pub(crate) fn attach_supervisor(&mut self, signals: crate::load::Signals) {
        self.supervisor = Some(signals);
    }

    fn profile_end(&self) -> Option<u64> {
        let run = &self.report.run;
        let p = run.profile.as_ref()?;
        let start = run
            .phases
            .iter()
            .find(|p| p.phase != PhaseKind::Observe)?
            .start_ms;
        let seconds = u64::from(p.idle_s) + u64::from(p.load_s) + u64::from(p.cooldown_s);
        Some(start.saturating_add(seconds * 1000))
    }

    /// Сетка начинается с наблюдения, а профиль может начаться между
    /// отсчётами. Не публикуем строку, которую пришлось бы потом отозвать.
    pub(crate) fn recording_through(&self) -> u64 {
        let mut through = self.elapsed_ms();
        if let Some(end) = self.profile_end() {
            through = through.min(end);
        }
        if let Some(signals) = &self.supervisor {
            through = through.min(signals.confirmed_ms());
        }
        through
    }

    /// Вызывается и до опроса устройств, и перед действиями окна.
    /// Номер редакции и причину остановки назначает один владелец осмотра.
    pub(crate) fn sync_supervised(&mut self) -> Result<(), SessionError> {
        let Some(signals) = &self.supervisor else {
            return Ok(());
        };
        let progress = signals.worker_progress();
        if self.report.run.state != RunState::Running {
            if let Some(progress) = progress {
                self.sync_workers(
                    progress,
                    self.report.run.stopped_at_ms.unwrap_or(self.elapsed_ms()),
                    true,
                )?;
            }
            return Ok(());
        }
        let now = self.elapsed_ms();
        let outcome = signals.outcome().filter(|o| o.at_ms <= now);
        let through = outcome.map_or_else(|| self.recording_through(), |o| o.at_ms);
        self.sync_profile_clock(through)?;
        if let Some(progress) = progress {
            self.sync_workers(progress, through, outcome.is_some())?;
        }
        if let Some(outcome) = outcome {
            if let Some(reason) = outcome.reason {
                return self.protect_at(through, reason);
            }
            if self
                .report
                .run
                .profile
                .as_ref()
                .is_none_or(|p| p.started.is_empty())
            {
                return self.protect_at(through, StopReason::WorkerLost);
            }
            return self.finish_run_at(through);
        }
        // Если окно первым перешло границу записи, ограничиваем даже
        // промежуточный снимок. Исход определит поток надзора.
        if self.profile_end().is_some_and(|end| now > end)
            && self.report.run.phases.last().unwrap().end_ms != Some(through)
        {
            self.change().run.phases.last_mut().unwrap().end_ms = Some(through);
        }
        Ok(())
    }

    /// На каждого исполнителя нужна своя строка, а на остановку — место
    /// для запроса, причины срабатывания защиты и подтверждения завершения.
    pub(crate) fn fits_profile(&self, workers: usize) -> bool {
        self.report.checks.len().saturating_add(workers) <= MAX_CHECKS
            && self.report.events.len() <= MAX_EVENTS - 3
    }

    /// При переходе от наблюдения меняется профиль, но не ряд и не его
    /// начало. Проверяем актуальность разрешения до изменения отчёта.
    pub fn begin_profile<A>(
        &mut self,
        run: &ApprovedRun<A>,
        overview: &[Channel],
    ) -> Result<(), SessionError> {
        let at = self.elapsed_ms();
        let p = run.profile();
        if self.report.state != State::Running
            || run.approved_ms() != at
            || p.targets
                .iter()
                .chain(run.required().iter().map(|c| &c.device))
                .any(|id| {
                    !self.report.devices.iter().any(|d| {
                        d.id == *id && d.present == Some(true) && d.origin == Origin::Detected
                    })
                })
        {
            return Err(SessionError::InvalidRun);
        }
        if !self.fits_profile(p.requested.len()) {
            return Err(SessionError::Limit);
        }
        if self.report.run.mode == RunMode::None {
            let mut available = run.required().to_vec();
            available.extend(
                overview
                    .iter()
                    .filter(|c| !run.required().contains(c))
                    .cloned(),
            );
            let channels = select_channels(&available, run.required(), &[])
                .map_err(|_| SessionError::InvalidRun)?
                .channels;
            self.apply(Event::RunStarted {
                profile: Some(p.clone()),
                power: run.power(),
                channels,
            })?;
            self.record_phase();
            return Ok(());
        }
        let duration = (u64::from(p.idle_s) + u64::from(p.load_s) + u64::from(p.cooldown_s)) * 1000;
        if self.report.run.mode != RunMode::Monitor
            || self.report.run.state != RunState::Running
            || run
                .required()
                .iter()
                .any(|c| !self.report.channels.contains(c))
            || at - self.report.run.phases[0].start_ms > MAX_WINDOW_MS - duration
        {
            return Err(SessionError::InvalidTransition);
        }
        let current = &mut self.change().run;
        current.mode = RunMode::Stress;
        current.power = run.power();
        current.profile = Some(p.clone());
        current.phases[0].end_ms = Some(at);
        current.phases.push(Phase {
            phase: if p.idle_s > 0 {
                PhaseKind::Idle
            } else {
                PhaseKind::Load
            },
            start_ms: at,
            end_ms: None,
        });
        self.record_phase();
        Ok(())
    }

    fn record_phase(&mut self) {
        if self.report.events.len() >= MAX_EVENTS - 3 {
            return;
        }
        let current = self.report.run.phases.last().unwrap();
        let mut detail = event(current.start_ms, "phase_change");
        detail.value = Some(Scalar::Text(
            match current.phase {
                PhaseKind::Observe => "observe",
                PhaseKind::Idle => "idle",
                PhaseKind::Load => "load",
                PhaseKind::Cooldown => "cooldown",
            }
            .into(),
        ));
        self.change().events.push(detail);
    }

    /// Проставляем границы разрешённого профиля по монотонным часам.
    /// При опоздании окна ограничиваем время моментом отзыва разрешения.
    pub fn sync_profile_clock(&mut self, through: u64) -> Result<(), SessionError> {
        let run = &self.report.run;
        if through > self.elapsed_ms() || run.state != RunState::Running {
            return Err(SessionError::InvalidTransition);
        }
        let p = run.profile.as_ref().ok_or(SessionError::InvalidRun)?;
        let first = run
            .phases
            .iter()
            .find(|p| p.phase != PhaseKind::Observe)
            .ok_or(SessionError::InvalidRun)?;
        let load = first.start_ms.saturating_add(u64::from(p.idle_s) * 1000);
        let cooldown = load.saturating_add(u64::from(p.load_s) * 1000);
        let cooling = p.cooldown_s > 0;
        if through >= load
            && run
                .phases
                .last()
                .is_some_and(|p| p.phase == PhaseKind::Idle)
        {
            self.profile_phase(PhaseKind::Load, load)?;
        }
        if cooling
            && through >= cooldown
            && self
                .report
                .run
                .phases
                .last()
                .is_some_and(|p| p.phase == PhaseKind::Load)
        {
            self.profile_phase(PhaseKind::Cooldown, cooldown)?;
        }
        Ok(())
    }

    pub fn profile_phase(&mut self, phase: PhaseKind, at_ms: u64) -> Result<(), SessionError> {
        let run = &self.report.run;
        let p = run.profile.as_ref().ok_or(SessionError::InvalidRun)?;
        let last = run.phases.last().ok_or(SessionError::InvalidRun)?;
        let valid = match (last.phase, phase) {
            (PhaseKind::Idle, PhaseKind::Load) => true,
            (PhaseKind::Load, PhaseKind::Cooldown) => p.cooldown_s > 0,
            _ => false,
        };
        if !valid
            || run.state != RunState::Running
            || !(last.start_ms..=self.elapsed_ms()).contains(&at_ms)
        {
            return Err(SessionError::InvalidTransition);
        }
        let phases = &mut self.change().run.phases;
        phases.last_mut().unwrap().end_ms = Some(at_ms);
        phases.push(Phase {
            phase,
            start_ms: at_ms,
            end_ms: None,
        });
        self.record_phase();
        Ok(())
    }

    pub fn worker_started(
        &mut self,
        work: Workload,
        threads: u32,
        bytes: u64,
    ) -> Result<(), SessionError> {
        let run = &self.report.run;
        let p = run.profile.as_ref().ok_or(SessionError::InvalidRun)?;
        if run.state != RunState::Running
            || !run
                .phases
                .last()
                .is_some_and(|p| p.phase == PhaseKind::Load)
            || !p.requested.contains(&work)
            || p.started.contains(&work)
            || work != Workload::Memory && bytes > 0
        {
            return Err(SessionError::InvalidTransition);
        }
        let threads = p.threads.checked_add(threads).ok_or(SessionError::Limit)?;
        let p = self.change().run.profile.as_mut().unwrap();
        p.started.push(work);
        p.threads = threads;
        p.memory_bytes += bytes;
        Ok(())
    }

    pub fn workers_stopped(&mut self, confirmed: bool) -> Result<(), SessionError> {
        if self.report.run.mode != RunMode::Stress
            || self.report.state != State::Running
            || self.report.events.len() >= MAX_EVENTS
        {
            return Err(SessionError::InvalidTransition);
        }
        let at = self.elapsed_ms();
        self.change().events.push(event(
            at,
            if confirmed {
                "workers_stopped"
            } else {
                "stop_unconfirmed"
            },
        ));
        Ok(())
    }

    /// Отметка отзыва поступает из потока надзора. Время подготовки снимка
    /// может быть позже, например, после возобновления работы окна.
    pub fn protect_at(&mut self, at_ms: u64, reason: StopReason) -> Result<(), SessionError> {
        if reason == StopReason::Crash
            || self.report.state != State::Running
            || self.report.run.state != RunState::Running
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
        let report = self.change();
        let run = &mut report.run;
        run.state = if reason == StopReason::Manual {
            RunState::Stopped
        } else {
            RunState::Protected
        };
        run.stop_reason = Some(reason);
        run.stopped_at_ms = Some(at_ms);
        run.phases.last_mut().unwrap().end_ms = Some(at_ms);
        if run.state == RunState::Protected && report.events.len() < MAX_EVENTS {
            let mut detail = event(at_ms, "protection");
            detail.cause = Some(
                match reason {
                    StopReason::Temperature => "temperature",
                    StopReason::DeviceLost => "device_lost",
                    StopReason::SensorLost => "sensor_lost",
                    StopReason::WorkerLost => "worker_lost",
                    StopReason::CalculationError => "calculation_error",
                    StopReason::WindowTimeout => "window_timeout",
                    StopReason::PowerChange => "power_change",
                    StopReason::Sleep => "sleep",
                    StopReason::Limit => "limit",
                    StopReason::Manual | StopReason::Crash => unreachable!(),
                }
                .into(),
            );
            report.events.push(detail);
        }
        self.emit(Milestone::RunEnded);
        Ok(())
    }

    pub fn record_sample(&mut self, row: Sample) -> Result<(), SessionError> {
        self.record_observation(row, &[], None)
    }

    pub(crate) fn record_observation(
        &mut self,
        mut row: Sample,
        statuses: &[ReadingStatus],
        power_change: Option<Power>,
    ) -> Result<(), SessionError> {
        let report = &*self.report;
        let start = report
            .run
            .phases
            .first()
            .ok_or(SessionError::InvalidRun)?
            .start_ms;
        if report.state != State::Running
            || report.run.state != RunState::Running
            || row.values.is_empty()
            || row.values.len() != report.channels.len()
            || row.t_ms < start
            || row.t_ms > self.recording_through()
            || !(row.t_ms - start).is_multiple_of(1000)
            || row.t_ms - start > MAX_WINDOW_MS
            || report.samples.len() >= MAX_SAMPLE_ROWS
            || report.samples.last().is_some_and(|s| s.t_ms >= row.t_ms)
        {
            return Err(SessionError::InvalidRun);
        }
        for (value, channel) in row.values.iter_mut().zip(&report.channels) {
            if value.is_some_and(|v| !valid_reading(channel.unit, v)) {
                *value = None;
            }
        }
        let report = self.change();
        if let Some(power) = power_change
            && report.events.len() < MAX_EVENTS - 3
        {
            let mut change = event(row.t_ms, "power_change");
            change.value = Some(Scalar::Text(
                match power {
                    Power::Ac => "ac",
                    Power::Battery => "battery",
                    Power::Unknown => "unknown",
                }
                .into(),
            ));
            report.events.push(change);
        }
        for (i, value) in row.values.iter().enumerate() {
            // Одно событие на начало/конец пропуска. Сам ряд однозначно
            // сохраняет все разрывы даже после заполнения квоты событий.
            if report.events.len() >= MAX_EVENTS - 3 {
                break;
            }
            let was_missing = report.samples.last().is_some_and(|s| s.values[i].is_none());
            if value.is_none() != was_missing {
                let mut gap = event(
                    row.t_ms,
                    if value.is_none() {
                        "sample_missing"
                    } else {
                        "sample_resumed"
                    },
                );
                gap.target = Some(report.channels[i].id.clone());
                if value.is_none()
                    && let Some(status) = statuses.get(i)
                {
                    use ReadingStatus::*;
                    gap.cause = Some(
                        match status {
                            Denied => "denied",
                            NoDriver | Unsupported => "unsupported",
                            Timeout => "timeout",
                            Absent => "absent",
                            Error => "error",
                            Cached | Unverified | Ambiguous => "sensor_lost",
                            _ => "unknown",
                        }
                        .into(),
                    );
                }
                report.events.push(gap);
            }
        }
        report.samples.push(row);
        Ok(())
    }

    pub(super) fn check_recording_window(&mut self, at: u64) {
        let run = &self.report.run;
        if run.state != RunState::Running {
            return;
        }
        let Some(end) = run.phases[0].start_ms.checked_add(MAX_WINDOW_MS) else {
            return;
        };
        if at <= end {
            return;
        }
        if run.mode == RunMode::Stress {
            let _ = self.protect_at(end, StopReason::Limit);
        } else {
            let r = self.change();
            r.run.state = RunState::Completed;
            r.run.phases[0].end_ms = Some(end);
            if r.events.len() < MAX_EVENTS {
                r.events.push(event(end, "recording_limit"));
            }
            self.emit(Milestone::RunEnded);
        }
    }
}

impl Session {
    fn sync_workers(
        &mut self,
        progress: crate::load::WorkerProgress,
        through: u64,
        terminal: bool,
    ) -> Result<(), SessionError> {
        use crate::load::{LaunchError, WorkerPhase};
        let stopped = progress.phase == WorkerPhase::Stopped;
        if (stopped || terminal || progress.phase == WorkerPhase::Unconfirmed)
            && !self.report.events.iter().any(|e| {
                e.kind
                    == if stopped {
                        "workers_stopped"
                    } else {
                        "stop_unconfirmed"
                    }
            })
            && (self.report.events.len() < MAX_EVENTS - 1
                || stopped
                    && self.report.run.state != RunState::Running
                    && self.report.events.len() < MAX_EVENTS)
        {
            self.workers_stopped(stopped)?;
        }
        let Some(phase) = self
            .report
            .run
            .phases
            .iter()
            .find(|p| p.phase == PhaseKind::Load)
        else {
            return Ok(());
        };
        let begin = phase.start_ms;
        let end = phase.end_ms.unwrap_or(through).min(through);
        for stat in progress.stats {
            let Some(start) = stat.started_ms.filter(|&t| t >= begin && t <= end) else {
                continue;
            };
            let (id, kind) = match stat.work {
                Workload::Cpu => (CheckId::CpuCompute, "cpu"),
                Workload::Gpu => (CheckId::GpuCompute, "gpu"),
                Workload::Memory => (CheckId::MemoryPattern, "memory"),
            };
            let profile = self.report.run.profile.as_ref().unwrap();
            let device = profile
                .targets
                .iter()
                .find(|id| {
                    self.report
                        .devices
                        .iter()
                        .any(|d| d.id == **id && d.kind == kind)
                })
                .cloned();
            if !profile.started.contains(&stat.work) {
                let profile = self.change().run.profile.as_mut().unwrap();
                profile.started.push(stat.work);
                profile.threads = profile.threads.saturating_add(stat.threads);
                if stat.work == Workload::Memory {
                    profile.memory_bytes = stat.allocated;
                }
            }
            let interrupted = self
                .supervisor
                .as_ref()
                .and_then(|s| s.outcome())
                .is_some_and(|o| o.reason.is_some());
            let status = if stat.error == Some(LaunchError::Calculation) {
                CheckStatus::Failed
            } else if stat.error.is_some() {
                CheckStatus::Error
            } else if interrupted || terminal && !stopped {
                CheckStatus::Interrupted
            } else if !stopped {
                CheckStatus::Running
            } else if stat.verified == 0 {
                CheckStatus::Unavailable
            } else {
                CheckStatus::Observed
            };
            let details = CheckDetails {
                verified_blocks: Some(stat.verified),
                errors: Some(u64::from(stat.error.is_some())),
                tested_bytes: (stat.work == Workload::Memory).then_some(stat.tested),
                duration_ms: Some(end - start),
                ..Default::default()
            };
            if let Some(i) = self
                .report
                .checks
                .iter()
                .rposition(|c| c.id == id && c.device == device)
            {
                let check = &self.report.checks[i];
                if check.status != status || check.details != details {
                    let check = &mut self.change().checks[i];
                    check.status = status;
                    check.details = details;
                }
            } else if self.report.checks.len() < MAX_CHECKS {
                self.record_check(
                    id,
                    device,
                    Method::Automatic,
                    Outcome {
                        status,
                        details,
                        note: String::new(),
                    },
                )?;
            }
        }
        Ok(())
    }
}
