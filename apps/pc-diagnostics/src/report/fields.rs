//! Словари формата v1. Производители данных и читатель используют одни и те же обозначения.
use super::{
    MAX_DESCRIPTION_CHARS, MAX_ID_CHARS,
    ReportError::{self, Invalid, Limit},
    json,
};
use crate::model::*;
use crate::telemetry::Metric;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

/// В учебном файле совпадают смысл величины и единица. Источники измерений от него независимы.
pub fn channel_metric(channel: &Channel, kind: &str) -> Option<Metric> {
    let metric = if channel.source == "demo" {
        Metric::ALL
            .into_iter()
            .find(|m| m.key() == channel.metric && m.unit() == channel.unit)?
    } else {
        Metric::from_channel(channel)?
    };
    let expected = match metric {
        Metric::MemoryUsage | Metric::MemoryUsed | Metric::MemoryAvailable => "memory",
        Metric::GpuTemperature | Metric::GpuFan | Metric::GpuMemoryFrequency | Metric::GpuPower => {
            "gpu"
        }
        Metric::CpuUsage
        | Metric::CpuMeanFrequency
        | Metric::CpuTemperature
        | Metric::PackageTemperature
        | Metric::TdieTemperature
        | Metric::TctlTdieTemperature
        | Metric::WmiCpuTemperature
        | Metric::WmiPackageTemperature
        | Metric::WmiTdieTemperature
        | Metric::WmiTctlTdieTemperature => "cpu",
    };
    (kind == expected).then_some(metric)
}

/// До переноса справочника в приложение источник один, в спецификации.
pub const KEY_CATALOG: &str =
    include_str!("../../../../docs/superpowers/specs/2026-12-22-pc-diagnostics-keys.csv");
static KEY_SECTIONS: LazyLock<BTreeMap<&str, &str>> = LazyLock::new(|| {
    KEY_CATALOG
        .lines()
        .skip(1)
        .map(|row| {
            let mut fields = row.split(',');
            (fields.next().unwrap(), fields.nth(1).unwrap())
        })
        .collect()
});

fn in_layout(section: &str, layout: Layout) -> bool {
    section == "base" || (section == "numpad" && layout == Layout::Full104)
}

pub fn layout_ids(layout: Layout) -> impl Iterator<Item = &'static str> {
    KEY_SECTIONS
        .iter()
        .filter_map(move |(&id, &section)| in_layout(section, layout).then_some(id))
}

fn keyboard(check: &Check) -> Result<(), ReportError> {
    if check.device.is_some() {
        return Err(Invalid("checks.device"));
    }
    if check.method != Method::Manual {
        return Err(Invalid("checks.method"));
    }
    let d = &check.details;
    if matches!(
        check.status,
        CheckStatus::Pending
            | CheckStatus::Skipped
            | CheckStatus::Interrupted
            | CheckStatus::NotApplicable
    ) && *d
        == (CheckDetails {
            reason: d.reason,
            ..Default::default()
        })
    {
        return Ok(());
    }
    let err = Invalid("checks.details.keyboard");
    let layout = d.layout.ok_or(err)?;
    let mut remaining: BTreeSet<_> = layout_ids(layout).collect();
    for set in [&d.passed, &d.failed, &d.stuck, &d.untested, &d.excluded] {
        let ids = set.as_ref().ok_or(err)?;
        if !ids.is_sorted() || ids.iter().any(|id| !remaining.remove(id.as_str())) {
            return Err(err);
        }
    }
    let extra = d.extra.as_ref().ok_or(err)?;
    if !remaining.is_empty()
        || d.unknown_seen.is_none()
        || extra.windows(2).any(|w| w[0].id >= w[1].id)
        || extra.iter().any(|key| {
            KEY_SECTIONS
                .get(key.id.as_str())
                .is_none_or(|section| in_layout(section, layout))
        })
    {
        return Err(err);
    }
    Ok(())
}

pub const DEVICE_KINDS: &[&str] = &[
    "cpu",
    "gpu",
    "memory",
    "memory_module",
    "motherboard",
    "chipset",
    "controller",
    "fan",
    "storage",
    "disk",
    "volume",
    "battery",
    "power",
    "display",
    "monitor",
    "network",
    "wifi",
    "ethernet",
    "bluetooth",
    "camera",
    "audio",
    "speaker",
    "headphones",
    "microphone",
    "input",
    "keyboard",
    "pointer",
    "mouse",
    "touchpad",
    "usb",
    "port",
    "other",
    "unknown",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ValueKind {
    Name,
    Version,
    Identifier,
    Flag,
    Count,
    Magnitude,
    Temperature,
    Percent,
    Date,
    Utc,
    Direction,
    Power,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InventoryField {
    pub kind: ValueKind,
    pub unit: Option<&'static str>,
}

/// Область — «system» или вид узла, найденного по локальному ID.
/// У неизвестного показателя единица остаётся прежней, вместо значения передаётся причина.
pub fn inventory_field(scope: &str, key: &str) -> Option<InventoryField> {
    use ValueKind::*;
    let (kind, unit) = match (scope, key) {
        (
            "system",
            "os" | "os_edition" | "architecture" | "form_factor" | "board_manufacturer"
            | "board_model" | "board_revision" | "bios_vendor" | "firmware_type",
        ) => (Name, None),
        ("system", "os_build" | "bios_version") | ("storage" | "disk", "firmware") => {
            (Version, None)
        }
        ("system", "bios_date") => (Date, None),
        ("system", "last_boot") => (Utc, None),
        (
            "system",
            "cpu_temperature_available" | "gpu_temperature_available" | "memory_status_available",
        )
        | ("gpu", "gpu_temperature_available")
        | ("battery", "capacity_anomaly") => (Flag, None),
        ("system", "secure_boot" | "tpm" | "disk_protection") => (Flag, None),
        ("system", "power") => (Power, None),
        ("system", "board_serial") => (Identifier, None),
        ("display" | "monitor", "width" | "height") => (Count, Some("px")),
        ("display" | "monitor", "refresh_rate") => (Magnitude, Some("Hz")),
        ("cpu", "cores" | "threads") => (Count, None),
        ("cpu", "l1_cache" | "l2_cache" | "l3_cache")
        | ("gpu", "dedicated_memory" | "shared_memory")
        | ("memory" | "memory_module" | "storage" | "disk" | "volume", "capacity")
        | ("memory", "available")
        | ("volume", "free_space")
        | ("storage" | "disk", "bytes_written") => (Count, Some("bytes")),
        ("cpu" | "gpu" | "memory" | "memory_module", "frequency" | "max_frequency") => {
            (Magnitude, Some("MHz"))
        }
        ("memory" | "memory_module", "speed") => (Magnitude, Some("MT/s")),
        ("memory" | "memory_module", "slot" | "memory_type" | "part_number")
        | ("storage" | "disk", "interface" | "health") => (Name, None),
        ("storage" | "disk", "power_on_hours") => (Magnitude, Some("h")),
        ("storage" | "disk", "temperature") => (Temperature, Some("degC")),
        ("storage" | "disk", "media_errors" | "unsafe_shutdowns" | "critical_flags")
        | ("battery", "cycles") => (Count, None),
        ("storage" | "disk" | "battery", "wear_percent") | ("battery", "charge_percent") => {
            (Percent, Some("percent"))
        }
        ("battery", "design_capacity" | "full_capacity" | "remaining_capacity") => {
            (Magnitude, Some("mWh"))
        }
        ("battery", "voltage") => (Magnitude, Some("mV")),
        ("battery", "power") => (Magnitude, Some("mW")),
        ("battery", "direction") => (Direction, None),
        ("network" | "wifi" | "ethernet", "connected") => (Flag, None),
        ("network" | "wifi" | "ethernet", "speed") => (Magnitude, Some("Mbps")),
        (_, "model" | "manufacturer") if scope == "system" || DEVICE_KINDS.contains(&scope) => {
            (Name, None)
        }
        (_, "identity_uncertain" | "driver_bound" | "local_packages_available")
            if DEVICE_KINDS.contains(&scope) =>
        {
            (Flag, None)
        }
        (_, "class") if DEVICE_KINDS.contains(&scope) => (Name, None),
        (
            "system" | "motherboard" | "memory_module" | "memory" | "disk" | "storage" | "battery"
            | "monitor" | "display" | "gpu",
            "serial",
        ) => (Identifier, None),
        _ => return None,
    };
    Some(InventoryField { kind, unit })
}

pub fn inventory_source(scope: &str, source: &str) -> bool {
    match source {
        "wmi" | "win32" | "registry" | "demo" => true,
        "setupapi" | "cfgmgr32" | "pnp" => scope != "system",
        "dxgi" => matches!(scope, "display" | "monitor" | "gpu"),
        "firmware" | "smbios" => matches!(
            scope,
            "system" | "motherboard" | "cpu" | "memory" | "memory_module"
        ),
        "processor_power" => scope == "cpu",
        "memory_status" => scope == "memory",
        "power" | "battery" => matches!(scope, "system" | "battery" | "power"),
        "storage" | "smart" | "nvme" => matches!(scope, "disk" | "volume" | "storage"),
        "wlan" | "ip_helper" => matches!(scope, "wifi" | "network" | "ethernet"),
        _ => false,
    }
}

pub(super) fn number(value: &Scalar) -> Option<f64> {
    match value {
        Scalar::Unsigned(n) => Some(*n as f64),
        Scalar::Signed(n) => Some(*n as f64),
        Scalar::Number(n) if n.is_finite() => Some(*n),
        _ => None,
    }
}

pub(crate) fn inventory(entry: &InventoryEntry, scope: &str) -> Result<(), ReportError> {
    use ValueKind::*;
    let field = inventory_field(scope, &entry.key).ok_or(Invalid("inventory.key"))?;
    if !inventory_source(scope, &entry.source) {
        return Err(Invalid("inventory.source"));
    }
    if entry.unit.as_deref() != field.unit {
        return Err(Invalid("inventory.unit"));
    }
    if entry.value.is_none() != entry.reason.is_some() {
        return Err(Invalid("inventory.reason"));
    }
    let Some(value) = &entry.value else {
        return Ok(());
    };
    let valid = match (field.kind, value) {
        (Name, Scalar::Text(s)) => safe_text(s, MAX_NAME_CHARS),
        (Version, Scalar::Text(s)) => version(s),
        (Identifier, Scalar::Text(s)) => safe_text(s, MAX_ID_CHARS),
        (Flag, Scalar::Flag(_)) | (Count, Scalar::Unsigned(_)) => true,
        (Temperature, _) => number(value).is_some_and(|x| x >= -273.15),
        (Magnitude, _) => number(value).is_some_and(|x| x >= 0.0),
        // В NVME_HEALTH_INFO_LOG расход расчётного ресурса может
        // превышать 100 %. Код 255 означает «больше 254 %».
        (Percent, Scalar::Unsigned(n))
            if matches!(scope, "disk" | "storage")
                && entry.key == "wear_percent"
                && entry.source == "nvme" =>
        {
            *n <= 255
        }
        (Percent, _) => number(value).is_some_and(|x| (0.0..=100.0).contains(&x)),
        (Date, Scalar::Text(s)) => json::date(s),
        (Utc, Scalar::Text(s)) => json::utc(s),
        (Direction, Scalar::Text(s)) => matches!(s.as_str(), "charging" | "discharging" | "idle"),
        (Power, Scalar::Text(s)) => matches!(s.as_str(), "ac" | "battery"),
        _ => false,
    };
    if !valid {
        return Err(Invalid("inventory.value"));
    }
    Ok(())
}

fn dotted_address(text: &str) -> bool {
    fn groups(part: &str, required: usize, valid: impl Fn(&str) -> bool) -> bool {
        let mut count = 0;
        part.split('.').any(|group| {
            count = if valid(group) { count + 1 } else { 0 };
            count == required
        })
    }
    // У IPv4 группы десятичные, у MAC в записи XXXX.XXXX.XXXX шестнадцатеричные.
    text.split(|c: char| !c.is_ascii_digit() && c != '.')
        .any(|part| groups(part, 4, |g| g.len() <= 3 && g.parse::<u8>().is_ok()))
        || text
            .split(|c: char| !c.is_ascii_hexdigit() && c != '.')
            .any(|part| groups(part, 3, |g| g.len() == 4))
}

fn ipv6_component(mut part: &str) -> bool {
    // Двоеточие может отделять адрес от имени. Проверяем с каждой границы
    // не более 8 групп по 4 цифры с разделителями. Хвост IPv4 проверен отдельно.
    const MAX_IPV6: usize = 8 * 4 + 7;
    while let Some((_, next)) = part.split_once(':') {
        if part
            .match_indices(':')
            .skip(2)
            .map(|(i, _)| i)
            .chain([part.len()])
            .take_while(|&end| end <= MAX_IPV6)
            .any(|end| part[..end].parse::<std::net::Ipv6Addr>().is_ok())
        {
            return true;
        }
        part = next;
    }
    false
}

fn mac_component(part: &str, compact: bool) -> bool {
    let (mut octets, mut end) = (0, 0);
    for group in part.split(['-', ':']) {
        end += group.len();
        octets = if group.len() == 2 { octets + 1 } else { 0 };
        // Последняя группа GUID класса устройства тоже состоит из 12 знаков.
        if octets == 6
            || (compact
                && group.len() == 12
                && (end < 36 || uuid::Uuid::try_parse(&part[end - 36..end]).is_err()))
        {
            return true;
        }
        end += 1;
    }
    false
}

fn network_address(text: &str, compact: bool) -> bool {
    (text.contains('.') && dotted_address(text))
        || (text.contains(':')
            && text
                .split(|c: char| !c.is_ascii_hexdigit() && c != ':')
                .any(ipv6_component))
        || text
            .split(|c: char| !c.is_ascii_hexdigit() && !matches!(c, '-' | ':'))
            .any(|part| mac_component(part, compact))
}

fn plain_text(s: &str, limit: usize) -> bool {
    !s.is_empty()
        && s.chars().count() <= limit
        && !s.chars().any(char::is_control)
        && !s.contains('\\')
        && !s.contains("://")
}

pub(crate) fn safe_text(s: &str, limit: usize) -> bool {
    plain_text(s, limit) && !network_address(s, false)
}

pub(crate) fn device_name(s: &str) -> bool {
    plain_text(s, MAX_NAME_CHARS) && !network_address(s, true)
}

// Версии пакетов Windows могут состоять из четырёх небольших чисел через точку.
pub(crate) fn version(value: &str) -> bool {
    let numeric = value.strip_prefix(['v', 'V']).unwrap_or(value);
    plain_text(value, MAX_NAME_CHARS)
        && !value.contains('/')
        && (numeric
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
            || !network_address(value, false))
}

pub fn local_id(id: &str) -> bool {
    !id.is_empty()
        && id != "system"
        && id.len() <= MAX_ID_CHARS
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        && !network_address(id, true)
}

pub fn hardware_id(id: &str) -> bool {
    if let Some((bus, _)) = id.split_once('\\')
        && !matches!(
            bus.to_ascii_uppercase().as_str(),
            "PCI"
                | "ACPI"
                | "USB"
                | "USBSTOR"
                | "HID"
                | "HDAUDIO"
                | "INTELAUDIO"
                | "DISPLAY"
                | "MONITOR"
                | "SCSI"
                | "IDE"
                | "STORAGE"
                | "SD"
                | "BTH"
                | "BTHENUM"
                | "ROOT"
                | "SWD"
                | "PCIIDE"
                | "UEFI"
                | "I2C"
                | "VMBUS"
        )
    {
        return false;
    }
    !id.is_empty()
        && id.len() <= MAX_ID_CHARS
        && !network_address(id, true)
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-&*{}\\+".contains(&b))
        && id.matches('\\').count() <= 1
        && !id.starts_with('\\')
        && !id.ends_with('\\')
}

pub fn device_location(value: &str) -> bool {
    if !safe_text(value, MAX_ID_CHARS) || value.contains('/') {
        return false;
    }
    let Some(address) = value.strip_prefix("pci:") else {
        return true;
    };
    let mut parts = address.split(':').map(|s| s.parse().ok());
    let (Some(Some(bus)), Some(Some(device)), Some(Some(function))) =
        (parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    crate::telemetry::PciAddress::new(bus, device, function)
        .is_some_and(|pci| pci.to_string() == value)
}

pub fn check_device(id: CheckId, kind: &str) -> bool {
    use CheckId::*;
    match id {
        WifiConnection => kind == "wifi",
        EthernetLink => kind == "ethernet",
        BluetoothConnection => kind == "bluetooth",
        CameraPreview => kind == "camera",
        AudioLeft | AudioRight => matches!(kind, "audio" | "speaker" | "headphones"),
        MicrophoneLevel => kind == "microphone",
        KeyboardKeys => false,
        UsbData | UsbPower | UsbVideo => matches!(kind, "port" | "usb"),
        DisplayColors => matches!(kind, "display" | "monitor"),
        PointerMotion => matches!(kind, "pointer" | "mouse" | "touchpad"),
        TouchpadGestures => kind == "touchpad",
        PowerCharge | PowerWake => matches!(kind, "battery" | "power" | "port"),
        MemoryPattern => matches!(kind, "memory" | "memory_module"),
        StorageRead => matches!(kind, "storage" | "disk"),
        CpuCompute => kind == "cpu",
        GpuCompute => kind == "gpu",
    }
}

pub fn detail_keys(id: CheckId) -> &'static [&'static str] {
    use CheckId::*;
    match id {
        WifiConnection => &[
            "connected",
            "radio_on",
            "signal_percent",
            "rx_kbps",
            "tx_kbps",
            "networks_seen",
            "scan",
        ],
        CameraPreview => &["moving_frames", "width", "height", "fps"],
        AudioLeft | AudioRight => &["heard", "distortion", "mono"],
        MicrophoneLevel => &["reacts", "muted", "peak_percent"],
        KeyboardKeys => &[
            "layout",
            "passed",
            "failed",
            "stuck",
            "untested",
            "excluded",
            "extra",
            "unknown_seen",
        ],
        BluetoothConnection | EthernetLink | UsbData | UsbPower | UsbVideo => {
            &["location", "connected", "transfer_ok", "speed_mbps"]
        }
        DisplayColors | PointerMotion | TouchpadGestures | PowerCharge | PowerWake => {
            &["location", "passed", "failed"]
        }
        MemoryPattern | StorageRead | CpuCompute | GpuCompute => {
            &["tested_bytes", "verified_blocks", "errors", "duration_ms"]
        }
    }
}

pub fn manual_features(id: CheckId) -> &'static [&'static str] {
    use CheckId::*;
    match id {
        DisplayColors => &[
            "white", "black", "red", "green", "blue", "pixels", "flicker", "tilt", "external",
        ],
        PointerMotion => &[
            "motion",
            "left",
            "right",
            "middle",
            "drag",
            "scroll",
            "double_click",
        ],
        TouchpadGestures => &[
            "motion",
            "left",
            "right",
            "tap",
            "drag",
            "scroll",
            "zoom",
            "swipe",
            "dead_zones",
        ],
        PowerCharge => &["ac", "battery", "charging", "discharging", "usb_c"],
        PowerWake => &["sleep", "wake"],
        _ => &[],
    }
}

pub(super) fn check_fields(check: &Check) -> Result<(), ReportError> {
    use CheckId::*;
    let d = &check.details;
    let allowed = detail_keys(check.id);
    let details = serde_json::to_value(d).map_err(|_| Invalid("checks.details"))?;
    if details.as_object().is_none_or(|map| {
        map.keys()
            .any(|key| key != "reason" && !allowed.contains(&key.as_str()))
    }) {
        return Err(Invalid("checks.details"));
    }
    if check.id == KeyboardKeys {
        keyboard(check)?;
    } else {
        let mut seen = BTreeSet::new();
        let features = manual_features(check.id);
        for function in [&d.passed, &d.failed].into_iter().flatten().flatten() {
            if !features.contains(&function.as_str()) || !seen.insert(function) {
                return Err(Invalid("checks.details"));
            }
        }
    }
    if let Some(location) = &d.location {
        if location.chars().count() > MAX_DESCRIPTION_CHARS {
            return Err(Limit("checks.details.location"));
        }
        if !safe_text(location, MAX_DESCRIPTION_CHARS) {
            return Err(Invalid("checks.details.location"));
        }
    }
    for (field, value, max) in [
        ("checks.details.fps", d.fps, f64::MAX),
        ("checks.details.speed_mbps", d.speed_mbps, f64::MAX),
        ("checks.details.signal_percent", d.signal_percent, 100.0),
        ("checks.details.peak_percent", d.peak_percent, 100.0),
    ] {
        if value.is_some_and(|v| !(0.0..=max).contains(&v)) {
            return Err(Invalid(field));
        }
    }
    if d.networks_seen.is_some() && d.scan != Some(Scan::Complete) {
        return Err(Invalid("checks.details.networks_seen"));
    }
    if check.status == CheckStatus::Passed {
        let confirmed = match check.id {
            CameraPreview => d.moving_frames == Some(true) && check.method != Method::Automatic,
            AudioLeft | AudioRight => {
                d.mono != Some(true)
                    && d.distortion != Some(true)
                    && check.method != Method::Automatic
                    && matches!(
                        (check.id, d.heard),
                        (AudioLeft, Some(Heard::Left)) | (AudioRight, Some(Heard::Right))
                    )
            }
            MicrophoneLevel => {
                d.reacts == Some(true) && d.muted != Some(true) && check.method != Method::Automatic
            }
            _ => true,
        };
        if !confirmed {
            return Err(Invalid("checks.status"));
        }
    }
    Ok(())
}

pub const EVENT_KINDS: &[&str] = &[
    "device_added",
    "device_removed",
    "sample_missing",
    "sample_resumed",
    "power_change",
    "throttle_start",
    "throttle_end",
    "protection",
    "calculation_error",
    "phase_change",
    "workers_stopped",
    "stop_unconfirmed",
    "recording_limit",
];

pub const EVENT_CAUSES: &[&str] = &[
    "temperature",
    "sensor_lost",
    "device_lost",
    "worker_lost",
    "window_timeout",
    "calculation_error",
    "power_change",
    "sleep",
    "limit",
    "manual",
    "crash",
    "thermal",
    "power_limit",
    "current_limit",
    "denied",
    "timeout",
    "unsupported",
    "absent",
    "error",
    "unknown",
];

pub(super) fn event_fields(
    event: &ReportEvent,
    device: bool,
    channel: bool,
) -> Result<(), ReportError> {
    let kind = event.kind.as_str();
    if !EVENT_KINDS.contains(&kind) {
        return Err(Invalid("events.kind"));
    }
    let valid_target = match kind {
        "sample_missing" | "sample_resumed" => channel,
        "device_added" | "device_removed" => device,
        "throttle_start" | "throttle_end" => device || channel,
        _ => event.target.is_none() || device || channel,
    };
    if !valid_target {
        return Err(Invalid("events.target"));
    }
    if event
        .cause
        .as_ref()
        .is_some_and(|s| !EVENT_CAUSES.contains(&s.as_str()))
    {
        return Err(Invalid("events.cause"));
    }
    if let Some(value) = &event.value {
        let valid = match (kind, value) {
            ("power_change", Scalar::Text(s)) => matches!(s.as_str(), "ac" | "battery" | "unknown"),
            ("phase_change", Scalar::Text(s)) => {
                matches!(s.as_str(), "observe" | "idle" | "load" | "cooldown")
            }
            (_, Scalar::Flag(_)) => true,
            _ => number(value).is_some(),
        };
        if !valid {
            return Err(Invalid("events.value"));
        }
    }
    Ok(())
}
