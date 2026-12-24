//! Файлы попадают только в новую временную папку на выбранном диске.
//! Готовый результат получает окончательное имя без замены чужих данных.
use super::{Package, UNKNOWN};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Cursor, Read, Write};
use std::path::{Path, PathBuf};

const ROOT: &str = "MyWorkDiagnostics";
const CONFLICT: &str = "Файл или папка с таким именем уже есть. Выберите другую папку, чтобы сохранить прежнюю программу и отчёты.";
const WRITE_ERROR: &str =
    "Не удалось записать диагностику. Проверьте доступ к диску и свободное место.";
const LIMIT: u64 = 512 * 1024 * 1024;

// У комплекта только переносимые имена. Ограничения Windows действуют
// и при подготовке флешки на Mac или Linux.
fn component(name: &str) -> bool {
    if name.is_empty()
        || name.ends_with('.')
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    !matches!(stem.as_str(), "CON" | "NUL" | "AUX" | "PRN")
        && !(stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
}

impl Package {
    fn transfer(&self, staging: Option<&Path>) -> Result<(), String> {
        let mut archive =
            zip::ZipArchive::new(Cursor::new(&self.bytes[..])).map_err(|_| UNKNOWN)?;
        if archive.has_duplicate_names() || archive.len() > 1024 {
            return Err(UNKNOWN.into());
        }
        let mut names = HashSet::new();
        let mut remaining = LIMIT;
        let mut executable = false;
        let mut components = false;
        for i in 0..archive.len() {
            let item = archive.by_index(i).map_err(|_| UNKNOWN)?;
            let name = std::str::from_utf8(item.name_raw()).map_err(|_| UNKNOWN)?;
            let size = item.size();
            if !item.is_file()
                || item.encrypted()
                || !matches!(
                    item.unix_mode().unwrap_or_default() & 0o170000,
                    0 | 0o100000
                )
                || name.len() > 200
                || !name.starts_with("MyWorkDiagnostics/")
                || !name.split('/').all(component)
                || !names.insert(name.to_ascii_lowercase())
                || size > 128 * 1024 * 1024
                || size > remaining
            {
                return Err(UNKNOWN.into());
            }
            remaining -= size;
            executable |= name == "MyWorkDiagnostics/MyWorkDiagnostics.exe" && size > 0;
            components |= name.starts_with("MyWorkDiagnostics/components/") && size > 0;
            let file = if let Some(dir) = staging {
                let path = dir.join(name);
                fs::create_dir_all(path.parent().ok_or(UNKNOWN)?).map_err(|_| WRITE_ERROR)?;
                Some(File::create_new(path).map_err(|_| WRITE_ERROR)?)
            } else {
                None
            };
            let mut reader = item.take(size + 1);
            let count = if let Some(mut out) = file {
                let written = io::copy(&mut reader, &mut out).map_err(|_| WRITE_ERROR)?;
                out.sync_all().map_err(|_| WRITE_ERROR)?;
                written
            } else {
                io::copy(&mut reader, &mut io::sink()).map_err(|_| UNKNOWN)?
            };
            if count != size {
                return Err(UNKNOWN.into());
            }
        }
        // Даже на диске с учётом регистра комплект должен раскладываться
        // в Windows. Файл не может одновременно быть родительской папкой.
        let conflict = names.iter().any(|path| {
            path.match_indices('/')
                .any(|(i, _)| names.contains(&path[..i]))
        });
        if conflict || !executable || !components {
            return Err(UNKNOWN.into());
        }
        Ok(())
    }

    pub(super) fn validate_archive(&self) -> Result<(), String> {
        self.transfer(None)
    }

    pub fn export(&self, dir: &Path, unpack: bool) -> Result<PathBuf, String> {
        if !dir.is_absolute() || !fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
            return Err("Выберите папку на доступном диске.".into());
        }
        let name = if unpack {
            ROOT.into()
        } else {
            self.info.filename()
        };
        let destination = dir.join(&name);
        let conflict = || match fs::symlink_metadata(&destination) {
            Ok(_) => CONFLICT,
            Err(_) => WRITE_ERROR,
        };
        if fs::symlink_metadata(&destination).is_ok() {
            return Err(CONFLICT.into());
        }
        let stage = tempfile::tempdir_in(dir).map_err(|_| WRITE_ERROR)?;
        let ready = stage.path().join(&name);
        if unpack {
            self.transfer(Some(stage.path()))?;
        } else {
            let mut out = File::create_new(&ready).map_err(|_| WRITE_ERROR)?;
            out.write_all(&self.bytes)
                .and_then(|_| out.sync_all())
                .map_err(|_| WRITE_ERROR)?;
        }
        // persist_noclobber защищает и от конкурирующего экспорта, который
        // успел занять имя во время записи. При ошибке дерево удалит stage.
        let staged = tempfile::TempPath::try_from_path(ready).map_err(|_| WRITE_ERROR)?;
        if let Err(failure) = staged.persist_noclobber(&destination) {
            #[cfg(unix)]
            if failure.error.kind() != io::ErrorKind::AlreadyExists
                && fs::symlink_metadata(&destination)
                    .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
            {
                // На Mac exFAT и FAT32 не поддерживают ни RENAME_EXCL, ни
                // жёсткие ссылки. Занимаем имя эксклюзивно, не затирая чужие файлы.
                if unpack {
                    fs::create_dir(&destination).map_err(|_| conflict())?;
                    // POSIX разрешает заменить каталог только пока он пуст.
                    if fs::rename(&failure.path, &destination).is_err() {
                        let _ = fs::remove_dir(&destination);
                        return Err(WRITE_ERROR.into());
                    }
                } else {
                    let file = File::create_new(&destination).map_err(|_| conflict())?;
                    replace_reservation(&failure.path, &destination, &file)
                        .map_err(|_| WRITE_ERROR)?;
                }
                return Ok(destination);
            }
            drop(failure);
            return Err(conflict().into());
        }
        Ok(destination)
    }
}

// На FAT сохраняем проверенный ZIP одним переименованием. При обрыве
// записи на этапе подготовки под итоговым именем нет части архива.
#[cfg(unix)]
fn replace_reservation(staged: &Path, dest: &Path, file: &File) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let original = file.metadata()?;
    let ours = || {
        fs::symlink_metadata(dest).is_ok_and(|entry| {
            entry.is_file()
                && entry.dev() == original.dev()
                && entry.ino() == original.ino()
                && entry.len() == 0
        })
    };
    if !ours() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    fs::rename(staged, dest).inspect_err(|_| {
        if ours() {
            let _ = fs::remove_file(dest);
        }
    })
}

#[cfg(all(test, unix))]
#[test]
fn replacing_a_reservation_must_never_overwrite_another_zip() {
    let dir = tempfile::tempdir().unwrap();
    let staged = dir.path().join("ready");
    fs::write(&staged, "checked").unwrap();
    let dest = dir.path().join("kit.zip");
    let reservation = File::create_new(&dest).unwrap();
    fs::remove_file(&dest).unwrap();
    fs::write(&dest, "other").unwrap();
    assert!(replace_reservation(&staged, &dest, &reservation).is_err());
    assert_eq!(fs::read(&dest).unwrap(), b"other");
    assert_eq!(fs::read(&staged).unwrap(), b"checked");
}
