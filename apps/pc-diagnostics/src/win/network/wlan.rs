//! Метод ACM уведомляет обо всех интерфейсах. Контекст — только неповторяющийся
//! номер подписки. Callback не разыменовывает адресов, принадлежащих окну.
use super::*;
use crate::CheckReason;
use std::{
    collections::HashMap,
    ffi::c_void,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
};
use windows_sys::Win32::NetworkManagement::WiFi::*;

struct Wlan(HANDLE);
impl Drop for Wlan {
    fn drop(&mut self) {
        unsafe {
            WlanCloseHandle(self.0, null());
        }
    }
}
struct Owned<T>(*mut T);
impl<T> Drop for Owned<T> {
    fn drop(&mut self) {
        unsafe {
            WlanFreeMemory(self.0.cast());
        }
    }
}
impl Wlan {
    fn open() -> Result<Self, Failure> {
        let mut handle = null_mut();
        let mut version = 0;
        api(unsafe { WlanOpenHandle(2, null(), &mut version, &mut handle) })?;
        if handle.is_null() {
            return Err(Failure::Error);
        }
        Ok(Self(handle))
    }

    fn interfaces(&self) -> Result<Vec<WLAN_INTERFACE_INFO>, Failure> {
        let mut ptr = null_mut();
        api(unsafe { WlanEnumInterfaces(self.0, null(), &mut ptr) })?;
        if ptr.is_null() {
            return Err(Failure::Error);
        }
        let _owned = Owned(ptr);
        unsafe {
            let size = (*ptr).dwNumberOfItems as usize;
            if size > MAX_DEVICES {
                return Err(Failure::Error);
            }
            Ok(std::slice::from_raw_parts((&raw const (*ptr).InterfaceInfo).cast(), size).to_vec())
        }
    }

    fn query(
        &self,
        id: &GUID,
        opcode: WLAN_INTF_OPCODE,
    ) -> Result<(Owned<c_void>, usize), CheckReason> {
        let mut data = null_mut();
        let mut bytes = 0;
        let result = unsafe {
            WlanQueryInterface(
                self.0,
                id,
                opcode,
                null(),
                &mut bytes,
                &mut data,
                null_mut(),
            )
        };
        match result {
            ERROR_SUCCESS if !data.is_null() => Ok((Owned(data), bytes as usize)),
            ERROR_ACCESS_DENIED => Err(CheckReason::Denied),
            ERROR_NOT_SUPPORTED => Err(CheckReason::Unsupported),
            _ => Err(CheckReason::Error),
        }
    }

    fn signal(&self, id: &GUID) -> Result<Signal, CheckReason> {
        let (data, bytes) = self.query(id, wlan_intf_opcode_current_connection)?;
        if bytes < size_of::<WLAN_CONNECTION_ATTRIBUTES>() {
            return Err(CheckReason::Error);
        }
        let row = unsafe { &*data.0.cast::<WLAN_CONNECTION_ATTRIBUTES>() };
        let signal = &row.wlanAssociationAttributes;
        Ok(Signal {
            quality: signal.wlanSignalQuality,
            rx_kbps: signal.ulRxRate,
            tx_kbps: signal.ulTxRate,
        })
    }

    fn state(&self, id: &GUID) -> Result<RadioState, Failure> {
        let row = self
            .interfaces()?
            .into_iter()
            .find(|r| uuid(r.InterfaceGuid) == uuid(*id))
            .ok_or(Failure::Invalidated)?;
        Ok(match connected(row.isState) {
            Some(true) => RadioState::Connected(self.signal(id)),
            None => RadioState::Changing,
            Some(false) => match self.query(id, wlan_intf_opcode_radio_state) {
                Ok((data, n)) => unsafe { radio_data(data.0, n) },
                Err(why) => RadioState::Unavailable(why),
            },
        })
    }

    fn seen(&self, id: &GUID) -> Result<u32, Failure> {
        let mut ptr = null_mut();
        api(unsafe { WlanGetAvailableNetworkList(self.0, id, 0, null(), &mut ptr) })?;
        if ptr.is_null() {
            return Err(Failure::Error);
        }
        let _owned = Owned(ptr);
        unsafe {
            let size = (*ptr).dwNumberOfItems as usize;
            if size > 65536 {
                return Err(Failure::Error);
            }
            Ok(available(std::slice::from_raw_parts(
                (&raw const (*ptr).Network).cast(),
                size,
            )))
        }
    }
}

fn connected(state: WLAN_INTERFACE_STATE) -> Option<bool> {
    if state == wlan_interface_state_connected
        || state == wlan_interface_state_ad_hoc_network_formed
    {
        Some(true)
    } else if state == wlan_interface_state_disconnected {
        Some(false)
    } else {
        None
    }
}

/// Буфер запроса содержит заголовок и сведения не более чем о 64 PHY.
/// Не формируем ссылку на полную структуру, если вернулась лишь её часть.
pub(super) unsafe fn radio_data(data: *const c_void, n: usize) -> RadioState {
    let header = std::mem::offset_of!(WLAN_RADIO_STATE, PhyRadioState);
    if n < header || data.is_null() {
        return RadioState::Unavailable(CheckReason::Error);
    }
    let count = unsafe { data.cast::<u32>().read_unaligned() } as usize;
    let mut state = WLAN_RADIO_STATE::default();
    if count > state.PhyRadioState.len()
        || n < header + count * size_of_val(&state.PhyRadioState[0])
    {
        return RadioState::Unavailable(CheckReason::Error);
    }
    unsafe {
        std::ptr::copy_nonoverlapping(
            data.cast::<u8>(),
            (&raw mut state).cast(),
            n.min(size_of::<WLAN_RADIO_STATE>()),
        )
    };
    radio(&state)
}

pub(super) fn radio(state: &WLAN_RADIO_STATE) -> RadioState {
    let Some(phys) = state.PhyRadioState.get(..state.dwNumberOfPhys as usize) else {
        return RadioState::Unavailable(CheckReason::Error);
    };
    if phys.iter().any(|p| {
        p.dot11HardwareRadioState == dot11_radio_state_on
            && p.dot11SoftwareRadioState == dot11_radio_state_on
    }) {
        RadioState::On
    } else if !phys.is_empty()
        && phys.iter().all(|p| {
            p.dot11HardwareRadioState == dot11_radio_state_off
                || p.dot11SoftwareRadioState == dot11_radio_state_off
        })
    {
        RadioState::Off
    } else {
        RadioState::Unavailable(CheckReason::Absent)
    }
}

pub(super) fn available(rows: &[WLAN_AVAILABLE_NETWORK]) -> u32 {
    rows.iter()
        .filter(|n| n.bNetworkConnectable != 0 && n.uNumberOfBssids != 0)
        .count() as u32
}

type Sender = SyncSender<(Uuid, bool)>;
static ROUTES: LazyLock<Mutex<HashMap<usize, Sender>>> = LazyLock::new(Default::default);
static NEXT: AtomicUsize = AtomicUsize::new(1);

pub(super) struct Subscription {
    pub(super) token: usize,
}
impl Subscription {
    pub(super) fn new() -> (Self, Receiver<(Uuid, bool)>) {
        let token = NEXT.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::sync_channel(32);
        ROUTES.lock().unwrap().insert(token, tx);
        (Self { token }, rx)
    }
}
impl Drop for Subscription {
    fn drop(&mut self) {
        if let Ok(mut routes) = ROUTES.lock() {
            routes.remove(&self.token);
        }
    }
}

pub(super) unsafe extern "system" fn notify(data: *mut L2_NOTIFICATION_DATA, ctx: *mut c_void) {
    let Some(row) = (unsafe { data.as_ref() }) else {
        return;
    };
    if row.NotificationSource != WLAN_NOTIFICATION_SOURCE_ACM {
        return;
    }
    let success = row.NotificationCode == wlan_notification_acm_scan_complete as u32;
    if (success || row.NotificationCode == wlan_notification_acm_scan_fail as u32)
        && let Ok(routes) = ROUTES.lock()
        && let Some(sender) = routes.get(&(ctx as usize))
    {
        let _ = sender.try_send((uuid(row.InterfaceGuid), success));
    }
}

pub(super) fn interfaces() -> Result<Vec<(Uuid, String, Option<bool>)>, Failure> {
    Wlan::open()?.interfaces().map(|rows| {
        rows.into_iter()
            .map(|r| {
                (
                    uuid(r.InterfaceGuid),
                    wide(&r.strInterfaceDescription).unwrap_or_default(),
                    connected(r.isState),
                )
            })
            .collect()
    })
}

fn scan_error(failure: Failure) -> ScanResult {
    match failure {
        Failure::Denied => ScanResult::Denied,
        Failure::Timeout => ScanResult::Timeout,
        Failure::Unsupported | Failure::Service => ScanResult::Unavailable,
        _ => ScanResult::Failed,
    }
}

fn scan(wlan: &Wlan, guid: &GUID, sink: &Publisher) -> Result<ScanResult, Failure> {
    let (subscription, rx) = Subscription::new();
    api(unsafe {
        WlanRegisterNotification(
            wlan.0,
            WLAN_NOTIFICATION_SOURCE_ACM,
            0,
            Some(notify),
            subscription.token as *const _,
            null(),
            null_mut(),
        )
    })?;
    let result = (|| {
        if sink.closed() || wifi_action(wlan.state(guid)?) != WifiAction::Scan {
            return Ok(ScanResult::Unavailable);
        }
        while rx.try_recv().is_ok() {}
        let end = Instant::now() + Duration::from_secs(5);
        let mut waiting = ScanWait::new(uuid(*guid), end);
        api(unsafe { WlanScan(wlan.0, guid, null(), null(), null()) })?;
        while Instant::now() < end && !sink.closed() {
            if let Ok((id, success)) = rx.recv_timeout(Duration::from_millis(50))
                && let Some(result) = waiting.notice(id, success, Instant::now())
            {
                if let Err(failure) = result {
                    return Ok(failure);
                }
                if sink.closed() {
                    return Ok(ScanResult::Unavailable);
                }
                let count = wlan.seen(guid)?;
                return Ok(if Instant::now() < end {
                    ScanResult::Complete(count)
                } else {
                    ScanResult::Timeout
                });
            }
        }
        Ok(ScanResult::Timeout)
    })();
    // Отмена ждёт выхода callback. Никаких блокировок и вызовов окна здесь нет.
    unsafe {
        WlanRegisterNotification(
            wlan.0,
            WLAN_NOTIFICATION_SOURCE_NONE,
            0,
            None,
            null(),
            null(),
            null_mut(),
        );
    }
    result
}

pub(super) fn inspect(id: Uuid, sink: &Publisher) -> Result<Update, Failure> {
    let wlan = Wlan::open()?;
    let guid = GUID::from_u128(id.as_u128());
    let mut state = wlan.state(&guid)?;
    let result = if wifi_action(state) == WifiAction::Scan {
        let result = scan(&wlan, &guid, sink).unwrap_or_else(scan_error);
        if !sink.closed() && !matches!(result, ScanResult::Timeout) {
            state = wlan.state(&guid)?;
        }
        result
    } else {
        ScanResult::Unavailable
    };
    Ok(Update::Wifi(state, result))
}
