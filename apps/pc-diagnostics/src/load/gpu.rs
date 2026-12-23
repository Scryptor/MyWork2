use crate::telemetry::Adapter;

pub fn selected_adapter(expected: Adapter, actual: Adapter, software: bool, remote: bool) -> bool {
    !software && !remote && expected.luid != 0 && expected.location.is_some() && expected == actual
}

#[cfg(any(test, windows))]
pub(crate) fn same_device(
    key: &crate::DeviceKey,
    target: &crate::Device,
    expected: Adapter,
    nodes: &mut [crate::FoundDevice],
    cards: &[Adapter],
) -> bool {
    use crate::{
        DeviceId, Uuid,
        telemetry::{Match, bind_adapters},
    };
    if cards.iter().filter(|a| a.luid == expected.luid).count() != 1
        || expected.location.is_none()
        || nodes.iter().filter(|n| n.key == *key).count() != 1
    {
        return false;
    }
    let devices: Vec<_> = nodes
        .iter_mut()
        .enumerate()
        .map(|(i, node)| {
            node.device.id = DeviceId::local(Uuid::nil(), i);
            node.device.clone()
        })
        .collect();
    cards
        .iter()
        .zip(bind_adapters(cards, &devices))
        .any(|(adapter, binding)| {
            let Match::Unique(id) = binding else {
                return false;
            };
            *adapter == expected
                && nodes.iter().any(|node| {
                    let d = &node.device;
                    d.id == id
                        && node.key == *key
                        && d.location == expected.location.map(|addr| addr.to_string())
                        && d.location == target.location
                        && d.hardware_ids == target.hardware_ids
                        && d.problem_code.unwrap_or_default() == 0
                        && d.started != Some(false)
                        && d.driver
                            .as_ref()
                            .is_none_or(|driver| driver.basic_display != Some(true))
                })
        })
}

#[cfg(windows)]
pub(super) fn run(
    slot: &crate::win::job::Slot,
    permit: super::Permit,
    adapter: Adapter,
) -> Result<(), super::LaunchError> {
    d3d::dispatch(slot, permit, adapter)
}

#[cfg(windows)]
mod d3d {
    use super::*;
    use crate::{
        load::{Block, BlockResult, LaunchError, Permit, cpu::GPU_LANES, verify_block},
        win::{elevation, job::Slot, native},
    };
    use std::{
        ffi::c_void,
        os::windows::ffi::OsStrExt,
        ptr::{null, null_mut},
        sync::atomic::Ordering::Release,
    };
    use windows::{
        Win32::{
            Foundation::HMODULE,
            Graphics::{
                Direct3D::{
                    D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_11_0,
                    Fxc::{D3DCOMPILE_ENABLE_STRICTNESS, D3DCOMPILE_OPTIMIZATION_LEVEL3},
                    ID3DBlob,
                },
                Direct3D11::*,
                Dxgi::*,
            },
        },
        core::Interface,
    };
    use windows_sys::Win32::{
        Foundation::FreeLibrary,
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    };

    fn shader() -> Option<Vec<u8>> {
        type Compile = unsafe extern "system" fn(
            *const c_void,
            usize,
            *const u8,
            *const c_void,
            *mut c_void,
            *const u8,
            *const u8,
            u32,
            u32,
            *mut *mut c_void,
            *mut *mut c_void,
        ) -> i32;
        struct Library(*mut c_void);
        impl Drop for Library {
            fn drop(&mut self) {
                unsafe {
                    FreeLibrary(self.0);
                }
            }
        }
        let path = elevation::system32()?.join("d3dcompiler_47.dll");
        let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        let source = include_bytes!("check.hlsl");
        unsafe {
            let raw = LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            if raw.is_null() {
                return None;
            }
            let library = Library(raw);
            let compile: Compile =
                std::mem::transmute(GetProcAddress(library.0, c"D3DCompile".as_ptr().cast())?);
            let mut output = null_mut();
            if compile(
                source.as_ptr().cast(),
                source.len(),
                null(),
                null(),
                null_mut(),
                c"main".as_ptr().cast(),
                c"cs_5_0".as_ptr().cast(),
                D3DCOMPILE_ENABLE_STRICTNESS | D3DCOMPILE_OPTIMIZATION_LEVEL3,
                0,
                &mut output,
                null_mut(),
            ) < 0
                || output.is_null()
            {
                return None;
            }
            let blob = ID3DBlob::from_raw(output);
            let bytes = blob.GetBufferSize();
            let ptr = blob.GetBufferPointer().cast::<u8>();
            if ptr.is_null() || !(1..=1024 * 1024).contains(&bytes) {
                return None;
            }
            Some(std::slice::from_raw_parts(ptr, bytes).to_vec())
        }
    }

    fn matches(expected: Adapter, desc: DXGI_ADAPTER_DESC1) -> bool {
        let luid = ((desc.AdapterLuid.HighPart as u64) << 32) | u64::from(desc.AdapterLuid.LowPart);
        if expected.luid != luid {
            return false;
        }
        let Ok(all) = native::enumerate_adapters() else {
            return false;
        };
        let mut found = all.into_iter().filter(|a| a.luid == luid);
        let Some(actual) = found.next() else {
            return false;
        };
        found.next().is_none()
            && actual.vendor_id == desc.VendorId
            && actual.device_id == desc.DeviceId
            && actual.subsystem_id.unwrap_or(0) == desc.SubSysId
            && selected_adapter(
                expected,
                actual,
                desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0,
                desc.Flags & DXGI_ADAPTER_FLAG_REMOTE.0 as u32 != 0,
            )
    }

    fn device(expected: Adapter) -> Option<(ID3D11Device, ID3D11DeviceContext)> {
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
            for i in 0..crate::MAX_DEVICES as u32 {
                let item = factory.EnumAdapters1(i).ok()?;
                if !matches(expected, item.GetDesc1().ok()?) {
                    continue;
                }
                let (mut device, mut context) = (None, None);
                let mut level = Default::default();
                D3D11CreateDevice(
                    &item,
                    D3D_DRIVER_TYPE_UNKNOWN,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_FLAG(0),
                    Some(&[D3D_FEATURE_LEVEL_11_0]),
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    Some(&mut level),
                    Some(&mut context),
                )
                .ok()?;
                let device = device?;
                let dxgi: IDXGIDevice = device.cast().ok()?;
                let actual: IDXGIAdapter1 = dxgi.GetAdapter().ok()?.cast().ok()?;
                if level != D3D_FEATURE_LEVEL_11_0 || !matches(expected, actual.GetDesc1().ok()?) {
                    return None;
                }
                return Some((device, context?));
            }
        }
        None
    }

    pub(super) fn dispatch(
        slot: &Slot,
        mut permit: Permit,
        expected: Adapter,
    ) -> Result<(), LaunchError> {
        if !slot.permits(&mut permit) {
            return Err(LaunchError::Revoked);
        }
        let code = shader().ok_or(LaunchError::Component)?;
        if !slot.permits(&mut permit) {
            return Err(LaunchError::Revoked);
        }
        let (device, context) = device(expected).ok_or(LaunchError::Device)?;
        let mut kernel = None;
        let mut target = None;
        let mut readback = None;
        let mut view = None;
        let size = (GPU_LANES * 4) as u32;
        let output = D3D11_BUFFER_DESC {
            ByteWidth: size,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_UNORDERED_ACCESS.0 as u32,
            MiscFlags: D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as u32,
            StructureByteStride: 4,
            ..Default::default()
        };
        let staging = D3D11_BUFFER_DESC {
            ByteWidth: size,
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..Default::default()
        };
        let descriptor = D3D11_UNORDERED_ACCESS_VIEW_DESC {
            ViewDimension: D3D11_UAV_DIMENSION_BUFFER,
            Anonymous: D3D11_UNORDERED_ACCESS_VIEW_DESC_0 {
                Buffer: D3D11_BUFFER_UAV {
                    FirstElement: 0,
                    NumElements: GPU_LANES as u32,
                    Flags: 0,
                },
            },
            ..Default::default()
        };
        unsafe {
            device
                .CreateComputeShader(&code, None, Some(&mut kernel))
                .map_err(|_| LaunchError::Device)?;
            device
                .CreateBuffer(&output, None, Some(&mut target))
                .map_err(|_| LaunchError::Device)?;
            device
                .CreateBuffer(&staging, None, Some(&mut readback))
                .map_err(|_| LaunchError::Device)?;
            let target = target.ok_or(LaunchError::Device)?;
            let readback = readback.ok_or(LaunchError::Device)?;
            device
                .CreateUnorderedAccessView(&target, Some(&descriptor), Some(&mut view))
                .map_err(|_| LaunchError::Device)?;
            context.CSSetShader(&kernel.ok_or(LaunchError::Device)?, None);
            let uav = view.as_ref().ok_or(LaunchError::Device)?;
            slot.threads.store(1, Release);
            loop {
                // На очереди не более одной порции. До следующей требуется
                // чтение всех результатов, включая последнюю дорожку.
                if !slot.permits(&mut permit) {
                    return Err(LaunchError::Revoked);
                }
                device
                    .GetDeviceRemovedReason()
                    .map_err(|_| LaunchError::Device)?;
                context.CSSetUnorderedAccessViews(0, 1, Some(&view), None);
                context.ClearUnorderedAccessViewUint(uav, &[u32::MAX; 4]);
                if !slot.permits(&mut permit) {
                    return Err(LaunchError::Revoked);
                }
                slot.mark_started();
                context.Dispatch(GPU_LANES as u32 / 64, 1, 1);
                context.CSSetUnorderedAccessViews(0, 1, Some(&None), None);
                if !slot.permits(&mut permit) {
                    return Err(LaunchError::Revoked);
                }
                context.CopyResource(&readback, &target);
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                context
                    .Map(&readback, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                    .map_err(|_| LaunchError::Device)?;
                let valid = !mapped.pData.is_null()
                    && mapped.RowPitch >= size
                    && verify_block(&Block::Gpu(std::slice::from_raw_parts(
                        mapped.pData.cast::<u32>(),
                        GPU_LANES,
                    ))) == BlockResult::Verified;
                context.Unmap(&readback, 0);
                if !valid {
                    return Err(LaunchError::Calculation);
                }
                slot.verified.fetch_add(1, Release);
            }
        }
    }
}
