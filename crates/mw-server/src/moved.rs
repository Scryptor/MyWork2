//! Учитываем отметки настольной программы до запуска команд с локальной базой.
use std::fs;
use std::path::Path;

use crate::{Command, ServerError};

fn marker(path: &Path) -> Result<Option<serde_json::Value>, String> {
    let bad = || {
        format!(
            "Не удалось прочитать отметку переноса {}. Проверьте папку данных",
            path.display()
        )
    };
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => {
            let bytes = fs::read(path).map_err(|_| bad())?;
            serde_json::from_slice(&bytes).map(Some).map_err(|_| bad())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err(bad()),
    }
}

/// Каждый подтверждённый возврат ведёт только в собственный подкаталог с файлом базы.
fn check_folder(data: &Path, command: Option<&Command>) -> Result<(), String> {
    let mut current = data.to_owned();
    while let Some(value) = marker(&current.join("vps-local.json"))? {
        let invalid = || {
            format!(
                "Не удалось определить рабочую папку по отметке {}",
                current.join("vps-local.json").display()
            )
        };
        let id = value
            .as_str()
            .filter(|s| {
                s.len() == 32
                    && s.bytes()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            })
            .ok_or_else(invalid)?;
        let next = current.join(format!("vps-return-{id}"));
        if !fs::symlink_metadata(&next).is_ok_and(|m| m.is_dir())
            || !fs::symlink_metadata(next.join(crate::DB_FILE_NAME)).is_ok_and(|m| m.is_file())
        {
            return Err(invalid());
        }
        current = next;
    }
    if current != data {
        return Err(format!(
            "После возврата с VPS рабочая база находится в папке {}. Укажите её через --data-dir",
            current.display()
        ));
    }
    let Some(profile) = marker(&data.join("vps.json"))? else {
        return Ok(());
    };
    let (Some(transfer), Some(phase)) = (profile["transfer"].as_bool(), profile["phase"].as_str())
    else {
        return Err("Не удалось определить состояние переноса по файлу vps.json".into());
    };
    if !matches!(
        phase,
        "Pending" | "Preparing" | "Staging" | "Activating" | "Active"
    ) {
        return Err("Не удалось определить состояние переноса по файлу vps.json".into());
    }
    if transfer && phase == "Active" {
        let message = "Рабочая база перенесена на VPS. В этой папке осталась архивная база";
        if matches!(
            command,
            Some(Command::Backup { .. } | Command::ExportSqlite { .. })
        ) {
            eprintln!("Предупреждение: {message}");
        } else {
            return Err(message.into());
        }
    }
    Ok(())
}

pub(crate) fn refuse_moved_base(
    data_dir: &Path,
    explicit: bool,
    command: Option<&Command>,
) -> Result<(), ServerError> {
    if let Err(message) = check_folder(data_dir, command) {
        if explicit {
            eprintln!(
                "Предупреждение: {message}. Используется явно указанная папка {}",
                data_dir.display()
            );
        } else {
            return Err(ServerError::Config(message));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const FIRST: &str = "0123456789abcdef0123456789abcdef";
    const SECOND: &str = "9876543210abcdef9876543210abcdef";

    fn point(from: &Path, id: &str) -> std::path::PathBuf {
        fs::write(
            from.join("vps-local.json"),
            serde_json::json!(id).to_string(),
        )
        .unwrap();
        let folder = from.join(format!("vps-return-{id}"));
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("mywork.db"), b"file").unwrap();
        folder
    }

    #[test]
    fn reports_the_last_folder_in_a_chain_of_returns() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path();
        let command = Command::Backup {
            include_workfiles: false,
        };
        assert!(refuse_moved_base(data, false, None).is_ok());
        let first = point(data, FIRST);
        let message = refuse_moved_base(data, false, Some(&command))
            .unwrap_err()
            .to_string();
        assert!(message.contains(&first.display().to_string()));
        assert!(message.contains("--data-dir"));
        let last = point(&first, SECOND);
        let message = refuse_moved_base(data, false, None)
            .unwrap_err()
            .to_string();
        assert!(message.contains(&last.display().to_string()));
        assert!(refuse_moved_base(data, true, Some(&command)).is_ok());
        assert!(refuse_moved_base(&last, false, None).is_ok());
    }

    #[test]
    fn an_active_archive_can_be_saved_but_not_silently_modified() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path();
        for (phase, transfer, archived) in [
            ("Pending", true, false),
            ("Active", false, false),
            ("Active", true, true),
        ] {
            fs::write(
                data.join("vps.json"),
                serde_json::json!({"transfer":transfer, "phase":phase}).to_string(),
            )
            .unwrap();
            for cmd in [
                None,
                Some(Command::Serve),
                Some(Command::CreateAdmin {
                    login: "first".into(),
                    name: String::new(),
                }),
                Some(Command::ImportLegacy {
                    include_prepayments_in_cash: None,
                    source: "source".into(),
                    replace: false,
                }),
                Some(Command::Restore {
                    copy: "copy".into(),
                }),
            ] {
                assert_eq!(
                    refuse_moved_base(data, false, cmd.as_ref()).is_err(),
                    archived
                );
                assert!(refuse_moved_base(data, true, cmd.as_ref()).is_ok());
            }
            for cmd in [
                Command::Backup {
                    include_workfiles: false,
                },
                Command::ExportSqlite {
                    folder: "dest".into(),
                    json: true,
                },
            ] {
                assert!(refuse_moved_base(data, false, Some(&cmd)).is_ok());
            }
        }
    }

    #[test]
    fn damaged_profiles_and_invalid_paths_require_an_explicit_folder() {
        for (name, value) in [
            ("vps.json", "{"),
            ("vps.json", "{}"),
            ("vps.json", r#"{"transfer":true,"phase":"damaged"}"#),
            ("vps-local.json", "{"),
            ("vps-local.json", r#""../other""#),
            ("vps-local.json", r#""a0000000000000000000000000000000""#),
        ] {
            let root = tempfile::tempdir().unwrap();
            let data = root.path();
            fs::write(data.join(name), value).unwrap();
            assert!(refuse_moved_base(data, false, None).is_err());
            assert!(refuse_moved_base(data, true, None).is_ok());
        }
    }
}
