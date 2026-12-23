//! Один набор разрешений покрывает всех исполнителей. Пустое разрешение
//! до старта отличается от отзыва. Истёкший срок нельзя продлить задним числом.
use super::LEASE_MS;
use thiserror::Error;

pub const ALGORITHM: &str = "blocks.1";

#[derive(Clone, Copy, Default)]
pub struct Permit {
    last: u64,
    deadline: u64,
    ended: bool,
}

impl Permit {
    pub fn accept(&mut self, now: u64, expires: u64) -> bool {
        if self.ended || now < self.last || self.deadline != 0 && now >= self.deadline {
            self.ended = true;
            return false;
        }
        self.last = now;
        if expires == 0 && self.deadline == 0 {
            return false;
        }
        if expires <= now || expires > now.saturating_add(LEASE_MS) {
            self.ended = true;
            return false;
        }
        self.deadline = expires;
        true
    }
    pub fn ended(&self) -> bool {
        self.ended
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Error)]
pub enum LaunchError {
    #[error("Не удалось выделить память с запасом для Windows")]
    Memory,
    #[error("Не удалось изолировать исполнителей")]
    Job,
    #[error("Устройство больше не соответствует выбору")]
    Device,
    #[error("Изменился источник питания")]
    Power,
    #[error("Не удалось подтвердить подлинность исполнителя")]
    Component,
    #[error("Остановка предыдущего прогона ещё не подтверждена")]
    Busy,
    #[error("Исполнитель не ответил или завершился с ошибкой")]
    Worker,
    #[error("Контрольный результат не совпал")]
    Calculation,
    #[error("Нет действующего разрешения на нагрузку")]
    Revoked,
}

#[cfg(test)]
mod tests;

use super::{ApprovedRun, Signals, Supervisor};
use crate::{StopReason, Workload};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerPhase {
    Preparing,
    Ready,
    Running,
    Stopping,
    Unconfirmed,
    Stopped,
}

#[derive(Clone, Debug)]
pub struct WorkerStats {
    pub work: Workload,
    pub started_ms: Option<u64>,
    pub threads: u32,
    pub allocated: u64,
    pub tested: u64,
    pub verified: u64,
    pub error: Option<LaunchError>,
}

#[derive(Clone, Debug)]
pub struct WorkerProgress {
    pub phase: WorkerPhase,
    pub stats: Vec<WorkerStats>,
    pub error: Option<LaunchError>,
}

impl WorkerProgress {
    /// Проверенный блок сохраняется в счётчике даже при сбое следующего.
    /// Для результата требуется также штатное завершение группы.
    pub fn check_status(&self, stat: &WorkerStats, interrupted: bool) -> crate::CheckStatus {
        use crate::CheckStatus;
        if stat.error == Some(LaunchError::Calculation) {
            CheckStatus::Failed
        } else if stat.error.is_some() {
            CheckStatus::Error
        } else if interrupted || self.error.is_some() || self.phase == WorkerPhase::Unconfirmed {
            CheckStatus::Interrupted
        } else if self.phase != WorkerPhase::Stopped {
            CheckStatus::Running
        } else if stat.verified == 0 {
            CheckStatus::Unavailable
        } else {
            CheckStatus::Observed
        }
    }
}

#[derive(Clone)]
pub(super) struct Progress(Arc<Mutex<WorkerProgress>>);
impl Progress {
    pub(super) fn get(&self) -> WorkerProgress {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    #[cfg(any(windows, test))]
    fn publish(&self, status: &WorkerProgress) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone_from(status);
    }
}

/// Исполнитель Windows не принимает допуск имитатора.
/// ```compile_fail
/// use pcd::load::{Workers,ApprovedRun};
/// fn forbidden(run: ApprovedRun<()>) { let _ = Workers::start(run); }
/// ```
pub struct Workers {
    supervisor: Supervisor,
    progress: Progress,
}

impl Workers {
    pub fn start(run: ApprovedRun) -> Result<Self, LaunchError> {
        #[cfg(windows)]
        return windows::start(run);
        #[cfg(not(windows))]
        {
            let _ = run;
            Err(LaunchError::Component)
        }
    }

    pub fn stop(&mut self, reason: StopReason) {
        self.supervisor.signals().stop(reason);
    }
    pub fn progress(&self) -> WorkerProgress {
        self.progress.get()
    }
    pub fn signals(&self) -> Signals {
        let mut signals = self.supervisor.signals();
        signals.workers = Some(self.progress.clone());
        signals
    }
}

#[cfg(windows)]
mod windows;

#[cfg(any(windows, test))]
mod controller;
#[cfg(any(windows, test))]
use controller::Fleet;

/// Прямой вызов, параметры командной строки и путь к отчёту не дают допуска.
pub fn worker_entry(
    mut arguments: impl Iterator<Item = std::ffi::OsString>,
) -> Result<(), LaunchError> {
    if arguments.next().is_some() {
        return Err(LaunchError::Revoked);
    }
    #[cfg(windows)]
    return windows::worker();
    #[cfg(not(windows))]
    Err(LaunchError::Revoked)
}
