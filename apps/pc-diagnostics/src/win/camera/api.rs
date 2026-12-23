//! Windows N без Media Feature Pack всё равно должна открывать окно.
//! Статического импорта mf*.dll нет. Сигнатуры соответствуют mfapi.h,
//! mfidl.h и mfreadwrite.h. Объекты освобождаются до MFShutdown.
use super::*;
use std::ffi::c_void;
use windows_sys::{
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    },
    core::{s, w},
};

struct Module(HMODULE);
impl Module {
    fn load(name: *const u16) -> Result<Self, Failure> {
        let module = unsafe { LoadLibraryExW(name, null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null() {
            Err(Failure::Unsupported)
        } else {
            Ok(Self(module))
        }
    }
}
impl Drop for Module {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}

type Startup = unsafe extern "system" fn(u32, u32) -> HRESULT;
type Shutdown = unsafe extern "system" fn() -> HRESULT;
type Attributes = unsafe extern "system" fn(*mut Option<IMFAttributes>, u32) -> HRESULT;
type MediaType = unsafe extern "system" fn(*mut Option<IMFMediaType>) -> HRESULT;
type Enumerate =
    unsafe extern "system" fn(*mut c_void, *mut *mut Option<IMFActivate>, *mut u32) -> HRESULT;
type CreateReader =
    unsafe extern "system" fn(*mut c_void, *mut c_void, *mut Option<IMFSourceReader>) -> HRESULT;

pub(super) struct Media {
    shutdown: Shutdown,
    attributes: Attributes,
    media_type: MediaType,
    enumerate: Enumerate,
    create: CreateReader,
    _modules: [Module; 3],
}

impl Media {
    pub(super) fn start() -> Result<Self, Failure> {
        let platform = Module::load(w!("mfplat.dll"))?;
        let devices = Module::load(w!("mf.dll"))?;
        let rw = Module::load(w!("mfreadwrite.dll"))?;
        macro_rules! function {
            ($lib:ident,$name:literal,$ty:ty) => {
                unsafe {
                    let symbol = GetProcAddress($lib.0, s!($name)).ok_or(Failure::Unsupported)?;
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(symbol)
                }
            };
        }
        let start = function!(platform, "MFStartup", Startup);
        let shutdown = function!(platform, "MFShutdown", Shutdown);
        let attributes = function!(platform, "MFCreateAttributes", Attributes);
        let media_type = function!(platform, "MFCreateMediaType", MediaType);
        let enumerate = function!(devices, "MFEnumDeviceSources", Enumerate);
        let create = function!(rw, "MFCreateSourceReaderFromMediaSource", CreateReader);
        unsafe { start(MF_VERSION, MFSTARTUP_FULL) }
            .ok()
            .map_err(status)?;
        Ok(Self {
            shutdown,
            attributes,
            media_type,
            enumerate,
            create,
            _modules: [rw, devices, platform],
        })
    }

    pub(super) fn attributes(&self) -> Result<IMFAttributes, Failure> {
        let mut attributes = None;
        unsafe { (self.attributes)(&mut attributes, 4) }
            .ok()
            .map_err(status)?;
        attributes.ok_or(Failure::Error)
    }

    pub(super) fn rgb(&self) -> Result<IMFMediaType, Failure> {
        let mut format = None;
        unsafe {
            (self.media_type)(&mut format).ok().map_err(status)?;
            let format = format.ok_or(Failure::Error)?;
            format
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(status)?;
            format
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                .map_err(status)?;
            Ok(format)
        }
    }

    pub(super) fn reader(
        &self,
        source: &IMFMediaSource,
        options: &IMFAttributes,
    ) -> Result<IMFSourceReader, Failure> {
        let mut reader = None;
        unsafe { (self.create)(source.as_raw(), options.as_raw(), &mut reader) }
            .ok()
            .map_err(status)?;
        reader.ok_or(Failure::Error)
    }

    pub(super) fn devices(&self) -> Result<Vec<IMFActivate>, Failure> {
        let attributes = self.attributes()?;
        let mut ptr = null_mut();
        let mut count = 0;
        unsafe {
            attributes
                .SetGUID(
                    &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                    &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
                )
                .map_err(status)?;
            (self.enumerate)(attributes.as_raw(), &mut ptr, &mut count)
                .ok()
                .map_err(status)?;
            if ptr.is_null() {
                return if count == 0 {
                    Ok(vec![])
                } else {
                    Err(Failure::Error)
                };
            }
            let rows = std::slice::from_raw_parts_mut(ptr, count as usize);
            let mut list = Vec::new();
            for entry in rows {
                if let Some(device) = entry.take()
                    && list.len() < crate::MAX_DEVICES
                {
                    list.push(device)
                }
            }
            CoTaskMemFree(Some(ptr.cast()));
            if list.len() != count as usize {
                return Err(Failure::Error);
            }
            Ok(list)
        }
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.shutdown)();
        }
    }
}
