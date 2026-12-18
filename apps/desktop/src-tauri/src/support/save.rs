//! Выбор места для журнала в системном окне вне обработчика загрузок WebKit.
use std::{io::Write, path::Path};
use tauri_plugin_dialog::DialogExt;

fn valid_request(name: &str, text: &str) -> bool {
    const MASK: &[u8] = b"MyWork-0000-00-00-0000.txt";
    text.starts_with("MyWork · Журнал для поддержки · Формат ")
        && name.len() == MASK.len()
        && name.bytes().zip(MASK).all(|(byte, &mask)| match mask {
            b'0' => byte.is_ascii_digit(),
            _ => byte == mask,
        })
}

fn write_journal(path: &Path, text: &str) -> Result<String, String> {
    if !path.is_absolute()
        || !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("txt"))
    {
        return Err("Выберите текстовый файл с расширением .txt.".into());
    }
    let parent = path.parent().ok_or("Выберите папку для журнала.")?;
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    temp.write_all(text.as_bytes())
        .and_then(|()| temp.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    temp.persist_noclobber(path).map_err(|e| {
        if e.error.kind() == std::io::ErrorKind::AlreadyExists {
            "Файл с таким именем уже есть. Выберите другое имя.".to_owned()
        } else {
            e.error.to_string()
        }
    })?;
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command]
pub(crate) async fn support_save(
    app: tauri::AppHandle,
    name: String,
    text: String,
) -> Result<Option<String>, String> {
    if !valid_request(&name, &text) {
        return Err("Проверьте имя и содержимое файла журнала.".into());
    }
    tokio::task::spawn_blocking(move || {
        let Some(choice) = app
            .dialog()
            .file()
            .set_title("Сохранить журнал для поддержки")
            .set_file_name(name)
            .add_filter("Текстовый файл", &["txt"])
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let path = choice.into_path().map_err(|e| e.to_string())?;
        write_journal(&path, &text).map(Some)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const JOURNAL: &str = "MyWork · Журнал для поддержки · Формат 2\nВывод операции\n";

    #[test]
    fn save_offers_only_a_journal_name_and_never_a_path_from_the_page() {
        let name = "MyWork-2026-12-01-1748.txt";
        assert!(valid_request(name, JOURNAL));
        assert!(!valid_request(name, "иной файл"));
        for bad in [
            "../../file.txt",
            "MyWork-2026-12-01/1748.txt",
            "MyWork-2026-12-01-1748.app",
            "MyWork-.txt",
        ] {
            assert!(!valid_request(bad, JOURNAL));
        }
    }

    #[test]
    fn save_writes_the_whole_preview_once_and_leaves_no_partial_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Журнал 1.txt");
        let text = format!("{JOURNAL}{}\nконец", "x".repeat(21 * 1024 * 1024));
        assert_eq!(write_journal(&path, &text).unwrap(), path.to_string_lossy());
        assert!(
            write_journal(&path, JOURNAL)
                .unwrap_err()
                .contains("уже есть")
        );
        assert_eq!(std::fs::read(&path).unwrap(), text.as_bytes());
        assert!(write_journal(&dir.path().join("отчёт.app"), &text).is_err());
        assert!(write_journal(std::path::Path::new("отчёт.txt"), &text).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
