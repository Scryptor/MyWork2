//! Файлы вложений на диске: пути только внутри `<папка данных>/attachments`.

use std::path::{Component, Path, PathBuf};

/// Длинная сторона миниатюры, пикселей.
pub(crate) const THUMB_SIDE: u32 = 320;
/// Качество JPEG миниатюры.
pub(crate) const THUMB_QUALITY: u8 = 80;

/// Путь внутри папки данных. Отказывает пустому, абсолютному, с `\`, `..` и не из `attachments/`.
pub fn resolve(data_dir: &Path, rel: &str) -> Option<PathBuf> {
    if rel.is_empty() || rel.contains('\\') {
        return None;
    }
    let path = Path::new(rel);
    let mut parts = path.components();
    if !matches!(parts.next(), Some(Component::Normal(first)) if first == "attachments") {
        return None;
    }
    let rest: Vec<_> = parts.collect();
    if rest.is_empty() || !rest.iter().all(|c| matches!(c, Component::Normal(_))) {
        return None;
    }
    Some(data_dir.join(path))
}

/// Имя миниатюры, выводимое из основного пути: `<файл>.thumb.jpg` рядом с ним.
/// Одинаковое для всех запросов, поэтому параллельные запросы пишут один и тот же файл.
pub(crate) fn thumb_rel(main_rel: &str) -> String {
    format!("{main_rel}.thumb.jpg")
}

/// Строит миниатюру JPEG (длинная сторона до 320 px) и пишет её в `to`.
pub(crate) fn write_thumbnail(from: &Path, to: &Path) -> Result<(), String> {
    let mut reader = image::ImageReader::open(from)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(super::photo::MAX_DECODE_ALLOC);
    reader.limits(limits);
    let img = reader.decode().map_err(|e| e.to_string())?;
    let thumb = img.thumbnail(THUMB_SIDE, THUMB_SIDE).to_rgb8();
    // Сначала во временный файл, затем атомарно на место: читатель не увидит половину файла.
    let tmp = to.with_extension(format!("tmp-{}", uuid::Uuid::new_v4()));
    let written = (|| {
        let file = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        let mut out = std::io::BufWriter::new(file);
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, THUMB_QUALITY)
            .encode_image(&image::DynamicImage::ImageRgb8(thumb))
            .map_err(|e| e.to_string())?;
        std::io::Write::flush(&mut out).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, to).map_err(|e| e.to_string())
    })();
    if written.is_err() {
        std::fs::remove_file(&tmp).ok();
    }
    written
}

/// Публикуем готовый файл одним переименованием, чтобы читатель не увидел часть данных.
pub(super) fn replace_file(to: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let parent = to
        .parent()
        .ok_or_else(|| std::io::Error::other("нет папки для вложения"))?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(bytes)?;
    // На Windows keep снимает атрибут временного файла. Стандартный rename
    // поддерживает замену файла, который ещё читает другой запрос.
    let path = tmp.into_temp_path().keep()?;
    if let Err(error) = std::fs::rename(&path, to) {
        remove_files(&[path]);
        return Err(error);
    }
    Ok(())
}

/// Удаляет файлы после фиксации записи: «нет файла» не ошибка, остальное — в журнал работы.
pub(crate) fn remove_files(paths: &[PathBuf]) {
    for path in paths {
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => tracing::warn!(path = %path.display(), error = %e, "файл вложения не удалён"),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn replace_keeps_the_old_file_for_an_open_reader() {
        use std::{fs, io::Read};
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("photo.jpg");
        fs::write(&file, b"old").unwrap();
        let mut reader = fs::File::open(&file).unwrap();
        super::replace_file(&file, b"new contents").unwrap();
        let mut old = Vec::new();
        reader.read_to_end(&mut old).unwrap();
        assert_eq!(old, b"old");
        assert_eq!(fs::read(&file).unwrap(), b"new contents");
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_TEMPORARY: u32 = 0x100;
            let attrs = fs::metadata(&file).unwrap().file_attributes();
            assert_eq!(attrs & FILE_ATTRIBUTE_TEMPORARY, 0);
        }
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
    }

    #[test]
    fn failed_replacement_preserves_the_destination_and_removes_the_temporary_file() {
        use std::fs;
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("photo.jpg");
        fs::create_dir(&target).unwrap();
        let existing = target.join("original");
        fs::write(&existing, b"old").unwrap();
        assert!(super::replace_file(&target, b"new contents").is_err());
        assert_eq!(fs::read(existing).unwrap(), b"old");
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
    }
}
