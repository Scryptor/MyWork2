//! Единственная граница формата JSON между интерфейсом и ProbeHost.
//! Устройство, единицы и название источника всегда определяет клиент.
use super::{Metric, ProbeError, ReadingStatus, SampleBatch};
use crate::{DeviceId, Uuid};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_FRAME: usize = 256 * 1024;
const VERSION: u32 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    Capabilities,
    Read,
    Stop,
}

#[derive(Serialize)]
struct Request {
    version: u32,
    session: Uuid,
    seq: u64,
    command: Command,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    version: u32,
    session: Uuid,
    seq: u64,
    command: Command,
    readings: Vec<WireReading>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireReading {
    metric: Metric,
    #[serde(deserialize_with = "Option::deserialize")]
    value: Option<f64>,
    status: ReadingStatus,
    #[serde(deserialize_with = "Option::deserialize")]
    sample_id: Option<u64>,
    #[serde(deserialize_with = "Option::deserialize")]
    age_ms: Option<u64>,
}

pub fn encode_command(session: Uuid, seq: u64, command: Command) -> Result<Vec<u8>, ProbeError> {
    serde_json::to_vec(&Request {
        version: VERSION,
        session,
        seq,
        command,
    })
    .map_err(|_| ProbeError::Invalid)
}

pub fn decode_response(
    bytes: &[u8],
    session: Uuid,
    seq: u64,
    command: Command,
    cpu: Option<&DeviceId>,
) -> Result<SampleBatch, ProbeError> {
    if bytes.is_empty() || bytes.len() > MAX_FRAME {
        return Err(ProbeError::Invalid);
    }
    let body: Response = serde_json::from_slice(bytes).map_err(|_| ProbeError::Invalid)?;
    if body.version != VERSION || body.command != command {
        return Err(ProbeError::Invalid);
    }
    if body.session != session {
        return Err(ProbeError::Session);
    }
    if body.seq != seq {
        return Err(ProbeError::Replay);
    }
    if (command == Command::Read) == body.readings.is_empty() {
        return Err(ProbeError::Invalid);
    }
    let mut readings = Vec::new();
    let mut sources = BTreeSet::new();
    for r in body.readings {
        let device = cpu.ok_or(ProbeError::Invalid)?;
        // Допущены только два независимых, непроверенных на стенде источника CPU.
        // Не принимаем от них подтверждение свежести даже при наличии метки.
        if !matches!(
            r.metric,
            Metric::CpuMeanFrequency
                | Metric::CpuTemperature
                | Metric::PackageTemperature
                | Metric::TdieTemperature
                | Metric::TctlTdieTemperature
        ) || !sources.insert(r.metric.source())
            || r.sample_id.is_some()
            || r.age_ms.is_some()
        {
            return Err(ProbeError::Invalid);
        }
        let observation = match (r.status, r.value) {
            (ReadingStatus::DisplayOnly, Some(v))
                if v.is_finite()
                    && r.metric != Metric::CpuTemperature
                    && (r.metric != Metric::CpuMeanFrequency || v > 0.0) =>
            {
                r.metric.display(v)
            }
            (
                ReadingStatus::Absent
                | ReadingStatus::Denied
                | ReadingStatus::Error
                | ReadingStatus::Unsupported
                | ReadingStatus::Timeout
                | ReadingStatus::NoDriver
                | ReadingStatus::Unverified
                | ReadingStatus::Ambiguous,
                None,
            ) => r.metric.unavailable(r.status),
            _ => return Err(ProbeError::Invalid),
        };
        readings.push(observation.bind(device));
    }
    Ok(SampleBatch {
        session,
        seq,
        readings,
    })
}

pub fn check_peer(
    expected_pid: u32,
    alive: bool,
    session: u32,
    actual_pid: u32,
    client_session: u32,
) -> Result<(), ProbeError> {
    if !alive || expected_pid == 0 || expected_pid != actual_pid || client_session != session {
        return Err(ProbeError::Peer);
    }
    Ok(())
}

pub fn frame_size(header: [u8; 4]) -> Result<usize, ProbeError> {
    let n = u32::from_le_bytes(header) as usize;
    (1..=MAX_FRAME)
        .contains(&n)
        .then_some(n)
        .ok_or(ProbeError::Invalid)
}

/// Страница read выбирает только одно из фиксированных защищённых свойств.
/// В запросе нет пути, имени узла, поля, команды запуска или строки WMI.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum ProtectedField {
    SecureBoot = 0,
    Tpm = 1,
    DiskProtection = 2,
}

impl ProtectedField {
    pub const ALL: [Self; 3] = [Self::SecureBoot, Self::Tpm, Self::DiskProtection];
    pub fn key(self) -> &'static str {
        match self {
            Self::SecureBoot => "secure_boot",
            Self::Tpm => "tpm",
            Self::DiskProtection => "disk_protection",
        }
    }
}

#[derive(Serialize)]
struct PageRequest {
    version: u32,
    session: Uuid,
    seq: u64,
    command: Command,
    page: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PageResponse {
    version: u32,
    session: Uuid,
    seq: u64,
    command: Command,
    page: u8,
    more: bool,
    key: ProtectedField,
    #[serde(deserialize_with = "Option::deserialize")]
    value: Option<bool>,
    status: PropertyStatus,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum PropertyStatus {
    Known,
    Absent,
    Denied,
    Error,
    Timeout,
    Unsupported,
}

pub fn encode_inventory_page(
    session: Uuid,
    seq: u64,
    field: ProtectedField,
) -> Result<Vec<u8>, ProbeError> {
    serde_json::to_vec(&PageRequest {
        version: VERSION,
        session,
        seq,
        command: Command::Read,
        page: field as u8,
    })
    .map_err(|_| ProbeError::Invalid)
}

pub fn decode_inventory_page(
    bytes: &[u8],
    session: Uuid,
    seq: u64,
    field: ProtectedField,
) -> Result<Result<bool, crate::MissingReason>, ProbeError> {
    use crate::MissingReason as Reason;
    if bytes.is_empty() || bytes.len() > MAX_FRAME {
        return Err(ProbeError::Invalid);
    }
    let page: PageResponse = serde_json::from_slice(bytes).map_err(|_| ProbeError::Invalid)?;
    if page.session != session {
        return Err(ProbeError::Session);
    }
    if page.seq != seq {
        return Err(ProbeError::Replay);
    }
    if page.version != VERSION
        || page.command != Command::Read
        || page.key != field
        || page.page != field as u8
        || page.more != (field as usize + 1 < ProtectedField::ALL.len())
    {
        return Err(ProbeError::Invalid);
    }
    Ok(match (page.status, page.value) {
        (PropertyStatus::Known, Some(v)) => Ok(v),
        (PropertyStatus::Absent, None) => Err(Reason::Absent),
        (PropertyStatus::Denied, None) => Err(Reason::Denied),
        (PropertyStatus::Error, None) => Err(Reason::Error),
        (PropertyStatus::Timeout, None) => Err(Reason::Timeout),
        (PropertyStatus::Unsupported, None) => Err(Reason::Unsupported),
        _ => return Err(ProbeError::Invalid),
    })
}
