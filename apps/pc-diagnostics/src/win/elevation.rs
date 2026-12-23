//! Повышенные права получает только проверенный сборщик.
use super::sensors::{ProbeClient, ProbeLaunch};
use crate::package::{PROBE, package_hash, pins_match};
use crate::ui::Access;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Component, Path, PathBuf, Prefix},
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Security::{
            GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation, WinTrust::*,
        },
        Storage::FileSystem::*,
        System::{
            Com::{
                COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
            },
            LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
            SystemInformation::GetSystemDirectoryW,
            SystemServices::FILE_READ_ONLY_VOLUME,
            Threading::{GetCurrentProcess, OpenProcessToken, QueryFullProcessImageNameW},
            WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE},
        },
        UI::{
            Shell::{
                SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW,
            },
            WindowsAndMessaging::SW_HIDE,
        },
    },
    core::{GUID, s, w},
};

pub(crate) struct Sta;
impl Sta {
    pub(crate) fn new() -> Option<Self> {
        let options = (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32;
        (unsafe { CoInitializeEx(null(), options) } >= 0).then(|| Self)
    }
}
impl Drop for Sta {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

pub(crate) fn user_context() -> bool {
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let token = OwnedHandle::from_raw_handle(token);
        let mut elevation = TOKEN_ELEVATION::default();
        let size = size_of::<TOKEN_ELEVATION>() as u32;
        let mut written = 0;
        GetTokenInformation(
            token.as_raw_handle(),
            TokenElevation,
            (&raw mut elevation).cast(),
            size,
            &mut written,
        ) != 0
            && written == size
            && elevation.TokenIsElevated == 0
    }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

pub(crate) fn system32() -> Option<PathBuf> {
    let mut buffer = vec![0u16; 32768];
    let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 || len >= buffer.len() {
        return None;
    }
    Some(String::from_utf16(&buffer[..len]).ok()?.into())
}

// Функции WTHelper разрешаем только в системной библиотеке. Обрабатываем
// сертификат из цепочки, которую фактически проверил WinVerifyTrust.
struct TrustModule(HMODULE);
impl Drop for TrustModule {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}

fn signer(path: &Path, file: &File) -> Option<[u8; 32]> {
    type Verify = unsafe extern "system" fn(HWND, *mut GUID, *mut std::ffi::c_void) -> i32;
    type Provider = unsafe extern "system" fn(HANDLE) -> *mut CRYPT_PROVIDER_DATA;
    type Signer = unsafe extern "system" fn(
        *mut CRYPT_PROVIDER_DATA,
        u32,
        i32,
        u32,
    ) -> *mut CRYPT_PROVIDER_SGNR;
    type Certificate =
        unsafe extern "system" fn(*mut CRYPT_PROVIDER_SGNR, u32) -> *mut CRYPT_PROVIDER_CERT;
    let dll = wide(&system32()?.join("wintrust.dll"));
    let name = wide(path);
    unsafe {
        let handle = LoadLibraryExW(dll.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if handle.is_null() {
            return None;
        }
        let module = TrustModule(handle);
        let verify: Verify = std::mem::transmute(GetProcAddress(module.0, s!("WinVerifyTrust"))?);
        let provider: Provider = std::mem::transmute(GetProcAddress(
            module.0,
            s!("WTHelperProvDataFromStateData"),
        )?);
        let signer: Signer = std::mem::transmute(GetProcAddress(
            module.0,
            s!("WTHelperGetProvSignerFromChain"),
        )?);
        let certificate: Certificate = std::mem::transmute(GetProcAddress(
            module.0,
            s!("WTHelperGetProvCertFromChain"),
        )?);
        let mut info = WINTRUST_FILE_INFO {
            cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
            pcwszFilePath: name.as_ptr(),
            hFile: file.as_raw_handle(),
            ..Default::default()
        };
        let mut data = WINTRUST_DATA {
            cbStruct: size_of::<WINTRUST_DATA>() as u32,
            dwUIChoice: WTD_UI_NONE,
            fdwRevocationChecks: WTD_REVOKE_NONE,
            dwUnionChoice: WTD_CHOICE_FILE,
            Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
            dwStateAction: WTD_STATEACTION_VERIFY,
            dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_DISABLE_MD2_MD4,
            ..Default::default()
        };
        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        // Возвращается LONG, и только ноль означает успех.
        let result = verify(INVALID_HANDLE_VALUE, &mut action, (&raw mut data).cast());
        let hash = (|| {
            if result != 0 || data.hWVTStateData.is_null() {
                return None;
            }
            let chain = provider(data.hWVTStateData);
            if chain.is_null() {
                return None;
            }
            let leaf = signer(chain, 0, 0, 0);
            if leaf.is_null() {
                return None;
            }
            let cert = certificate(leaf, 0).as_ref()?.pCert.as_ref()?;
            if cert.pbCertEncoded.is_null() || cert.cbCertEncoded == 0 {
                return None;
            }
            let bytes = std::slice::from_raw_parts(cert.pbCertEncoded, cert.cbCertEncoded as usize);
            Some(Sha256::digest(bytes).into())
        })();
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        if verify(INVALID_HANDLE_VALUE, &mut action, (&raw mut data).cast()) != 0 {
            return None;
        }
        hash
    }
}

pub(crate) fn locked_file(path: &Path) -> Option<File> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .ok()?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT) != 0
        || info.nNumberOfLinks != 1
    {
        return None;
    }
    Some(file)
}

pub(crate) fn local_volume(path: &Path) -> Option<Vec<u16>> {
    let Component::Prefix(prefix) = path.components().next()? else {
        return None;
    };
    let letter = match prefix.kind() {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => char::from(letter),
        _ => return None,
    };
    let volume: Vec<_> = format!("{letter}:\\").encode_utf16().chain([0]).collect();
    matches!(
        unsafe { GetDriveTypeW(volume.as_ptr()) },
        DRIVE_FIXED | DRIVE_REMOVABLE
    )
    .then_some(volume)
}

/// Запрет записи в уже открытый файл не запрещает добавлять новые DLL
/// рядом с ним во время показа UAC. До изоляции запуска .NET в переносном
/// комплекте повышаем права только в защищённом каталоге сборщика.
fn protected(dir: &Path) -> bool {
    let Some(volume) = local_volume(dir) else {
        return false;
    };
    let mut flags = 0;
    if unsafe {
        GetVolumeInformationW(
            volume.as_ptr(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            &mut flags,
            null_mut(),
            0,
        )
    } == 0
    {
        return false;
    }
    if flags & FILE_READ_ONLY_VOLUME != 0 {
        return true;
    }
    [
        FILE_ADD_FILE,
        FILE_ADD_SUBDIRECTORY,
        FILE_WRITE_ATTRIBUTES,
        WRITE_DAC,
        WRITE_OWNER,
    ]
    .into_iter()
    .all(|right| {
        let result = OpenOptions::new()
            .access_mode(right)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .open(dir);
        result.is_err_and(|e| {
            e.raw_os_error()
                .is_some_and(|n| matches!(n as u32, ERROR_ACCESS_DENIED | ERROR_WRITE_PROTECT))
        })
    })
}

fn local_path(path: &Path) -> Option<PathBuf> {
    let original = path.to_str()?;
    let original = original.strip_prefix(r"\\?\").unwrap_or(original);
    if !Path::new(original).is_absolute() || original.encode_utf16().count() >= 260 {
        return None;
    }
    local_volume(path)?;
    let canonical = fs::canonicalize(path).ok()?;
    let resolved = canonical.to_str()?;
    let resolved = resolved.strip_prefix(r"\\?\").unwrap_or(resolved);
    if !resolved.eq_ignore_ascii_case(original) {
        return None;
    }
    Some(resolved.into())
}

pub(crate) fn directory_chain(dir: &Path) -> Option<Vec<File>> {
    let mut held = Vec::new();
    let mut path = PathBuf::new();
    for component in dir.components() {
        path.push(component);
        match component {
            Component::Prefix(_) | Component::RootDir => continue,
            Component::Normal(_) => (),
            _ => return None,
        }
        let folder = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(&path)
            .ok()?;
        let meta = folder.metadata().ok()?;
        if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return None;
        }
        held.push(folder);
    }
    Some(held)
}

fn file_hash(file: &mut File) -> Option<[u8; 32]> {
    let mut hash = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let n = file.read(&mut buffer).ok()?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    file.rewind().ok()?;
    Some(hash.finalize().into())
}

struct VerifiedProbe {
    path: PathBuf,
    held: Vec<File>,
}

fn verify_package() -> Option<VerifiedProbe> {
    // Без пары констант пробная сборка не пытается вызвать runas.
    let publisher = option_env!("MWDIAG_PUBLISHER_SHA256")?;
    let expected = option_env!("MWDIAG_PROBE_SHA256")?;
    let entry = local_path(&std::env::current_exe().ok()?)?;
    if entry.file_name()? != "MyWorkDiagnostics.exe" {
        return None;
    }
    let dir = entry.parent()?.join("components").join("probe");
    let path = dir.join(PROBE);
    let mut held = directory_chain(&dir)?;
    if !protected(&dir) || local_path(&path)? != path {
        return None;
    }
    let ui = locked_file(&entry)?;
    let ui_signer = signer(&entry, &ui)?;
    held.push(ui);
    let mut probe_signer = None;
    let mut files = vec![];
    let mut bytes = 0u64;
    for item in fs::read_dir(&dir).ok()? {
        let item = item.ok()?;
        let name = item.file_name().into_string().ok()?;
        let mut file = locked_file(&item.path())?;
        bytes = bytes.checked_add(file.metadata().ok()?.len())?;
        if bytes > 512 * 1024 * 1024 || files.len() >= 1024 {
            return None;
        }
        files.push((name.clone(), file_hash(&mut file)?));
        if name == PROBE {
            probe_signer = signer(&path, &file);
        }
        held.push(file);
    }
    for required in [
        "ProbeHost.dll",
        "ProbeHost.deps.json",
        "ProbeHost.runtimeconfig.json",
        "hostfxr.dll",
        "hostpolicy.dll",
        "coreclr.dll",
    ] {
        if !files.iter().any(|(name, _)| name == required) {
            return None;
        }
    }
    if !pins_match(
        Some(publisher),
        Some(expected),
        ui_signer,
        probe_signer?,
        package_hash(&files)?,
    ) || !protected(&dir)
    {
        return None;
    }
    Some(VerifiedProbe { path, held })
}

fn process_matches(process: &OwnedHandle, expected: &Path) -> bool {
    let mut name = vec![0u16; 32768];
    let mut n = name.len() as u32;
    if unsafe { QueryFullProcessImageNameW(process.as_raw_handle(), 0, name.as_mut_ptr(), &mut n) }
        == 0
    {
        return false;
    }
    String::from_utf16(&name[..n as usize])
        .ok()
        .and_then(|text| local_path(Path::new(&text)))
        .is_some_and(|path| path == expected)
}

pub(crate) fn request() -> Result<ProbeClient, Access> {
    if !user_context() {
        return Err(Access::Unavailable);
    }
    let _sta = Sta::new().ok_or(Access::Unavailable)?;
    let verified = verify_package().ok_or(Access::Untrusted)?;
    let launch = ProbeLaunch::new().map_err(|_| Access::Unavailable)?;
    let arguments: Vec<_> = launch
        .arguments()
        .join(" ")
        .encode_utf16()
        .chain([0])
        .collect();
    let executable = wide(&verified.path);
    let working = wide(&system32().ok_or(Access::Unavailable)?);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: executable.as_ptr(),
        lpParameters: arguments.as_ptr(),
        lpDirectory: working.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    let process = unsafe {
        if ShellExecuteExW(&mut info) == 0 {
            return Err(if GetLastError() == ERROR_CANCELLED {
                Access::Declined
            } else {
                Access::Unavailable
            });
        }
        if info.hProcess.is_null() || info.hProcess == INVALID_HANDLE_VALUE {
            return Err(Access::Unavailable);
        }
        OwnedHandle::from_raw_handle(info.hProcess)
    };
    if !process_matches(&process, &verified.path) {
        return Err(Access::Untrusted);
    }
    let mut client = launch.connect(process).map_err(|_| Access::Unavailable)?;
    client.hold_package(verified.held);
    Ok(client)
}

pub(crate) struct WorkerFiles {
    pub worker: PathBuf,
    _held: Vec<File>,
}

/// Обе стороны запуска сверяют издателя и расположение. В отличие от
/// ProbeHost исполнитель всегда работает в контексте обычного пользователя.
pub(crate) fn worker_files(parent: Option<u32>) -> Option<WorkerFiles> {
    let publisher = option_env!("MWDIAG_PUBLISHER_SHA256")?;
    let here = local_path(&std::env::current_exe().ok()?)?;
    let root = if parent.is_some() {
        here.parent()?.parent()?
    } else {
        here.parent()?
    };
    let entry = root.join("MyWorkDiagnostics.exe");
    let worker = root.join("components").join("load-worker.exe");
    if here != *if parent.is_some() { &worker } else { &entry }
        || local_path(&entry)? != entry
        || local_path(&worker)? != worker
    {
        return None;
    }
    let mut held = directory_chain(worker.parent()?)?;
    let ui = locked_file(&entry)?;
    let executable = locked_file(&worker)?;
    let leaf = signer(&entry, &ui)?;
    if signer(&worker, &executable)? != leaf || !crate::package::publisher_matches(publisher, leaf)
    {
        return None;
    }
    if let Some(pid) = parent {
        use windows_sys::Win32::System::{
            Diagnostics::ToolHelp::*,
            Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
        };
        let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if raw == INVALID_HANDLE_VALUE {
            return None;
        }
        let snapshot = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut info = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut info) };
        while ok != 0 && info.th32ProcessID != std::process::id() {
            ok = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut info) };
        }
        if ok == 0 || info.th32ParentProcessID != pid {
            return None;
        }
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null()
            || !process_matches(&unsafe { OwnedHandle::from_raw_handle(handle) }, &entry)
        {
            return None;
        }
    }
    held.extend([ui, executable]);
    Some(WorkerFiles {
        worker,
        _held: held,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;

    #[test]
    fn authentication_is_offline_and_does_not_elevate_the_test_runner() {
        let path = std::env::current_exe().unwrap();
        let file = locked_file(&path).unwrap();
        assert_eq!(signer(&path, &file), None);
    }

    #[test]
    fn dependency_bytes_stay_locked_until_the_handle_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Demo.dll");
        fs::write(&file, b"demo").unwrap();
        let handle = locked_file(&file).unwrap();
        assert!(fs::OpenOptions::new().write(true).open(&file).is_err());
        assert!(fs::rename(&file, dir.path().join("other.dll")).is_err());
        assert!(!protected(dir.path()));
        drop(handle);
        fs::OpenOptions::new()
            .write(true)
            .open(&file)
            .unwrap()
            .write_all(b"demo")
            .unwrap();
    }

    #[test]
    fn check_an_explicit_public_runtime_signature_when_supplied() {
        let Some(path) = std::env::var_os("MWDIAG_TEST_SIGNED_DLL").map(PathBuf::from) else {
            return;
        };
        let file = locked_file(&path).unwrap();
        let leaf = signer(&path, &file).expect("Ожидалась подпись среды .NET");
        assert_ne!(leaf, [0; 32]);
        assert!(!crate::package::pins_match(None, None, leaf, leaf, [0; 32]));
    }
}
