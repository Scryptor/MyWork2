use super::wmi::LocalWmi;
use crate::{Device, DeviceId, Uuid, telemetry::*};
use std::{
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};
use windows::{
    Wdk::Graphics::Direct3D::{
        D3DKMT_ADAPTER_PERFDATA, D3DKMT_ADAPTER_PERFDATACAPS, D3DKMT_ADAPTERADDRESS,
        D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID, D3DKMT_PHYSICAL_ADAPTER_COUNT,
        D3DKMT_QUERYADAPTERINFO, D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid,
        D3DKMTQueryAdapterInfo, KMTQAITYPE_ADAPTERADDRESS, KMTQAITYPE_ADAPTERPERFDATA,
        KMTQAITYPE_ADAPTERPERFDATA_CAPS, KMTQAITYPE_PHYSICALADAPTERCOUNT, KMTQUERYADAPTERINFOTYPE,
    },
    Win32::{
        Foundation::{
            LUID, NTSTATUS, STATUS_ACCESS_DENIED, STATUS_DEVICE_REMOVED, STATUS_INVALID_PARAMETER,
            STATUS_NOT_SUPPORTED,
        },
        Graphics::Dxgi::{
            CreateDXGIFactory1, DXGI_ADAPTER_FLAG_REMOTE, DXGI_ADAPTER_FLAG_SOFTWARE,
            DXGI_ERROR_NOT_FOUND, IDXGIFactory1,
        },
    },
    core::w,
};
use windows_sys::Win32::{
    Foundation::FILETIME,
    System::{
        SystemInformation::{
            GetLogicalProcessorInformationEx, GlobalMemoryStatusEx, MEMORYSTATUSEX,
            RelationProcessorPackage, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
        },
        Threading::{GetActiveProcessorGroupCount, GetSystemTimes},
    },
};

pub(super) fn cpu_times() -> Result<CpuTimes, ReadingStatus> {
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    let [mut idle, mut kernel, mut user] = [FILETIME::default(); 3];
    // Не выдаём загрузку основной группы за суммарную загрузку многогруппового ПК.
    if unsafe { GetActiveProcessorGroupCount() } != 1 {
        return Err(ReadingStatus::Unsupported);
    }
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return Err(ReadingStatus::Error);
    }
    Ok(CpuTimes {
        idle: ticks(idle),
        kernel: ticks(kernel),
        user: ticks(user),
    })
}

pub(super) fn memory() -> [Observation; 3] {
    let mut m = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
        MEMORY_METRICS.map(|metric| metric.unavailable(ReadingStatus::Error))
    } else {
        memory_observations(m.ullTotalPhys, m.ullAvailPhys)
    }
}

pub(crate) fn one_processor() -> bool {
    let mut first = SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX::default();
    let capacity = size_of_val(&first) as u32;
    let mut bytes = capacity;
    unsafe {
        GetLogicalProcessorInformationEx(RelationProcessorPackage, &mut first, &mut bytes) != 0
            && first.Relationship == RelationProcessorPackage
            && single_package_record(capacity, bytes, first.Size)
    }
}

pub(super) fn read_cpu_temperature(deadline: Instant) -> Result<Observation, ReadingStatus> {
    if !one_processor() {
        return Err(ReadingStatus::Ambiguous);
    }
    let wmi = LocalWmi::connect(r"root\LibreHardwareMonitor")?;
    let cpus = wmi
        .query(
            "SELECT Identifier FROM Hardware WHERE HardwareType = 'Cpu'",
            deadline,
            64,
            |row| row.text(w!("Identifier")).map(Option::unwrap_or_default),
        )?
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    let sensors = wmi
        .query(
            "SELECT Identifier, Parent, Name, Value FROM Sensor WHERE SensorType = 'Temperature'",
            deadline,
            2048,
            |row| {
                Ok::<_, ReadingStatus>(WmiTemperature {
                    parent: row.text(w!("Parent"))?.unwrap_or_default(),
                    identifier: row.text(w!("Identifier"))?.unwrap_or_default(),
                    name: row.text(w!("Name"))?.unwrap_or_default(),
                    value: row.float(w!("Value"))?,
                })
            },
        )?
        .into_iter()
        .collect::<Result<Vec<_>, _>>()?;
    Ok(wmi_cpu_temperature(&cpus, &sensors))
}

// Не ждём зависший WMI и не накапливаем новые потоки за тем же источником.
// Запоздавшее значение исключено даже из графика.
#[derive(Default)]
struct CpuTemperature {
    pending: Option<Receiver<Result<Observation, ReadingStatus>>>,
}

impl CpuTemperature {
    fn read(&mut self) -> Result<Observation, ReadingStatus> {
        if self
            .pending
            .as_ref()
            .is_some_and(|rx| matches!(rx.try_recv(), Err(TryRecvError::Empty)))
        {
            return Err(ReadingStatus::Timeout);
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let deadline = Instant::now() + Duration::from_millis(350);
        std::thread::Builder::new()
            .name("cpu-wmi".into())
            .spawn(move || {
                let _ = tx.send(read_cpu_temperature(deadline));
            })
            .map_err(|_| ReadingStatus::Error)?;
        let result = rx.recv_timeout(deadline.saturating_duration_since(Instant::now()));
        match result {
            Ok(value) if Instant::now() <= deadline => value,
            _ => {
                self.pending = Some(rx);
                Err(ReadingStatus::Timeout)
            }
        }
    }
}

fn driver_result(status: NTSTATUS) -> Result<(), ReadingStatus> {
    match status {
        NTSTATUS(0) => Ok(()),
        STATUS_ACCESS_DENIED => Err(ReadingStatus::Denied),
        STATUS_DEVICE_REMOVED => Err(ReadingStatus::Absent),
        STATUS_NOT_SUPPORTED | STATUS_INVALID_PARAMETER => Err(ReadingStatus::Unsupported),
        _ => Err(ReadingStatus::Error),
    }
}

struct GraphicsHandle(u32);
impl Drop for GraphicsHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: self.0 });
        }
    }
}

impl GraphicsHandle {
    fn open(luid: u64) -> Result<Self, ReadingStatus> {
        let mut request = D3DKMT_OPENADAPTERFROMLUID {
            AdapterLuid: LUID {
                LowPart: luid as u32,
                HighPart: (luid >> 32) as i32,
            },
            ..Default::default()
        };
        driver_result(unsafe { D3DKMTOpenAdapterFromLuid(&mut request) })?;
        Ok(Self(request.hAdapter))
    }

    // T — структура WDK, в точности соответствующая указанному виду запроса.
    unsafe fn query<T: Default>(&self, kind: KMTQUERYADAPTERINFOTYPE) -> Result<T, ReadingStatus> {
        let mut data = T::default();
        let mut request = D3DKMT_QUERYADAPTERINFO {
            hAdapter: self.0,
            Type: kind,
            pPrivateDriverData: (&raw mut data).cast(),
            PrivateDriverDataSize: size_of::<T>() as u32,
        };
        driver_result(unsafe { D3DKMTQueryAdapterInfo(&mut request) })?;
        Ok(data)
    }

    fn location(&self) -> Option<PciAddress> {
        let address: D3DKMT_ADAPTERADDRESS =
            unsafe { self.query(KMTQAITYPE_ADAPTERADDRESS) }.ok()?;
        PciAddress::new(
            address.BusNumber,
            address.DeviceNumber,
            address.FunctionNumber,
        )
    }

    fn read(adapter: Adapter) -> Result<GpuData, ReadingStatus> {
        let handle = Self::open(adapter.luid)?;
        let count: D3DKMT_PHYSICAL_ADAPTER_COUNT =
            unsafe { handle.query(KMTQAITYPE_PHYSICALADAPTERCOUNT)? };
        if count.Count != 1 || (adapter.location.is_some() && handle.location() != adapter.location)
        {
            return Err(ReadingStatus::Ambiguous);
        }
        // PhysicalAdapterIndex = 0 допустим только после подтверждения единственного GPU.
        let data: D3DKMT_ADAPTER_PERFDATA = unsafe { handle.query(KMTQAITYPE_ADAPTERPERFDATA)? };
        gpu_available(count.Count, data.PowerStateOverride)?;
        let caps: Result<D3DKMT_ADAPTER_PERFDATACAPS, _> =
            unsafe { handle.query(KMTQAITYPE_ADAPTERPERFDATA_CAPS) };
        Ok(GpuData {
            temperature_tenths: data.Temperature,
            memory_hz: data.MemoryFrequency,
            power_tenths_percent: data.Power,
            fan_rpm: data.FanRPM,
            max_fan_rpm: caps.ok().map(|c| c.MaxFanRPM),
        })
    }
}

/// Новый список после каждого изменения PnP. Программные и удалённые адаптеры исключены.
pub fn enumerate_adapters() -> Result<Vec<Adapter>, ProbeError> {
    Ok(graphics()?
        .into_iter()
        .map(|(adapter, _, _)| adapter)
        .collect())
}

pub(super) fn gpu_temperature(adapter: Adapter) -> Result<Observation, ReadingStatus> {
    Ok(GraphicsHandle::read(adapter)?.observations()[0])
}

pub(super) fn graphics() -> Result<Vec<(Adapter, u64, u64)>, ProbeError> {
    let factory: IDXGIFactory1 =
        unsafe { CreateDXGIFactory1() }.map_err(|_| ProbeError::Unavailable)?;
    let mut list = Vec::new();
    for index in 0.. {
        if index > crate::MAX_DEVICES as u32 {
            return Err(ProbeError::Invalid);
        }
        let item = match unsafe { factory.EnumAdapters1(index) } {
            Ok(item) => item,
            Err(error) if error.code() == DXGI_ERROR_NOT_FOUND => break,
            Err(_) => return Err(ProbeError::Unavailable),
        };
        let desc = unsafe { item.GetDesc1() }.map_err(|_| ProbeError::Unavailable)?;
        if desc.Flags & (DXGI_ADAPTER_FLAG_REMOTE.0 | DXGI_ADAPTER_FLAG_SOFTWARE.0) as u32 != 0 {
            continue;
        }
        let luid = ((desc.AdapterLuid.HighPart as u64) << 32) | u64::from(desc.AdapterLuid.LowPart);
        list.push((
            Adapter {
                luid,
                vendor_id: desc.VendorId,
                device_id: desc.DeviceId,
                subsystem_id: (desc.SubSysId != 0).then_some(desc.SubSysId),
                location: GraphicsHandle::open(luid)
                    .ok()
                    .and_then(|gpu| gpu.location()),
            },
            desc.DedicatedVideoMemory as u64,
            desc.SharedSystemMemory as u64,
        ));
    }
    Ok(list)
}

pub struct LiveAdapter {
    pub adapter: Adapter,
    pub binding: Match,
    pub observations: [Observation; 4],
}

/// Непривилегированное наблюдение. Отдельно от ProbeHost и допуска к нагрузке.
/// Создавать на рабочем потоке по явному запросу и заново после обновления PnP.
pub struct NativeSensors {
    session: Uuid,
    seq: u64,
    cpu: DeviceId,
    memory: DeviceId,
    previous: Option<CpuTimes>,
    temperature: CpuTemperature,
    adapters: Result<Vec<LiveAdapter>, ProbeError>,
}

impl NativeSensors {
    pub fn discover(cpu: DeviceId, memory: DeviceId, devices: &[Device]) -> Self {
        let adapters = enumerate_adapters().map(|list| {
            let matches = bind_adapters(&list, devices);
            list.into_iter()
                .zip(matches)
                .map(|(adapter, binding)| LiveAdapter {
                    adapter,
                    binding,
                    observations: GPU_METRICS.map(|m| m.unavailable(ReadingStatus::WarmingUp)),
                })
                .collect()
        });
        Self {
            session: Uuid::new_v4(),
            seq: 0,
            cpu,
            memory,
            previous: None,
            temperature: CpuTemperature::default(),
            adapters,
        }
    }

    /// Отдельный живой просмотр для несопоставленных источников.
    pub fn adapters(&self) -> Result<&[LiveAdapter], ProbeError> {
        self.adapters.as_deref().map_err(|e| *e)
    }

    fn usage(&mut self) -> Observation {
        let current = match cpu_times() {
            Ok(now) => now,
            Err(status) => {
                self.previous = None;
                return Metric::CpuUsage.unavailable(status);
            }
        };
        match self.previous.replace(current) {
            None => Metric::CpuUsage.unavailable(ReadingStatus::WarmingUp),
            Some(previous) => current.usage_since(previous).map_or_else(
                || Metric::CpuUsage.unavailable(ReadingStatus::Error),
                |percent| Metric::CpuUsage.display(percent),
            ),
        }
    }
}

impl SensorSource for NativeSensors {
    fn read(&mut self) -> Result<SampleBatch, ProbeError> {
        self.seq = self.seq.checked_add(1).ok_or(ProbeError::Invalid)?;
        let mut readings = vec![self.usage().bind(&self.cpu)];
        readings.extend(memory().map(|o| o.bind(&self.memory)));
        let temperature = self
            .temperature
            .read()
            .unwrap_or_else(|s| Metric::WmiCpuTemperature.unavailable(s));
        readings.push(temperature.bind(&self.cpu));
        if let Ok(adapters) = &mut self.adapters {
            for gpu in adapters {
                gpu.observations = match GraphicsHandle::read(gpu.adapter) {
                    Ok(data) => data.observations(),
                    Err(status) => GPU_METRICS.map(|m| m.unavailable(status)),
                };
                if let Match::Unique(id) = &gpu.binding {
                    readings.extend(gpu.observations.map(|o| o.bind(id)));
                }
            }
        }
        Ok(SampleBatch {
            session: self.session,
            seq: self.seq,
            readings,
        })
    }
}

pub(super) fn gpu_observations(adapter: Adapter, counters: &GraphicsCounters) -> Vec<Observation> {
    use windows::Wdk::Graphics::Direct3D::{D3DKMT_NODE_PERFDATA, KMTQAITYPE_NODEPERFDATA};
    let mut items = match GraphicsHandle::read(adapter) {
        Ok(data) => data.observations().to_vec(),
        Err(reason) => GPU_METRICS.map(|m| m.unavailable(reason)).to_vec(),
    };
    let check = || {
        let handle = GraphicsHandle::open(adapter.luid)?;
        let count: D3DKMT_PHYSICAL_ADAPTER_COUNT =
            unsafe { handle.query(KMTQAITYPE_PHYSICALADAPTERCOUNT)? };
        if count.Count != 1 || adapter.location.is_some() && handle.location() != adapter.location {
            return Err(ReadingStatus::Ambiguous);
        }
        Ok(handle)
    };
    match check() {
        Ok(handle) => {
            // По умолчанию оба индекса равны нулю. Проверку физического
            // адаптера выше нельзя заменять порядком перечисления DXGI.
            let node: Result<D3DKMT_NODE_PERFDATA, _> =
                unsafe { handle.query(KMTQAITYPE_NODEPERFDATA) };
            items.extend(counters.observations(adapter.luid, 0));
            match node {
                Ok(data) => items.extend(node_observations(
                    data.NodeOrdinal,
                    data.PhysicalAdapterIndex,
                    data.Frequency,
                    data.Voltage,
                )),
                Err(why) => items.extend(
                    [Metric::GpuEngine0Frequency, Metric::GpuEngine0Voltage]
                        .map(|m| m.unavailable(why)),
                ),
            }
        }
        Err(why) => items.extend(
            [
                Metric::GpuUsage,
                Metric::GpuDedicatedUsed,
                Metric::GpuSharedUsed,
                Metric::GpuEngine0Frequency,
                Metric::GpuEngine0Voltage,
            ]
            .map(|m| m.unavailable(why)),
        ),
    }
    items
}
