//! Поток связи с процессами не владеет часами защиты. Задержка запуска,
//! драйвера или завершения не продлевает выданное разрешение.
use super::*;
use crate::load::Lease;
use std::thread;
use std::time::{Duration, Instant};

pub(super) trait Fleet {
    fn poll(&mut self, now: u64, stats: &mut [WorkerStats]) -> Result<bool, LaunchError>;
    fn issue(&mut self, deadline: u64);
    fn cancel(&mut self);
    fn reap(&mut self, force: bool) -> bool;
}

impl LaunchError {
    fn reason(self) -> StopReason {
        match self {
            Self::Calculation => StopReason::CalculationError,
            Self::Device => StopReason::DeviceLost,
            Self::Memory => StopReason::Limit,
            Self::Power => StopReason::PowerChange,
            _ => StopReason::WorkerLost,
        }
    }
}

struct Controller<C> {
    signals: Signals,
    lease: Lease,
    shared: Progress,
    current: WorkerProgress,
    clock: C,
    load_at: u64,
    cool_at: u64,
    last_grant: u64,
}

impl<C: Fn() -> u64> Controller<C> {
    fn run(&mut self, mut fleet: impl Fleet) {
        let expired = loop {
            let now = (self.clock)();
            if self.lease.revoked() {
                break false;
            }
            if self.expired(now) {
                break true;
            }
            if now >= self.cool_at {
                break false;
            }
            match self.step(&mut fleet, now) {
                Ok(()) => (),
                Err(LaunchError::Revoked) if self.expired((self.clock)()) => break true,
                Err(why) => {
                    self.fail(why);
                    break false;
                }
            }
            self.shared.publish(&self.current);
            thread::sleep(Duration::from_millis(5));
        };
        fleet.cancel();
        self.current.phase = WorkerPhase::Stopping;
        self.shared.publish(&self.current);
        let since = Instant::now();
        if expired {
            // Отмену уже передали. Не заменяем причину истечения допуска
            // выходом исполнителя, обнаруженным раньше следующего такта защиты.
            while !self.lease.revoked()
                && self.signals.confirmed_ms() < self.last_grant
                && since.elapsed() < Duration::from_millis(80)
            {
                thread::sleep(Duration::from_millis(2));
            }
            if !self.lease.revoked() {
                self.fail(LaunchError::Worker);
            }
        }
        self.last_poll(&mut fleet);
        let mut forced = false;
        while !fleet.reap(forced) {
            if !forced && since.elapsed() >= Duration::from_millis(150) {
                // Проверили обычное завершение прежде, чем закрыть Job.
                // Даже немедленная реакция на принудительную остановку
                // уже не подтверждает штатный результат всей группы.
                forced = true;
                continue;
            }
            if since.elapsed() >= Duration::from_secs(1)
                && self.current.phase != WorkerPhase::Unconfirmed
            {
                self.fail(LaunchError::Worker);
                self.current.phase = WorkerPhase::Unconfirmed;
                self.shared.publish(&self.current);
            }
            thread::sleep(Duration::from_millis(10));
        }
        self.last_poll(&mut fleet);
        if forced
            || self.signals.outcome().is_none_or(|o| o.reason.is_none())
                && self
                    .current
                    .stats
                    .iter()
                    .any(|s| s.started_ms.is_none() || s.verified == 0)
        {
            self.fail(LaunchError::Worker);
        }
    }

    fn last_poll(&mut self, fleet: &mut impl Fleet) {
        let previous = self
            .current
            .stats
            .iter()
            .map(|s| s.error)
            .collect::<Vec<_>>();
        let result = fleet.poll((self.clock)(), &mut self.current.stats);
        for (stat, first) in self.current.stats.iter_mut().zip(previous) {
            stat.error = first
                .filter(|e| *e != LaunchError::Revoked)
                .or(stat.error.filter(|e| *e != LaunchError::Revoked));
        }
        let error = result
            .err()
            .filter(|e| *e != LaunchError::Revoked)
            .or_else(|| self.current.stats.iter().find_map(|s| s.error));
        if let Some(error) = error {
            self.fail(error);
        }
    }

    fn fail(&mut self, error: LaunchError) {
        self.current.error.get_or_insert(error);
        self.signals.stop(error.reason());
    }

    fn expired(&self, now: u64) -> bool {
        self.last_grant != 0 && self.last_grant < self.cool_at && now >= self.last_grant
    }

    fn step(&mut self, fleet: &mut impl Fleet, now: u64) -> Result<(), LaunchError> {
        let ready = fleet.poll(now, &mut self.current.stats);
        let now = (self.clock)();
        if self.expired(now) {
            return Err(LaunchError::Revoked);
        }
        if !ready? {
            if self.last_grant > 0 || now >= self.load_at.saturating_add(5_000) {
                return Err(LaunchError::Worker);
            }
            return Ok(());
        }
        if self.last_grant == 0 {
            self.current.phase = WorkerPhase::Ready;
        }
        let expires = self.lease.expires_ms();
        if now >= self.load_at
            && now < expires
            && expires != self.last_grant
            && !self.lease.revoked()
        {
            fleet.issue(expires);
            self.current.phase = WorkerPhase::Running;
            self.last_grant = expires;
        }
        Ok(())
    }
}

impl Workers {
    pub(super) fn launch_with<A, F: Fleet, C: Fn() -> u64 + Clone + Send + Sync + 'static>(
        run: ApprovedRun<A>,
        clock: C,
        make: impl FnOnce() -> Result<F, LaunchError> + Send + 'static,
    ) -> Result<Self, LaunchError> {
        let profile = run.profile();
        let load_at = run.approved_ms() + u64::from(profile.idle_s) * 1000;
        let cool_at = load_at + u64::from(profile.load_s) * 1000;
        let current = WorkerProgress {
            phase: WorkerPhase::Preparing,
            error: None,
            stats: profile
                .requested
                .iter()
                .map(|&work| WorkerStats {
                    work,
                    started_ms: None,
                    threads: 0,
                    allocated: 0,
                    tested: 0,
                    verified: 0,
                    error: None,
                })
                .collect(),
        };
        let progress = Progress(Arc::new(Mutex::new(current.clone())));
        let supervisor =
            Supervisor::start_inner(&run, clock.clone(), true).map_err(|_| LaunchError::Worker)?;
        if let Some(controls) = run.controls {
            let signals = supervisor.signals();
            let lease = supervisor.lease();
            thread::Builder::new()
                .name("pc-control".into())
                .spawn(move || {
                    while !lease.revoked() {
                        match controls.recv_timeout(Duration::from_millis(100)) {
                            Ok(sample) => {
                                signals.send(crate::load::GuardEvent::Measurement(sample))
                            }
                            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                                signals.send(crate::load::GuardEvent::CollectorLost);
                                break;
                            }
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => (),
                        }
                    }
                })
                .map_err(|_| LaunchError::Worker)?;
        }
        let mut owner = Controller {
            signals: supervisor.signals(),
            lease: supervisor.lease(),
            clock,
            current,
            shared: progress.clone(),
            load_at,
            cool_at,
            last_grant: 0,
        };
        thread::Builder::new()
            .name("pc-workers".into())
            .spawn(move || {
                if !owner.lease.revoked() {
                    match make() {
                        Ok(fleet) => owner.run(fleet),
                        Err(error) => owner.fail(error),
                    }
                }
                owner.current.phase = WorkerPhase::Stopped;
                owner.shared.publish(&owner.current);
                owner.signals.settled();
            })
            .map_err(|_| LaunchError::Worker)?;
        Ok(Self {
            supervisor,
            progress,
        })
    }
}
