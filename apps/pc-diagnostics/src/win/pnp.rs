//! Сначала перечисляем узлы, включая не получившие драйвер. Потом читаем
//! назначенные драйверы и отдельно совместимые пакеты из локальной базы INF.
use super::{
    inventory::{failure, last_error, wide},
    wmi::LocalWmi,
};
use crate::{
    DeviceKey, Driver, FoundDevice, Group, GroupState, InventoryLimit, MAX_DEVICES,
    MissingReason as Reason, Scalar, Signature, attach_drivers,
    inventory::{
        ProbeResult, device_kind, empty_driver, file_time, inf_name, pci_position, same_package,
        text,
    },
};
use std::{
    collections::BTreeSet,
    os::windows::io::{FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Devices::{DeviceAndDriverInstallation::*, Properties::*},
        Foundation::*,
        Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING},
        System::Registry::{
            HKEY, KEY_QUERY_VALUE, REG_BINARY, REG_DWORD, REG_MULTI_SZ, REG_SZ, RegCloseKey,
            RegQueryValueExW,
        },
    },
    core::{GUID, PCWSTR, w},
};

type Read<T> = Result<T, Reason>;

struct InfoSet(HDEVINFO);

impl Drop for InfoSet {
    fn drop(&mut self) {
        unsafe {
            SetupDiDestroyDeviceInfoList(self.0);
        }
    }
}

impl InfoSet {
    fn new(guid: *const GUID, flags: u32) -> Read<Self> {
        let handle = unsafe { SetupDiGetClassDevsW(guid, null(), null_mut(), flags) };
        if handle == INVALID_HANDLE_VALUE as isize {
            Err(last_error())
        } else {
            Ok(Self(handle))
        }
    }

    fn item(&self, index: u32) -> Read<Option<SP_DEVINFO_DATA>> {
        let mut data = node();
        unsafe {
            if SetupDiEnumDeviceInfo(self.0, index, &mut data) != 0 {
                return Ok(Some(data));
            }
            if GetLastError() == ERROR_NO_MORE_ITEMS {
                Ok(None)
            } else {
                Err(last_error())
            }
        }
    }

    fn instance(&self, data: &SP_DEVINFO_DATA) -> Read<String> {
        let mut id = [0u16; 512];
        if unsafe {
            SetupDiGetDeviceInstanceIdW(self.0, data, id.as_mut_ptr(), id.len() as u32, null_mut())
        } == 0
        {
            return Err(last_error());
        }
        wide(&id).ok_or(Reason::Absent)
    }
}

fn node() -> SP_DEVINFO_DATA {
    SP_DEVINFO_DATA {
        cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
        ..Default::default()
    }
}

struct Node<'a> {
    set: &'a InfoSet,
    data: SP_DEVINFO_DATA,
}

impl Node<'_> {
    fn registry(&self, property: u32, kind: u32) -> Read<Vec<u16>> {
        let mut values = vec![0u16; 8192];
        let (mut actual, mut bytes) = (0, 0);
        if unsafe {
            SetupDiGetDeviceRegistryPropertyW(
                self.set.0,
                &self.data,
                property,
                &mut actual,
                values.as_mut_ptr().cast(),
                (values.len() * 2) as u32,
                &mut bytes,
            )
        } == 0
        {
            return Err(last_error());
        }
        if kind != actual || bytes % 2 != 0 || bytes as usize > values.len() * 2 {
            return Err(Reason::Error);
        }
        values.truncate(bytes as usize / 2);
        Ok(values)
    }

    fn string(&self, property: u32) -> Read<String> {
        wide(&self.registry(property, REG_SZ)?).ok_or(Reason::Absent)
    }

    fn ids(&self, property: u32) -> Vec<String> {
        self.registry(property, REG_MULTI_SZ)
            .unwrap_or_default()
            .split(|c| *c == 0)
            .take_while(|part| !part.is_empty())
            .filter_map(|s| String::from_utf16(s).ok())
            .collect()
    }

    fn number(&self, property: u32) -> Option<u32> {
        let n = self.registry(property, REG_DWORD).ok()?;
        (n.len() == 2).then(|| u32::from(n[0]) | (u32::from(n[1]) << 16))
    }

    fn property(&self, key: &DEVPROPKEY, kind: u32) -> Read<Vec<u16>> {
        let mut value = vec![0u16; 1024];
        let (mut actual, mut bytes) = (0, 0);
        if unsafe {
            SetupDiGetDevicePropertyW(
                self.set.0,
                &self.data,
                key,
                &mut actual,
                value.as_mut_ptr().cast(),
                (value.len() * 2) as u32,
                &mut bytes,
                0,
            )
        } == 0
        {
            return Err(last_error());
        }
        if actual != kind || bytes % 2 != 0 || bytes as usize > value.len() * 2 {
            return Err(Reason::Error);
        }
        value.truncate(bytes as usize / 2);
        Ok(value)
    }

    fn string_property(&self, key: &DEVPROPKEY) -> Option<String> {
        wide(&self.property(key, DEVPROP_TYPE_STRING).ok()?)
    }

    fn time(&self, key: &DEVPROPKEY) -> Option<chrono::DateTime<chrono::Utc>> {
        file_time(ticks(&self.property(key, DEVPROP_TYPE_FILETIME).ok()?)?)
    }

    fn parent(&self) -> Option<DeviceKey> {
        let mut handle = 0;
        let mut name = [0u16; 512];
        unsafe {
            if CM_Get_Parent(&mut handle, self.data.DevInst, 0) == CR_SUCCESS
                && CM_Get_Device_IDW(handle, name.as_mut_ptr(), name.len() as u32, 0) == CR_SUCCESS
            {
                return Some(DeviceKey::new(&wide(&name)?));
            }
        }
        self.string_property(&DEVPKEY_Device_Parent)
            .map(|id| DeviceKey::new(&id))
    }

    fn driver(&self) -> Read<Driver> {
        // Ссылка на назначенный ключ нужна даже при недоступности его полей.
        self.string(SPDRP_DRIVER)?;
        let key = DriverKey::open(self);
        let value = |property: &DEVPROPKEY, legacy: PCWSTR| {
            self.string_property(property)
                .or_else(|| wide(&key.as_ref()?.property(legacy, REG_SZ)?))
        };
        let mut driver = empty_driver();
        driver.provider = value(&DEVPKEY_Device_DriverProvider, w!("ProviderName"));
        driver.version = value(&DEVPKEY_Device_DriverVersion, w!("DriverVersion"));
        driver.inf =
            value(&DEVPKEY_Device_DriverInfPath, w!("InfPath")).and_then(|path| inf_name(&path));
        driver.date = self
            .time(&DEVPKEY_Device_DriverDate)
            .or_else(|| {
                file_time(ticks(
                    &key.as_ref()?.property(w!("DriverDateData"), REG_BINARY)?,
                )?)
            })
            .map(|t| t.date_naive());
        driver.installed_at = self.time(&DEVPKEY_Device_InstallDate);
        Ok(driver)
    }

    fn collect(&self, instance: &str, present: Option<bool>) -> FoundDevice {
        let class = self.string(SPDRP_CLASS);
        let kind = device_kind(class.as_deref().unwrap_or_default());
        let bus = self
            .string(SPDRP_ENUMERATOR_NAME)
            .ok()
            .or_else(|| instance.split_once('\\').map(|(bus, _)| bus.to_owned()));
        // FriendlyName может содержать имя владельца гарнитуры. Используем
        // описание из INF, а на персонализируемых шинах — общее название.
        let name = if bus
            .as_deref()
            .is_some_and(|b| b.to_ascii_uppercase().starts_with("BTH"))
        {
            "Устройство Bluetooth".into()
        } else {
            self.string(SPDRP_DEVICEDESC)
                .unwrap_or_else(|_| "Неизвестное устройство".into())
        };
        let mut row = FoundDevice::new(instance, kind, &name);
        row.set("class", "setupapi", class.and_then(|s| text(&s)));
        row.set(
            "manufacturer",
            "setupapi",
            self.string(SPDRP_MFG).and_then(|s| text(&s)),
        );
        row.parent = self.parent();
        if self
            .number(SPDRP_CAPABILITIES)
            .is_some_and(|f| f & CM_DEVCAP_UNIQUEID != 0)
        {
            row.witness = Some(instance.to_ascii_uppercase());
        }
        let d = &mut row.device;
        d.present = present;
        d.bus = bus;
        d.hardware_ids = self.ids(SPDRP_HARDWAREID);
        d.compatible_ids = self.ids(SPDRP_COMPATIBLEIDS);
        d.service = self.string(SPDRP_SERVICE).ok();
        d.location = self
            .number(SPDRP_BUSNUMBER)
            .zip(self.number(SPDRP_ADDRESS))
            .and_then(|(n, a)| pci_position(d.bus.as_deref()?, n, a));
        let (mut status, mut problem) = (0, 0);
        let cr = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, self.data.DevInst, 0) };
        if cr == CR_SUCCESS {
            d.started = Some(status & DN_STARTED != 0);
            d.problem_code = (problem != 0).then_some(problem);
        }
        let bound = if d.problem_code == Some(28) {
            Ok(Scalar::Flag(false))
        } else {
            self.driver().map(|driver| {
                d.driver = Some(driver);
                Scalar::Flag(true)
            })
        };
        row.set("driver_bound", "setupapi", bound);
        row
    }

    fn packages(&self, deadline: Instant, bound: Option<&Driver>) -> Read<Vec<Driver>> {
        let mut params = SP_DEVINSTALL_PARAMS_W {
            cbSize: size_of::<SP_DEVINSTALL_PARAMS_W>() as u32,
            ..Default::default()
        };
        let mut data = self.data;
        let handle = self.set.0;
        // Эти флаги управляют только локальным поиском SetupAPI. Не выбираем
        // драйвер, не вызываем установщик класса, не передаём путь из отчёта.
        unsafe {
            if SetupDiGetDeviceInstallParamsW(handle, &data, &mut params) == 0 {
                return Err(last_error());
            }
            params.FlagsEx |= DI_FLAGSEX_ALLOWEXCLUDEDDRVS | DI_FLAGSEX_NO_DRVREG_MODIFY;
            params.Flags |= DI_QUIETINSTALL;
            params.DriverPath.fill(0);
            if SetupDiSetDeviceInstallParamsW(handle, &data, &params) == 0
                || SetupDiBuildDriverInfoList(handle, &mut data, SPDIT_COMPATDRIVER) == 0
            {
                return Err(last_error());
            }
        }
        let result = compatible(handle, &data, deadline, bound);
        unsafe {
            SetupDiDestroyDriverInfoList(handle, &data, SPDIT_COMPATDRIVER);
        }
        result
    }
}

fn ticks(value: &[u16]) -> Option<u64> {
    (value.len() == 4).then(|| {
        value
            .iter()
            .rev()
            .fold(0u64, |acc, &v| acc << 16 | u64::from(v))
    })
}

struct DriverKey(HKEY);

fn key_error(code: WIN32_ERROR) -> Reason {
    match code {
        ERROR_FILE_NOT_FOUND
        | ERROR_PATH_NOT_FOUND
        | ERROR_KEY_DOES_NOT_EXIST
        | ERROR_NO_DRIVER_SELECTED => Reason::Absent,
        ERROR_ACCESS_DENIED => Reason::Denied,
        ERROR_TIMEOUT | WAIT_TIMEOUT => Reason::Timeout,
        _ => Reason::Error,
    }
}

impl DriverKey {
    fn open(node: &Node<'_>) -> Option<Self> {
        Self::try_open(node).ok()
    }
    fn try_open(node: &Node<'_>) -> Read<Self> {
        let key = unsafe {
            SetupDiOpenDevRegKey(
                node.set.0,
                &node.data,
                DICS_FLAG_GLOBAL,
                0,
                DIREG_DRV,
                KEY_QUERY_VALUE,
            )
        };
        if key.is_null() || key == INVALID_HANDLE_VALUE {
            Err(key_error(unsafe { GetLastError() }))
        } else {
            Ok(Self(key))
        }
    }
    fn property(&self, name: PCWSTR, kind: u32) -> Option<Vec<u16>> {
        self.read(name, kind).ok()
    }
    fn read(&self, name: PCWSTR, kind: u32) -> Read<Vec<u16>> {
        let mut values = vec![0u16; 1024];
        let (mut actual, mut bytes) = (0, (values.len() * 2) as u32);
        let status = unsafe {
            RegQueryValueExW(
                self.0,
                name,
                null(),
                &mut actual,
                values.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(key_error(status));
        }
        if kind != actual || bytes % 2 != 0 || bytes as usize > values.len() * 2 {
            return Err(Reason::Error);
        }
        values.truncate(bytes as usize / 2);
        Ok(values)
    }
}
impl Drop for DriverKey {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

pub(super) struct NetDevice {
    pub guid: Option<crate::Uuid>,
    pub instance: String,
    pub kind: Option<u32>,
    pub code: Option<u32>,
    pub caption: String,
}
fn net_guid(raw: Read<Vec<u16>>) -> Read<Option<crate::Uuid>> {
    match raw {
        Ok(value) => wide(&value)
            .and_then(|s| crate::Uuid::parse_str(&s).ok())
            .filter(|id| !id.is_nil())
            .map(Some)
            .ok_or(Reason::Error),
        Err(Reason::Absent) => Ok(None),
        Err(error) => Err(error),
    }
}
#[cfg(test)]
#[test]
fn network_key_errors_distinguish_absence_and_failed_reads() {
    assert_eq!(key_error(ERROR_FILE_NOT_FOUND), Reason::Absent);
    assert_eq!(key_error(ERROR_KEY_DOES_NOT_EXIST), Reason::Absent);
    assert_eq!(key_error(ERROR_ACCESS_DENIED), Reason::Denied);
    assert_eq!(key_error(ERROR_TIMEOUT), Reason::Timeout);
    assert_eq!(key_error(ERROR_INVALID_DATA), Reason::Error);
    assert!(net_guid(Ok(vec![1, 0])).is_err());
    assert_eq!(net_guid(Err(Reason::Denied)), Err(Reason::Denied));
    assert_eq!(net_guid(Err(Reason::Absent)), Ok(None));
}

/// Только привязка адаптера к PnP. Без WMI, перебора других классов и пакетов.
pub(super) fn net_devices() -> Read<Vec<NetDevice>> {
    let set = InfoSet::new(&GUID_DEVCLASS_NET, DIGCF_PRESENT)?;
    let mut list = vec![];
    for i in 0..MAX_DEVICES as u32 {
        let Some(data) = set.item(i)? else {
            return Ok(list);
        };
        let node = Node { set: &set, data };
        let driver = match DriverKey::try_open(&node) {
            Ok(driver) => driver,
            Err(Reason::Absent) => continue,
            Err(error) => return Err(error),
        };
        let guid = net_guid(driver.read(w!("NetCfgInstanceId"), REG_SZ))?;
        let kind = driver
            .property(w!("*IfType"), REG_SZ)
            .and_then(|v| wide(&v))
            .and_then(|s| s.parse().ok());
        let (mut status, mut code) = (0, 0);
        let cr = unsafe { CM_Get_DevNode_Status(&mut status, &mut code, data.DevInst, 0) };
        list.push(NetDevice {
            guid,
            instance: set.instance(&data)?,
            kind,
            code: (cr == CR_SUCCESS && code != 0).then_some(code),
            caption: node.string(SPDRP_DEVICEDESC).unwrap_or_default(),
        });
    }
    Err(Reason::Error)
}

pub(super) fn bluetooth_radios() -> Read<Vec<(String, String)>> {
    use windows_sys::Win32::Devices::Bluetooth::GUID_BTHPORT_DEVICE_INTERFACE;
    let set = InfoSet::new(
        &GUID_BTHPORT_DEVICE_INTERFACE,
        DIGCF_DEVICEINTERFACE | DIGCF_PRESENT,
    )?;
    let mut radios = vec![];
    for i in 0..MAX_DEVICES as u32 {
        let Some(data) = set.item(i)? else {
            return Ok(radios);
        };
        let node = Node { set: &set, data };
        radios.push((
            set.instance(&data)?,
            node.string(SPDRP_DEVICEDESC).unwrap_or_default(),
        ));
    }
    Err(Reason::Error)
}

fn compatible(
    handle: HDEVINFO,
    data: &SP_DEVINFO_DATA,
    deadline: Instant,
    bound: Option<&Driver>,
) -> Read<Vec<Driver>> {
    let mut list = vec![];
    for index in 0..128 {
        if Instant::now() >= deadline {
            return Err(Reason::Timeout);
        }
        let mut item = SP_DRVINFO_DATA_V2_W {
            cbSize: size_of::<SP_DRVINFO_DATA_V2_W>() as u32,
            ..Default::default()
        };
        let mut buffer = [0u64; 1024];
        let detail = buffer.as_mut_ptr().cast::<SP_DRVINFO_DETAIL_DATA_W>();
        unsafe {
            if SetupDiEnumDriverInfoW(handle, data, SPDIT_COMPATDRIVER, index, &mut item) == 0 {
                return if GetLastError() == ERROR_NO_MORE_ITEMS {
                    Ok(list)
                } else {
                    Err(last_error())
                };
            }
            (*detail).cbSize = size_of::<SP_DRVINFO_DETAIL_DATA_W>() as u32;
            if SetupDiGetDriverInfoDetailW(
                handle,
                data,
                &item,
                detail,
                size_of_val(&buffer) as u32,
                null_mut(),
            ) == 0
                && GetLastError() != ERROR_INSUFFICIENT_BUFFER
            {
                return Err(last_error());
            }
        }
        // При ERROR_INSUFFICIENT_BUFFER фиксированные поля всё равно заполнены.
        let mut driver = empty_driver();
        driver.inf = unsafe { wide(&(*detail).InfFileName) }.and_then(|s| inf_name(&s));
        if driver.inf.is_none()
            || bound.is_some_and(|current| same_package(current, &driver))
            || list.iter().any(|d| same_package(d, &driver))
        {
            continue;
        }
        let v = item.DriverVersion;
        driver.version = (v != 0).then(|| {
            format!(
                "{}.{}.{}.{}",
                v >> 48,
                (v >> 32) & 0xffff,
                (v >> 16) & 0xffff,
                v & 0xffff
            )
        });
        driver.provider = wide(&item.ProviderName);
        driver.date = file_time(
            (u64::from(item.DriverDate.dwHighDateTime) << 32)
                | u64::from(item.DriverDate.dwLowDateTime),
        )
        .map(|d| d.date_naive());
        list.push(driver);
    }
    Err(Reason::Error)
}

fn signed_drivers(
    deadline: Instant,
) -> Result<Vec<(DeviceKey, Driver)>, crate::telemetry::ReadingStatus> {
    let wmi = LocalWmi::connect(r"root\cimv2")?;
    const DRIVERS: &str = concat!(
        "SELECT DeviceID, DriverProviderName, DriverVersion, DriverDate, InfName, ",
        "IsSigned, Signer FROM Win32_PnPSignedDriver",
    );
    let rows = wmi.query(DRIVERS, deadline, MAX_DEVICES, |row| {
        let instance = row.string(windows::core::w!("DeviceID")).ok()?;
        let mut driver = empty_driver();
        driver.provider = row.string(windows::core::w!("DriverProviderName")).ok();
        driver.version = row.string(windows::core::w!("DriverVersion")).ok();
        driver.date = row
            .string(windows::core::w!("DriverDate"))
            .ok()
            .and_then(|d| crate::inventory::cim_datetime(&d))
            .map(|d| d.date_naive());
        driver.inf = row
            .string(windows::core::w!("InfName"))
            .ok()
            .and_then(|s| inf_name(&s));
        driver.signature = match row.flag(windows::core::w!("IsSigned")) {
            Ok(Some(true)) => Signature::Signed,
            Ok(Some(false)) => Signature::Unsigned,
            _ => Signature::Unknown,
        };
        driver.signer = row.string(windows::core::w!("Signer")).ok();
        if driver.inf.is_none() && driver.version.is_none() {
            return None;
        }
        Some((DeviceKey::new(&instance), driver))
    })?;
    Ok(rows.into_iter().flatten().collect())
}

pub(super) fn collect(deadline: Instant) -> ProbeResult {
    // Снимок всех известных узлов должен предшествовать снимку подключённых.
    // Иначе подключение между двумя вызовами попадёт в историю как отключённое.
    let known = InfoSet::new(null(), DIGCF_ALLCLASSES);
    let present = match InfoSet::new(null(), DIGCF_ALLCLASSES | DIGCF_PRESENT) {
        Ok(set) => Arc::new(set),
        Err(e) => return failure(Group::Pnp, e),
    };
    let mut result = ProbeResult::empty(Group::Pnp, GroupState::Complete);
    let mut seen = BTreeSet::new();
    let mut details = vec![];
    let mut partial = false;
    let until = deadline - Duration::from_millis(750);
    for connected in [true, false] {
        let set = if connected {
            &*present
        } else {
            match &known {
                Ok(set) => set,
                Err(_) => {
                    result.partial();
                    break;
                }
            }
        };
        let mut index = 0;
        loop {
            if Instant::now() >= until || index > 2 * MAX_DEVICES as u32 {
                result.limited(InventoryLimit::Source);
                break;
            }
            let data = match set.item(index) {
                Ok(Some(d)) => d,
                Ok(None) => break,
                Err(_) => {
                    result.partial();
                    break;
                }
            };
            index += 1;
            let Ok(instance) = set.instance(&data) else {
                result.partial();
                continue;
            };
            if !seen.insert(DeviceKey::new(&instance)) {
                continue;
            }
            if result.devices.len() >= MAX_DEVICES {
                result.limited(InventoryLimit::Devices);
                break;
            }
            let node = Node { set, data };
            let mut row = node.collect(&instance, Some(connected));
            if connected {
                partial |= row.device.started.is_none();
                details.push((result.devices.len(), data));
            } else {
                row.set("local_packages_available", "setupapi", Err(Reason::Absent));
            }
            result.devices.push(row);
        }
        if result.state != GroupState::Complete {
            break;
        }
    }
    let package_deadline = until - Duration::from_millis(350);
    let set = Arc::clone(&present);
    let (done, cancel) = mpsc::channel::<()>();
    let _guard = std::thread::Builder::new()
        .name("inventory-cancel".into())
        .spawn(move || {
            if matches!(
                cancel.recv_timeout(package_deadline.saturating_duration_since(Instant::now())),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                unsafe {
                    SetupDiCancelDriverInfoSearch(set.0);
                }
            }
        });
    for (i, data) in details {
        let row = &mut result.devices[i];
        let node = Node {
            set: &present,
            data,
        };
        let packages = if Instant::now() >= package_deadline {
            Err(Reason::Timeout)
        } else {
            node.packages(package_deadline, row.device.driver.as_ref())
        };
        if packages.is_err() {
            partial = true;
        }
        let available = packages.map(|items| {
            row.device.local_packages = items;
            Scalar::Flag(true)
        });
        row.set("local_packages_available", "setupapi", available);
    }
    drop(done);
    if partial {
        result.partial();
    }
    if Instant::now() < until
        && let Ok(drivers) = signed_drivers(until)
    {
        attach_drivers(&mut result.devices, drivers);
        for row in &mut result.devices {
            if row.device.driver.is_some()
                && let Some(field) = row.fields.iter_mut().find(|f| f.key == "driver_bound")
                && field.value.is_none()
            {
                field.value = Some(Scalar::Flag(true));
                field.reason = None;
                field.source = "wmi".into();
            }
        }
    }
    super::system::graphics(&mut result.devices);
    result
}

/// Получаем путь интерфейса только от SetupAPI. Внешние пути недопустимы.
/// В вызывающий код попадает открытый дескриптор, в отчёт — только локальный ID.
pub(super) fn interfaces(
    guid: &GUID,
    access: u32,
    deadline: Instant,
    mut visit: impl FnMut(&str, Read<OwnedHandle>),
) -> Read<()> {
    let set = InfoSet::new(guid, DIGCF_DEVICEINTERFACE | DIGCF_PRESENT)?;
    for index in 0..MAX_DEVICES as u32 {
        if Instant::now() >= deadline {
            return Err(Reason::Timeout);
        }
        let mut iface = SP_DEVICE_INTERFACE_DATA {
            cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..Default::default()
        };
        let mut storage = [0u64; 1024];
        let detail = storage
            .as_mut_ptr()
            .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
        let mut data = node();
        let mut required = 0;
        unsafe {
            if SetupDiEnumDeviceInterfaces(set.0, null(), guid, index, &mut iface) == 0 {
                return if GetLastError() == ERROR_NO_MORE_ITEMS {
                    Ok(())
                } else {
                    Err(last_error())
                };
            }
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(
                set.0,
                &iface,
                detail,
                size_of_val(&storage) as u32,
                &mut required,
                &mut data,
            ) == 0
            {
                return Err(last_error());
            }
            if required as usize > size_of_val(&storage)
                || (required as usize) < size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>()
            {
                return Err(Reason::Error);
            }
            let id = set.instance(&data)?;
            let path = std::slice::from_raw_parts(
                std::ptr::addr_of!((*detail).DevicePath).cast::<u16>(),
                (required as usize - 4) / 2,
            );
            if !path.contains(&0) {
                return Err(Reason::Error);
            }
            let file = CreateFileW(
                path.as_ptr(),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            );
            visit(
                &id,
                if file == INVALID_HANDLE_VALUE {
                    Err(last_error())
                } else {
                    Ok(OwnedHandle::from_raw_handle(file))
                },
            );
        }
    }
    Err(Reason::Error)
}

/// Для отдельного наблюдения запрашиваем только класс видеоадаптеров.
pub(super) fn display_devices(deadline: Instant) -> Read<Vec<FoundDevice>> {
    let set = InfoSet::new(&GUID_DEVCLASS_DISPLAY, DIGCF_PRESENT)?;
    let mut list = Vec::new();
    for index in 0..MAX_DEVICES as u32 {
        if Instant::now() >= deadline {
            return Err(Reason::Timeout);
        }
        let Some(data) = set.item(index)? else {
            return Ok(list);
        };
        let id = set.instance(&data)?;
        let node = Node { set: &set, data };
        list.push(node.collect(&id, Some(true)));
    }
    Err(Reason::Error)
}
