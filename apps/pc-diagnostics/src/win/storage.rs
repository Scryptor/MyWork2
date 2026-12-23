//! Только локальные поля WMI и IOCTL_STORAGE_QUERY_PROPERTY. Дескриптор
//! открывается без права на запись и без доступа к секторам накопителя.
use super::{
    inventory::{last_error, reason},
    pnp,
    wmi::{LocalWmi, Row},
};
use crate::{
    DeviceKey, FoundDevice, Group, GroupState, MAX_DEVICES, MissingReason as Reason, Scalar, Uuid,
    inventory::{
        DiskIdentity, ProbeResult, Value, firmware, nvme_bounds, nvme_fields, storage_temperature,
        text, unique_disk,
    },
};
use std::{
    mem::offset_of,
    os::windows::io::{AsRawHandle, OwnedHandle},
    ptr::null_mut,
    time::{Duration, Instant},
};
use windows::core::w;
use windows_sys::Win32::{
    Storage::FileSystem::{BusTypeNvme, BusTypeRAID, BusTypeSas, BusTypeSata, BusTypeUsb},
    System::{IO::DeviceIoControl, Ioctl::*},
};

fn query(handle: &OwnedHandle, request: &[u32], output: &mut [u8]) -> Result<usize, Reason> {
    let mut bytes = 0;
    let ok = unsafe {
        DeviceIoControl(
            handle.as_raw_handle(),
            IOCTL_STORAGE_QUERY_PROPERTY,
            request.as_ptr().cast(),
            size_of_val(request) as u32,
            output.as_mut_ptr().cast(),
            output.len() as u32,
            &mut bytes,
            null_mut(),
        )
    };
    if ok == 0 {
        Err(last_error())
    } else if bytes as usize > output.len() {
        Err(Reason::Error)
    } else {
        Ok(bytes as usize)
    }
}

fn bus(handle: &OwnedHandle) -> Result<i32, Reason> {
    let mut data = [0u8; 4096];
    let length = query(
        handle,
        &[
            StorageDeviceProperty as u32,
            PropertyStandardQuery as u32,
            0,
        ],
        &mut data,
    )?;
    let offset = offset_of!(STORAGE_DEVICE_DESCRIPTOR, BusType);
    if length < offset + 4 {
        return Err(Reason::Error);
    }
    Ok(i32::from_le_bytes(
        data[offset..offset + 4].try_into().unwrap(),
    ))
}

fn temperature(handle: &OwnedHandle) -> Value {
    let mut data = [0u8; 4096];
    let length = query(
        handle,
        &[
            StorageDeviceTemperatureProperty as u32,
            PropertyStandardQuery as u32,
            0,
        ],
        &mut data,
    )?;
    let start = offset_of!(STORAGE_TEMPERATURE_DATA_DESCRIPTOR, TemperatureInfo);
    if length < start {
        return Err(Reason::Error);
    }
    let count = u16::from_le_bytes([data[12], data[13]]) as usize;
    let size = size_of::<STORAGE_TEMPERATURE_INFO>();
    if start + count * size > length {
        return Err(Reason::Error);
    }
    for info in data[start..start + count * size].chunks_exact(size) {
        if u16::from_le_bytes([info[0], info[1]]) == 0 {
            return storage_temperature(i16::from_le_bytes([info[2], info[3]]));
        }
    }
    Err(Reason::Absent)
}

fn nvme(handle: &OwnedHandle, row: &mut FoundDevice) -> Result<(), Reason> {
    const HEADER: usize = size_of::<STORAGE_PROTOCOL_DATA_DESCRIPTOR>();
    const PAGE: usize = 512;
    let mut request = [0u32; (HEADER + PAGE) / 4];
    // Стандартный запрос глобальной страницы здоровья контроллера, Log Id 02h.
    request[0] = StorageAdapterProtocolSpecificProperty as u32;
    request[1] = PropertyStandardQuery as u32;
    request[2] = ProtocolTypeNvme as u32;
    request[3] = NVMeDataTypeLogPage as u32;
    request[4] = 2;
    request[6] = size_of::<STORAGE_PROTOCOL_SPECIFIC_DATA>() as u32;
    request[7] = PAGE as u32;
    let mut data = [0u8; HEADER + PAGE];
    let bytes = query(handle, &request, &mut data)?;
    let word = |i: usize| u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
    if bytes < HEADER
        || word(0) as usize != HEADER
        || word(1) as usize != HEADER
        || word(2) != request[2]
        || word(3) != request[3]
    {
        return Err(Reason::Error);
    }
    let range = nvme_bounds(bytes, word(6), word(7)).ok_or(Reason::Error)?;
    nvme_fields(row, &data[range])
        .then_some(())
        .ok_or(Reason::Error)
}

fn set_if_better(row: &mut FoundDevice, key: &str, source: &str, value: Value) {
    if let Some(i) = row.fields.iter().position(|f| f.key == key) {
        if row.fields[i].value.is_some() || value.is_err() {
            return;
        }
        row.fields.remove(i);
    }
    row.set(key, source, value);
}

fn properties(row: &mut FoundDevice, handle: Result<OwnedHandle, Reason>) {
    let disk = handle.as_ref().map_err(|why| *why);
    let kind = disk.and_then(bus);
    let interface = match kind {
        Ok(n) if n == BusTypeNvme => Some("NVMe"),
        Ok(n) if n == BusTypeSata => Some("SATA"),
        Ok(n) if n == BusTypeUsb => Some("USB"),
        Ok(n) if n == BusTypeRAID => Some("RAID"),
        Ok(n) if n == BusTypeSas => Some("SAS"),
        _ => None,
    };
    if let Some(interface) = interface {
        row.fields.retain(|f| f.key != "interface");
        row.set("interface", "storage", text(interface));
    }
    let status = kind.and_then(|n| {
        if n == BusTypeNvme {
            nvme(disk?, row)
        } else {
            Err(Reason::Unsupported)
        }
    });
    if let Err(why) = status {
        for key in [
            "power_on_hours",
            "wear_percent",
            "media_errors",
            "critical_flags",
            "unsafe_shutdowns",
            "bytes_written",
        ] {
            set_if_better(row, key, "storage", Err(why));
        }
    }
    if !row
        .fields
        .iter()
        .any(|e| e.key == "temperature" && e.value.is_some())
    {
        set_if_better(row, "temperature", "storage", disk.and_then(temperature));
    }
}

fn identity(row: &Row, number: &str) -> Option<DiskIdentity> {
    let number = if number == "Index" {
        row.number(w!("Index"))
    } else {
        row.number(w!("Number"))
    }
    .ok()?;
    Some(DiskIdentity {
        number,
        serial: row.string(w!("SerialNumber")).ok()?,
        bytes: row.number(w!("Size")).ok()?,
    })
}

fn physical(row: &Row) -> (FoundDevice, Option<DiskIdentity>) {
    let id = row
        .string(w!("PNPDeviceID"))
        .or_else(|_| row.string(w!("DeviceID")))
        .unwrap_or_else(|_| Uuid::new_v4().to_string());
    let name = row.string(w!("Model"));
    let mut disk = FoundDevice::new(&id, "disk", name.as_deref().unwrap_or("Накопитель"));
    disk.set("model", "wmi", name.and_then(|m| text(&m)));
    disk.set(
        "interface",
        "wmi",
        row.string(w!("InterfaceType")).and_then(|s| text(&s)),
    );
    disk.set(
        "capacity",
        "wmi",
        row.number(w!("Size")).map(Scalar::Unsigned),
    );
    disk.set(
        "firmware",
        "wmi",
        row.string(w!("FirmwareRevision")).and_then(|s| text(&s)),
    );
    let serial = row.string(w!("SerialNumber")).and_then(|s| firmware(&s));
    if let Ok(Scalar::Text(s)) = &serial {
        disk.witness = Some(s.clone());
    }
    disk.set("serial", "wmi", serial);
    (disk, identity(row, "Index"))
}

fn volumes(wmi: &LocalWmi, deadline: Instant, result: &mut ProbeResult) {
    const VOLUMES: &str = concat!(
        "SELECT DeviceID, DriveLetter, Capacity, FreeSpace FROM Win32_Volume ",
        "WHERE DriveType=3 OR DriveType=2",
    );
    match wmi.query(VOLUMES, deadline, MAX_DEVICES, |r| {
        let id = r.string(w!("DeviceID")).ok()?;
        let letter = r
            .string(w!("DriveLetter"))
            .ok()
            .filter(|s| s.len() == 2 && s.as_bytes()[0].is_ascii_alphabetic() && s.ends_with(':'));
        let display = letter.map_or_else(|| "Том".into(), |letter| format!("Том {letter}"));
        let mut volume = FoundDevice::new(&id, "volume", &display);
        volume.set(
            "capacity",
            "wmi",
            r.number(w!("Capacity")).map(Scalar::Unsigned),
        );
        volume.set(
            "free_space",
            "wmi",
            r.number(w!("FreeSpace")).map(Scalar::Unsigned),
        );
        Some(volume)
    }) {
        Ok(rows) => result.devices.extend(rows.into_iter().flatten()),
        Err(_) => result.partial(),
    }
}

fn reliability(
    disks: &mut [(FoundDevice, Option<DiskIdentity>)],
    deadline: Instant,
) -> Result<(), Reason> {
    let provider = LocalWmi::connect(r"root\Microsoft\Windows\Storage").map_err(reason)?;
    let data = provider
        .query(
            "SELECT Number, SerialNumber, Size, HealthStatus FROM MSFT_Disk",
            deadline,
            MAX_DEVICES,
            |row| {
                let id = identity(row, "Number")?;
                let health = row.number(w!("HealthStatus")).and_then(|n| match n {
                    0 => text("Исправен по данным Windows"),
                    1 => text("Предупреждение"),
                    2 => text("Критическое состояние"),
                    _ => Err(Reason::Absent),
                });
                Some((id, health))
            },
        )
        .map_err(reason)?;
    let (ids, health): (Vec<_>, Vec<_>) = data.into_iter().flatten().unzip();
    let counters = provider
        .query(
            "SELECT DeviceId, Temperature, Wear, PowerOnHours FROM MSFT_StorageReliabilityCounter",
            deadline,
            MAX_DEVICES,
            |row| {
                let number = row.string(w!("DeviceId")).ok()?.parse::<u64>().ok()?;
                Some((
                    number,
                    [
                        ("temperature", row.number(w!("Temperature"))),
                        ("wear_percent", row.number(w!("Wear"))),
                        ("power_on_hours", row.number(w!("PowerOnHours"))),
                    ],
                ))
            },
        )
        .map_err(reason);
    for (row, key) in disks {
        let Some(key) = key else {
            continue;
        };
        let Some(index) = unique_disk(key, &ids) else {
            continue;
        };
        row.set("health", "wmi", health[index].clone());
        if let Ok(counters) = &counters {
            let mut matching = counters
                .iter()
                .flatten()
                .filter(|(number, _)| *number == key.number);
            if let Some((_, fields)) = matching.next()
                && matching.next().is_none()
            {
                for (field, v) in fields {
                    set_if_better(row, field, "wmi", v.map(Scalar::Unsigned));
                }
            }
        }
    }
    counters.map(|_| ())
}

const DISKS: &str = concat!(
    "SELECT Index, PNPDeviceID, DeviceID, Model, FirmwareRevision, SerialNumber, ",
    "InterfaceType, Size FROM Win32_DiskDrive",
);

pub(super) fn collect(deadline: Instant) -> ProbeResult {
    let mut result = ProbeResult::empty(Group::Storage, GroupState::Complete);
    let until = deadline - Duration::from_millis(300);
    let wmi = LocalWmi::connect(r"root\cimv2").map_err(reason);
    let disks = wmi.as_ref().map_err(|e| *e).and_then(|wmi| {
        wmi.query(DISKS, until, MAX_DEVICES, physical)
            .map_err(reason)
    });
    let mut disks = disks.unwrap_or_else(|_| {
        result.partial();
        Vec::new()
    });
    let status = pnp::interfaces(&GUID_DEVINTERFACE_DISK, 0, until, |instance, file| {
        let key = DeviceKey::new(instance);
        if let Some((row, _)) = disks.iter_mut().find(|(row, _)| row.key == key) {
            properties(row, file);
        } else {
            let mut row = FoundDevice::new(instance, "disk", "Накопитель");
            properties(&mut row, file);
            disks.push((row, None));
        }
    });
    if status.is_err() {
        result.partial();
    }
    if let Ok(wmi) = &wmi {
        volumes(wmi, until, &mut result);
    }
    let reliability = reliability(&mut disks, until);
    if reliability.is_err() {
        result.partial();
    }
    for (mut disk, _) in disks {
        for key in [
            "model",
            "interface",
            "serial",
            "capacity",
            "firmware",
            "health",
            "power_on_hours",
            "temperature",
            "wear_percent",
            "media_errors",
            "critical_flags",
            "unsafe_shutdowns",
            "bytes_written",
        ] {
            let why = reliability
                .err()
                .or_else(|| status.err())
                .unwrap_or(Reason::Absent);
            set_if_better(&mut disk, key, "storage", Err(why));
        }
        result.devices.push(disk);
    }
    result
}

/// Отдельный мониторинг. Обращаемся только к свойству температуры, без
/// чтения данных, просмотра томов или полного опроса накопителей.
pub(super) fn temperature_groups(deadline: Instant) -> Vec<crate::ui::SensorGroup> {
    use crate::{
        telemetry::{Metric, ReadingStatus},
        ui::SensorGroup,
    };
    let mut groups = Vec::new();
    let _ = pnp::interfaces(&GUID_DEVINTERFACE_DISK, 0, deadline, |instance, file| {
        let metric = Metric::StorageTemperature;
        let obs = match file.as_ref().map_err(|why| *why).and_then(temperature) {
            Ok(Scalar::Unsigned(n)) => metric.display(n as f64),
            Ok(Scalar::Signed(n)) => metric.display(n as f64),
            Err(Reason::Absent) => metric.unavailable(ReadingStatus::Absent),
            Err(Reason::Denied) => metric.unavailable(ReadingStatus::Denied),
            Err(Reason::Unsupported) => metric.unavailable(ReadingStatus::Unsupported),
            Err(Reason::Timeout) => metric.unavailable(ReadingStatus::Timeout),
            _ => metric.unavailable(ReadingStatus::Error),
        };
        let row = FoundDevice::new(instance, "disk", "Накопитель");
        groups.push(SensorGroup::new(row, vec![obs]));
    });
    groups
}

use super::sensors::ProbeClient;
use crate::checks::disk::{DiskError, DiskResult, choose_disk, volume_disks};
use crate::ui::{DiskJob, DiskList};
use std::{path::PathBuf, sync::Mutex};

fn media(paths: &[PathBuf]) -> Option<Vec<u32>> {
    use std::os::windows::{ffi::OsStrExt, io::FromRawHandle};
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        Storage::FileSystem::{
            CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, GetVolumeNameForVolumeMountPointW,
            GetVolumePathNameW, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, OPEN_EXISTING,
        },
    };
    let mut disks = vec![];
    let exe = std::env::current_exe().ok()?;
    for path in paths.iter().chain([&exe]) {
        let full = path.canonicalize().ok()?;
        let path: Vec<_> = full.as_os_str().encode_wide().chain([0]).collect();
        let mut root = vec![0u16; 32768];
        let mut volume = [0u16; 128];
        if unsafe { GetVolumePathNameW(path.as_ptr(), root.as_mut_ptr(), root.len() as u32) } == 0
            || unsafe {
                GetVolumeNameForVolumeMountPointW(
                    root.as_ptr(),
                    volume.as_mut_ptr(),
                    volume.len() as u32,
                )
            } == 0
        {
            return None;
        }
        let name = super::inventory::wide(&volume)?;
        if !name.starts_with(r"\\?\Volume{") || !name.ends_with("}\\") {
            return None;
        }
        let end = volume.iter().position(|&n| n == 0)?;
        volume[end - 1] = 0;
        let handle = unsafe {
            CreateFileW(
                volume.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
        let mut data = [0u8; 8 + 256 * 24];
        let mut bytes = 0;
        if unsafe {
            DeviceIoControl(
                handle.as_raw_handle(),
                IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
                std::ptr::null(),
                0,
                data.as_mut_ptr().cast(),
                data.len() as u32,
                &mut bytes,
                null_mut(),
            )
        } == 0
        {
            // Включая ERROR_MORE_DATA. Первая часть списка не доказывает,
            // что выбранная цель не входит в этот том.
            return None;
        }
        disks.extend(volume_disks(data.get(..bytes as usize)?)?);
    }
    Some(disks)
}

fn disk_devices() -> Result<Vec<(u32, FoundDevice)>, DiskError> {
    let deadline = Instant::now() + Duration::from_secs(2);
    let wmi = LocalWmi::connect(r"root\cimv2").map_err(|_| DiskError::Changed)?;
    wmi.query(DISKS, deadline, MAX_DEVICES, |row| {
        row.string(w!("PNPDeviceID"))
            .ok()
            .filter(|s| !s.trim().is_empty())?;
        let (device, identity) = physical(row);
        Some((u32::try_from(identity?.number).ok()?, device))
    })
    .map(|v| v.into_iter().flatten().collect())
    .map_err(|_| DiskError::Changed)
}

pub(crate) fn list_disks(
    client: &Mutex<ProbeClient>,
    paths: &[PathBuf],
) -> Result<DiskList, DiskError> {
    let targets = client
        .try_lock()
        .map_err(|_| DiskError::InUse)?
        .list_disks()?;
    Ok(DiskList::new(targets, disk_devices()?, media(paths)))
}

pub(crate) fn read_disk(
    client: &Mutex<ProbeClient>,
    job: DiskJob,
    progress: impl FnMut(DiskResult),
) -> Result<DiskResult, DiskError> {
    // За время выбора возможны смена носителя отчётов и смена его номера.
    // Сборщик ещё раз сверит саму цель на том же дескрипторе перед чтением.
    let deadline = Instant::now() + Duration::from_secs(2);
    choose_disk(&job.targets, job.id, media(&job.folders).as_deref(), false)?;
    if Instant::now() >= deadline {
        return Err(DiskError::Medium);
    }
    client
        .try_lock()
        .map_err(|_| DiskError::InUse)?
        .read_disk(job.id, &job.cancel, progress)
}
