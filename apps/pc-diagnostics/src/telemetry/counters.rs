//! Разбор экземпляров PDH. В рабочей копии остаются только локальный ID
//! и значение. Имена экземпляров и номера процессов не выходят в отчёт.
use super::{Metric, Observation, ReadingStatus};
use std::collections::{BTreeMap, BTreeSet};

type Key = (u64, u32);

fn hex(value: &str) -> Option<u64> {
    let s = value.strip_prefix("0x")?;
    if s.len() != 8 || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(s, 16).ok()
}

fn decimal(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn key(name: &str) -> Option<Key> {
    let (high, tail) = name.strip_prefix("luid_")?.split_once('_')?;
    let (low, physical) = tail.split_once("_phys_")?;
    Some((hex(high)? << 32 | hex(low)?, decimal(physical)?))
}

fn engine(name: &str) -> Option<(Key, u32, u32)> {
    let (pid, tail) = name.strip_prefix("pid_")?.split_once('_')?;
    let (instance, tail) = tail.split_once("_eng_")?;
    let (index, kind) = tail.split_once("_engtype_")?;
    if kind.is_empty()
        || !kind
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b' ' | b'-'))
    {
        return None;
    }
    Some((key(instance)?, decimal(index)?, decimal(pid)?))
}

#[derive(Default)]
struct Counters {
    processes: BTreeSet<(u32, u32)>,
    engines: BTreeMap<u32, f64>,
    memory: [Option<f64>; 2],
    invalid: bool,
}

#[derive(Default)]
pub struct GraphicsCounters(BTreeMap<Key, Counters>);

impl GraphicsCounters {
    pub fn engine(&mut self, instance: &str, percent: f64) -> bool {
        let Some((id, index, pid)) = engine(instance) else {
            return false;
        };
        let card = self.0.entry(id).or_default();
        if !(0.0..=100.0).contains(&percent) || !card.processes.insert((index, pid)) {
            card.invalid = true;
            return false;
        }
        let sum = card.engines.entry(index).or_default();
        *sum += percent;
        card.invalid |= *sum > 100.;
        true
    }

    pub fn memory(&mut self, instance: &str, shared: bool, bytes: f64) -> bool {
        let Some(id) = key(instance) else {
            return false;
        };
        let slot = &mut self.0.entry(id).or_default().memory[usize::from(shared)];
        if slot.is_some() || !bytes.is_finite() || bytes < 0. || bytes.fract() != 0. {
            *slot = Some(f64::NAN);
            return false;
        }
        *slot = Some(bytes);
        true
    }

    pub fn observations(&self, luid: u64, physical: u32) -> [Observation; 3] {
        let card = self.0.get(&(luid, physical));
        let read = |metric: Metric, number: Option<f64>| match number {
            Some(value) => metric.display(value),
            None => metric.unavailable(ReadingStatus::Unsupported),
        };
        let busy = card.and_then(|c| {
            if c.invalid {
                Some(f64::NAN)
            } else {
                c.engines.values().copied().reduce(f64::max)
            }
        });
        [
            read(Metric::GpuUsage, busy),
            read(Metric::GpuDedicatedUsed, card.and_then(|c| c.memory[0])),
            read(Metric::GpuSharedUsed, card.and_then(|c| c.memory[1])),
        ]
    }
}

/// Идентификатор движка является частью метрики. Нельзя использовать
/// память адаптера, соседний узел или усреднять частоту разных движков.
pub fn node_observations(node: u32, physical: u32, hz: u64, mv: u32) -> [Observation; 2] {
    let freq = Metric::GpuEngine0Frequency;
    let voltage = Metric::GpuEngine0Voltage;
    if node != 0 || physical != 0 {
        return [freq, voltage].map(|m| m.unavailable(ReadingStatus::Ambiguous));
    }
    [
        if hz == 0 || hz == u64::MAX {
            freq.unavailable(ReadingStatus::Absent)
        } else {
            freq.display(hz as f64 / 1e6)
        },
        if mv == 0 || mv == u32::MAX {
            voltage.unavailable(ReadingStatus::Absent)
        } else {
            voltage.display(f64::from(mv) / 1000.)
        },
    ]
}
