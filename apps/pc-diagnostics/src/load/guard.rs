//! Поток надзора никогда не входит в окно, драйвер, очередь записи или IPC
//! процесса. Разрешение с коротким сроком читают отправители работы.
use super::{ApprovedRun, ControlSample, MAX_AGE_MS};
use crate::{
    DeviceId, PhaseKind, Power, StopReason, Unit,
    telemetry::{Adapter, Metric, valid_reading},
};
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
    mpsc::{self, RecvTimeoutError, SyncSender},
};
use std::time::Duration;

pub const LEASE_MS: u64 = 600;
pub const RENEW_MS: u64 = 200;
const POLL: Duration = Duration::from_millis(20);

#[derive(Clone, Debug)]
pub enum GuardEvent {
    Timer,
    Heartbeat(u64),
    Measurement(ControlSample),
    DeviceLost(DeviceId),
    BindingLost(DeviceId),
    Power(Power),
    Sleep,
    CalculationError,
    WorkerLost,
    CollectorLost,
    Manual,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Decision {
    Continue(PhaseKind),
    Stop(StopReason),
    Complete,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RunOutcome {
    pub at_ms: u64,
    pub reason: Option<StopReason>,
}

#[derive(Clone)]
struct Identity {
    targets: Vec<DeviceId>,
    adapter: Option<(DeviceId, Adapter)>,
    power: Power,
}

impl Identity {
    fn reason(&self, event: &GuardEvent) -> Option<StopReason> {
        Some(match event {
            GuardEvent::Manual => StopReason::Manual,
            GuardEvent::DeviceLost(id) | GuardEvent::BindingLost(id)
                if self.targets.contains(id) =>
            {
                StopReason::DeviceLost
            }
            GuardEvent::Sleep => StopReason::Sleep,
            GuardEvent::Power(power) if *power != self.power => StopReason::PowerChange,
            GuardEvent::WorkerLost => StopReason::WorkerLost,
            GuardEvent::CollectorLost => StopReason::SensorLost,
            GuardEvent::CalculationError => StopReason::CalculationError,
            _ => return None,
        })
    }
}

struct Watch {
    last: ControlSample,
    threshold: Option<f64>,
}

pub struct Guard {
    identity: Identity,
    controls: Vec<Watch>,
    load_at: u64,
    cooldown_at: u64,
    end_at: u64,
    now: u64,
    beat: u64,
    terminal: Option<Decision>,
}

impl Guard {
    pub fn new<A>(run: &ApprovedRun<A>) -> Self {
        let p = run.profile();
        let now = run.approved_ms();
        let load_at = now + u64::from(p.idle_s) * 1000;
        let cooldown_at = load_at + u64::from(p.load_s) * 1000;
        let mut targets = p.targets.clone();
        let controls = run
            .samples()
            .iter()
            .map(|s| {
                if !targets.contains(&s.channel.device) {
                    targets.push(s.channel.device.clone());
                }
                let threshold = p
                    .limits
                    .iter()
                    .find(|l| l.channel == s.channel.id)
                    .map(|l| l.max_degc);
                Watch {
                    last: s.clone(),
                    threshold,
                }
            })
            .collect();
        Self {
            identity: Identity {
                targets,
                adapter: run.adapter().and_then(|a| {
                    run.required()
                        .iter()
                        .find(|c| Metric::from_channel(c) == Some(Metric::GpuTemperature))
                        .map(|c| (c.device.clone(), a))
                }),
                power: run.power(),
            },
            controls,
            load_at,
            cooldown_at,
            end_at: cooldown_at + u64::from(p.cooldown_s) * 1000,
            now,
            beat: now,
            terminal: None,
        }
    }

    fn first_deadline(&self) -> (u64, StopReason) {
        let window = self.beat.saturating_add(LEASE_MS);
        let source = self
            .controls
            .iter()
            .map(|w| w.last.measured_ms.saturating_add(MAX_AGE_MS + 1))
            .min()
            .unwrap_or(0);
        if window <= source {
            (window, StopReason::WindowTimeout)
        } else {
            (source, StopReason::SensorLost)
        }
    }

    fn work_deadline(&self, renewed_until: u64) -> u64 {
        // Даже при задержке самого надзора копия разрешения в другом
        // процессе не должна пережить известный нам срок защиты.
        self.first_deadline()
            .0
            .min(self.cooldown_at)
            .min(renewed_until)
    }

    pub fn tick(&mut self, now_ms: u64, event: GuardEvent) -> Decision {
        if let Some(decision) = self.terminal {
            return decision;
        }
        let decision = self.step(now_ms, event);
        if !matches!(decision, Decision::Continue(_)) {
            self.terminal = Some(decision);
        }
        decision
    }

    fn step(&mut self, now: u64, event: GuardEvent) -> Decision {
        use Decision::*;
        if let Some(reason) = self.identity.reason(&event) {
            return Stop(reason);
        }
        if now < self.now {
            return Stop(StopReason::Limit);
        }
        self.now = now;
        // Поздний ответ или переход к остыванию не отменяет истечения
        // разрешения раньше плановой границы нагрузки.
        let (deadline, reason) = self.first_deadline();
        if now >= deadline && deadline < self.cooldown_at {
            return Stop(reason);
        }
        if now >= self.end_at {
            return Complete;
        }
        if now >= self.cooldown_at {
            return Continue(PhaseKind::Cooldown);
        }
        match event {
            GuardEvent::Heartbeat(at) if at <= now => self.beat = self.beat.max(at),
            GuardEvent::Measurement(s) => {
                if let Some(w) = self
                    .controls
                    .iter_mut()
                    .find(|w| w.last.channel == s.channel)
                    && s.generation == w.last.generation
                    && s.sequence > w.last.sequence
                    && s.measured_ms >= w.last.measured_ms
                    && s.measured_ms <= now
                    && valid_reading(s.channel.unit, s.value)
                {
                    if w.threshold.is_some_and(|max| s.value >= max) {
                        return Stop(StopReason::Temperature);
                    }
                    if s.channel.unit == Unit::Bytes && s.value < 2_147_483_648. {
                        return Stop(StopReason::Limit);
                    }
                    w.last = s;
                }
            }
            _ => (),
        }
        Continue(if now < self.load_at {
            PhaseKind::Idle
        } else {
            PhaseKind::Load
        })
    }
}

const END_REACHED: u8 = 1;
const WORKERS_SETTLED: u8 = 2;

#[derive(Default)]
struct State {
    completion: AtomicU8,
    revoked: AtomicBool,
    expires: AtomicU64,
    confirmed: AtomicU64,
    #[cfg(test)]
    confirmed_heartbeat: AtomicU64,
    outcome: OnceLock<RunOutcome>,
}

impl State {
    /// Штатный итог возможен после последней проверки исполнителей.
    /// Поток защиты не ждёт их. Ошибку публикуем сразу при обнаружении.
    fn finish(&self, end_at: u64, flag: u8) {
        let complete = self.completion.fetch_or(flag, Ordering::AcqRel) | flag;
        if complete == (END_REACHED | WORKERS_SETTLED) {
            self.stop(|| end_at, None);
        }
    }

    fn stop(&self, stamp: impl FnOnce() -> u64, reason: Option<StopReason>) {
        // Отзыв для всех целей предшествует публикации, даже при двух
        // одновременных причинах. Повторный запуск требует нового объекта.
        if !self.revoked.swap(true, Ordering::AcqRel) {
            let _ = self.outcome.set(RunOutcome {
                at_ms: stamp(),
                reason,
            });
        }
    }
}

#[derive(Clone)]
pub struct Lease(Arc<State>);

impl Lease {
    pub fn permits(&self, now_ms: u64) -> bool {
        now_ms < self.expires_ms() && !self.0.revoked.load(Ordering::Acquire)
    }

    pub fn expires_ms(&self) -> u64 {
        if self.0.revoked.load(Ordering::Acquire) {
            0
        } else {
            self.0.expires.load(Ordering::Acquire)
        }
    }

    pub fn revoked(&self) -> bool {
        self.0.revoked.load(Ordering::Acquire)
    }
}

#[derive(Clone)]
pub struct Signals {
    pub(super) workers: Option<super::workers::Progress>,
    state: Arc<State>,
    sender: SyncSender<GuardEvent>,
    identity: Arc<Identity>,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    end_at: u64,
}

impl Signals {
    pub fn worker_progress(&self) -> Option<super::WorkerProgress> {
        self.workers.as_ref().map(|p| p.get())
    }
    #[cfg(any(windows, test))]
    pub(super) fn settled(&self) {
        self.state.finish(self.end_at, WORKERS_SETTLED);
    }
    pub(super) fn stop(&self, reason: StopReason) {
        self.state
            .stop(|| (self.clock)().min(self.end_at), Some(reason));
    }

    pub(crate) fn adapter(&self) -> Option<&(DeviceId, Adapter)> {
        self.identity.adapter.as_ref()
    }

    pub fn send(&self, event: GuardEvent) {
        if self.state.revoked.load(Ordering::Acquire) {
            return;
        }
        if let Some(reason) = self.identity.reason(&event) {
            self.state
                .stop(|| (self.clock)().min(self.end_at), Some(reason));
        } else if self.state.completion.load(Ordering::Acquire) & END_REACHED == 0
            && matches!(event, GuardEvent::Heartbeat(_) | GuardEvent::Measurement(_))
            && self.sender.try_send(event).is_err()
        {
            self.state.stop(
                || (self.clock)().min(self.end_at),
                Some(StopReason::SensorLost),
            );
        }
    }

    /// Вызывать только в обработчике сообщения настоящего окна.
    pub fn heartbeat(&self) {
        self.send(GuardEvent::Heartbeat((self.clock)()));
    }

    pub fn outcome(&self) -> Option<RunOutcome> {
        self.state.outcome.get().copied()
    }

    /// До этого момента надзор уже проверил сроки защиты. Пока нет
    /// окончательного исхода, окно не может публиковать более поздние строки.
    pub fn confirmed_ms(&self) -> u64 {
        self.state.confirmed.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(super) fn confirmed_heartbeat_ms(&self) -> u64 {
        self.state.confirmed_heartbeat.load(Ordering::Acquire)
    }
}

pub struct Supervisor {
    signals: Signals,
}

impl Supervisor {
    /// Часы возвращают время от начала осмотра. Доступ к ним не должен
    /// блокироваться. У исполнителей своя проверка абсолютного срока.
    pub fn start<A>(
        run: &ApprovedRun<A>,
        clock: impl Fn() -> u64 + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        Self::start_inner(run, clock, false)
    }

    pub(super) fn start_inner<A>(
        run: &ApprovedRun<A>,
        clock: impl Fn() -> u64 + Send + Sync + 'static,
        workers: bool,
    ) -> std::io::Result<Self> {
        let mut guard = Guard::new(run);
        let state = Arc::new(State {
            completion: AtomicU8::new(if workers { 0 } else { WORKERS_SETTLED }),
            confirmed: AtomicU64::new(run.approved_ms()),
            ..State::default()
        });
        let (sender, receiver) = mpsc::sync_channel(256);
        let signals = Signals {
            workers: None,
            state: state.clone(),
            sender,
            identity: Arc::new(guard.identity.clone()),
            clock: Arc::new(clock),
            end_at: guard.end_at,
        };
        let clock = signals.clock.clone();
        std::thread::Builder::new()
            .name("pc-guard".into())
            .spawn(move || {
                let mut renew_at = 0;
                let mut renewed_until = 0;
                let mut event = GuardEvent::Timer;
                while !state.revoked.load(Ordering::Acquire) {
                    let now = clock();
                    match guard.tick(now, event) {
                        Decision::Stop(reason) => {
                            let at = match reason {
                                StopReason::WindowTimeout | StopReason::SensorLost => {
                                    guard.first_deadline().0
                                }
                                _ => now,
                            };
                            state.stop(|| at, Some(reason));
                            break;
                        }
                        Decision::Complete => {
                            state.expires.store(0, Ordering::Release);
                            state.confirmed.store(guard.end_at, Ordering::Release);
                            state.finish(guard.end_at, END_REACHED);
                            break;
                        }
                        Decision::Continue(PhaseKind::Load) => {
                            if now >= renew_at {
                                renewed_until = now.saturating_add(LEASE_MS);
                                renew_at = now.saturating_add(RENEW_MS);
                            }
                            state
                                .expires
                                .store(guard.work_deadline(renewed_until), Ordering::Release);
                        }
                        Decision::Continue(_) => (),
                    }
                    if state.revoked.load(Ordering::Acquire) {
                        break;
                    }
                    state.confirmed.store(now, Ordering::Release);
                    #[cfg(test)]
                    state
                        .confirmed_heartbeat
                        .store(guard.beat, Ordering::Release);
                    event = match receiver.recv_timeout(POLL) {
                        Ok(next) => next,
                        Err(RecvTimeoutError::Timeout) => GuardEvent::Timer,
                        Err(RecvTimeoutError::Disconnected) => {
                            state.stop(|| clock().min(guard.end_at), Some(StopReason::WorkerLost));
                            break;
                        }
                    };
                }
            })?;
        Ok(Self { signals })
    }
    pub fn signals(&self) -> Signals {
        self.signals.clone()
    }
    pub fn lease(&self) -> Lease {
        Lease(self.signals.state.clone())
    }
    pub fn outcome(&self) -> Option<RunOutcome> {
        self.signals.outcome()
    }
}

impl Drop for Supervisor {
    fn drop(&mut self) {
        self.signals.send(GuardEvent::Manual);
    }
}
