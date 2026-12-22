//! Уведомления не создают строки устройств. Они только запрашивают ещё одно
//! перечисление, в том числе при подключении во время первого опроса.
use crate::{MissingReason, inventory::notification_pair};
use std::{
    ffi::c_void,
    ptr::null_mut,
    sync::atomic::{AtomicBool, Ordering},
};
use windows_sys::{
    Win32::{
        Devices::DeviceAndDriverInstallation::{
            CM_NOTIFY_ACTION, CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER,
            CM_NOTIFY_FILTER_FLAG_ALL_DEVICE_INSTANCES, CM_NOTIFY_FILTER_TYPE_DEVICEINSTANCE,
            CONFIGRET, CR_SUCCESS, HCMNOTIFICATION, PCM_NOTIFY_CALLBACK,
        },
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    },
    core::{s, w},
};

type Register = unsafe extern "system" fn(
    *const CM_NOTIFY_FILTER,
    *const c_void,
    PCM_NOTIFY_CALLBACK,
    *mut HCMNOTIFICATION,
) -> CONFIGRET;
type Unregister = unsafe extern "system" fn(HCMNOTIFICATION) -> CONFIGRET;

unsafe extern "system" fn notify(
    _: HCMNOTIFICATION,
    context: *const c_void,
    _: CM_NOTIFY_ACTION,
    _: *const CM_NOTIFY_EVENT_DATA,
    _: u32,
) -> u32 {
    // Память остаётся выделенной до завершения последнего обращения.
    if !context.is_null() {
        unsafe { &*context.cast::<AtomicBool>() }.store(true, Ordering::Release);
    }
    0
}

pub(super) struct Notifications {
    flag: *mut AtomicBool,
    handle: HCMNOTIFICATION,
    module: HMODULE,
    unregister: Unregister,
}

impl Notifications {
    pub fn subscribe() -> Result<Self, MissingReason> {
        let filter = CM_NOTIFY_FILTER {
            cbSize: size_of::<CM_NOTIFY_FILTER>() as u32,
            FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINSTANCE,
            Flags: CM_NOTIFY_FILTER_FLAG_ALL_DEVICE_INSTANCES,
            ..Default::default()
        };
        unsafe {
            let module =
                LoadLibraryExW(w!("cfgmgr32.dll"), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if module.is_null() {
                return Err(MissingReason::Unsupported);
            }
            let Some((register, unregister)) = notification_pair(
                GetProcAddress(module, s!("CM_Register_Notification")),
                GetProcAddress(module, s!("CM_Unregister_Notification")),
            ) else {
                FreeLibrary(module);
                return Err(MissingReason::Unsupported);
            };
            // Обе сигнатуры соответствуют cfgmgr32.h. На системах без пары
            // функций остаётся доступным ручное обновление.
            let register: Register = std::mem::transmute(register);
            let unregister: Unregister = std::mem::transmute(unregister);
            let flag = Box::into_raw(Box::new(AtomicBool::new(false)));
            let mut handle = null_mut();
            if register(&filter, flag.cast(), Some(notify), &mut handle) != CR_SUCCESS {
                drop(Box::from_raw(flag));
                FreeLibrary(module);
                return Err(MissingReason::Error);
            }
            Ok(Self {
                flag,
                handle,
                module,
                unregister,
            })
        }
    }

    pub fn take(&self) -> bool {
        unsafe { &*self.flag }.swap(false, Ordering::AcqRel)
    }
}

impl Drop for Notifications {
    fn drop(&mut self) {
        unsafe {
            // При отказе нельзя освобождать адрес, которым всё ещё может
            // пользоваться системный callback. Снятие идёт вне callback.
            if (self.unregister)(self.handle) == CR_SUCCESS {
                drop(Box::from_raw(self.flag));
                FreeLibrary(self.module);
            }
        }
    }
}
