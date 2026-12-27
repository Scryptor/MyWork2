//! Повышенные права получает только проверенный сборщик.
use super::sensors::{ProbeClient, ProbeLaunch};
use crate::package::{PROBE, PROBE_FILES, layout_matches, probe_hash, publisher_matches};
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
    token_elevated(unsafe { GetCurrentProcess() }) == Some(false)
}

fn token_elevated(process: HANDLE) -> Option<bool> {
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let token = OwnedHandle::from_raw_handle(token);
        let mut elevation = TOKEN_ELEVATION::default();
        let size = size_of::<TOKEN_ELEVATION>() as u32;
        let mut written = 0;
        (GetTokenInformation(
            token.as_raw_handle(),
            TokenElevation,
            (&raw mut elevation).cast(),
            size,
            &mut written,
        ) != 0
            && written == size)
            .then_some(elevation.TokenIsElevated != 0)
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

pub(crate) mod bootstrap;

const SIGNED_BUILD: bool = cfg!(all(
    feature = "signed-package",
    target_env = "msvc",
    target_arch = "x86_64"
));

const BOOTSTRAP: &str = "probe-bootstrap.exe";

struct ProbeFiles {
    files: Vec<File>,
    hashes: Vec<(String, [u8; 32])>,
}

impl ProbeFiles {
    fn open(dir: &Path, leaf: [u8; 32], expected: &str) -> Option<Self> {
        Self::verify(dir, leaf, expected, signer)
    }

    fn verify(
        dir: &Path,
        leaf: [u8; 32],
        expected: &str,
        issuer: impl Fn(&Path, &File) -> Option<[u8; 32]>,
    ) -> Option<Self> {
        if local_path(dir)? != dir {
            return None;
        }
        let mut names = Vec::new();
        for entry in fs::read_dir(dir).ok()? {
            if names.len() >= 1024 {
                return None;
            }
            names.push(entry.ok()?.file_name().into_string().ok()?);
        }
        names.sort_unstable();
        if !names.iter().map(String::as_str).eq(PROBE_FILES.lines()) {
            return None;
        }
        let mut files = vec![];
        let mut hashes = vec![];
        let mut bytes = 0u64;
        for name in names {
            let path = dir.join(&name);
            let mut file = locked_file(&path)?;
            let len = file.metadata().ok()?.len();
            bytes = bytes.checked_add(len)?;
            if len == 0 || len > 64 * 1024 * 1024 || bytes > 512 * 1024 * 1024 {
                return None;
            }
            if name == PROBE && issuer(&path, &file)? != leaf {
                return None;
            }
            file.rewind().ok()?;
            hashes.push((name, file_hash(&mut file)?));
            files.push(file);
        }
        if !publisher_matches(expected, probe_hash(&hashes)?) {
            return None;
        }
        Some(Self { files, hashes })
    }
}

struct VerifiedProbe {
    path: PathBuf,
    held: Vec<File>,
}

#[derive(Clone, Copy)]
struct Pins<'a> {
    publisher: &'a str,
    expected: &'a str,
    bootstrap: &'a str,
    worker: &'a str,
    marker: &'a str,
}

impl Pins<'static> {
    fn embedded() -> Option<Self> {
        // Только штатная сборка MSVC с полным набором привязок.
        if !SIGNED_BUILD {
            return None;
        }
        Some(Self {
            publisher: option_env!("MWDIAG_PUBLISHER_SHA256")?,
            expected: option_env!("MWDIAG_PROBE_SHA256")?,
            bootstrap: option_env!("MWDIAG_BOOTSTRAP_SHA256")?,
            worker: option_env!("MWDIAG_WORKER_SHA256")?,
            marker: option_env!("MWDIAG_LAYOUT_SHA256")?,
        })
    }
}

fn verify_then_launch<T>(
    entry: &Path,
    pins: Pins<'_>,
    issuer: impl Fn(&Path, &File) -> Option<[u8; 32]>,
    launch: impl FnOnce(VerifiedProbe) -> Result<T, Access>,
) -> Result<T, Access> {
    let verified = verify_package(entry, pins, issuer).ok_or(Access::Untrusted)?;
    launch(verified)
}

fn verify_package(
    entry: &Path,
    pins: Pins<'_>,
    issuer: impl Fn(&Path, &File) -> Option<[u8; 32]>,
) -> Option<VerifiedProbe> {
    let entry = local_path(entry)?;
    if entry.file_name()? != "MyWorkDiagnostics.exe" {
        return None;
    }
    let root = entry.parent()?;
    let components = root.join("components");
    let dir = components.join("probe");
    let path = components.join(BOOTSTRAP);
    let mut held = directory_chain(&dir)?;
    held.extend(directory_chain(&root.join("notices"))?);
    let ui = locked_file(&entry)?;
    let leaf = issuer(&entry, &ui)?;
    if !publisher_matches(pins.publisher, leaf) {
        return None;
    }
    held.push(ui);
    let mut native = |image: &Path, pin: &str| {
        if local_path(image)? != image {
            return None;
        }
        let mut file = locked_file(image)?;
        let hash = file_hash(&mut file)?;
        if !publisher_matches(pin, hash) || issuer(image, &file)? != leaf {
            return None;
        }
        held.push(file);
        Some(hash)
    };
    let boot_hash = native(&path, pins.bootstrap)?;
    let worker_hash = native(&components.join("load-worker.exe"), pins.worker)?;
    let mut notices = locked_file(&root.join("notices").join("THIRD-PARTY.txt"))?;
    if notices.metadata().ok()?.len() > 64 * 1024 * 1024 {
        return None;
    }
    let probe = ProbeFiles::verify(&dir, leaf, pins.expected, issuer)?;
    if !layout_matches(
        Some(pins.marker),
        &probe.hashes,
        boot_hash,
        worker_hash,
        file_hash(&mut notices)?,
    ) {
        return None;
    }
    held.push(notices);
    held.extend(probe.files);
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
    if !SIGNED_BUILD {
        return Err(Access::Trial);
    }
    if !user_context() {
        return Err(Access::Unavailable);
    }
    let _sta = Sta::new().ok_or(Access::Unavailable)?;
    let pins = Pins::embedded().ok_or(Access::Untrusted)?;
    let entry = std::env::current_exe().map_err(|_| Access::Untrusted)?;
    verify_then_launch(&entry, pins, signer, launch_checked)
}

// Сообщение выводит обычное окно. Загрузчик завершает работу сразу после
// ограниченных попыток удаления, даже если пользователь уже ушёл.
fn watch_cleanup(process: &OwnedHandle) -> Result<(), Access> {
    use windows_sys::Win32::{
        System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
        UI::WindowsAndMessaging::{MB_ICONWARNING, MB_OK, MessageBoxW},
    };
    let process = process.try_clone().map_err(|_| Access::Unavailable)?;
    std::thread::Builder::new().spawn(move || unsafe {
        let handle = process.as_raw_handle();
        let mut code = 0;
        if WaitForSingleObject(handle, INFINITE) == WAIT_OBJECT_0
            && GetExitCodeProcess(handle, &mut code) != 0
            && code == u32::from(bootstrap::CLEANUP_FAILED)
        {
            MessageBoxW(
                null_mut(),
                w!("Не удалось полностью удалить временную копию сборщика. В папке Windows осталась защищённая папка MyWorkDiagnostics. Обратитесь к администратору."),
                w!("MyWork Diagnostics"),
                MB_OK | MB_ICONWARNING,
            );
        }
    }).map_err(|_| Access::Unavailable)?;
    Ok(())
}

fn launch_checked(verified: VerifiedProbe) -> Result<ProbeClient, Access> {
    use windows_sys::Win32::System::Threading::SetEvent;
    let launch = ProbeLaunch::new().map_err(|_| Access::Unavailable)?;
    let ready = bootstrap::create_ready(launch.session).ok_or(Access::Unavailable)?;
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
    watch_cleanup(&process)?;
    let mut client = launch
        .connect_bootstrap(process)
        .map_err(|_| Access::Unavailable)?;
    if unsafe { SetEvent(ready.as_raw_handle()) } == 0 {
        return Err(Access::Unavailable);
    }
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
    if !SIGNED_BUILD {
        return None;
    }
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
    let mut executable = locked_file(&worker)?;
    if parent.is_none()
        && !publisher_matches(
            option_env!("MWDIAG_WORKER_SHA256")?,
            file_hash(&mut executable)?,
        )
    {
        return None;
    }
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
    fn trial_cannot_prepare_an_elevation_even_with_a_writable_directory() {
        if !SIGNED_BUILD {
            assert!(Pins::embedded().is_none());
            assert!(matches!(request(), Err(Access::Trial)));
        }
        assert!(bootstrap::test_descriptor());
        let scratch = tempfile::tempdir().unwrap();
        assert!(ProbeFiles::open(scratch.path(), [0; 32], &"0".repeat(64)).is_none());
        let env = bootstrap::test_environment();
        let data = String::from_utf16(&env).unwrap();
        assert!(data.ends_with("\0\0"));
        let keys = data
            .split('\0')
            .filter_map(|line| line.split_once('=').map(|p| p.0))
            .collect::<Vec<_>>();
        assert_eq!(
            keys,
            [
                "DOTNET_EnableDiagnostics",
                "MWDIAG_PIPE",
                "PATH",
                "SystemRoot",
                "TEMP",
                "TMP",
                "WINDIR"
            ]
        );
    }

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
        drop(handle);
        fs::OpenOptions::new()
            .write(true)
            .open(&file)
            .unwrap()
            .write_all(b"demo")
            .unwrap();
    }

    #[test]
    #[ignore = "Нужна подписанная библиотека .NET в MWDIAG_TEST_SIGNED_DLL"]
    fn check_public_runtime_signature() {
        let path = PathBuf::from(
            std::env::var_os("MWDIAG_TEST_SIGNED_DLL")
                .expect("Укажите подписанную библиотеку .NET в MWDIAG_TEST_SIGNED_DLL"),
        );
        let file = locked_file(&path).unwrap();
        let leaf = signer(&path, &file).expect("Ожидалась подпись среды .NET");
        assert_ne!(leaf, [0; 32]);
        assert!(!crate::package::pins_match(None, None, leaf, leaf, [0; 32]));
    }
}

#[cfg(test)]
mod signed_tests;
