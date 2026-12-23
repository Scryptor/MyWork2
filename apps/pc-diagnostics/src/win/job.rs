//! Один владелец Job Object. Для каждой цели создаётся отдельная безымянная
//! секция в памяти. В неё пишется абсолютная граница разрешения по QPC,
//! а не длительность, отсчитываемая от получения команды.
use crate::load::{LaunchError, Permit};
use std::{
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr::{null, null_mut},
    sync::atomic::{
        AtomicBool, AtomicU32, AtomicU64,
        Ordering::{Acquire, Release},
    },
};
use windows_sys::Win32::{
    Foundation::*,
    Security::SECURITY_ATTRIBUTES,
    System::{
        JobObjects::*,
        Memory::*,
        Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
        Threading::*,
    },
};

const CHANNEL: &str = "MWDIAG_SECTION";
const VERSION: u32 = 2;

pub(crate) fn monotonic_ms() -> u64 {
    let (mut value, mut frequency) = (0, 0);
    if unsafe { QueryPerformanceFrequency(&mut frequency) } == 0
        || frequency <= 0
        || unsafe { QueryPerformanceCounter(&mut value) } == 0
        || value < 0
    {
        return u64::MAX;
    }
    ((value as u128 * 1000) / frequency as u128) as u64
}

// В секции нет объектов с указателями или значений с закрытыми
// дискриминантами. Инициализируется владельцем до ResumeThread.
#[derive(Default)]
#[repr(C)]
pub(crate) struct Slot {
    version: AtomicU32,
    pub owner: AtomicU32,
    child: AtomicU32,
    pub work: AtomicU32,
    pub power: AtomicU32,
    pub adapter: [AtomicU64; 5],
    pub deadline: AtomicU64,
    pub cancelled: AtomicBool,
    pub ready: AtomicBool,
    pub finished: AtomicBool,
    pub started: AtomicU64,
    pub threads: AtomicU32,
    pub allocated: AtomicU64,
    pub verified: AtomicU64,
    pub tested: AtomicU64,
    pub error: AtomicU32,
    #[cfg(test)]
    sibling: AtomicU64,
    #[cfg(test)]
    test_exit: AtomicU64,
}

impl Slot {
    pub fn mark_started(&self) {
        if self.started.load(Acquire) == 0 {
            let _ = self
                .started
                .compare_exchange(0, monotonic_ms(), Release, Acquire);
        }
    }

    pub fn permits(&self, permit: &mut Permit) -> bool {
        let expires = self.deadline.load(Acquire);
        permit.accept(monotonic_ms(), expires) && !self.cancelled.load(Acquire)
    }
}

pub(crate) struct Mailbox(MEMORY_MAPPED_VIEW_ADDRESS);

impl Mailbox {
    fn map(handle: HANDLE) -> Result<Self, LaunchError> {
        let address = unsafe { MapViewOfFile(handle, FILE_MAP_WRITE, 0, 0, size_of::<Slot>()) };
        if address.Value.is_null() {
            return Err(LaunchError::Job);
        }
        Ok(Self(address))
    }

    pub fn slot(&self) -> &Slot {
        // Адрес выровнен на страницу, область живёт столько же, сколько владелец.
        unsafe { &*self.0.Value.cast::<Slot>() }
    }

    pub fn inherited() -> Result<Self, LaunchError> {
        let raw = std::env::var(CHANNEL)
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|&n| n != 0 && n != usize::MAX)
            .ok_or(LaunchError::Job)? as HANDLE;
        let mut flags = 0;
        if unsafe { GetHandleInformation(raw, &mut flags) } == 0
            || flags & HANDLE_FLAG_INHERIT == 0
            || !in_job(unsafe { GetCurrentProcess() }, null_mut())
        {
            return Err(LaunchError::Job);
        }
        let mailbox = Self::map(raw)?;
        let slot = mailbox.slot();
        if slot.child.load(Acquire) != std::process::id()
            || slot.version.load(Acquire) != VERSION
            || slot.owner.load(Acquire) == 0
            || slot.ready.load(Acquire)
            || slot.finished.load(Acquire)
            || slot.deadline.load(Acquire) != 0
            || slot.cancelled.load(Acquire)
        {
            return Err(LaunchError::Job);
        }
        // После MapViewOfFile больше не нужен сам дескриптор секции.
        unsafe {
            CloseHandle(raw);
        }
        Ok(mailbox)
    }
}

impl Drop for Mailbox {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(self.0);
        }
    }
}

pub(crate) struct Child {
    process: OwnedHandle,
    mailbox: Mailbox,
}

impl Child {
    pub fn slot(&self) -> &Slot {
        self.mailbox.slot()
    }
    pub fn exited(&self) -> bool {
        unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) == WAIT_OBJECT_0 }
    }
    pub fn completed(&self) -> bool {
        let mut code = 0;
        self.exited()
            && self.slot().finished.load(Acquire)
            && unsafe { GetExitCodeProcess(self.process.as_raw_handle(), &mut code) } != 0
            && code == 0
    }
    pub fn cancel(&self) {
        self.slot().cancelled.store(true, Release);
    }
}

fn in_job(process: HANDLE, job: HANDLE) -> bool {
    let mut result = 0;
    unsafe { IsProcessInJob(process, job, &mut result) != 0 && result != 0 }
}

fn inheritance() -> SECURITY_ATTRIBUTES {
    SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        bInheritHandle: 1,
        lpSecurityDescriptor: null_mut(),
    }
}

pub(crate) struct Job(OwnedHandle, std::cell::RefCell<Option<OwnedHandle>>);

impl AsRawHandle for Job {
    fn as_raw_handle(&self) -> std::os::windows::io::RawHandle {
        self.0.as_raw_handle()
    }
}

impl Job {
    pub fn new() -> Result<Self, LaunchError> {
        let raw = unsafe { CreateJobObjectW(null(), null()) };
        if raw.is_null() {
            return Err(LaunchError::Job);
        }
        let job = Self(
            unsafe { OwnedHandle::from_raw_handle(raw) },
            Default::default(),
        );
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if unsafe {
            SetInformationJobObject(
                raw,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size_of_val(&limits) as u32,
            )
        } == 0
        {
            return Err(LaunchError::Job);
        }
        Ok(job)
    }

    pub fn failed_process(&self) -> Option<OwnedHandle> {
        self.1.take()
    }

    pub fn spawn(
        &self,
        path: &Path,
        args: &str,
        configure: impl FnOnce(&Slot),
    ) -> Result<Child, LaunchError> {
        let raw = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                &inheritance(),
                PAGE_READWRITE,
                0,
                size_of::<Slot>() as u32,
                null(),
            )
        };
        if raw.is_null() {
            return Err(LaunchError::Job);
        }
        let section = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mailbox = Mailbox::map(raw)?;
        unsafe {
            mailbox.0.Value.cast::<Slot>().write(Slot::default());
        }
        let slot = mailbox.slot();
        slot.version.store(VERSION, Release);
        slot.owner.store(std::process::id(), Release);
        configure(slot);
        let process = self.launch(path, args, &section, slot)?;
        Ok(Child { process, mailbox })
    }

    fn launch(
        &self,
        path: &Path,
        args: &str,
        section: &OwnedHandle,
        slot: &Slot,
    ) -> Result<OwnedHandle, LaunchError> {
        let raw = section.as_raw_handle();
        let executable: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut command: Vec<_> = format!("\"{}\" {args}", path.to_str().ok_or(LaunchError::Job)?)
            .encode_utf16()
            .chain([0])
            .collect();
        let environment: Vec<_> = format!(
            "{CHANNEL}={}\0SystemRoot={}\0\0",
            raw as usize,
            std::env::var("SystemRoot").map_err(|_| LaunchError::Job)?
        )
        .encode_utf16()
        .collect();
        let mut bytes = 0;
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut bytes);
        }
        if !(1..=65536).contains(&bytes) {
            return Err(LaunchError::Job);
        }
        let mut buffer = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        let attributes = buffer.as_mut_ptr().cast();
        if unsafe { InitializeProcThreadAttributeList(attributes, 1, 0, &mut bytes) } == 0 {
            return Err(LaunchError::Job);
        }
        let startup = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                cb: size_of::<STARTUPINFOEXW>() as u32,
                ..Default::default()
            },
            lpAttributeList: attributes,
        };
        let mut info = PROCESS_INFORMATION::default();
        let created = unsafe {
            UpdateProcThreadAttribute(
                attributes,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                (&raw const raw).cast(),
                size_of::<HANDLE>(),
                null_mut(),
                null(),
            ) != 0
                && CreateProcessW(
                    executable.as_ptr(),
                    command.as_mut_ptr(),
                    null(),
                    null(),
                    1,
                    CREATE_SUSPENDED
                        | EXTENDED_STARTUPINFO_PRESENT
                        | CREATE_NO_WINDOW
                        | CREATE_UNICODE_ENVIRONMENT,
                    environment.as_ptr().cast(),
                    null(),
                    &startup.StartupInfo,
                    &mut info,
                ) != 0
        };
        unsafe {
            DeleteProcThreadAttributeList(attributes);
        }
        if !created {
            return Err(LaunchError::Job);
        }
        let process = unsafe { OwnedHandle::from_raw_handle(info.hProcess) };
        let thread = unsafe { OwnedHandle::from_raw_handle(info.hThread) };
        slot.child.store(info.dwProcessId, Release);
        if unsafe { AssignProcessToJobObject(self.0.as_raw_handle(), info.hProcess) } == 0
            || !in_job(info.hProcess, self.0.as_raw_handle())
            || unsafe { ResumeThread(thread.as_raw_handle()) } != 1
        {
            // TerminateProcess только запрашивает завершение. Даже если
            // включить в группу не удалось, сохраняем дескриптор для ожидания.
            unsafe {
                TerminateProcess(info.hProcess, 1);
            }
            self.1.replace(Some(process));
            return Err(LaunchError::Job);
        }
        Ok(process)
    }
}

#[cfg(test)]
mod tests;
