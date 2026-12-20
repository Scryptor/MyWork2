//! Восстановление доступа после импорта из MyWork 2. Только из командной строки
//! владельца локальной папки, без запуска окна и сетевых служб.

use mw_core::{Actor, Core, CoreError, SystemClock};
use mw_server::{DB_FILE_NAME, ServerError};
use std::path::Path;
use std::sync::Arc;

/// Добавляет новую учётную запись в существующую локальную базу этой установки.
/// Путь, адрес базы и пароль из параметров запуска или окружения не читаются.
pub fn create_import_admin(login: &str) -> Result<String, String> {
    let data = crate::installation_data_dir()?;
    let path = data.join(DB_FILE_NAME);
    if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() > 0) {
        return Err("В этой установке нет локальной базы MyWork после импорта".into());
    }
    let _lock = mw_server::lock::acquire(&data)
        .map_err(|e| format!("{e}. Закройте MyWork и повторите команду"))?;
    check_local(&data)?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("Не удалось запустить команду. {e}"))?
        .block_on(create_in(&data, &path, login))
}

fn check_local(data: &Path) -> Result<(), String> {
    if !crate::recovery::own_database(data) {
        return Err("Команда доступна на компьютере с базой мастерской. Проверьте настройки сети и завершите восстановление из копии.".into());
    }
    Ok(())
}

async fn create_in(data: &Path, path: &Path, login: &str) -> Result<String, String> {
    // Сначала проверяем файл только для чтения. Команда не создаёт базу и не применяет миграции.
    const INVALID: &str =
        "Не удалось открыть локальную базу MyWork. Проверьте её целостность и версию программы.";
    if !mw_db::backup::inspect_copy(path)
        .await
        .is_ok_and(|check| check.intact && check.unknown_migrations.is_empty())
    {
        return Err(INVALID.into());
    }
    let db = mw_db::connect(&mw_db::sqlite_url(path))
        .await
        .map_err(|_| INVALID)?;
    let result = async {
        mw_db::transfer::check_schema(&db).await.map_err(|_| {
            "Версия или состав таблиц базы отличаются. Сначала откройте MyWork обычным способом, затем закройте и повторите команду."
        })?;
        // Как при штатном запуске, используется только при отсутствии пояса в базе.
        let timezone = iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".into());
        let core = Core::open(db.clone(), Arc::new(SystemClock), &timezone)
            .await
            .map_err(|_| INVALID)?;
        let actor = Actor::unrestricted("Восстановление доступа");
        if core
            .list_legacy_imports(&actor)
            .await
            .map_err(|_| INVALID)?
            .is_empty()
        {
            return Err("Эта команда доступна только после импорта из MyWork 2".into());
        }
        let password = mw_server::cli::ask_password().map_err(|e| e.to_string())?;
        check_local(data)?;
        mw_server::create_admin(&core, login, "", &password)
            .await
            .map(|user| user.login)
            .map_err(|error| match error {
                ServerError::Core(CoreError::Validation(fields)) if !fields.is_empty() => {
                    if fields
                        .iter()
                        .any(|f| f.field == "login" && f.code == "duplicate")
                    {
                        "Такой логин уже есть. Укажите новый логин".into()
                    } else {
                        fields[0].message_ru().to_owned()
                    }
                }
                other => other.to_string(),
            })
    }
    .await;
    db.close()
        .await
        .map_err(|_| "Не удалось закрыть базу. Проверьте результат при входе в MyWork")?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use mw_core::backups::{RESTORE_MARKER, RESTORE_STAGING};
    use std::fs;

    #[test]
    fn recovery_allows_host_but_not_client_or_pending_restore() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let settings = data.join("network.json");
        check_local(data).unwrap();
        fs::write(&settings, r#"{"host":8443}"#).unwrap();
        check_local(data).unwrap();
        assert!(!crate::recovery::local_only(data));
        let pin = "A".repeat(64);
        let client = serde_json::json!({
            "peer": {"address":"192.168.10.2:8443","pin":pin},
            "pins": {"192.168.10.2:8443":pin}
        });
        fs::write(&settings, client.to_string()).unwrap();
        assert!(crate::network::Settings::read(data).unwrap().peer.is_some());
        assert!(check_local(data).is_err());
        fs::write(&settings, "{").unwrap();
        assert!(check_local(data).is_err());
        fs::write(&settings, r#"{"host":8443}"#).unwrap();
        for marker in [RESTORE_MARKER, RESTORE_STAGING] {
            fs::write(data.join(marker), []).unwrap();
            assert!(check_local(data).is_err());
            fs::remove_file(data.join(marker)).unwrap();
        }
    }
}
