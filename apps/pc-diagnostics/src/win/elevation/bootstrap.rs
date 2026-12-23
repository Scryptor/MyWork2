//! Единственная точка UAC. Съёмный носитель служит только источником
//! проверенных байтов. Внешние пути и команды не принимаются.
use super::*;
use crate::{package::BootstrapStart, win::sensors::STARTUP_TIMEOUT};
use std::time::Instant;
use windows_sys::Win32::{
    Security::{
        Authorization::{GetSecurityInfo, SE_FILE_OBJECT, SE_KERNEL_OBJECT, SE_OBJECT_TYPE},
        EqualSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, TOKEN_USER, TokenUser,
    },
    System::{
        LibraryLoader::SetDefaultDllDirectories,
        Pipes::{GetNamedPipeServerProcessId, GetNamedPipeServerSessionId},
        RemoteDesktop::ProcessIdToSessionId,
        Threading::{
            CreateEventW, OpenEventW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_SYNCHRONIZE, WaitForSingleObject,
        },
    },
};

mod child;
mod stage;

pub(super) const CLEANUP_FAILED: u8 = 3;

pub fn start() -> u8 {
    if !SIGNED_BUILD || unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) } == 0 {
        return 1;
    }
    run().unwrap_or(1)
}

fn exit_code(result: Option<()>, cleaned: bool) -> u8 {
    if !cleaned {
        CLEANUP_FAILED
    } else {
        u8::from(result.is_none())
    }
}

fn run() -> Option<u8> {
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    let publisher = option_env!("MWDIAG_PUBLISHER_SHA256")?;
    let expected = option_env!("MWDIAG_PROBE_SHA256")?;
    if !token_elevated(unsafe { GetCurrentProcess() })? {
        return None;
    }
    let args: Vec<_> = std::env::args_os().skip(1).take(3).collect();
    let launch = BootstrapStart::parse(args.iter().map(|arg| arg.to_str().unwrap_or_default()))?;
    let system = system32()?;
    std::env::set_current_dir(&system).ok()?;
    let here = local_path(&std::env::current_exe().ok()?)?;
    let components = here.parent()?;
    if here.file_name()? != BOOTSTRAP || components.file_name()? != "components" {
        return None;
    }
    let entry = components.parent()?.join("MyWorkDiagnostics.exe");
    let probe_dir = components.join("probe");
    let _chain = directory_chain(&probe_dir)?;
    let bootstrap = locked_file(&here)?;
    let gui = locked_file(&entry)?;
    let leaf = signer(&here, &bootstrap)?;
    if !publisher_matches(publisher, leaf) || signer(&entry, &gui)? != leaf {
        return None;
    }
    let raw = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            launch.owner,
        )
    };
    if raw.is_null() {
        return None;
    }
    let owner = unsafe { OwnedHandle::from_raw_handle(raw) };
    if !process_matches(&owner, &entry) || token_elevated(raw)? {
        return None;
    }
    let ready = open_ready(raw, launch.session)?;
    let source = ProbeFiles::open(&probe_dir, leaf, expected)?;
    let mut stage = stage::Stage::create(&system)?;
    let result = (|| {
        stage.populate(source, leaf, expected)?;
        let pipe = channel(&owner, launch)?;
        child::run(&system, &stage, launch, pipe, &owner, ready, deadline)
    })();
    Some(exit_code(result, stage.finish()))
}

struct Descriptor(PSECURITY_DESCRIPTOR);
impl Drop for Descriptor {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}

impl Descriptor {
    fn read(handle: HANDLE, object: SE_OBJECT_TYPE, info: u32) -> Option<Self> {
        let mut descriptor = null_mut();
        if unsafe {
            GetSecurityInfo(
                handle,
                object,
                info,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                &mut descriptor,
            )
        } != ERROR_SUCCESS
            || descriptor.is_null()
        {
            return None;
        }
        Some(Self(descriptor))
    }

    fn owner(&self) -> Option<windows_sys::Win32::Security::PSID> {
        use windows_sys::Win32::Security::GetSecurityDescriptorOwner;
        let (mut owner, mut defaulted) = (null_mut(), 0);
        if unsafe { GetSecurityDescriptorOwner(self.0, &mut owner, &mut defaulted) } == 0
            || owner.is_null()
        {
            return None;
        }
        Some(owner)
    }
}

/// Идентификатор пользователя берём из токена живого окна. Учётная запись
/// администратора, подтвердившего UAC, может отличаться от владельца канала.
fn owns_object(owner: HANDLE, handle: HANDLE, object: SE_OBJECT_TYPE) -> Option<()> {
    let descriptor = Descriptor::read(handle, object, OWNER_SECURITY_INFORMATION)?;
    let mut raw = null_mut();
    let mut data = [0usize; 64];
    let mut len = 0;
    unsafe {
        if OpenProcessToken(owner, TOKEN_QUERY, &mut raw) == 0 {
            return None;
        }
        let _token = OwnedHandle::from_raw_handle(raw);
        if GetTokenInformation(
            raw,
            TokenUser,
            data.as_mut_ptr().cast(),
            size_of_val(&data) as u32,
            &mut len,
        ) == 0
            || len < size_of::<TOKEN_USER>() as u32
        {
            return None;
        }
        let user = &*data.as_ptr().cast::<TOKEN_USER>();
        (EqualSid(descriptor.owner()?, user.User.Sid) != 0).then_some(())
    }
}

fn ready_name(session: uuid::Uuid) -> Vec<u16> {
    format!(r"Local\MyWorkDiagnostics-ready-{}", session.simple())
        .encode_utf16()
        .chain([0])
        .collect()
}

// Только исходный дескриптор окна позволяет установить событие. Новый
// дескриптор загрузчика позволяет лишь ждать и проверять владельца.
pub(super) fn create_ready(session: uuid::Uuid) -> Option<OwnedHandle> {
    let user = crate::win::pipe::user_sid().ok()?;
    let sddl: Vec<_> = format!("O:{user}D:P(A;;0x00120000;;;BA)(A;;0x00120000;;;OW)")
        .encode_utf16()
        .chain([0])
        .collect();
    let acl = Descriptor::from_sddl(sddl.as_ptr())?;
    let name = ready_name(session);
    unsafe {
        let raw = CreateEventW(&acl.attributes(), 1, 0, name.as_ptr());
        if raw.is_null() {
            return None;
        }
        let existing = GetLastError() == ERROR_ALREADY_EXISTS;
        let handle = OwnedHandle::from_raw_handle(raw);
        (!existing).then_some(handle)
    }
}

fn open_ready(owner: HANDLE, session: uuid::Uuid) -> Option<OwnedHandle> {
    let raw = unsafe { OpenEventW(READ_CONTROL | SYNCHRONIZE, 0, ready_name(session).as_ptr()) };
    if raw.is_null() {
        return None;
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    owns_object(owner, raw, SE_KERNEL_OBJECT)?;
    Some(handle)
}

fn channel(owner: &OwnedHandle, launch: BootstrapStart) -> Option<OwnedHandle> {
    let path: Vec<u16> = format!(r"\\.\pipe\MyWorkDiagnostics-{}", launch.session.simple())
        .encode_utf16()
        .chain([0])
        .collect();
    let raw = unsafe {
        CreateFileW(
            path.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
            null_mut(),
        )
    };
    if raw == INVALID_HANDLE_VALUE {
        return None;
    }
    let pipe = unsafe { OwnedHandle::from_raw_handle(raw) };
    let (mut pid, mut session, mut current) = (0, 0, 0);
    unsafe {
        if GetNamedPipeServerProcessId(raw, &mut pid) == 0
            || pid != launch.owner
            || GetNamedPipeServerSessionId(raw, &mut session) == 0
            || ProcessIdToSessionId(std::process::id(), &mut current) == 0
            || session != current
            || WaitForSingleObject(owner.as_raw_handle(), 0) != WAIT_TIMEOUT
        {
            return None;
        }
    }
    owns_object(owner.as_raw_handle(), raw, SE_FILE_OBJECT)?;
    if unsafe { SetHandleInformation(raw, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) } == 0 {
        return None;
    }
    Some(pipe)
}

#[cfg(test)]
pub(super) fn test_descriptor() -> bool {
    stage::test_descriptor()
}

#[cfg(test)]
pub(super) fn test_environment() -> Vec<u16> {
    child::environment(
        Path::new(r"C:\Windows\System32"),
        Path::new(r"C:\Windows\Stage\temp"),
        42,
    )
    .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Threading::SetEvent;

    #[test]
    fn pipe_owner_is_the_window_user_even_with_a_different_default_owner() {
        let session = uuid::Uuid::new_v4();
        let _server = crate::win::pipe::Pipe::new(session).unwrap();
        let name = format!(r"\\.\pipe\MyWorkDiagnostics-{}", session.simple());
        let client = OpenOptions::new()
            .read(true)
            .write(true)
            .open(name)
            .unwrap();
        let process = unsafe { GetCurrentProcess() };
        assert!(owns_object(process, client.as_raw_handle(), SE_FILE_OBJECT).is_some());
    }

    #[test]
    fn only_a_fresh_noninherited_startup_event_confirms_the_session() {
        let session = uuid::Uuid::new_v4();
        let process = unsafe { GetCurrentProcess() };
        assert!(open_ready(process, session).is_none());
        let send = create_ready(session).unwrap();
        assert!(create_ready(session).is_none());
        let receive = open_ready(process, session).unwrap();
        unsafe {
            let mut flags = 0;
            assert_ne!(GetHandleInformation(send.as_raw_handle(), &mut flags), 0);
            assert_eq!(flags & HANDLE_FLAG_INHERIT, 0);
            assert_ne!(GetHandleInformation(receive.as_raw_handle(), &mut flags), 0);
            assert_eq!(flags & HANDLE_FLAG_INHERIT, 0);
            assert_eq!(
                WaitForSingleObject(receive.as_raw_handle(), 0),
                WAIT_TIMEOUT
            );
            assert_ne!(SetEvent(send.as_raw_handle()), 0);
            assert_eq!(
                WaitForSingleObject(receive.as_raw_handle(), 0),
                WAIT_OBJECT_0
            );
        }
    }

    #[test]
    fn a_residue_overrides_an_otherwise_successful_exit() {
        assert_eq!(exit_code(Some(()), true), 0);
        assert_eq!(exit_code(None, true), 1);
        assert_eq!(exit_code(Some(()), false), CLEANUP_FAILED);
        assert_eq!(exit_code(None, false), CLEANUP_FAILED);
        assert_ne!(CLEANUP_FAILED, 0);
        assert_ne!(CLEANUP_FAILED, 1);
    }
}
