//! Физические батареи перечисляются по интерфейсу. Агрегированное значение
//! Windows используется только для общей информации о внешнем питании.
use super::{inventory::last_error, pnp};
use crate::{
    FoundDevice, Group, GroupState, MissingReason as Reason,
    inventory::{BatteryInfo, BatteryStatus, ProbeResult, battery_fields, text},
};
use std::{
    os::windows::io::{AsRawHandle, OwnedHandle},
    ptr::null_mut,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::GENERIC_READ,
    System::{IO::DeviceIoControl, Power::*},
};

fn query<I, O: Default>(handle: &OwnedHandle, code: u32, input: &I) -> Result<O, Reason> {
    let mut output = O::default();
    let mut bytes = 0;
    let ok = unsafe {
        DeviceIoControl(
            handle.as_raw_handle(),
            code,
            (input as *const I).cast(),
            size_of::<I>() as u32,
            (&raw mut output).cast(),
            size_of::<O>() as u32,
            &mut bytes,
            null_mut(),
        )
    };
    if ok == 0 {
        Err(last_error())
    } else if bytes as usize != size_of::<O>() {
        Err(Reason::Error)
    } else {
        Ok(output)
    }
}

fn read(handle: OwnedHandle, row: &mut FoundDevice) -> Result<(), Reason> {
    let tag: u32 = query(&handle, IOCTL_BATTERY_QUERY_TAG, &0u32)?;
    if tag == BATTERY_TAG_INVALID {
        return Err(Reason::Absent);
    }
    let info = query::<_, BATTERY_INFORMATION>(
        &handle,
        IOCTL_BATTERY_QUERY_INFORMATION,
        &BATTERY_QUERY_INFORMATION {
            BatteryTag: tag,
            InformationLevel: BatteryInformation,
            AtRate: 0,
        },
    );
    let status = query::<_, BATTERY_STATUS>(
        &handle,
        IOCTL_BATTERY_QUERY_STATUS,
        &BATTERY_WAIT_STATUS {
            BatteryTag: tag,
            ..Default::default()
        },
    );
    battery_fields(
        row,
        info.map(|value| BatteryInfo {
            design: value.DesignedCapacity,
            full: value.FullChargedCapacity,
            cycles: value.CycleCount,
            relative: value.Capabilities & BATTERY_CAPACITY_RELATIVE != 0,
        }),
        status.map(|value| BatteryStatus {
            remaining: value.Capacity,
            voltage: value.Voltage,
            rate: value.Rate,
            charging: value.PowerState & BATTERY_CHARGING != 0,
            discharging: value.PowerState & BATTERY_DISCHARGING != 0,
        }),
    );
    Ok(())
}

pub(super) fn collect(deadline: Instant) -> ProbeResult {
    let mut result = ProbeResult::empty(Group::Power, GroupState::Complete);
    let mut status = SYSTEM_POWER_STATUS::default();
    let source = if unsafe { GetSystemPowerStatus(&mut status) } == 0 {
        Err(last_error())
    } else {
        match status.ACLineStatus {
            0 => text("battery"),
            1 => text("ac"),
            _ => Err(Reason::Absent),
        }
    };
    if source.is_err() {
        result.partial();
    }
    result.system_field("power", "power", source);
    let batteries = pnp::interfaces(
        &GUID_DEVICE_BATTERY,
        GENERIC_READ,
        deadline - Duration::from_millis(250),
        |id, handle| {
            let mut row = FoundDevice::new(id, "battery", "Батарея");
            if let Err(why) = handle.and_then(|h| read(h, &mut row)) {
                battery_fields(&mut row, Err(why), Err(why));
            }
            if row.fields.iter().any(|entry| {
                matches!(
                    entry.reason,
                    Some(Reason::Denied | Reason::Error | Reason::Timeout)
                )
            }) {
                result.partial();
            }
            result.devices.push(row);
        },
    );
    if batteries.is_err() {
        result.partial();
    }
    result
}
