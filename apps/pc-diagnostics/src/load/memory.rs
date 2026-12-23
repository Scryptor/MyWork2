use super::LaunchError;

const GIB: u64 = 1 << 30;

pub fn memory_budget(available: u64) -> Option<u64> {
    let limit = (available / 4)
        .min(GIB)
        .min(available.saturating_sub(2 * GIB));
    let bytes = limit / 4096 * 4096;
    (bytes != 0).then_some(bytes)
}

pub fn reserve_memory<T>(
    available: u64,
    allocate: impl FnOnce(u64) -> Option<T>,
) -> Result<T, LaunchError> {
    memory_budget(available)
        .and_then(allocate)
        .ok_or(LaunchError::Memory)
}

#[cfg(any(test, windows))]
pub(super) fn fill_page(
    words: &mut [u64],
    offset: u64,
    pattern: u64,
    mut permitted: impl FnMut() -> bool,
) -> Result<(), LaunchError> {
    use super::{Block, BlockResult, verify_block};
    for (i, page) in words.chunks_mut(512).enumerate() {
        if !permitted() {
            return Err(LaunchError::Revoked);
        }
        let offset = offset + i as u64 * 512;
        for (index, word) in page.iter_mut().enumerate() {
            *word = pattern ^ (offset + index as u64);
        }
        let words = std::hint::black_box(page);
        if verify_block(&Block::Memory {
            words,
            offset,
            pattern,
        }) == BlockResult::Mismatch
        {
            return Err(LaunchError::Calculation);
        }
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn available() -> Result<u64, LaunchError> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 || m.ullTotalPhys < m.ullAvailPhys {
        return Err(LaunchError::Memory);
    }
    Ok(m.ullAvailPhys)
}

#[cfg(windows)]
pub(super) fn run(
    slot: &crate::win::job::Slot,
    mut permit: super::Permit,
) -> Result<(), LaunchError> {
    use std::sync::atomic::Ordering::Release;
    use windows_sys::Win32::System::Memory::*;
    struct Pages(*mut core::ffi::c_void, usize);
    impl Drop for Pages {
        fn drop(&mut self) {
            unsafe {
                VirtualFree(self.0, 0, MEM_RELEASE);
            }
        }
    }
    if !slot.permits(&mut permit) {
        return Err(LaunchError::Revoked);
    }
    let pages = reserve_memory(available()?, |bytes| {
        let address = unsafe {
            VirtualAlloc(
                std::ptr::null(),
                bytes as usize,
                MEM_RESERVE | MEM_COMMIT,
                PAGE_READWRITE,
            )
        };
        (!address.is_null()).then(|| Pages(address, bytes as usize))
    })?;
    if !slot.permits(&mut permit) {
        return Err(LaunchError::Revoked);
    }
    // VirtualAlloc выдаёт собственные нулевые страницы, вплоть до конца блока.
    let words = unsafe { std::slice::from_raw_parts_mut(pages.0.cast::<u64>(), pages.1 / 8) };
    slot.threads.store(1, Release);
    slot.allocated.store(pages.1 as u64, Release);
    let mut pattern = 0xaaaa_aaaa_aaaa_aaaa;
    loop {
        for (page, chunk) in words.chunks_mut(512).enumerate() {
            if page.is_multiple_of(256) && available()? < 2 * GIB {
                return Err(LaunchError::Memory);
            }
            if !slot.permits(&mut permit) {
                return Err(LaunchError::Revoked);
            }
            slot.mark_started();
            fill_page(chunk, page as u64 * 512, pattern, || {
                slot.permits(&mut permit)
            })?;
            slot.verified.fetch_add(1, Release);
            slot.tested.fetch_max((page as u64 + 1) * 4096, Release);
        }
        pattern = !pattern;
    }
}
