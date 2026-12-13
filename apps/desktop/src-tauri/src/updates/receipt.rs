//! Итог показываем после реального перезапуска, в том числе если системный
//! установщик был отменён после закрытия окна. Путь пакета здесь не хранится.
use super::{Release, github};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::Path;

#[derive(Serialize, Deserialize)]
struct Receipt {
    from: String,
    version: String,
    notes: String,
}

pub(super) fn status(
    path: &Path,
    previous: bool,
    current: &str,
    notes: &str,
) -> (Option<Release>, Option<String>) {
    let (mut installed, interrupted) = take(path, current);
    // До 0.1.2 включительно в квитанцию попадало всё описание выпуска на GitHub.
    if let Some(release) = &mut installed
        && !notes.trim().is_empty()
    {
        release.notes = notes.to_owned();
    }
    // Отмечаем встроенные заметки и при прерванной установке, чтобы не показать их позже.
    let manual = bundled(
        &path.with_file_name("release-seen.txt"),
        previous && installed.is_none() && interrupted.is_none(),
        current,
        notes,
    );
    (installed.or(manual), interrupted)
}

/// У первой ручной установки поверх 0.0.8.6 нет квитанции от старого приложения.
/// Показываем встроенное описание только на существующем рабочем месте.
pub(super) fn bundled(
    marker: &Path,
    announce: bool,
    current: &str,
    notes: &str,
) -> Option<Release> {
    if notes.trim().is_empty() || std::fs::read_to_string(marker).is_ok_and(|v| v == current) {
        return None;
    }
    let dir = marker.parent()?;
    std::fs::create_dir_all(dir).ok()?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir).ok()?;
    tmp.write_all(current.as_bytes()).ok()?;
    tmp.persist(marker).ok()?;
    announce.then(|| Release {
        version: current.into(),
        notes: notes.into(),
        url: github::page(current),
        size: None,
    })
}

pub(super) fn save(path: &Path, current: &str, release: &Release) -> std::io::Result<()> {
    let dir = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    let receipt = Receipt {
        from: current.into(),
        version: release.version.clone(),
        notes: release.notes.clone(),
    };
    serde_json::to_writer(&mut tmp, &receipt)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

fn take(path: &Path, current: &str) -> (Option<Release>, Option<String>) {
    let Some(receipt) = std::fs::File::open(path)
        .ok()
        .and_then(|f| serde_json::from_reader::<_, Receipt>(f.take(2 * 1024 * 1024)).ok())
    else {
        return (None, None);
    };
    if std::fs::remove_file(path).is_err() {
        return (None, None);
    }
    if receipt.version == current && receipt.from != current {
        return (
            Some(Release {
                version: current.into(),
                notes: receipt.notes,
                url: github::page(current),
                size: None,
            }),
            None,
        );
    }
    if receipt.from == current {
        return (None,Some("Обновление не завершилось. Работает прежняя версия MyWork. Повторите проверку или установите обновление вручную.".into()));
    }
    (None, None)
}
