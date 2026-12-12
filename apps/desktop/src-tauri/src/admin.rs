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
    if !crate::recovery::local_only(data) {
        return Err("Проверьте настройки сети и завершите восстановление из копии. Команда доступна только в локальном режиме, без хоста и подключения к мастерской.".into());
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
