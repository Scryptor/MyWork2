use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Ссылка внутри одного отчёта. Не используется для сопоставления разных осмотров.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DeviceId(String);

impl DeviceId {
    pub(crate) fn local(report_id: Uuid, index: usize) -> Self {
        Self(format!("d{}_{index}", report_id.simple()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Signature {
    Signed,
    Unsigned,
    Invalid,
    Unknown,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Driver {
    #[serde(deserialize_with = "Option::deserialize")]
    pub provider: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub version: Option<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub date: Option<NaiveDate>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub inf: Option<String>,
    pub signature: Signature,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installed_at: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub basic_display: Option<bool>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    #[default]
    Detected,
    Manual,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    pub id: DeviceId,
    pub kind: String,
    pub name: String,
    #[serde(deserialize_with = "Option::deserialize")]
    pub present: Option<bool>,
    pub hardware_ids: Vec<String>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub driver: Option<Driver>,
    #[serde(deserialize_with = "Option::deserialize")]
    pub problem_code: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<DeviceId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bus: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub compatible_ids: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub local_packages: Vec<Driver>,
    #[serde(default)]
    pub origin: Origin,
}

impl Device {
    pub(crate) fn detected(id: DeviceId, kind: String, name: String) -> Self {
        Self {
            id,
            kind,
            name,
            present: Some(true),
            hardware_ids: Vec::new(),
            driver: None,
            problem_code: None,
            parent: None,
            bus: None,
            compatible_ids: Vec::new(),
            service: None,
            started: None,
            location: None,
            local_packages: Vec::new(),
            origin: Origin::Detected,
        }
    }
}
