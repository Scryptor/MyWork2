//! Окно выбирает только непрозрачный ключ из последнего списка сборщика.
//! Номер и серия нужны для отображения и независимой проверки соответствия.
use crate::Uuid;
use serde::Deserialize;
use thiserror::Error;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiskTarget {
    pub id: Uuid,
    pub number: u32,
    pub serial: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub healthy: Option<bool>,
    pub program: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Error)]
pub enum DiskError {
    #[error("Выбранный накопитель изменился или его нельзя однозначно определить")]
    Changed,
    #[error("Для пробы нужен исправный накопитель с доступным SMART")]
    Health,
    #[error("Нельзя проверять носитель программы или отчётов. Проверьте расположение папки")]
    Medium,
    #[error("Сначала остановите нагрузку и дождитесь завершения исполнителей")]
    Busy,
    #[error("Сборщик занят. Дождитесь окончания опроса и обновите список")]
    InUse,
    #[error("Сборщик недоступен. Повторите запрос доступа")]
    Disconnected,
    #[error("Остановка чтения не подтверждена. Проверки диска и нагрузка заблокированы")]
    Unconfirmed,
}

fn serial_key(serial: &str) -> Option<String> {
    if serial.len() > 128 || !serial.bytes().all(|c| (32..=126).contains(&c)) {
        return None;
    }
    let key = serial
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_uppercase();
    if matches!(
        key.as_str(),
        "" | "UNKNOWN"
            | "NA"
            | "NONE"
            | "NULL"
            | "TOBEFILLEDBYOEM"
            | "DEFAULTSTRING"
            | "SERIALNUMBER"
            | "NOTSPECIFIED"
            | "NOTAVAILABLE"
    ) || key.bytes().all(|b| b == b'0')
        || key.bytes().all(|b| b == b'F')
    {
        return None;
    }
    Some(key)
}

pub fn choose_disk<'a>(
    targets: &'a [DiskTarget],
    id: Uuid,
    reports: Option<&[u32]>,
    busy: bool,
) -> Result<&'a DiskTarget, DiskError> {
    if busy {
        return Err(DiskError::Busy);
    }
    let disk = targets
        .iter()
        .find(|d| d.id == id)
        .ok_or(DiskError::Changed)?;
    let key = serial_key(&disk.serial).ok_or(DiskError::Changed)?;
    if id.get_version_num() != 4
        || targets
            .iter()
            .filter(|d| {
                d.id == id
                    || d.number == disk.number
                    || serial_key(&d.serial).as_ref() == Some(&key)
            })
            .count()
            != 1
    {
        return Err(DiskError::Changed);
    }
    if disk.healthy != Some(true) {
        return Err(DiskError::Health);
    }
    if disk.program || reports.is_none_or(|numbers| numbers.contains(&disk.number)) {
        return Err(DiskError::Medium);
    }
    Ok(disk)
}

use crate::telemetry::{MAX_FRAME, ProbeError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskCommand {
    List,
    Begin(Uuid),
    Progress(Uuid),
    Cancel(Uuid),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiskCode {
    Running,
    Complete,
    Changed,
    Cancelled,
    Denied,
    Error,
    Timeout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiskResult {
    pub id: Uuid,
    pub code: DiskCode,
    pub bytes: u64,
    pub duration_ms: u64,
}

impl DiskCommand {
    fn fields(self) -> (&'static str, Option<Uuid>) {
        match self {
            Self::List => ("disk_list", None),
            Self::Begin(id) => ("disk_begin", Some(id)),
            Self::Progress(id) => ("disk_progress", Some(id)),
            Self::Cancel(id) => ("disk_cancel", Some(id)),
        }
    }

    pub fn encode(self, session: Uuid, seq: u64) -> Result<Vec<u8>, ProbeError> {
        #[derive(serde::Serialize)]
        struct Request {
            version: u32,
            session: Uuid,
            seq: u64,
            command: &'static str,
            #[serde(skip_serializing_if = "Option::is_none")]
            disk: Option<Uuid>,
        }
        let (command, disk) = self.fields();
        if disk.is_some_and(|id| id.get_version_num() != 4) {
            return Err(ProbeError::Invalid);
        }
        serde_json::to_vec(&Request {
            version: 1,
            session,
            seq,
            command,
            disk,
        })
        .map_err(|_| ProbeError::Invalid)
    }

    pub fn result(self, session: Uuid, seq: u64, bytes: &[u8]) -> Result<DiskResult, ProbeError> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Response {
            version: u32,
            session: Uuid,
            seq: u64,
            command: String,
            result: DiskResult,
        }
        if bytes.len() > MAX_FRAME {
            return Err(ProbeError::Invalid);
        }
        let reply: Response = serde_json::from_slice(bytes).map_err(|_| ProbeError::Invalid)?;
        if reply.session != session {
            return Err(ProbeError::Session);
        }
        if reply.seq != seq {
            return Err(ProbeError::Replay);
        }
        let (command, disk) = self.fields();
        let result = reply.result;
        if reply.version != 1
            || reply.command != command
            || disk != Some(result.id)
            || result.bytes > 16 * 1024 * 1024
            || result.code == DiskCode::Complete
                && (result.bytes != 16 * 1024 * 1024 || result.duration_ms > 5000)
            || matches!(result.code, DiskCode::Changed | DiskCode::Denied) && result.bytes != 0
        {
            return Err(ProbeError::Invalid);
        }
        Ok(result)
    }
}

pub fn disk_list(session: Uuid, seq: u64, bytes: &[u8]) -> Result<Vec<DiskTarget>, ProbeError> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Response {
        version: u32,
        session: Uuid,
        seq: u64,
        command: String,
        targets: Vec<DiskTarget>,
    }
    if bytes.len() > MAX_FRAME {
        return Err(ProbeError::Invalid);
    }
    let reply: Response = serde_json::from_slice(bytes).map_err(|_| ProbeError::Invalid)?;
    if reply.session != session {
        return Err(ProbeError::Session);
    }
    if reply.seq != seq {
        return Err(ProbeError::Replay);
    }
    if reply.version != 1
        || reply.command != "disk_list"
        || reply.targets.len() > 256
        || reply.targets.iter().enumerate().any(|(i, d)| {
            d.id.get_version_num() != 4
                || d.serial.len() > 128
                || !d.serial.bytes().all(|c| (32..=126).contains(&c))
                || reply.targets[..i].iter().any(|p| p.id == d.id)
        })
    {
        return Err(ProbeError::Invalid);
    }
    Ok(reply.targets)
}

/// Перечень всех физических носителей тома (VOLUME_DISK_EXTENTS, Windows x64).
pub fn volume_disks(data: &[u8]) -> Option<Vec<u32>> {
    let count = u32::from_le_bytes(data.get(..4)?.try_into().ok()?) as usize;
    if !(1..=256).contains(&count) {
        return None;
    }
    data.get(8..8 + 24 * count)?
        .chunks_exact(24)
        .map(|row| {
            let offset = i64::from_le_bytes(row[8..16].try_into().ok()?);
            let length = i64::from_le_bytes(row[16..24].try_into().ok()?);
            if offset < 0 || length <= 0 || offset.checked_add(length).is_none() {
                return None;
            }
            Some(u32::from_le_bytes(row[..4].try_into().ok()?))
        })
        .collect()
}

pub struct DiskOperation {
    id: Uuid,
    last: Option<DiskResult>,
    cancelled: bool,
}

impl DiskOperation {
    pub fn new(id: Uuid) -> Self {
        Self {
            id,
            last: None,
            cancelled: false,
        }
    }

    pub fn next(
        &mut self,
        cancel: bool,
        elapsed_ms: u64,
    ) -> Result<Option<DiskCommand>, DiskError> {
        if self.last.is_none() {
            if self.cancelled {
                return Err(DiskError::Changed);
            }
            self.cancelled = cancel;
            return Ok((!cancel).then_some(DiskCommand::Begin(self.id)));
        }
        if self.last.is_some_and(|r| r.code != DiskCode::Running) {
            return Ok(None);
        }
        // У сборщика отдельный таймер. Даже при зависшем драйвере окно
        // дождётся ответа об остановке или заблокирует повтор.
        if elapsed_ms >= 7500 {
            return Err(DiskError::Unconfirmed);
        }
        if cancel && !self.cancelled {
            self.cancelled = true;
            return Ok(Some(DiskCommand::Cancel(self.id)));
        }
        Ok(Some(DiskCommand::Progress(self.id)))
    }

    pub fn update(&mut self, result: DiskResult) -> Result<(), ProbeError> {
        if result.id != self.id
            || self.last.is_some_and(|last| {
                last.code != DiskCode::Running
                    || result.bytes < last.bytes
                    || result.code == DiskCode::Running && result.duration_ms < last.duration_ms
            })
        {
            return Err(ProbeError::Invalid);
        }
        self.last = Some(result);
        Ok(())
    }

    pub fn result(&self) -> Option<DiskResult> {
        self.last
    }
}
