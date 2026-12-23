//! Отдельный STA без владельца HWND. Диалог не блокирует команды
//! главного окна, в том числе остановку. Всегда остаётся ввод пути.
use super::{Picker, wide};
use crate::win::elevation::Sta;
use std::{
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::{PathBuf, Prefix},
    ptr::null_mut,
};
use windows_sys::{
    Win32::{
        Storage::FileSystem::{GetDriveTypeW, GetVolumeInformationW},
        System::{
            Com::CoTaskMemFree, SystemServices::FILE_READ_ONLY_VOLUME,
            WindowsProgramming::DRIVE_REMOVABLE,
        },
        UI::{Controls::Dialogs::*, Shell::*},
    },
    w,
};

pub(super) fn choose(picker: Picker) -> Option<PathBuf> {
    let _sta = Sta::new()?;
    let mut buffer = vec![0u16; 32768];
    unsafe {
        match picker {
            Picker::Open | Picker::Compare => {
                let mut dialog = OPENFILENAMEW {
                    lStructSize: size_of::<OPENFILENAMEW>() as u32,
                    lpstrFilter: w!("Отчёты MyWork (*.mwdiag)\0*.mwdiag\0Все файлы\0*.*\0"),
                    lpstrTitle: if picker == Picker::Compare {
                        w!("Выбрать второй отчёт")
                    } else {
                        w!("Открыть отчёт")
                    },
                    lpstrFile: buffer.as_mut_ptr(),
                    nMaxFile: buffer.len() as u32,
                    Flags: OFN_EXPLORER
                        | OFN_FILEMUSTEXIST
                        | OFN_NOCHANGEDIR
                        | OFN_DONTADDTORECENT
                        | OFN_HIDEREADONLY
                        | OFN_NODEREFERENCELINKS,
                    ..Default::default()
                };
                if GetOpenFileNameW(&mut dialog) == 0 {
                    return None;
                }
            }
            Picker::Folder => {
                let options = BROWSEINFOW {
                    lpszTitle: w!("Выберите папку для отчётов"),
                    ulFlags: BIF_RETURNONLYFSDIRS | BIF_EDITBOX | BIF_NEWDIALOGSTYLE,
                    ..Default::default()
                };
                let pidl = SHBrowseForFolderW(&options);
                if pidl.is_null() {
                    return None;
                }
                let ok = SHGetPathFromIDListW(pidl, buffer.as_mut_ptr());
                CoTaskMemFree(pidl.cast());
                if ok == 0 {
                    return None;
                }
            }
        }
    }
    let end = buffer.iter().position(|&n| n == 0)?;
    (end > 0).then(|| OsString::from_wide(&buffer[..end]).into())
}

pub(super) fn suggestion() -> Option<PathBuf> {
    let path = std::env::current_exe().ok()?;
    let letter = match path.components().next()? {
        std::path::Component::Prefix(p) => match p.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => char::from(letter),
            _ => return None,
        },
        _ => return None,
    };
    let volume = wide(&format!("{letter}:\\"));
    let mut flags = 0;
    unsafe {
        if GetDriveTypeW(volume.as_ptr()) != DRIVE_REMOVABLE
            || GetVolumeInformationW(
                volume.as_ptr(),
                null_mut(),
                0,
                null_mut(),
                null_mut(),
                &mut flags,
                null_mut(),
                0,
            ) == 0
            || flags & FILE_READ_ONLY_VOLUME != 0
        {
            return None;
        }
    }
    let folder = path.parent()?.join("Reports");
    let test = if folder.try_exists().ok()? {
        folder.as_path()
    } else {
        path.parent()?
    };
    crate::report::check_storage(test).ok()?;
    Some(folder)
}
