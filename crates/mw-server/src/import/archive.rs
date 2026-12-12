//! Временный источник для команды импорта. ZIP поступает файлом или по SSH через stdin.

use std::fs::{File, create_dir_all};
use std::io::{self, BufReader, Read, Seek};
use std::path::{Path, PathBuf};

use tempfile::TempDir;

use crate::ServerError;

const MAX_ZIP: u64 = 8 << 30;
const MAX_TREE: u64 = 16 << 30;
const MAX_ENTRIES: usize = 100_000;

pub(super) struct Source {
    pub folder: PathBuf,
    // Распакованная папка нужна до завершения импорта, в том числе при ошибке.
    _temp: Option<TempDir>,
}

pub(super) fn zip_file(source: &Path) -> bool {
    source.is_file()
        && source
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

pub(super) async fn prepare(source: &Path) -> Result<Source, ServerError> {
    let stdin = source == Path::new("-");
    if !stdin && !zip_file(source) {
        return Ok(Source {
            folder: source.to_owned(),
            _temp: None,
        });
    }
    let path = source.to_owned();
    tokio::task::spawn_blocking(move || {
        let file = if stdin {
            let mut file = tempfile::tempfile()?;
            let size = io::copy(&mut io::stdin().lock().take(MAX_ZIP + 1), &mut file)?;
            if size > MAX_ZIP {
                return Err(invalid("Размер ZIP превышает 8 ГиБ"));
            }
            file.rewind()?;
            file
        } else {
            let file = File::open(path)?;
            if file.metadata()?.len() > MAX_ZIP {
                return Err(invalid("Размер ZIP превышает 8 ГиБ"));
            }
            file
        };
        unpack(BufReader::new(file), MAX_TREE)
    })
    .await
    .map_err(|_| ServerError::Config("Распаковка ZIP прервана".into()))?
    .map_err(|source| ServerError::Io {
        context: "Не удалось открыть ZIP с данными MyWork 2".into(),
        source,
    })
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn unpack(reader: impl Read + Seek, mut remaining: u64) -> io::Result<Source> {
    let mut zip = zip::ZipArchive::new(reader)?;
    if zip.len() > MAX_ENTRIES {
        return Err(invalid("В архиве больше 100 000 файлов и папок"));
    }
    // До распаковки отвергаем повторы путей и перекрывающиеся записи.
    zip.validate_header_consistency()?;
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    let dir = builder.prefix("mw-legacy-").tempdir()?;
    let mut folder = None;
    for index in 0..zip.len() {
        let entry = zip.by_index(index)?;
        let name = entry.name()?;
        if entry.is_symlink()
            || name.starts_with('/')
            || name.contains([':', '\\'])
            || name.split('/').any(|part| part == "..")
            || name.split('/').count() > 64
        {
            return Err(invalid("В архиве есть ссылка или недопустимый путь"));
        }
        let relative = entry
            .enclosed_name()
            .ok_or_else(|| invalid("Недопустимый путь в ZIP"))?;
        let path = dir.path().join(&relative);
        if entry.is_dir() {
            create_dir_all(path)?;
            continue;
        }
        let parent = path
            .parent()
            .ok_or_else(|| invalid("Отсутствует папка файла ZIP"))?;
        if relative.components().count() <= 2
            && relative
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("baza.sqlite"))
        {
            if folder.is_some() {
                return Err(invalid(
                    "Найдено несколько баз MyWork 2. Оставьте одну базу",
                ));
            }
            folder = Some(parent.to_owned());
        }
        let size = entry.size();
        remaining = remaining
            .checked_sub(size)
            .ok_or_else(|| invalid("Распакованные файлы занимают больше 16 ГиБ"))?;
        create_dir_all(parent)?;
        let mut output = File::create_new(path)?;
        // Не доверяем объявленному размеру, читаем до конца, чтобы проверить CRC.
        if io::copy(&mut entry.take(size + 1), &mut output)? != size {
            return Err(invalid("Размер файла в ZIP не совпадает с заявленным"));
        }
    }
    Ok(Source {
        folder: folder
            .ok_or_else(|| invalid("Нужен файл baza.sqlite в корне ZIP или внутри одной папки"))?,
        _temp: Some(dir),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;

    fn sample(extra: &str, symlink: bool) -> Cursor<Vec<u8>> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default();
        zip.start_file("baza.sqlite", options).unwrap();
        zip.write_all(b"fixture").unwrap();
        if symlink {
            zip.add_symlink(extra, "../other", options).unwrap();
        } else {
            zip.start_file(extra, options).unwrap();
            zip.write_all(b"abc").unwrap();
        }
        zip.finish().unwrap()
    }

    #[test]
    fn zip_rejects_unsafe_paths_links_and_ambiguous_sources() {
        for name in [
            "../outside",
            "/absolute",
            "C:/outside",
            "dir/../x",
            "..\\x",
            "copy/BAZA.SQLITE",
        ] {
            assert!(unpack(sample(name, false), 64).is_err(), "{name}");
        }
        assert!(unpack(sample("link", true), 64).is_err());
    }

    #[test]
    fn zip_bounds_the_whole_tree_and_removes_the_temporary_folder() {
        assert!(unpack(sample("Config.ini", false), 9).is_err());
        let unpacked = unpack(sample("Config.ini", false), 10).unwrap();
        let dir = unpacked.folder.clone();
        assert_eq!(std::fs::read(dir.join("Config.ini")).unwrap(), b"abc");
        drop(unpacked);
        assert!(!dir.exists());
    }
}
