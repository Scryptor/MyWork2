//! Перевод строго заданных полей Windows в общие типы. Без ввода-вывода.
use super::{ProbeResult, Value, text};
use crate::{
    FoundDevice, Group, GroupState, HistoryEntry, HistoryKind, InventoryLimit, MissingReason,
    Period, Scalar, report::MAX_HISTORY, telemetry::ReadingStatus,
};
use chrono::{DateTime, Datelike, NaiveDateTime, TimeDelta, Utc};

/// ProtectionStatus из Win32_EncryptableVolume. Выключенная защита тома
/// не свидетельствует о том, что все его данные уже расшифрованы.
pub fn protection_status(value: u64) -> Value {
    match value {
        0 => Ok(Scalar::Flag(false)),
        1 => Ok(Scalar::Flag(true)),
        2 => Err(MissingReason::Absent),
        _ => Err(MissingReason::Error),
    }
}

pub fn map_property<T>(value: Result<Option<T>, ReadingStatus>) -> Result<T, MissingReason> {
    match value {
        Ok(Some(v)) => Ok(v),
        Ok(None) | Err(ReadingStatus::Absent) => Err(MissingReason::Absent),
        Err(ReadingStatus::Denied) => Err(MissingReason::Denied),
        Err(ReadingStatus::Unsupported | ReadingStatus::Unverified | ReadingStatus::NoDriver) => {
            Err(MissingReason::Unsupported)
        }
        Err(ReadingStatus::Timeout) => Err(MissingReason::Timeout),
        Err(_) => Err(MissingReason::Error),
    }
}

pub fn cim_datetime(value: &str) -> Option<DateTime<Utc>> {
    if !value.is_ascii() || value.len() != 25 || !matches!(value.as_bytes()[21], b'+' | b'-') {
        return None;
    }
    let date = NaiveDateTime::parse_from_str(&value[..21], "%Y%m%d%H%M%S%.6f").ok()?;
    let minutes: i64 = value[21..].parse().ok()?;
    let utc = date
        .and_utc()
        .checked_sub_signed(TimeDelta::minutes(minutes))?;
    (0..=9999).contains(&utc.year()).then_some(utc)
}

pub fn file_time(ticks: u64) -> Option<DateTime<Utc>> {
    if ticks == 0 {
        return None;
    }
    let seconds = (ticks / 10_000_000) as i64 - 11_644_473_600;
    let nanos = (ticks % 10_000_000) as u32 * 100;
    let date = DateTime::from_timestamp(seconds, nanos)?;
    (0..=9999).contains(&date.year()).then_some(date)
}

/// Класс Processor у Windows включает логические процессоры. Физические
/// пакеты отдельно перечисляет Win32_Processor. Image может быть сканером.
pub fn device_kind(class: &str) -> &'static str {
    match class.to_ascii_lowercase().as_str() {
        "display" => "gpu",
        "camera" => "camera",
        "monitor" => "monitor",
        "net" => "network",
        "bluetooth" => "bluetooth",
        "media" | "audioendpoint" => "audio",
        "diskdrive" => "disk",
        "volume" => "volume",
        "keyboard" => "keyboard",
        "mouse" => "mouse",
        "hidclass" => "input",
        "usb" | "usbdevice" => "usb",
        "battery" => "battery",
        "hdc" | "scsiadapter" | "1394" | "sdhost" | "usbhost" | "system" => "controller",
        "" | "unknown" => "unknown",
        _ => "other",
    }
}

#[derive(Clone, Copy)]
pub struct BatteryInfo {
    pub design: u32,
    pub full: u32,
    pub relative: bool,
    pub cycles: u32,
}

#[derive(Clone, Copy)]
pub struct BatteryStatus {
    pub remaining: u32,
    pub voltage: u32,
    pub rate: i32,
    pub charging: bool,
    pub discharging: bool,
}

fn reported(value: u32) -> Result<u32, MissingReason> {
    (value != u32::MAX)
        .then_some(value)
        .ok_or(MissingReason::Absent)
}

fn count(value: u32) -> Scalar {
    Scalar::Unsigned(u64::from(value))
}

fn fraction(
    part: Result<u32, MissingReason>,
    whole: Result<u32, MissingReason>,
    wear: bool,
) -> Value {
    let (a, b) = (part?, whole?);
    if b == 0 || a > b {
        return Err(MissingReason::Error);
    }
    let numerator = if wear { b - a } else { a };
    Ok(Scalar::Number(f64::from(numerator) * 100.0 / f64::from(b)))
}

pub fn battery_fields(
    row: &mut FoundDevice,
    info: Result<BatteryInfo, MissingReason>,
    status: Result<BatteryStatus, MissingReason>,
) {
    let design = info.and_then(|i| reported(i.design));
    let full = info.and_then(|i| reported(i.full));
    let remaining = status.and_then(|s| reported(s.remaining));
    let absolute = |n: Result<u32, MissingReason>| {
        if info?.relative {
            return Err(MissingReason::Unsupported);
        }
        n.map(count)
    };
    let wear = fraction(full, design, true);
    let charge = fraction(remaining, full, false);
    let anomaly = matches!((design, full), (Ok(0), _) | (Ok(_), Ok(0)))
        || matches!((design,full),(Ok(d),Ok(f)) if f>d)
        || matches!((remaining,full),(Ok(r),Ok(f)) if r>f);
    let cycles = info.and_then(|i| reported(i.cycles)).and_then(|n| {
        if n == 0 {
            Err(MissingReason::Absent)
        } else {
            Ok(count(n))
        }
    });
    let direction = status.and_then(|s| match (s.charging, s.discharging) {
        (true, false) => text("charging"),
        (false, true) => text("discharging"),
        (false, false) => text("idle"),
        (true, true) => Err(MissingReason::Error),
    });
    let rate = status.and_then(|s| {
        if s.rate == i32::MIN {
            Err(MissingReason::Absent)
        } else {
            Ok(s.rate.unsigned_abs())
        }
    });
    for (key, value) in [
        ("design_capacity", absolute(design)),
        ("full_capacity", absolute(full)),
        ("remaining_capacity", absolute(remaining)),
        ("wear_percent", wear),
        ("charge_percent", charge),
        ("cycles", cycles),
        (
            "voltage",
            status.and_then(|s| reported(s.voltage)).map(count),
        ),
        ("direction", direction),
        ("power", absolute(rate)),
        ("capacity_anomaly", info.map(|_| Scalar::Flag(anomaly))),
    ] {
        row.set(key, "battery", value);
    }
}

pub fn storage_temperature(celsius: i16) -> Value {
    match celsius {
        i16::MIN => Err(MissingReason::Absent),
        n if n < -273 => Err(MissingReason::Error),
        n if n >= 0 => Ok(Scalar::Unsigned(n as u64)),
        n => Ok(Scalar::Signed(i64::from(n))),
    }
}

/// Только стандартная страница NVME_HEALTH_INFO_LOG. Счётчики little-endian
/// имеют 128 бит. При переполнении не обрезаем их до младшего слова.
pub fn nvme_fields(row: &mut FoundDevice, page: &[u8]) -> bool {
    if page.len() != 512 {
        return false;
    }
    let counter = |offset: usize, multiplier: u64| {
        let n = u128::from_le_bytes(page[offset..offset + 16].try_into().unwrap());
        u64::try_from(n)
            .ok()
            .and_then(|n| n.checked_mul(multiplier))
            .map(Scalar::Unsigned)
            .ok_or(MissingReason::Error)
    };
    let kelvin = u16::from_le_bytes([page[1], page[2]]);
    let temperature = if kelvin == 0 || kelvin == u16::MAX {
        Err(MissingReason::Absent)
    } else {
        Ok(Scalar::Number(f64::from(kelvin) - 273.15))
    };
    for (key, value) in [
        ("critical_flags", Ok(count(page[0].into()))),
        ("temperature", temperature),
        ("wear_percent", Ok(count(page[5].into()))),
        // Единица округляется вверх до 1000 блоков. Ноль означает,
        // что контроллер не сообщает объём записи.
        (
            "bytes_written",
            match counter(48, 512_000) {
                Ok(Scalar::Unsigned(0)) => Err(MissingReason::Absent),
                other => other,
            },
        ),
        ("power_on_hours", counter(128, 1)),
        ("unsafe_shutdowns", counter(144, 1)),
        ("media_errors", counter(160, 1)),
    ] {
        row.set(key, "nvme", value);
    }
    true
}

pub fn stability_history<'a>(
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    events: impl IntoIterator<Item = (&'a str, u32, DateTime<Utc>)>,
) -> ProbeResult {
    let mut result = ProbeResult::empty(Group::Events, GroupState::Complete);
    for (provider, code, time) in events {
        if time > end || start - time > TimeDelta::days(7) {
            continue;
        }
        let period = if time < start {
            Period::Prior
        } else {
            Period::Current
        };
        let kind = match provider.to_ascii_lowercase().as_str() {
            "microsoft-windows-whea-logger" => HistoryKind::Whea,
            "microsoft-windows-kernel-power" if code == 41 => HistoryKind::UnexpectedRestart,
            "display" if code == 4101 => HistoryKind::DisplayReset,
            "disk" if matches!(code, 7 | 9 | 11 | 15 | 51 | 52 | 153 | 154 | 157) => {
                HistoryKind::Disk
            }
            "storahci" | "stornvme" | "storport" if code == 129 => HistoryKind::Disk,
            _ => continue,
        };
        if let Some(entry) = result
            .history
            .iter_mut()
            .find(|e| e.period == period && e.kind == kind && e.code == code)
        {
            entry.count += 1;
            entry.last_at = entry.last_at.max(time);
        } else if result.history.len() < MAX_HISTORY {
            result.history.push(HistoryEntry {
                period,
                kind,
                code,
                last_at: time,
                count: 1,
            });
        } else {
            result.limited(InventoryLimit::History);
        }
    }
    result
}

pub fn pci_position(bus: &str, bus_number: u32, address: u32) -> Option<String> {
    if !bus.eq_ignore_ascii_case("PCI") {
        return None;
    }
    crate::telemetry::PciAddress::new(bus_number, address >> 16, address & 0xffff)
        .map(|p| p.to_string())
}

pub fn monitor_instance(interface: &str) -> Option<String> {
    let path = interface.strip_prefix(r"\\?\")?;
    let mut segments = path.split('#');
    let (bus, model, instance, guid) = (
        segments.next()?,
        segments.next()?,
        segments.next()?,
        segments.next()?,
    );
    if !bus.eq_ignore_ascii_case("DISPLAY")
        || model.is_empty()
        || instance.is_empty()
        || !guid.starts_with('{')
        || !guid.ends_with('}')
        || segments.next().is_some()
    {
        return None;
    }
    Some(format!(r"{bus}\{model}\{instance}"))
}

pub fn empty_driver() -> crate::Driver {
    crate::Driver {
        provider: None,
        version: None,
        date: None,
        inf: None,
        signature: crate::Signature::Unknown,
        signer: None,
        installed_at: None,
        basic_display: None,
    }
}

pub fn inf_name(path: &str) -> Option<String> {
    let name = path.rsplit(['\\', '/']).next()?;
    (name.to_ascii_lowercase().ends_with(".inf")
        && !name.contains(':')
        && crate::report::fields::safe_text(name, crate::report::MAX_ID_CHARS))
    .then(|| name.into())
}

pub fn same_package(left: &crate::Driver, right: &crate::Driver) -> bool {
    left.inf
        .as_ref()
        .zip(right.inf.as_ref())
        .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
}

pub struct DiskIdentity {
    pub number: u64,
    pub serial: String,
    pub bytes: u64,
}

/// Номер сверяем только в пределах одного опроса и вместе с отчётливо
/// определённым серийным номером и размером. Буква тома здесь не участвует.
pub fn unique_disk(device: &DiskIdentity, candidates: &[DiskIdentity]) -> Option<usize> {
    super::firmware(&device.serial).ok()?;
    if device.bytes == 0 {
        return None;
    }
    let mut same = candidates.iter().enumerate().filter(|(_, other)| {
        other
            .serial
            .trim()
            .eq_ignore_ascii_case(device.serial.trim())
    });
    let (index, other) = same.next()?;
    (same.next().is_none() && other.number == device.number && other.bytes == device.bytes)
        .then_some(index)
}

pub fn nvme_bounds(bytes: usize, offset: u32, length: u32) -> Option<std::ops::Range<usize>> {
    // Смещение от начала STORAGE_PROTOCOL_SPECIFIC_DATA за двумя ULONG.
    if offset < 40 || length != 512 {
        return None;
    }
    let start = 8usize.checked_add(offset as usize)?;
    let end = start.checked_add(length as usize)?;
    (end <= bytes).then_some(start..end)
}
