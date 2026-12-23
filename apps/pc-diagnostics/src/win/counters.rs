//! Счётчики WDDM принадлежат одному рабочему потоку. Значения PDH никогда
//! не подтверждают температуру, наличие конкретной модели или допуск.
use crate::telemetry::GraphicsCounters;
use std::{
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::{Win32::System::Performance::*, w};

pub(super) struct Query {
    handle: PDH_HQUERY,
    counters: [PDH_HCOUNTER; 3],
    previous: Option<Instant>,
}

impl Drop for Query {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.handle);
        }
    }
}

impl Query {
    pub fn new() -> Option<Self> {
        let mut handle = null_mut();
        if unsafe { PdhOpenQueryW(null(), 0, &mut handle) } != 0 || handle.is_null() {
            return None;
        }
        let counters = [
            w!("\\GPU Engine(*)\\Utilization Percentage"),
            w!("\\GPU Adapter Memory(*)\\Dedicated Usage"),
            w!("\\GPU Adapter Memory(*)\\Shared Usage"),
        ]
        .map(|path| {
            let mut counter = null_mut();
            if unsafe { PdhAddEnglishCounterW(handle, path, 0, &mut counter) } == 0 {
                counter
            } else {
                null_mut()
            }
        });
        Some(Self {
            handle,
            counters,
            previous: None,
        })
    }

    pub fn sample(&mut self) -> GraphicsCounters {
        let mut result = GraphicsCounters::default();
        if unsafe { PdhCollectQueryData(self.handle) } != 0 {
            self.previous = None;
            return result;
        }
        let now = Instant::now();
        let ready = self.previous.replace(now).is_some_and(|time| {
            (Duration::from_millis(300)..Duration::from_secs(2)).contains(&now.duration_since(time))
        });
        for (i, counter) in self.counters.iter().copied().enumerate() {
            if counter.is_null() || i == 0 && !ready {
                continue;
            }
            read_items(counter, |name, value| {
                if i == 0 {
                    result.engine(name, value);
                } else {
                    result.memory(name, i == 2, value);
                }
            });
        }
        result
    }
}

fn read_items(counter: PDH_HCOUNTER, mut consume: impl FnMut(&str, f64)) {
    // pdh.h, возвращаем реальное значение, включая ошибочные проценты > 100.
    const NO_CAP: u32 = 0x8000;
    let format = PDH_FMT_DOUBLE | NO_CAP;
    let (mut bytes, mut count) = (0, 0);
    if unsafe { PdhGetFormattedCounterArrayW(counter, format, &mut bytes, &mut count, null_mut()) }
        != PDH_MORE_DATA
        || !(1..=4 * 1024 * 1024).contains(&bytes)
    {
        return;
    }
    let capacity = bytes;
    // Буфер содержит массив структур и следующие за ним строки UTF-16.
    let mut buffer = vec![0u64; (capacity as usize).div_ceil(8)];
    let base = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
    if unsafe { PdhGetFormattedCounterArrayW(counter, format, &mut bytes, &mut count, base) } != 0
        || bytes > capacity
        || count > 32_768
        || count as usize * size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>() > bytes as usize
    {
        return;
    }
    let start = base as usize;
    let end = start + bytes as usize;
    let items = unsafe { std::slice::from_raw_parts(base, count as usize) };
    for item in items {
        let p = item.szName as usize;
        if p < start + size_of_val(items) || p >= end || !p.is_multiple_of(2) {
            continue;
        }
        let units = unsafe { std::slice::from_raw_parts(item.szName, ((end - p) / 2).min(256)) };
        let Some(n) = units.iter().position(|c| *c == 0) else {
            continue;
        };
        let Ok(name) = String::from_utf16(&units[..n]) else {
            continue;
        };
        let value = if matches!(
            item.FmtValue.CStatus,
            PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA
        ) {
            unsafe { item.FmtValue.Anonymous.doubleValue }
        } else {
            f64::NAN
        };
        consume(&name, value);
    }
}
