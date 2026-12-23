//! Локальная одноразовая копия. Права назначаются в момент создания,
//! до записи первого байта. У каждого файла тот же защищённый владелец.
use super::*;
use windows_sys::Win32::{
    Security::{
        ACCESS_ALLOWED_ACE,
        Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION, GetAce, GetSecurityDescriptorControl,
        GetSecurityDescriptorDacl, IsWellKnownSid, OBJECT_INHERIT_ACE, SE_DACL_PROTECTED,
        SECURITY_ATTRIBUTES, WinBuiltinAdministratorsSid, WinLocalSystemSid,
    },
    System::SystemServices::{ACCESS_ALLOWED_ACE_TYPE, FILE_PERSISTENT_ACLS},
};

impl Descriptor {
    fn private(directory: bool) -> Option<Self> {
        let sddl = if directory {
            w!("O:BAG:BAD:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)")
        } else {
            w!("O:BAG:BAD:P(A;;FA;;;BA)(A;;FA;;;SY)")
        };
        let mut raw = null_mut();
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl,
                SDDL_REVISION_1,
                &mut raw,
                null_mut(),
            )
        };
        if ok == 0 || raw.is_null() {
            return None;
        }
        Some(Self(raw))
    }

    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            bInheritHandle: 0,
            lpSecurityDescriptor: self.0,
        }
    }

    fn check(&self, directory: bool) -> Option<()> {
        let (mut control, mut revision) = (0, 0);
        let (mut present, mut acl, mut defaulted) = (0, null_mut(), 0);
        let flags = if directory {
            OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE
        } else {
            0
        };
        unsafe {
            if IsWellKnownSid(self.owner()?, WinBuiltinAdministratorsSid) == 0
                || GetSecurityDescriptorControl(self.0, &mut control, &mut revision) == 0
                || control & SE_DACL_PROTECTED == 0
                || GetSecurityDescriptorDacl(self.0, &mut present, &mut acl, &mut defaulted) == 0
                || present == 0
                || acl.is_null()
                || (*acl).AceCount != 2
            {
                return None;
            }
            for (i, sid) in [WinBuiltinAdministratorsSid, WinLocalSystemSid]
                .into_iter()
                .enumerate()
            {
                let mut raw = null_mut();
                if GetAce(acl, i as u32, &mut raw) == 0 {
                    return None;
                }
                let ace = raw.cast::<ACCESS_ALLOWED_ACE>().as_ref()?;
                if u32::from(ace.Header.AceType) != ACCESS_ALLOWED_ACE_TYPE
                    || u32::from(ace.Header.AceFlags) != flags
                    || ace.Mask != FILE_ALL_ACCESS
                    || IsWellKnownSid((&raw const ace.SidStart).cast_mut().cast(), sid) == 0
                {
                    return None;
                }
            }
        }
        Some(())
    }
}

fn verify_acl(handle: HANDLE, directory: bool) -> Option<()> {
    Descriptor::read(
        handle,
        OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
    )?
    .check(directory)
}

fn make_dir(path: &Path) -> Option<()> {
    let descriptor = Descriptor::private(true)?;
    let created = unsafe { CreateDirectoryW(wide(path).as_ptr(), &descriptor.attributes()) };
    (created != 0).then_some(())
}

fn private_dir(path: &Path) -> Option<File> {
    let dir = OpenOptions::new()
        .access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
        .ok()?;
    let meta = dir.metadata().ok()?;
    if !meta.is_dir()
        || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || local_path(path)? != path
    {
        return None;
    }
    verify_acl(dir.as_raw_handle(), true)?;
    Some(dir)
}

fn copy_file(path: &Path, mut source: File) -> Option<()> {
    let descriptor = Descriptor::private(false)?;
    let handle = unsafe {
        CreateFileW(
            wide(path).as_ptr(),
            GENERIC_WRITE | READ_CONTROL,
            0,
            &descriptor.attributes(),
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
            null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return None;
    }
    let mut target = unsafe { File::from_raw_handle(handle) };
    verify_acl(handle, false)?;
    // Переносим только основной поток. Не переносим DACL, ссылки и побочные потоки.
    let len = source.metadata().ok()?.len();
    (std::io::copy(&mut source, &mut target).ok()? == len).then_some(())
}

pub(super) struct Stage {
    root: PathBuf,
    held: Vec<File>,
    payload: Option<ProbeFiles>,
}

impl Stage {
    pub(super) fn create(
        system: &Path,
        source: ProbeFiles,
        leaf: [u8; 32],
        expected: &str,
    ) -> Option<Self> {
        // Не используем TEMP, каталог профиля или каталог запуска. Родитель —
        // системная папка Windows на локальном томе с постоянными ACL.
        let windows = system.parent()?;
        let volume = local_volume(windows)?;
        let mut flags = 0;
        if unsafe { GetDriveTypeW(volume.as_ptr()) } != DRIVE_FIXED
            || unsafe {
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
            || flags & FILE_PERSISTENT_ACLS == 0
        {
            return None;
        }
        let held = directory_chain(system)?;
        if local_path(system)? != system {
            return None;
        }
        let root = windows.join(format!(
            "MyWorkDiagnostics-{}",
            uuid::Uuid::new_v4().simple()
        ));
        make_dir(&root)?;
        let mut stage = Stage {
            root,
            held,
            payload: None,
        };
        stage.held.push(private_dir(&stage.root)?);
        let probe = stage.root.join("probe");
        for path in [&probe, &stage.temp()] {
            make_dir(path)?;
            stage.held.push(private_dir(path)?);
        }
        for (name, file) in PROBE_FILES.lines().zip(source.files) {
            copy_file(&probe.join(name), file)?;
        }
        // Повторная проверка читает только защищённые копии, включая подпись
        // ProbeHost и полный список хешей, закреплённый в подписанном загрузчике.
        stage.payload = Some(ProbeFiles::open(&probe, leaf, expected)?);
        Some(stage)
    }

    pub(super) fn temp(&self) -> PathBuf {
        self.root.join("temp")
    }

    pub(super) fn executable(&self) -> PathBuf {
        self.root.join("probe").join(PROBE)
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        self.payload.take();
        self.held.clear();
        // Никакого обхода чужих папок. Даже после неудачи удаляем только
        // известные файлы в созданной нами уникальной папке.
        let probe = self.root.join("probe");
        for name in PROBE_FILES.lines() {
            let _ = fs::remove_file(probe.join(name));
        }
        let _ = fs::remove_dir(probe);
        let _ = fs::remove_dir(self.temp());
        let _ = fs::remove_dir(&self.root);
    }
}

#[cfg(test)]
pub(super) fn test_descriptor() -> bool {
    [false, true].into_iter().all(|directory| {
        Descriptor::private(directory)
            .is_some_and(|acl| acl.check(directory).is_some() && acl.check(!directory).is_none())
    })
}
