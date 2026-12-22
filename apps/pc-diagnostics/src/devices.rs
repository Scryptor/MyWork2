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

mod registry;
pub use registry::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeviceFinding {
    Disconnected,
    NoDriver,
    StartFailed,
    RestartRequired,
    Disabled,
    ReportedFailure,
    SignatureUnverified,
    UnknownCode(u32),
    BasicDisplay,
    DriverBound,
    Unverified,
}

impl DeviceFinding {
    pub fn current_problem(self) -> bool {
        matches!(
            self,
            Self::NoDriver | Self::StartFailed | Self::ReportedFailure | Self::SignatureUnverified
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Disconnected => "Сейчас не подключено",
            Self::NoDriver => "Нет драйвера",
            Self::StartFailed => "Не удалось запустить",
            Self::RestartRequired => "Требуется перезагрузка",
            Self::Disabled => "Отключено",
            Self::ReportedFailure => "Устройство сообщило о сбое",
            Self::SignatureUnverified => "Подпись не проверена",
            Self::UnknownCode(_) => "Неизвестный код Windows",
            Self::BasicDisplay => "Базовый видеоадаптер Майкрософт · ограниченный режим",
            Self::DriverBound => "Драйвер установлен",
            Self::Unverified => "Нет сведений о драйвере",
        }
    }
}

pub fn classify_device(device: &Device) -> DeviceFinding {
    use DeviceFinding::*;
    if device.present == Some(false) {
        return Disconnected;
    }
    match device.problem_code {
        Some(10) => StartFailed,
        Some(14) => RestartRequired,
        Some(22) => Disabled,
        Some(28) => NoDriver,
        Some(43) => ReportedFailure,
        Some(45) => Disconnected,
        Some(52) => SignatureUnverified,
        Some(n) if n != 0 => UnknownCode(n),
        _ if device.kind == "gpu"
            && device
                .driver
                .as_ref()
                .is_some_and(|d| d.basic_display == Some(true)) =>
        {
            BasicDisplay
        }
        _ if device.driver.is_some() => DriverBound,
        _ => Unverified,
    }
}

/// Драйверы присоединяются к уже обнаруженным узлам по экземпляру Windows.
/// Совместимые пакеты не подтверждают назначение драйвера.
pub fn attach_drivers(rows: &mut [FoundDevice], drivers: Vec<(DeviceKey, Driver)>) {
    let mut by_key = std::collections::BTreeMap::new();
    for (key, driver) in drivers {
        let known = by_key.entry(key).or_insert_with(|| Some(driver.clone()));
        if known.as_ref() != Some(&driver) {
            *known = None;
        }
    }
    for row in rows {
        if row.device.problem_code != Some(28)
            && let Some(Some(driver)) = by_key.get(&row.key)
        {
            if let Some(current) = row.device.driver.as_mut() {
                if current.inf.is_some()
                    && driver.inf.is_some()
                    && !crate::inventory::same_package(current, driver)
                    || current
                        .version
                        .as_ref()
                        .zip(driver.version.as_ref())
                        .is_some_and(|(a, b)| a != b)
                {
                    continue;
                }
                current.provider = current.provider.take().or_else(|| driver.provider.clone());
                current.version = current.version.take().or_else(|| driver.version.clone());
                current.date = current.date.or(driver.date);
                current.inf = current.inf.take().or_else(|| driver.inf.clone());
                current.signature = driver.signature;
                current.signer = driver.signer.clone();
            } else {
                row.device.driver = Some(driver.clone());
            }
        }
    }
}
