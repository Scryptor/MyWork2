//! Из канала System выбираем только поставщика, номер и время. Никогда
//! не запрашиваем XML события, домен, учётную запись или сообщение.
use super::inventory::{failure, last_error, wide};
use crate::{
    Group, GroupState, InventoryLimit, MissingReason as Reason,
    inventory::{ProbeResult, file_time, stability_history},
};
use chrono::{DateTime, TimeDelta, Utc};
use std::{
    mem::size_of_val,
    time::{Duration, Instant, SystemTime},
};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_NO_MORE_ITEMS, GetLastError},
        System::EventLog::*,
    },
    core::w,
};

struct Handle(EVT_HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            EvtClose(self.0);
        }
    }
}

fn read(context: &Handle, event: &Handle) -> Option<(String, u32, DateTime<Utc>)> {
    let mut values = [EVT_VARIANT::default(); 128];
    let (mut bytes, mut count) = (0, 0);
    unsafe {
        if EvtRender(
            context.0,
            event.0,
            EvtRenderEventValues,
            size_of_val(&values) as u32,
            values.as_mut_ptr().cast(),
            &mut bytes,
            &mut count,
        ) == 0
            || count != 3
            || bytes as usize > size_of_val(&values)
            || (bytes as usize) < 3 * size_of::<EVT_VARIANT>()
        {
            return None;
        }
        if values[0].Type != EvtVarTypeString as u32 || values[2].Type != EvtVarTypeFileTime as u32
        {
            return None;
        }
        let code = match values[1].Type as i32 {
            n if n == EvtVarTypeUInt16 => u32::from(values[1].Anonymous.UInt16Val),
            n if n == EvtVarTypeUInt32 => values[1].Anonymous.UInt32Val,
            _ => return None,
        };
        let ptr = values[0].Anonymous.StringVal;
        let base = values.as_ptr() as usize;
        let offset = (ptr as usize).checked_sub(base)?;
        if offset < 3 * size_of::<EVT_VARIANT>() || offset % 2 != 0 || offset >= bytes as usize {
            return None;
        }
        let provider = wide(std::slice::from_raw_parts(
            ptr,
            (bytes as usize - offset) / 2,
        ))?;
        let time = file_time(values[2].Anonymous.FileTimeVal)?;
        Some((provider, code, time))
    }
}

pub(super) fn collect(start: DateTime<Utc>, deadline: Instant) -> ProbeResult {
    let end = DateTime::<Utc>::from(SystemTime::now());
    let from = (start - TimeDelta::days(7)).to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let expression = format!(
        "*[System[TimeCreated[@SystemTime >= '{from}'] and (Provider[@Name='Microsoft-Windows-WHEA-Logger'] or (Provider[@Name='Microsoft-Windows-Kernel-Power'] and EventID=41) or (Provider[@Name='Display'] and EventID=4101) or Provider[@Name='disk'] or Provider[@Name='Disk'] or ((Provider[@Name='storahci'] or Provider[@Name='stornvme'] or Provider[@Name='storport']) and EventID=129))]]"
    );
    let path: Vec<_> = expression.encode_utf16().chain([0]).collect();
    let query = unsafe {
        EvtQuery(
            0,
            w!("System"),
            path.as_ptr(),
            EvtQueryChannelPath | EvtQueryReverseDirection,
        )
    };
    if query == 0 {
        return failure(Group::Events, last_error());
    }
    let query = Handle(query);
    let keys = [
        w!("Event/System/Provider/@Name"),
        w!("Event/System/EventID"),
        w!("Event/System/TimeCreated/@SystemTime"),
    ];
    let context =
        unsafe { EvtCreateRenderContext(keys.len() as u32, keys.as_ptr(), EvtRenderContextValues) };
    if context == 0 {
        return failure(Group::Events, last_error());
    }
    let context = Handle(context);
    let mut rows = Vec::new();
    let mut state = GroupState::Complete;
    let mut limited = false;
    let until = deadline - Duration::from_millis(300);
    let mut total = 0;
    loop {
        if Instant::now() >= until {
            state = GroupState::Timeout;
            break;
        }
        if total >= 32768 {
            limited = true;
            break;
        }
        let mut slots = [0isize; 32];
        let mut count = 0;
        if unsafe {
            EvtNext(
                query.0,
                slots.len() as u32,
                slots.as_mut_ptr(),
                100,
                0,
                &mut count,
            )
        } == 0
        {
            if unsafe { GetLastError() } != ERROR_NO_MORE_ITEMS {
                state = failure(Group::Events, last_error()).state;
            }
            break;
        }
        if count == 0 || count as usize > slots.len() {
            state = failure(Group::Events, Reason::Error).state;
            break;
        }
        total += count;
        for handle in slots.into_iter().take(count as usize).map(Handle) {
            if let Some(record) = read(&context, &handle) {
                rows.push(record);
            } else {
                state = GroupState::Partial;
            }
        }
    }
    let mut result = stability_history(
        start,
        end,
        rows.iter()
            .map(|(provider, code, time)| (provider.as_str(), *code, *time)),
    );
    if state != GroupState::Complete {
        result.state = if result.history.is_empty() {
            state
        } else {
            GroupState::Partial
        };
    }
    if limited {
        result.limited(InventoryLimit::Source);
    }
    result
}
