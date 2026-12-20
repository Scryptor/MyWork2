//! Ограничитель неудачных попыток входа (в памяти).
//!
//! Окно начинается с первой попытки по ключу и длится `window`; набрав `max_failures`
//! неудач внутри окна, ключ заблокирован до его конца. После окна ключ забывается.

use std::collections::HashMap;
use std::sync::Mutex;

use chrono::{DateTime, Duration, Utc};

/// Сколько записей можно накопить, прежде чем при добавлении удалять истёкшие.
const PRUNE_THRESHOLD: usize = 10_000;
const PRUNE_INTERVAL: Duration = Duration::minutes(1);

#[derive(Default)]
struct Entries {
    map: HashMap<String, Entry>,
    pruned_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    /// Время первой попытки окна.
    started: DateTime<Utc>,
    /// Неудачи и ещё не завершённые попытки.
    taken: u32,
    /// Попытки, которые нельзя сбросить даже при успешном входе с того же логина.
    active: u32,
}

pub(crate) struct LoginLimiter {
    max_failures: u32,
    window: Duration,
    // Замок не держится через `.await`.
    entries: Mutex<Entries>,
}

/// Место в ограничителе занято с допуска. Обрыв до проверки возвращает его,
/// после начала проверки сохраняет попытку, даже если ответ уже некому отправить.
pub(crate) struct Admission<'a> {
    limiter: &'a LoginLimiter,
    key: &'a str,
    window_start: DateTime<Utc>,
    outcome: Outcome,
}

enum Outcome {
    Ignore,
    Count,
    Reset,
}

impl Admission<'_> {
    pub(crate) fn started(&mut self) {
        self.outcome = Outcome::Count;
    }

    pub(crate) fn forgive(&mut self) {
        self.outcome = Outcome::Ignore;
    }

    pub(crate) fn reset(&mut self) {
        self.outcome = Outcome::Reset;
    }
}

impl Drop for Admission<'_> {
    fn drop(&mut self) {
        let mut entries = self.limiter.lock();
        let Some(entry) = entries
            .map
            .get_mut(self.key)
            .filter(|e| e.started == self.window_start)
        else {
            return;
        };
        entry.active -= 1;
        match self.outcome {
            Outcome::Ignore => entry.taken -= 1,
            Outcome::Count => {}
            Outcome::Reset => entry.taken = entry.active,
        }
        if entry.taken == 0 {
            entries.map.remove(self.key);
        }
    }
}

impl LoginLimiter {
    pub(crate) fn new(max_failures: u32, window: Duration) -> Self {
        LoginLimiter {
            max_failures,
            window,
            entries: Mutex::default(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Entries> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Допускает попытку и сразу её засчитывает (под замком, поэтому параллельные запросы
    /// не обходят предел). `Err(секунды)` — ключ заблокирован ещё столько (с округлением
    /// вверх, не меньше 1); такая попытка не засчитывается.
    pub(crate) fn begin<'a>(
        &'a self,
        key: &'a str,
        now: DateTime<Utc>,
    ) -> Result<Admission<'a>, u64> {
        let mut entries = self.lock();
        // Срок конкретного ключа проверяется ниже независимо от уборки всей таблицы.
        if entries.map.len() > PRUNE_THRESHOLD
            && entries
                .pruned_at
                .is_none_or(|last| (now - last).abs() >= PRUNE_INTERVAL)
            && !entries.map.contains_key(key)
        {
            entries.map.retain(|_, e| now < e.started + self.window);
            entries.pruned_at = Some(now);
        }
        let fresh = Entry {
            started: now,
            taken: 0,
            active: 0,
        };
        let entry = entries.map.entry(key.to_owned()).or_insert(fresh);
        let end = entry.started + self.window;
        if now >= end {
            *entry = fresh;
        } else if entry.taken >= self.max_failures {
            let millis = (end - now).num_milliseconds().max(0) as u64;
            return Err(millis.div_ceil(1000).max(1));
        }
        entry.taken += 1;
        entry.active += 1;
        Ok(Admission {
            limiter: self,
            key,
            window_start: entry.started,
            outcome: Outcome::Ignore,
        })
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.lock().map.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone, Utc};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 11, 9, 0, 0).unwrap()
    }

    #[test]
    fn cancellation_gives_back_only_attempts_that_have_not_started() {
        let l = LoginLimiter::new(1, Duration::minutes(15));
        let waiting = l.begin("k", t0()).unwrap();
        assert_eq!(l.begin("k", t0()).err(), Some(900));
        drop(waiting);
        assert_eq!(l.len(), 0);
        let mut checking = l.begin("k", t0()).unwrap();
        checking.started();
        drop(checking);
        assert_eq!(l.begin("k", t0()).err(), Some(900));
    }

    #[test]
    fn cancellation_does_not_release_slots_in_a_new_window() {
        let l = LoginLimiter::new(1, Duration::minutes(15));
        let before = l.begin("k", t0()).unwrap();
        let now = t0() + Duration::minutes(15);
        let _after = l.begin("k", now).unwrap();
        drop(before);
        assert_eq!(l.begin("k", now).err(), Some(900));
    }

    impl LoginLimiter {
        fn fail(&self, key: &str, now: DateTime<Utc>) -> Result<(), u64> {
            self.begin(key, now)
                .map(|mut admission| admission.started())
        }
    }

    #[test]
    fn blocks_after_limit_until_window_ends() {
        let l = LoginLimiter::new(3, Duration::minutes(15));
        let t0 = t0();
        for _ in 0..3 {
            assert_eq!(l.fail("k", t0), Ok(()));
        }
        assert_eq!(l.fail("k", t0 + Duration::minutes(1)), Err(840));
        assert_eq!(l.fail("other", t0), Ok(()));
        assert_eq!(l.fail("k", t0 + Duration::minutes(15)), Ok(()));
    }

    #[test]
    fn reset_forgets_failures_but_keeps_other_active_attempts() {
        let l = LoginLimiter::new(3, Duration::minutes(15));
        l.fail("k", t0()).unwrap();
        let mut active = l.begin("k", t0()).unwrap();
        active.started();
        l.begin("k", t0()).unwrap().reset();
        assert_eq!(l.fail("k", t0()), Ok(()));
        assert_eq!(l.fail("k", t0()), Ok(()));
        assert_eq!(l.fail("k", t0()), Err(900));
        drop(active);
        assert_eq!(l.fail("k", t0()), Err(900));
    }

    #[test]
    fn forgive_makes_room_for_one_more_attempt() {
        let l = LoginLimiter::new(2, Duration::minutes(15));
        l.fail("k", t0()).unwrap();
        let mut second = l.begin("k", t0()).unwrap();
        second.started();
        assert_eq!(l.fail("k", t0()), Err(900));
        second.forgive();
        drop(second);
        assert_eq!(l.fail("k", t0()), Ok(()));
        assert_eq!(l.fail("k", t0()), Err(900));
    }

    #[test]
    fn expired_entries_are_pruned() {
        let l = LoginLimiter::new(1, Duration::minutes(1));
        for i in 0..10_001 {
            assert_eq!(l.fail(&format!("k{i}"), t0()), Ok(()));
        }
        assert_eq!(l.fail("fresh", t0() + Duration::minutes(2)), Ok(()));
        assert_eq!(l.len(), 1);
    }

    #[test]
    fn pruning_runs_at_most_once_a_minute() {
        let l = LoginLimiter::new(1, Duration::minutes(15));
        // Эта запись истечёт через секунду после первого обхода.
        l.fail("old", t0() - Duration::seconds(899)).unwrap();
        for i in 0..10_000 {
            l.fail(&format!("k{i}"), t0()).unwrap();
        }
        l.fail("first", t0()).unwrap();
        for i in 0..1000 {
            l.fail(&format!("next{i}"), t0() + Duration::seconds(59))
                .unwrap();
        }
        assert_eq!(l.len(), 11_002, "повторный обход раньше срока");
        l.fail("second", t0() + Duration::minutes(1)).unwrap();
        assert_eq!(l.len(), 11_002, "просроченная запись осталась");
        l.fail("fresh", t0() + Duration::seconds(930)).unwrap();
        assert_eq!(l.len(), 1002);
    }

    #[test]
    fn remaining_time_rounds_up_and_is_at_least_one_second() {
        let l = LoginLimiter::new(1, Duration::seconds(10));
        assert_eq!(l.fail("k", t0()), Ok(()));
        assert_eq!(l.fail("k", t0() + Duration::milliseconds(9_500)), Err(1));
        assert_eq!(l.fail("k", t0() + Duration::milliseconds(500)), Err(10));
    }
}
