//! Подключение только запрашивает перечисление. При отключении сохраняем
//! ключ, иначе быстрый возврат во время долгого опроса скроет разрыв.
use crate::{DeviceKey, MAX_DEVICES, MissingReason, inventory::notification_pair};
use std::{
    ffi::c_void,
    mem::offset_of,
    ptr::null_mut,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, SyncSender, sync_channel},
    },
};
use windows_sys::{
    Win32::{
        Devices::DeviceAndDriverInstallation::{
            CM_NOTIFY_ACTION, CM_NOTIFY_ACTION_DEVICEINSTANCEREMOVED, CM_NOTIFY_EVENT_DATA,
            CM_NOTIFY_FILTER, CM_NOTIFY_FILTER_FLAG_ALL_DEVICE_INSTANCES,
            CM_NOTIFY_FILTER_TYPE_DEVICEINSTANCE, CONFIGRET, CR_SUCCESS, HCMNOTIFICATION,
            MAX_DEVICE_ID_LEN, PCM_NOTIFY_CALLBACK,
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

type Instance = [u16; MAX_DEVICE_ID_LEN as usize];

struct Signals {
    refresh: AtomicBool,
    overflow: AtomicBool,
    removed: SyncSender<Instance>,
}

impl Signals {
    fn new(capacity: usize) -> (Self, Receiver<Instance>) {
        let (removed, receive) = sync_channel(capacity);
        (
            Self {
                refresh: AtomicBool::new(false),
                overflow: AtomicBool::new(false),
                removed,
            },
            receive,
        )
    }
}

// CM_NOTIFY_EVENT_DATA заканчивается массивом переменной длины. Указатель
// Windows действителен только в callback. Копируем максимум MAX_DEVICE_ID_LEN
// символов в заранее ограниченную очередь, не блокируя поток Configuration Manager.
unsafe fn instance(data: *const CM_NOTIFY_EVENT_DATA, bytes: usize) -> Option<Instance> {
    const OFFSET: usize = offset_of!(CM_NOTIFY_EVENT_DATA, u);
    if data.is_null()
        || bytes < OFFSET + 4
        || !bytes.is_multiple_of(2)
        || unsafe { data.cast::<i32>().read_unaligned() } != CM_NOTIFY_FILTER_TYPE_DEVICEINSTANCE
    {
        return None;
    }
    let pointer = unsafe { data.cast::<u8>().add(OFFSET).cast::<u16>() };
    let mut buffer = [0; MAX_DEVICE_ID_LEN as usize];
    for (i, word) in buffer.iter_mut().take((bytes - OFFSET) / 2).enumerate() {
        *word = unsafe { pointer.add(i).read_unaligned() };
        if *word == 0 {
            return (i != 0).then_some(buffer);
        }
    }
    None
}

unsafe extern "system" fn notify(
    _: HCMNOTIFICATION,
    context: *const c_void,
    action: CM_NOTIFY_ACTION,
    data: *const CM_NOTIFY_EVENT_DATA,
    bytes: u32,
) -> u32 {
    // Память остаётся выделенной до завершения последнего обращения.
    if !context.is_null() {
        let flags = unsafe { &*context.cast::<Signals>() };
        if action == CM_NOTIFY_ACTION_DEVICEINSTANCEREMOVED
            && unsafe { instance(data, bytes as usize) }
                .is_none_or(|id| flags.removed.try_send(id).is_err())
        {
            flags.overflow.store(true, Ordering::Release);
        }
        flags.refresh.store(true, Ordering::Release);
    }
    0
}

pub(super) struct Notifications {
    flag: *mut Signals,
    receiver: Receiver<Instance>,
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
            let (flags, receiver) = Signals::new(MAX_DEVICES);
            let flag = Box::into_raw(Box::new(flags));
            let mut handle = null_mut();
            if register(&filter, flag.cast(), Some(notify), &mut handle) != CR_SUCCESS {
                drop(Box::from_raw(flag));
                FreeLibrary(module);
                return Err(MissingReason::Error);
            }
            Ok(Self {
                flag,
                receiver,
                handle,
                module,
                unregister,
            })
        }
    }

    pub fn take(&self) -> Option<(Vec<DeviceKey>, bool)> {
        let flags = unsafe { &*self.flag };
        if !flags.refresh.swap(false, Ordering::AcqRel) {
            return None;
        }
        let mut overflow = flags.overflow.swap(false, Ordering::AcqRel);
        let mut removed = Vec::new();
        for id in self.receiver.try_iter().take(MAX_DEVICES) {
            if let Some(key) = super::inventory::wide(&id) {
                removed.push(DeviceKey::new(&key));
            } else {
                overflow = true;
            }
        }
        Some((removed, overflow))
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

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        CM_NOTIFY_ACTION_DEVICEINSTANCEREMOVED, CM_NOTIFY_ACTION_DEVICEINSTANCESTARTED,
    };
    #[test]
    fn only_removal_copies_the_bounded_instance_before_callback_returns() {
        let (flags, receiver) = Signals::new(1);
        let mut payload = [0u32; 64];
        payload[0] = CM_NOTIFY_FILTER_TYPE_DEVICEINSTANCE as u32;
        let instance: Vec<_> = r"USB\DEMO\TEST".encode_utf16().chain([0]).collect();
        let bytes = (8 + instance.len() * 2) as u32;
        let id = payload[2..].as_mut_ptr().cast::<u16>();
        unsafe {
            std::ptr::copy_nonoverlapping(instance.as_ptr(), id, instance.len());
        }
        let send = |action, size| unsafe {
            notify(
                null_mut(),
                (&raw const flags).cast(),
                action,
                payload.as_ptr().cast(),
                size,
            )
        };
        send(CM_NOTIFY_ACTION_DEVICEINSTANCESTARTED, bytes);
        assert!(flags.refresh.swap(false, Ordering::AcqRel));
        assert!(receiver.try_recv().is_err());
        send(CM_NOTIFY_ACTION_DEVICEINSTANCEREMOVED, bytes - 2);
        assert!(receiver.try_recv().is_err());
        assert!(flags.overflow.swap(false, Ordering::AcqRel));
        send(CM_NOTIFY_ACTION_DEVICEINSTANCEREMOVED, bytes);
        assert!(flags.refresh.swap(false, Ordering::AcqRel));
        send(CM_NOTIFY_ACTION_DEVICEINSTANCEREMOVED, bytes);
        assert!(flags.overflow.swap(false, Ordering::AcqRel));
        payload.fill(0);
        let copied = receiver.try_recv().unwrap();
        assert_eq!(&copied[..instance.len()], instance);
        assert!(receiver.try_recv().is_err());
    }
}
