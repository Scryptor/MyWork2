//! Типы версии 1. Состав и взаимные связи полей проверяет кодек отчёта.
//! У обязательных nullable-полей отсутствие ключа отличается от явного null.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::devices::{Device, DeviceId};

pub const FORMAT_VERSION: u32 = 1;
pub const MAX_DEVICES: usize = 2048;
pub const MAX_CHECKS: usize = 4096;
pub const MAX_CHANNELS: usize = 128;
pub const MAX_NAME_CHARS: usize = 256;
pub const MAX_NOTE_CHARS: usize = 2000;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Before,
    After,
    Standalone,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Order {
    Number(String),
    Barcode(String),
}

impl Order {
    pub fn is_valid(&self) -> bool {
        match self {
            Self::Number(value) => {
                !value.starts_with('0')
                    && value.bytes().all(|c| c.is_ascii_digit())
                    && value.parse::<i64>().is_ok()
            }
            Self::Barcode(value) => {
                !value.is_empty()
                    && value.chars().count() <= 128
                    && !value.chars().any(char::is_control)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Baseline {
    pub report_id: Uuid,
    pub revision: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Running,
    Completed,
    Interrupted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterruptReason {
    Crash,
    Manual,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CollectionMode {
    Selected,
    Full,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    System,
    Pnp,
    Storage,
    Power,
    Events,
    Sensors,
    Network,
}

impl Group {
    pub const ALL: [Group; 7] = [
        Self::System,
        Self::Pnp,
        Self::Storage,
        Self::Power,
        Self::Events,
        Self::Sensors,
        Self::Network,
    ];
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupState {
    NotRequested,
    Pending,
    Running,
    Complete,
    Partial,
    Denied,
    Unsupported,
    Timeout,
    Error,
    Interrupted,
}

impl GroupState {
    pub fn waiting(self) -> bool {
        matches!(self, Self::Pending | Self::Running)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Collection {
    pub mode: CollectionMode,
    #[serde(deserialize_with = "Option::deserialize")]
    pub auto_at_ms: Option<u64>,
    pub groups: BTreeMap<Group, GroupState>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Machine {
    #[serde(deserialize_with = "Option::deserialize")]
    pub model: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub serial: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Period {
    Prior,
    Current,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryKind {
    Whea,
    DisplayReset,
    Disk,
    UnexpectedRestart,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryEntry {
    pub period: Period,
    pub kind: HistoryKind,
    pub code: u32,
    pub last_at: DateTime<Utc>,
    pub count: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Scalar {
    Text(String),
    Flag(bool),
    Unsigned(u64),
    Signed(i64),
    Number(f64),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MissingReason {
    Unsupported,
    Denied,
    Absent,
    Timeout,
    Error,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InventoryEntry {
    pub scope: String,
    pub key: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub value: Option<Scalar>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub unit: Option<String>,
    pub source: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub reason: Option<MissingReason>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum CheckId {
    #[serde(rename = "wifi.connection")]
    WifiConnection,
    #[serde(rename = "camera.preview")]
    CameraPreview,
    #[serde(rename = "audio.left")]
    AudioLeft,
    #[serde(rename = "audio.right")]
    AudioRight,
    #[serde(rename = "microphone.level")]
    MicrophoneLevel,
    #[serde(rename = "keyboard.keys")]
    KeyboardKeys,
    #[serde(rename = "bluetooth.connection")]
    BluetoothConnection,
    #[serde(rename = "ethernet.link")]
    EthernetLink,
    #[serde(rename = "usb.data")]
    UsbData,
    #[serde(rename = "usb.power")]
    UsbPower,
    #[serde(rename = "usb.video")]
    UsbVideo,
    #[serde(rename = "display.colors")]
    DisplayColors,
    #[serde(rename = "pointer.motion")]
    PointerMotion,
    #[serde(rename = "touchpad.gestures")]
    TouchpadGestures,
    #[serde(rename = "power.charge")]
    PowerCharge,
    #[serde(rename = "power.wake")]
    PowerWake,
    #[serde(rename = "memory.pattern")]
    MemoryPattern,
    #[serde(rename = "storage.read")]
    StorageRead,
    #[serde(rename = "cpu.compute")]
    CpuCompute,
    #[serde(rename = "gpu.compute")]
    GpuCompute,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    Automatic,
    Manual,
    Assisted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Passed,
    Failed,
    Observed,
    NoDriver,
    Disabled,
    NotDetected,
    Denied,
    Busy,
    Unavailable,
    Pending,
    Running,
    Skipped,
    NotApplicable,
    Error,
    Interrupted,
}

impl CheckStatus {
    pub fn unfinished(self) -> bool {
        matches!(self, Self::Pending | Self::Running)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckReason {
    Denied,
    Absent,
    Unsupported,
    Timeout,
    DeviceLost,
    Error,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scan {
    NotNeeded,
    Complete,
    Denied,
    Timeout,
    Error,
    Unavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Heard {
    Left,
    Right,
    Both,
    None,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    Full104,
    Compact87,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtraKeyResult {
    Observed,
    Passed,
    Failed,
    Stuck,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtraKey {
    pub id: String,
    pub result: ExtraKeyResult,
}

/// В файле допускаются только именованные результаты, без произвольных данных устройства.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckDetails {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<CheckReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connected: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radio_on: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signal_percent: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rx_kbps: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tx_kbps: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub networks_seen: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scan: Option<Scan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moving_frames: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fps: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heard: Option<Heard>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distortion: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mono: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reacts: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peak_percent: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout: Option<Layout>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub passed: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stuck: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub untested: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excluded: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra: Option<Vec<ExtraKey>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unknown_seen: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transfer_ok: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed_mbps: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tested_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verified_blocks: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub errors: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub id: CheckId,
    #[serde(deserialize_with = "Option::deserialize")]
    pub device: Option<DeviceId>,
    pub attempt: u32,
    pub method: Method,
    pub status: CheckStatus,
    pub at_ms: u64,
    pub details: CheckDetails,
    pub note: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunMode {
    None,
    Monitor,
    Stress,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    NotStarted,
    Running,
    Completed,
    Stopped,
    Protected,
    Interrupted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    Manual,
    Temperature,
    SensorLost,
    DeviceLost,
    WorkerLost,
    WindowTimeout,
    CalculationError,
    PowerChange,
    Sleep,
    Limit,
    Crash,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Power {
    Ac,
    Battery,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhaseKind {
    Observe,
    Idle,
    Load,
    Cooldown,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Phase {
    pub phase: PhaseKind,
    pub start_ms: u64,
    #[serde(deserialize_with = "Option::deserialize")]
    pub end_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Workload {
    Cpu,
    Gpu,
    Memory,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitSource {
    Device,
    ManufacturerSpec,
    Simulator,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limit {
    pub channel: String,
    #[serde(rename = "max_degC")]
    pub max_degc: f64,
    pub source: LimitSource,
    pub rule: String,
}

/// Желание мастера, без старых температурных пределов и без допуска к работе.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProfileRequest {
    pub algorithm: String,
    pub targets: Vec<DeviceId>,
    pub requested: Vec<Workload>,
    pub idle_s: u32,
    pub load_s: u32,
    pub cooldown_s: u32,
}

impl ProfileRequest {
    pub fn into_profile(self) -> Profile {
        Profile {
            algorithm: self.algorithm,
            targets: self.targets,
            requested: self.requested,
            idle_s: self.idle_s,
            load_s: self.load_s,
            cooldown_s: self.cooldown_s,
            started: Vec::new(),
            threads: 0,
            memory_bytes: 0,
            limits: Vec::new(),
        }
    }
}

/// Запись параметров уже начатого прогона. По ней нельзя запустить исполнителя.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub algorithm: String,
    pub targets: Vec<DeviceId>,
    pub requested: Vec<Workload>,
    pub started: Vec<Workload>,
    pub threads: u32,
    pub memory_bytes: u64,
    pub idle_s: u32,
    pub load_s: u32,
    pub cooldown_s: u32,
    pub limits: Vec<Limit>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Run {
    pub mode: RunMode,
    pub state: RunState,
    #[serde(deserialize_with = "Option::deserialize")]
    pub stop_reason: Option<StopReason>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub stopped_at_ms: Option<u64>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub profile: Option<Profile>,
    pub power: Power,
    pub phases: Vec<Phase>,
}

impl Default for Run {
    fn default() -> Self {
        Self {
            mode: RunMode::None,
            state: RunState::NotStarted,
            stop_reason: None,
            stopped_at_ms: None,
            profile: None,
            power: Power::Unknown,
            phases: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    #[serde(rename = "degC")]
    DegC,
    Rpm,
    #[serde(rename = "MHz")]
    Mhz,
    #[serde(rename = "W")]
    Watts,
    #[serde(rename = "V")]
    Volts,
    Percent,
    Bytes,
    OpsPerS,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Channel {
    pub id: String,
    pub device: DeviceId,
    pub metric: String,
    pub unit: Unit,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub t_ms: u64,
    pub values: Vec<Option<f64>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReportEvent {
    pub at_ms: u64,
    pub kind: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Scalar>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub format_version: u32,
    pub app_version: String,
    pub report_id: Uuid,
    pub revision: u32,
    #[serde(deserialize_with = "Option::deserialize")]
    pub baseline: Option<Baseline>,
    pub stage: Stage,
    #[serde(deserialize_with = "Option::deserialize")]
    pub order: Option<Order>,
    pub started_at: DateTime<Utc>,
    pub captured_at: DateTime<Utc>,
    pub elapsed_ms: u64,
    pub state: State,
    #[serde(deserialize_with = "Option::deserialize")]
    pub stop_reason: Option<InterruptReason>,
    pub collection: Collection,
    pub history: Vec<HistoryEntry>,
    pub machine: Machine,
    pub inventory: Vec<InventoryEntry>,
    pub devices: Vec<Device>,
    pub checks: Vec<Check>,
    pub run: Run,
    pub channels: Vec<Channel>,
    pub events: Vec<ReportEvent>,
    pub note: String,
    /// Отдельный поток samples.ndjson. Не входит в report.json.
    #[serde(skip)]
    pub samples: Vec<Sample>,
}

impl Report {
    /// Вывод о работоспособности и последняя попытка могут относиться к разным повторам.
    pub fn last_confirmed(&self, id: CheckId, device: Option<&DeviceId>) -> Option<&Check> {
        self.checks
            .iter()
            .filter(|check| {
                check.id == id
                    && check.device.as_ref() == device
                    && matches!(check.status, CheckStatus::Passed | CheckStatus::Failed)
            })
            .max_by_key(|check| check.attempt)
    }
}
