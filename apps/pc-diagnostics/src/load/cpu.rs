//! Контрольная сумма последовательных квадратов по модулю 2³².
//! Исполнитель считает поэлементно, проверка использует точную формулу.
pub enum Block<'a> {
    Cpu {
        start: u32,
        checksum: u32,
    },
    Gpu(&'a [u32]),
    Memory {
        offset: u64,
        pattern: u64,
        words: &'a [u64],
    },
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum BlockResult {
    Verified,
    Mismatch,
}

const CPU_LENGTH: u32 = 8192;
pub(super) const GPU_LANES: usize = 4096;

fn squares(start: u32, n: u32) -> u32 {
    let n = u64::from(n);
    let a = u64::from(start);
    let linear = n * (n - 1);
    let base = linear * (2 * n - 1) / 6;
    a.wrapping_mul(a.wrapping_mul(n).wrapping_add(linear))
        .wrapping_add(base) as u32
}

pub fn verify_block(block: &Block<'_>) -> BlockResult {
    let matches = match *block {
        Block::Cpu { start, checksum } => checksum == squares(start, CPU_LENGTH),
        Block::Gpu(values) => {
            values.len() == GPU_LANES
                && values
                    .iter()
                    .enumerate()
                    .all(|(i, v)| *v == squares(i as u32 + 1, 256))
        }
        Block::Memory {
            offset,
            pattern,
            words,
        } => {
            !words.is_empty()
                && words
                    .iter()
                    .enumerate()
                    .all(|(i, word)| *word == pattern ^ offset.wrapping_add(i as u64))
        }
    };
    if matches {
        BlockResult::Verified
    } else {
        BlockResult::Mismatch
    }
}

#[cfg(any(test, windows))]
pub(super) fn check_sum(start: u32) -> BlockResult {
    let mut checksum = 0u32;
    for offset in 0..CPU_LENGTH {
        let x = std::hint::black_box(start.wrapping_add(offset));
        checksum = checksum.wrapping_add(x.wrapping_mul(x));
    }
    verify_block(&Block::Cpu { start, checksum })
}

#[cfg(windows)]
pub(super) fn run(
    slot: &crate::win::job::Slot,
    mut lease: super::Permit,
) -> Result<(), super::LaunchError> {
    use super::LaunchError;
    use std::{
        sync::atomic::Ordering::{Acquire, Release},
        thread,
    };
    let count = thread::available_parallelism()
        .map_err(|_| LaunchError::Worker)?
        .get()
        .saturating_sub(1)
        .max(1);
    // Все вычислительные потоки получают разрешение только после запуска всего пула.
    let ready = std::sync::atomic::AtomicBool::new(false);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    thread::scope(|scope| {
        let mut handles = vec![];
        for i in 0..count {
            if !slot.permits(&mut lease) {
                cancel.store(true, Release);
                return Err(LaunchError::Revoked);
            }
            let (ready, cancel) = (&ready, &cancel);
            let task = thread::Builder::new().spawn_scoped(scope, move || {
                let mut permit = lease;
                let mut seed = i as u32;
                while !ready.load(Acquire) {
                    if cancel.load(Acquire) || !slot.permits(&mut permit) {
                        cancel.store(true, Release);
                        return Ok(());
                    }
                    thread::yield_now();
                }
                while !cancel.load(Acquire) && slot.permits(&mut permit) {
                    slot.mark_started();
                    if check_sum(seed) == BlockResult::Mismatch {
                        cancel.store(true, Release);
                        return Err(LaunchError::Calculation);
                    }
                    seed = seed.wrapping_add(CPU_LENGTH);
                    slot.verified.fetch_add(1, Release);
                }
                cancel.store(true, Release);
                Ok(())
            });
            match task {
                Ok(task) => handles.push(task),
                Err(_) => {
                    cancel.store(true, Release);
                    return Err(LaunchError::Worker);
                }
            }
        }
        slot.threads.store(count as u32, Release);
        ready.store(true, Release);
        for handle in handles {
            handle.join().map_err(|_| LaunchError::Worker)??;
        }
        Ok(())
    })
}
