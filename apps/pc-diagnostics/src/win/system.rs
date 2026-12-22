//! Запрашиваем только перечисленные свойства. Сетевые имена, владельцы,
//! ключи шифрования и имя компьютера не запрашиваются.
use super::{
    inventory::{failure, last_error, reason, wide},
    native,
    wmi::{LocalWmi, Row},
};
use crate::{
    DeviceId, FoundDevice, Group, GroupState, MAX_DEVICES, MissingReason as Reason, Scalar, Uuid,
    inventory::{ProbeResult, Value, cim_datetime, firmware, monitor_instance, text},
    telemetry::{Match, Observation, bind_adapters},
};
use std::{
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows::core::{PCWSTR, w};
use windows_sys::Win32::{
    Graphics::Gdi::{
        DEVMODEW, DISPLAY_DEVICE_ACTIVE, DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS,
        EnumDisplayDevicesW, EnumDisplaySettingsW,
    },
    System::{
        Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW},
        SystemInformation::{
            FirmwareTypeBios, FirmwareTypeUefi, GetFirmwareType, GlobalMemoryStatusEx,
            MEMORYSTATUSEX,
        },
    },
    UI::WindowsAndMessaging::EDD_GET_DEVICE_INTERFACE_NAME,
};

fn label(row: &Row, key: PCWSTR) -> Value {
    row.string(key).and_then(|v| firmware(&v))
}
fn count(row: &Row, key: PCWSTR) -> Value {
    row.number(key).map(Scalar::Unsigned)
}
fn datetime(row: &Row, key: PCWSTR, only_date: bool) -> Value {
    let date = cim_datetime(&row.string(key)?).ok_or(Reason::Absent)?;
    if only_date {
        text(&date.date_naive().to_string())
    } else {
        text(&date.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true))
    }
}

fn read_spec<const N: usize>(
    result: &mut ProbeResult,
    wmi: &Result<LocalWmi, Reason>,
    deadline: Instant,
    query: &'static str,
    keys: [&'static str; N],
    mut read: impl FnMut(&Row) -> [Value; N],
) {
    let source = wmi
        .as_ref()
        .map_err(|why| *why)
        .and_then(|wmi| {
            wmi.query(query, deadline, 32, |row| read(row))
                .map_err(reason)
        })
        .and_then(|mut items| {
            if items.len() == 1 {
                Ok(items.remove(0))
            } else if items.is_empty() {
                Err(Reason::Absent)
            } else {
                Err(Reason::Error)
            }
        });
    let values = source.unwrap_or_else(|why| std::array::from_fn(|_| Err(why)));
    for (key, value) in keys.into_iter().zip(values) {
        result.system_field(key, "wmi", value);
    }
}

fn cpu(row: &Row) -> FoundDevice {
    let model = row.string(w!("Name"));
    let instance = row
        .string(w!("DeviceID"))
        .unwrap_or_else(|_| Uuid::new_v4().to_string());
    let mut device = FoundDevice::new(
        &format!("cpu:{instance}"),
        "cpu",
        model.as_deref().unwrap_or("Процессор"),
    );
    device.set("model", "wmi", model.and_then(|m| text(&m)));
    device.set("manufacturer", "wmi", label(row, w!("Manufacturer")));
    device.set("cores", "wmi", count(row, w!("NumberOfCores")));
    device.set(
        "threads",
        "wmi",
        count(row, w!("NumberOfLogicalProcessors")),
    );
    device.set("max_frequency", "wmi", count(row, w!("MaxClockSpeed")));
    for (key, name) in [
        ("l2_cache", w!("L2CacheSize")),
        ("l3_cache", w!("L3CacheSize")),
    ] {
        let size = row
            .number(name)
            .and_then(|n| n.checked_mul(1024).ok_or(Reason::Error));
        device.set(key, "wmi", size.map(Scalar::Unsigned));
    }
    device
}

fn memory_module(row: &Row) -> FoundDevice {
    let label_slot = row
        .string(w!("DeviceLocator"))
        .or_else(|_| row.string(w!("BankLabel")));
    let key = row
        .string(w!("Tag"))
        .or_else(|_| label_slot.clone())
        .unwrap_or_else(|_| Uuid::new_v4().to_string());
    let mut device = FoundDevice::new(
        &format!("ram:{key}"),
        "memory_module",
        label_slot.as_deref().unwrap_or("Модуль памяти"),
    );
    device.set("slot", "wmi", label_slot.and_then(|s| text(&s)));
    device.set("capacity", "wmi", count(row, w!("Capacity")));
    device.set("manufacturer", "wmi", label(row, w!("Manufacturer")));
    device.set("part_number", "wmi", label(row, w!("PartNumber")));
    let serial = label(row, w!("SerialNumber"));
    if let Ok(Scalar::Text(s)) = &serial {
        device.witness = Some(s.clone());
    }
    device.set("serial", "wmi", serial);
    device.set(
        "frequency",
        "wmi",
        row.number(w!("ConfiguredClockSpeed")).and_then(|v| {
            if v == 0 {
                Err(Reason::Absent)
            } else {
                Ok(Scalar::Unsigned(v))
            }
        }),
    );
    let kind = row.number(w!("SMBIOSMemoryType")).and_then(|n| match n {
        18 => text("DDR"),
        19 => text("DDR2"),
        24 => text("DDR3"),
        26 => text("DDR4"),
        27 => text("LPDDR"),
        28 => text("LPDDR2"),
        29 => text("LPDDR3"),
        30 => text("LPDDR4"),
        34 => text("DDR5"),
        35 => text("LPDDR5"),
        0..=2 => Err(Reason::Absent),
        _ => text(&format!("SMBIOS {n}")),
    });
    device.set("memory_type", "wmi", kind);
    device
}

fn hardware(result: &mut ProbeResult, wmi: &LocalWmi, deadline: Instant) {
    const CPU: &str = concat!(
        "SELECT DeviceID, Name, Manufacturer, NumberOfCores, NumberOfLogicalProcessors, ",
        "MaxClockSpeed, L2CacheSize, L3CacheSize FROM Win32_Processor",
    );
    const MEMORY: &str = concat!(
        "SELECT Tag, DeviceLocator, BankLabel, Capacity, ConfiguredClockSpeed, ",
        "Manufacturer, PartNumber, SerialNumber, SMBIOSMemoryType FROM Win32_PhysicalMemory",
    );
    match wmi.query(CPU, deadline, MAX_DEVICES, cpu) {
        Ok(mut cpus) if !cpus.is_empty() => {
            // Несколько сокетов требуют связи кэша с конкретным процессором.
            let l1 = if cpus.len() == 1 {
                wmi.query(
                    "SELECT InstalledSize FROM Win32_CacheMemory WHERE Level = 3",
                    deadline,
                    MAX_DEVICES,
                    |row| row.number(w!("InstalledSize")),
                )
                .map_err(reason)
                .and_then(|items| {
                    let mut total = 0u64;
                    for n in items {
                        total = total.checked_add(n?).ok_or(Reason::Error)?;
                    }
                    if total == 0 {
                        return Err(Reason::Absent);
                    }
                    total
                        .checked_mul(1024)
                        .map(Scalar::Unsigned)
                        .ok_or(Reason::Error)
                })
            } else {
                Err(Reason::Unsupported)
            };
            for cpu in &mut cpus {
                cpu.set("l1_cache", "wmi", l1.clone());
            }
            result.devices.extend(cpus);
        }
        _ => result.partial(),
    }
    match wmi.query(MEMORY, deadline, MAX_DEVICES, memory_module) {
        Ok(rows) => result.devices.extend(rows),
        Err(_) => result.partial(),
    }
}

fn memory() -> Result<MEMORYSTATUSEX, Reason> {
    let mut m = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
        return Err(last_error());
    }
    Ok(m)
}

fn secure_boot() -> Value {
    let mut value = 0u32;
    let mut size = 4;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            windows_sys::core::w!("SYSTEM\\CurrentControlSet\\Control\\SecureBoot\\State"),
            windows_sys::core::w!("UEFISecureBootEnabled"),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut value).cast(),
            &mut size,
        )
    };
    match status {
        0 if size == 4 && value <= 1 => Ok(Scalar::Flag(value == 1)),
        5 => Err(Reason::Denied),
        2 => Err(Reason::Unsupported),
        _ => Err(Reason::Error),
    }
}

pub(super) fn collect(
    deadline: Instant,
    protected: Option<&std::sync::Mutex<super::sensors::ProbeClient>>,
) -> ProbeResult {
    let mut result = ProbeResult::empty(Group::System, GroupState::Complete);
    let end = deadline;
    let deadline = deadline - Duration::from_millis(300);
    let mut firmware_type = 0;
    let firmware_type = if unsafe { GetFirmwareType(&mut firmware_type) } != 0 {
        if firmware_type == FirmwareTypeUefi {
            text("UEFI")
        } else if firmware_type == FirmwareTypeBios {
            text("BIOS")
        } else {
            Err(Reason::Absent)
        }
    } else {
        Err(last_error())
    };
    result.system_field("firmware_type", "win32", firmware_type);
    result.system_field("secure_boot", "registry", secure_boot());
    let stats = memory();
    let mut ram = FoundDevice::new("memory:physical", "memory", "Оперативная память");
    ram.set(
        "capacity",
        "memory_status",
        stats.map(|m| Scalar::Unsigned(m.ullTotalPhys)),
    );
    ram.set(
        "available",
        "memory_status",
        stats.map(|m| Scalar::Unsigned(m.ullAvailPhys)),
    );
    result.devices.push(ram);
    let wmi = LocalWmi::connect(r"root\cimv2").map_err(reason);
    read_spec(
        &mut result,
        &wmi,
        deadline,
        "SELECT Manufacturer, Model, PCSystemType FROM Win32_ComputerSystem",
        ["manufacturer", "model", "form_factor"],
        |r| {
            [
                label(r, w!("Manufacturer")),
                label(r, w!("Model")),
                r.number(w!("PCSystemType")).and_then(|n| match n {
                    1 => text("Настольный компьютер"),
                    2 => text("Мобильный компьютер"),
                    3 => text("Рабочая станция"),
                    4..=7 => text("Сервер"),
                    _ => Err(Reason::Absent),
                }),
            ]
        },
    );
    read_spec(
        &mut result,
        &wmi,
        deadline,
        "SELECT SerialNumber, SMBIOSBIOSVersion, ReleaseDate, Manufacturer FROM Win32_BIOS",
        ["serial", "bios_version", "bios_date", "bios_vendor"],
        |r| {
            [
                label(r, w!("SerialNumber")),
                label(r, w!("SMBIOSBIOSVersion")),
                datetime(r, w!("ReleaseDate"), true),
                label(r, w!("Manufacturer")),
            ]
        },
    );
    read_spec(
        &mut result,
        &wmi,
        deadline,
        "SELECT Product, Manufacturer, Version, SerialNumber FROM Win32_BaseBoard",
        [
            "board_model",
            "board_manufacturer",
            "board_revision",
            "board_serial",
        ],
        |r| {
            [
                label(r, w!("Product")),
                label(r, w!("Manufacturer")),
                label(r, w!("Version")),
                label(r, w!("SerialNumber")),
            ]
        },
    );
    read_spec(
        &mut result,
        &wmi,
        deadline,
        "SELECT Caption, BuildNumber, OSArchitecture, LastBootUpTime FROM Win32_OperatingSystem",
        ["os", "os_build", "architecture", "last_boot"],
        |r| {
            [
                label(r, w!("Caption")),
                label(r, w!("BuildNumber")),
                label(r, w!("OSArchitecture")),
                datetime(r, w!("LastBootUpTime"), false),
            ]
        },
    );
    if let Ok(wmi) = &wmi {
        hardware(&mut result, wmi, deadline);
    }
    let tpm = LocalWmi::connect(r"root\cimv2\Security\MicrosoftTpm").map_err(reason);
    read_spec(
        &mut result,
        &tpm,
        deadline,
        "SELECT IsEnabled_InitialValue FROM Win32_Tpm",
        ["tpm"],
        |r| {
            [
                crate::inventory::map_property(r.flag(w!("IsEnabled_InitialValue")))
                    .map(Scalar::Flag),
            ]
        },
    );
    let protection =
        LocalWmi::connect(r"root\cimv2\Security\MicrosoftVolumeEncryption").map_err(reason);
    read_spec(
        &mut result,
        &protection,
        deadline,
        "SELECT ProtectionStatus FROM Win32_EncryptableVolume WHERE VolumeType = 0",
        ["disk_protection"],
        |r| {
            [r.number(w!("ProtectionStatus"))
                .and_then(crate::inventory::protection_status)]
        },
    );
    if let Some(client) = protected
        && result.system.iter().any(|entry| {
            entry.reason.is_some()
                && matches!(
                    entry.key.as_str(),
                    "secure_boot" | "tpm" | "disk_protection"
                )
        })
        && let Ok(mut client) = client.try_lock()
        && Instant::now() < deadline
    {
        result.protected_pages(client.inventory(end - Duration::from_millis(200)));
    }
    if stats.is_err() || result.system.iter().any(|entry| entry.reason.is_some()) {
        result.partial();
    }
    result
}

fn modes(devices: &mut [FoundDevice]) {
    const INTERFACE: u32 = EDD_GET_DEVICE_INTERFACE_NAME;
    for index in 0..MAX_DEVICES as u32 {
        let mut adapter = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        if unsafe { EnumDisplayDevicesW(null(), index, &mut adapter, 0) } == 0 {
            break;
        }
        if adapter.StateFlags & DISPLAY_DEVICE_ACTIVE == 0 {
            continue;
        }
        let mut mode = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        if unsafe {
            EnumDisplaySettingsW(
                adapter.DeviceName.as_ptr(),
                ENUM_CURRENT_SETTINGS,
                &mut mode,
            )
        } == 0
        {
            continue;
        }
        for child in 0..MAX_DEVICES as u32 {
            let mut monitor = DISPLAY_DEVICEW {
                cb: size_of::<DISPLAY_DEVICEW>() as u32,
                ..Default::default()
            };
            if unsafe {
                EnumDisplayDevicesW(adapter.DeviceName.as_ptr(), child, &mut monitor, INTERFACE)
            } == 0
            {
                break;
            }
            if monitor.StateFlags & DISPLAY_DEVICE_ACTIVE == 0 {
                continue;
            }
            let Some(instance) = wide(&monitor.DeviceID).and_then(|s| monitor_instance(&s)) else {
                continue;
            };
            let key = crate::DeviceKey::new(&instance);
            let Some(device) = devices
                .iter_mut()
                .find(|row| row.key == key && row.device.kind == "monitor")
            else {
                continue;
            };
            for (key, n) in [
                ("width", mode.dmPelsWidth),
                ("height", mode.dmPelsHeight),
                ("refresh_rate", mode.dmDisplayFrequency),
            ] {
                device.set(
                    key,
                    "win32",
                    if n > 1 {
                        Ok(Scalar::Unsigned(n.into()))
                    } else {
                        Err(Reason::Absent)
                    },
                );
            }
        }
    }
}

pub(super) fn graphics(devices: &mut [FoundDevice]) {
    modes(devices);
    let mut refs = vec![];
    for (index, row) in devices.iter_mut().enumerate() {
        if row.device.kind == "monitor" {
            row.set("model", "setupapi", text(&row.device.name));
            for key in ["width", "height", "refresh_rate"] {
                if !row.fields.iter().any(|e| e.key == key) {
                    row.set(key, "win32", Err(Reason::Absent));
                }
            }
        }
        if row.device.kind != "gpu" || row.device.present != Some(true) {
            continue;
        }
        let mut d = row.device.clone();
        d.id = DeviceId::local(Uuid::nil(), index);
        refs.push((index, d));
    }
    let Ok(items) = native::graphics() else {
        for (index, _) in refs {
            for key in ["dedicated_memory", "shared_memory"] {
                devices[index].set(key, "dxgi", Err(Reason::Unsupported));
            }
        }
        return;
    };
    let adapters: Vec<_> = items.iter().map(|(adapter, _, _)| *adapter).collect();
    let candidates: Vec<_> = refs.iter().map(|(_, d)| d.clone()).collect();
    let bindings = bind_adapters(&adapters, &candidates);
    for (index, d) in refs {
        let item = bindings
            .iter()
            .position(|m| matches!(m,Match::Unique(id) if *id==d.id))
            .map(|n| items[n])
            .ok_or(Reason::Absent);
        devices[index].set(
            "dedicated_memory",
            "dxgi",
            item.map(|(_, v, _)| Scalar::Unsigned(v)),
        );
        devices[index].set(
            "shared_memory",
            "dxgi",
            item.map(|(_, _, v)| Scalar::Unsigned(v)),
        );
    }
}

fn available(observation: Observation) -> Value {
    if observation.value.is_some() {
        Ok(Scalar::Flag(true))
    } else {
        Err(reason(observation.status))
    }
}

pub(super) fn sensors(deadline: Instant) -> ProbeResult {
    let mut result = ProbeResult::empty(Group::Sensors, GroupState::Complete);
    result.system_field(
        "memory_status_available",
        "win32",
        memory().map(|_| Scalar::Flag(true)),
    );
    let gpu = native::enumerate_adapters()
        .map_err(|_| Reason::Unsupported)
        .and_then(|adapters| {
            let mut readings = adapters.into_iter().map(|adapter| {
                native::gpu_temperature(adapter)
                    .map_err(reason)
                    .and_then(available)
            });
            let mut value = readings.next().unwrap_or(Err(Reason::Absent));
            for next in readings {
                if next.is_ok() {
                    value = next;
                } else {
                    result.partial();
                }
            }
            value
        });
    result.system_field("gpu_temperature_available", "win32", gpu);
    let cpu = native::read_cpu_temperature(deadline - Duration::from_millis(200))
        .map_err(reason)
        .and_then(available);
    result.system_field("cpu_temperature_available", "wmi", cpu);
    if result.system.iter().any(|f| f.reason.is_some()) {
        result.partial();
    }
    result
}

/// Начальное состояние. Полные проверки интерфейсов подключаются через set_network.
pub fn network(deadline: Instant) -> ProbeResult {
    let wmi = match LocalWmi::connect(r"root\cimv2") {
        Ok(wmi) => wmi,
        Err(e) => return failure(Group::Network, reason(e)),
    };
    let rows = wmi.query(
        "SELECT PNPDeviceID, AdapterTypeID, NetConnectionStatus, Speed FROM Win32_NetworkAdapter",
        deadline,
        MAX_DEVICES,
        |r| {
            let id = r.string(w!("PNPDeviceID")).ok()?;
            let kind = if r.number(w!("AdapterTypeID")) == Ok(9) {
                "wifi"
            } else {
                "network"
            };
            let mut row = FoundDevice::new(&id, kind, "Сетевой адаптер");
            let connected = r.number(w!("NetConnectionStatus")).and_then(|s| match s {
                2 => Ok(Scalar::Flag(true)),
                0 | 4 | 5 | 6 | 7 => Ok(Scalar::Flag(false)),
                _ => Err(Reason::Absent),
            });
            row.set("connected", "wmi", connected);
            row.set(
                "speed",
                "wmi",
                r.number(w!("Speed")).and_then(|s| {
                    if s == 0 || s == u64::MAX {
                        Err(Reason::Absent)
                    } else {
                        Ok(Scalar::Number(s as f64 / 1e6))
                    }
                }),
            );
            Some(row)
        },
    );
    match rows {
        Ok(rows) => ProbeResult::devices(
            Group::Network,
            GroupState::Partial,
            rows.into_iter().flatten().collect(),
        ),
        Err(e) => failure(Group::Network, reason(e)),
    }
}
