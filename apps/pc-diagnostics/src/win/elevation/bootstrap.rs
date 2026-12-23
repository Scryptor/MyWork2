//! Единственная точка UAC. Съёмный носитель служит только источником
//! проверенных байтов. Внешние пути и команды не принимаются.
use super::*;
use crate::package::BootstrapStart;
use windows_sys::Win32::{
    Security::{
        Authorization::{GetSecurityInfo, SE_FILE_OBJECT},
        EqualSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, TOKEN_USER, TokenUser,
    },
    System::{
        LibraryLoader::SetDefaultDllDirectories,
        Pipes::{GetNamedPipeServerProcessId, GetNamedPipeServerSessionId},
        RemoteDesktop::ProcessIdToSessionId,
        Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
            WaitForSingleObject,
        },
    },
};

mod child;
mod stage;

pub fn start() -> bool {
    if !SIGNED_BUILD || unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) } == 0 {
        return false;
    }
    run().is_some()
}

fn run() -> Option<()> {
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
    let source = ProbeFiles::open(&probe_dir, leaf, expected)?;
    let stage = stage::Stage::create(&system, source, leaf, expected)?;
    let pipe = channel(&owner, launch)?;
    child::run(&system, &stage, launch, pipe, &owner)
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
    fn read(handle: HANDLE, info: u32) -> Option<Self> {
        let mut descriptor = null_mut();
        if unsafe {
            GetSecurityInfo(
                handle,
                SE_FILE_OBJECT,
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
fn owns_pipe(owner: HANDLE, pipe: HANDLE) -> Option<()> {
    let descriptor = Descriptor::read(pipe, OWNER_SECURITY_INFORMATION)?;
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
    owns_pipe(owner.as_raw_handle(), raw)?;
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
