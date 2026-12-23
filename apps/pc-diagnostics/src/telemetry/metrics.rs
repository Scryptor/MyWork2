use super::{Reading, ReadingStatus};
use crate::{Channel, DeviceId, Unit};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    CpuUsage,
    CpuMeanFrequency,
    CpuTemperature,
    PackageTemperature,
    TdieTemperature,
    TctlTdieTemperature,
    WmiCpuTemperature,
    WmiPackageTemperature,
    WmiTdieTemperature,
    WmiTctlTdieTemperature,
    MemoryUsage,
    MemoryUsed,
    MemoryAvailable,
    GpuTemperature,
    GpuFan,
    GpuMemoryFrequency,
    GpuPower,
    GpuUsage,
    GpuDedicatedUsed,
    GpuSharedUsed,
    GpuEngine0Frequency,
    GpuEngine0Voltage,
    StorageTemperature,
}

impl Metric {
    pub const ALL: [Self; 23] = [
        Self::CpuUsage,
        Self::CpuMeanFrequency,
        Self::CpuTemperature,
        Self::PackageTemperature,
        Self::TdieTemperature,
        Self::TctlTdieTemperature,
        Self::WmiCpuTemperature,
        Self::WmiPackageTemperature,
        Self::WmiTdieTemperature,
        Self::WmiTctlTdieTemperature,
        Self::MemoryUsage,
        Self::MemoryUsed,
        Self::MemoryAvailable,
        Self::GpuTemperature,
        Self::GpuFan,
        Self::GpuMemoryFrequency,
        Self::GpuPower,
        Self::GpuUsage,
        Self::GpuDedicatedUsed,
        Self::GpuSharedUsed,
        Self::GpuEngine0Frequency,
        Self::GpuEngine0Voltage,
        Self::StorageTemperature,
    ];

    pub fn from_channel(channel: &Channel) -> Option<Self> {
        Self::ALL.into_iter().find(|m| {
            m.key() == channel.metric && m.unit() == channel.unit && m.source() == channel.source
        })
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::GpuUsage => "gpu_usage",
            Self::GpuDedicatedUsed => "gpu_dedicated_used",
            Self::GpuSharedUsed => "gpu_shared_used",
            Self::GpuEngine0Frequency => "gpu_engine0_frequency",
            Self::GpuEngine0Voltage => "gpu_engine0_voltage",
            Self::StorageTemperature => "storage_temperature",
            Self::CpuUsage => "cpu_usage",
            Self::CpuMeanFrequency => "cpu_mean_frequency",
            Self::CpuTemperature | Self::WmiCpuTemperature => "cpu_temperature",
            Self::PackageTemperature | Self::WmiPackageTemperature => "package_temperature",
            Self::TdieTemperature | Self::WmiTdieTemperature => "tdie_temperature",
            Self::TctlTdieTemperature | Self::WmiTctlTdieTemperature => "tctl_tdie_temperature",
            Self::MemoryUsage => "memory_usage",
            Self::MemoryUsed => "memory_used",
            Self::MemoryAvailable => "memory_available",
            Self::GpuTemperature => "gpu_temperature",
            Self::GpuFan => "gpu_fan",
            Self::GpuMemoryFrequency => "gpu_memory_frequency",
            Self::GpuPower => "gpu_power_percent",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::GpuUsage => "Загрузка GPU · самый занятый движок",
            Self::GpuDedicatedUsed => "Выделено GPU · занято",
            Self::GpuSharedUsed => "Общая память GPU · занято",
            Self::GpuEngine0Frequency => "Частота GPU · движок 0",
            Self::GpuEngine0Voltage => "Напряжение GPU · движок 0",
            Self::StorageTemperature => "Температура накопителя",
            Self::CpuUsage => "Загрузка CPU",
            Self::CpuMeanFrequency => "Средняя частота CPU",
            Self::CpuTemperature | Self::WmiCpuTemperature => "Температура CPU",
            Self::PackageTemperature | Self::WmiPackageTemperature => "Температура CPU Package",
            Self::TdieTemperature | Self::WmiTdieTemperature => "Температура CPU Tdie",
            Self::TctlTdieTemperature | Self::WmiTctlTdieTemperature => "Температура CPU Tctl/Tdie",
            Self::MemoryUsage => "Занятость ОЗУ",
            Self::MemoryUsed => "Занято ОЗУ",
            Self::MemoryAvailable => "Доступно ОЗУ",
            Self::GpuTemperature => "Температура GPU",
            Self::GpuFan => "Основной вентилятор GPU",
            Self::GpuMemoryFrequency => "Частота видеопамяти",
            Self::GpuPower => "Относительная мощность GPU",
        }
    }

    pub fn unit(self) -> Unit {
        match self {
            Self::GpuUsage => Unit::Percent,
            Self::GpuDedicatedUsed => Unit::Bytes,
            Self::GpuSharedUsed => Unit::Bytes,
            Self::GpuEngine0Frequency => Unit::Mhz,
            Self::GpuEngine0Voltage => Unit::Volts,
            Self::StorageTemperature => Unit::DegC,
            Self::CpuUsage | Self::MemoryUsage | Self::GpuPower => Unit::Percent,
            Self::CpuMeanFrequency | Self::GpuMemoryFrequency => Unit::Mhz,
            Self::MemoryUsed | Self::MemoryAvailable => Unit::Bytes,
            Self::GpuFan => Unit::Rpm,
            Self::GpuTemperature
            | Self::CpuTemperature
            | Self::PackageTemperature
            | Self::TdieTemperature
            | Self::TctlTdieTemperature
            | Self::WmiCpuTemperature
            | Self::WmiPackageTemperature
            | Self::WmiTdieTemperature
            | Self::WmiTctlTdieTemperature => Unit::DegC,
        }
    }

    pub fn source(self) -> &'static str {
        match self {
            Self::GpuUsage => "pdh",
            Self::GpuDedicatedUsed => "pdh",
            Self::GpuSharedUsed => "pdh",
            Self::GpuEngine0Frequency => "d3dkmt",
            Self::GpuEngine0Voltage => "d3dkmt",
            Self::StorageTemperature => "storage",
            Self::CpuUsage => "system_times",
            Self::CpuMeanFrequency => "processor_power",
            Self::WmiCpuTemperature
            | Self::WmiPackageTemperature
            | Self::WmiTdieTemperature
            | Self::WmiTctlTdieTemperature => "lhm_wmi",
            Self::MemoryUsage | Self::MemoryUsed | Self::MemoryAvailable => "memory_status",
            Self::GpuTemperature | Self::GpuFan | Self::GpuMemoryFrequency | Self::GpuPower => {
                "d3dkmt"
            }
            Self::CpuTemperature
            | Self::PackageTemperature
            | Self::TdieTemperature
            | Self::TctlTdieTemperature => "lhm_0_9_6",
        }
    }

    pub fn channel(self, device: &DeviceId) -> Channel {
        Channel {
            id: format!("c_{}_{}_{}", device.as_str(), self.source(), self.key()),
            device: device.clone(),
            metric: self.key().into(),
            unit: self.unit(),
            source: self.source().into(),
        }
    }

    pub fn unavailable(self, status: ReadingStatus) -> Observation {
        Observation {
            metric: self,
            value: None,
            status,
        }
    }

    pub fn display(self, value: f64) -> Observation {
        if !valid_reading(self.unit(), value) {
            return self.unavailable(ReadingStatus::Error);
        }
        Observation {
            metric: self,
            value: Some(value),
            status: ReadingStatus::DisplayOnly,
        }
    }
}

/// Значение для живого просмотра, в том числе до сопоставления с устройством отчёта.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Observation {
    pub metric: Metric,
    pub value: Option<f64>,
    pub status: ReadingStatus,
}

impl Observation {
    pub fn bind(self, id: &DeviceId) -> Reading {
        Reading {
            channel: self.metric.channel(id),
            value: self.value,
            sample_id: None,
            age_ms: None,
            status: self.status,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CpuTimes {
    pub idle: u64,
    pub kernel: u64,
    pub user: u64,
}

impl CpuTimes {
    pub fn usage_since(self, previous: Self) -> Option<f64> {
        // GetSystemTimes включает idle в kernel.
        let kernel = self.kernel.checked_sub(previous.kernel)?;
        let user = self.user.checked_sub(previous.user)?;
        let busy = kernel
            .checked_sub(self.idle.checked_sub(previous.idle)?)?
            .checked_add(user)?;
        let total = kernel.checked_add(user)?;
        (total > 0).then(|| 100.0 * busy as f64 / total as f64)
    }
}

pub const MEMORY_METRICS: [Metric; 3] = [
    Metric::MemoryUsage,
    Metric::MemoryUsed,
    Metric::MemoryAvailable,
];
pub const GPU_METRICS: [Metric; 4] = [
    Metric::GpuTemperature,
    Metric::GpuFan,
    Metric::GpuMemoryFrequency,
    Metric::GpuPower,
];

pub fn memory_observations(total: u64, available: u64) -> [Observation; 3] {
    if total == 0 || available > total {
        return MEMORY_METRICS.map(|m| m.unavailable(ReadingStatus::Error));
    }
    let used = (total - available) as f64;
    [
        Metric::MemoryUsage.display(100.0 * used / total as f64),
        Metric::MemoryUsed.display(used),
        Metric::MemoryAvailable.display(available as f64),
    ]
}

#[derive(Clone, Copy, Debug)]
pub struct GpuData {
    pub temperature_tenths: u32,
    pub fan_rpm: u32,
    pub max_fan_rpm: Option<u32>,
    pub memory_hz: u64,
    pub power_tenths_percent: u32,
}

impl GpuData {
    /// Значения D3DKMT не содержат отметки физического измерения. Не даём им метку времени запроса.
    pub fn observations(self) -> [Observation; 4] {
        let missing = |m: Metric| m.unavailable(ReadingStatus::Absent);
        [
            match self.temperature_tenths {
                0 | u32::MAX => missing(Metric::GpuTemperature),
                n => Metric::GpuTemperature.display(f64::from(n) / 10.0),
            },
            match self.fan_rpm {
                u32::MAX => missing(Metric::GpuFan),
                0 if !self
                    .max_fan_rpm
                    .is_some_and(|max| max > 0 && max < u32::MAX) =>
                {
                    missing(Metric::GpuFan)
                }
                n => Metric::GpuFan.display(f64::from(n)),
            },
            match self.memory_hz {
                0 | u64::MAX => missing(Metric::GpuMemoryFrequency),
                n => Metric::GpuMemoryFrequency.display(n as f64 / 1_000_000.0),
            },
            match self.power_tenths_percent {
                0 | u32::MAX => missing(Metric::GpuPower),
                n => Metric::GpuPower.display(f64::from(n) / 10.0),
            },
        ]
    }
}

pub fn gpu_available(physical_count: u32, power_state: u8) -> Result<(), ReadingStatus> {
    if physical_count != 1 {
        return Err(ReadingStatus::Ambiguous);
    }
    if power_state != 1 {
        return Err(ReadingStatus::Absent);
    }
    Ok(())
}

/// Локальная строка WMI. Поля Parent и Identifier не выходят в отчёт.
#[derive(Clone)]
pub struct WmiTemperature {
    pub parent: String,
    pub identifier: String,
    pub name: String,
    pub value: Option<f64>,
}

pub fn wmi_cpu_temperature(cpus: &[String], temperatures: &[WmiTemperature]) -> Observation {
    let absent = Metric::WmiCpuTemperature.unavailable(ReadingStatus::Absent);
    let ambiguous = Metric::WmiCpuTemperature.unavailable(ReadingStatus::Ambiguous);
    let [cpu] = cpus else {
        return if cpus.is_empty() { absent } else { ambiguous };
    };
    let Some((kind, index)) = cpu.rsplit_once('/') else {
        return ambiguous;
    };
    if index.parse::<u32>().is_err() {
        return ambiguous;
    }
    let prefix = format!("{cpu}/temperature/");
    let mut matched = None;
    for sensor in temperatures {
        if &sensor.parent != cpu
            || sensor
                .identifier
                .strip_prefix(&prefix)
                .is_none_or(|s| s.parse::<u32>().is_err())
        {
            continue;
        }
        let metric = match (kind, sensor.name.as_str()) {
            ("/intelcpu", "CPU Package") => Metric::WmiPackageTemperature,
            ("/amdcpu", "Core (Tdie)") => Metric::WmiTdieTemperature,
            ("/amdcpu", "Core (Tctl/Tdie)") => Metric::WmiTctlTdieTemperature,
            _ => continue,
        };
        if matched.is_some() {
            return ambiguous;
        }
        matched = Some(sensor.value.map_or_else(
            || metric.unavailable(ReadingStatus::Absent),
            |v| metric.display(v),
        ));
    }
    matched.unwrap_or(absent)
}

// Размер ответа Windows задаётся активным вариантом SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX.
#[cfg(any(windows, test))]
pub(crate) fn single_package_record(capacity: u32, written: u32, first_size: u32) -> bool {
    (8..=capacity).contains(&written) && first_size == written
}

/// Отбрасываем ошибки представления и заведомо невозможные показания
/// оборудования. Это проверка данных, не температурный предел для нагрузки.
pub fn valid_reading(unit: Unit, v: f64) -> bool {
    v.is_finite()
        && match unit {
            Unit::DegC => (-273.15..=1000.).contains(&v),
            Unit::Percent => (0.0..=100.).contains(&v),
            Unit::Bytes => (0.0..u64::MAX as f64).contains(&v),
            Unit::Rpm | Unit::Mhz | Unit::Volts | Unit::Watts => (0.0..=1_000_000.).contains(&v),
            Unit::OpsPerS => v >= 0.,
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_package_may_be_smaller_than_union_of_all_windows_records() {
        assert!(single_package_record(80, 48, 48));
        assert!(!single_package_record(96, 96, 48));
        assert!(!single_package_record(80, 0, 0));
        assert!(!single_package_record(80, 96, 96));
    }
}
