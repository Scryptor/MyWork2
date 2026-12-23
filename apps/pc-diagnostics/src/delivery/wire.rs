//! Протокол локальной доставки. Все реквизиты заказа передаёт отправитель.
//! Ни одно сообщение не содержит внутренних ключей базы, адреса файла и сессии сотрудника.
use super::{Receipt, ReceiptStatus, intent};
use crate::{Baseline, FORMAT_VERSION, Order, Stage, Uuid, report::MAX_ARCHIVE_BYTES};
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub const OFFER: &str = "/pc-diagnostics/v1/offer";
pub const UPLOAD: &str = "/pc-diagnostics/v1/upload";
pub const STATUS: &str = "/pc-diagnostics/v1/status";
pub const GRANT_HEADER: &str = "x-mw-diagnostic-grant";
pub const GRANT_TTL: Duration = Duration::from_secs(120);
pub const MAX_METADATA: usize = 4096;
pub const MAX_UPLOAD: usize = 4 + MAX_METADATA + MAX_ARCHIVE_BYTES;

fn uuid_v4(id: Uuid) -> bool {
    id.get_variant() == uuid::Variant::RFC4122 && id.get_version_num() == 4
}

/// Запрос поддержки формата до передачи каких-либо сведений об осмотре.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    pub protocol: u16,
    pub format: u32,
}

impl Offer {
    pub const fn current() -> Self {
        Self {
            protocol: 1,
            format: FORMAT_VERSION,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub offer: Offer,
    pub id: Uuid,
}

impl Grant {
    pub fn valid(&self) -> bool {
        self.offer == Offer::current() && uuid_v4(self.id)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Descriptor {
    pub key: Baseline,
    pub stage: Stage,
    pub sha256: [u8; 32],
    pub target_order: Order,
}

impl Descriptor {
    pub fn valid(&self) -> bool {
        uuid_v4(self.key.report_id)
            && (1..=i32::MAX as u32).contains(&self.key.revision)
            && intent::valid_order(&self.target_order)
            && !matches!(&self.target_order,Order::Barcode(value) if value.trim().is_empty())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Submission {
    pub offer: Offer,
    pub report: Descriptor,
    pub size: u64,
}

impl Submission {
    pub fn check(&self) -> Result<(), Rejection> {
        if self.offer != Offer::current() {
            return Err(Rejection::Version);
        }
        if !self.report.valid() || !(1..=MAX_ARCHIVE_BYTES as u64).contains(&self.size) {
            return Err(Rejection::Intent);
        }
        Ok(())
    }

    /// Отдельный короткий блок перед исходными байтами. Длина JSON в сетевом порядке.
    pub fn prefix(&self) -> Result<Vec<u8>, Rejection> {
        self.check()?;
        let data = serde_json::to_vec(self).map_err(|_| Rejection::Intent)?;
        if data.len() > MAX_METADATA {
            return Err(Rejection::Intent);
        }
        let mut prefix = Vec::with_capacity(data.len() + 4);
        prefix.extend_from_slice(&(data.len() as u32).to_be_bytes());
        prefix.extend_from_slice(&data);
        Ok(prefix)
    }
}

/// Длина всего сообщения дополнительно ограничивается при чтении тела HTTP.
pub fn unpack(body: &[u8]) -> Result<(Submission, &[u8]), Rejection> {
    if body.len() > MAX_UPLOAD {
        return Err(Rejection::Intent);
    }
    let (length, rest) = body.split_first_chunk::<4>().ok_or(Rejection::Intent)?;
    let len = u32::from_be_bytes(*length) as usize;
    if !(1..=MAX_METADATA).contains(&len) {
        return Err(Rejection::Intent);
    }
    let (metadata, archive) = rest.split_at_checked(len).ok_or(Rejection::Intent)?;
    let submission: Submission = serde_json::from_slice(metadata).map_err(|_| Rejection::Intent)?;
    submission.check()?;
    if archive.len() as u64 != submission.size {
        return Err(Rejection::Intent);
    }
    Ok((submission, archive))
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proof {
    pub offer: Offer,
    pub id: Uuid,
    pub report: Descriptor,
}

impl Proof {
    pub fn valid(&self) -> bool {
        self.offer == Offer::current() && uuid_v4(self.id) && self.report.valid()
    }
}

impl Receipt {
    pub fn proof(&self) -> Proof {
        Proof {
            offer: Offer::current(),
            id: self.id,
            report: Descriptor {
                key: self.key,
                stage: self.stage,
                sha256: self.sha256,
                target_order: self.target_order.clone(),
            },
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub offer: Offer,
    pub id: Uuid,
    pub report: Descriptor,
    pub status: ReceiptStatus,
}

impl Reply {
    pub fn proof(&self) -> Proof {
        Proof {
            offer: self.offer,
            id: self.id,
            report: self.report.clone(),
        }
    }
}

/// Ответы содержат только закрытый набор кодов без текста из БД и внутренних ошибок.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rejection {
    Version,
    Intent,
    Archive,
    ContentConflict,
    OrderConflict,
    Full,
    Busy,
    Denied,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Failure {
    pub error: Rejection,
}
