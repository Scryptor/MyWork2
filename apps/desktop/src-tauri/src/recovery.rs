//! Восстановление при сбое открытия локальной базы, до запуска встроенного сервера.

use crate::network::Settings;
use mw_core::backups::{
    BackupKind, DEFAULT_DIR, MANIFEST_FILE, RESTORE_MARKER, RESTORE_STAGING, RestoreSource,
};
use mw_core::{Clock, CoreError, SystemClock};
use mw_server::ServerError;
use std::path::{Path, PathBuf};
use tauri::AppHandle;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

pub(super) fn can_offer(data: &Path, error: &ServerError) -> bool {
    matches!(error, ServerError::Database(_) | ServerError::Core(_)) && local_only(data)
}

pub(super) fn local_only(data: &Path) -> bool {
    Settings::read(data).is_ok_and(|settings| settings.is_local()) && no_restore_pending(data)
}

/// Команда администратора работает под замком папки, без запуска сетевого хоста.
pub(super) fn own_database(data: &Path) -> bool {
    Settings::read(data).is_ok_and(|settings| settings.peer.is_none()) && no_restore_pending(data)
}

fn no_restore_pending(data: &Path) -> bool {
    [RESTORE_MARKER, RESTORE_STAGING].iter().all(|name| {
        std::fs::symlink_metadata(data.join(name))
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    })
}

/// В этот момент приложение уже держит замок папки данных. У команды нет входа из WebView.
/// Системные диалоги и проверка большой копии не должны останавливать главный поток.
pub(super) fn offer(app: AppHandle, data: PathBuf, problem: String, logs: PathBuf) {
    tracing::error!("не удалось открыть локальную базу: {problem}");
    tauri::async_runtime::spawn_blocking(move || {
        let mut question = format!(
            "Не удалось открыть базу MyWork. {problem}\n\nЖурнал — {}\n\n\
             Можно восстановить мастерскую из резервной копии. Выберите папку с файлом {MANIFEST_FILE}. \
             До вашего подтверждения данные останутся на месте.",
            logs.display()
        );
        let backups = data.join(DEFAULT_DIR);
        while super::startup::message(&app, question)
            .title("Восстановление MyWork")
            .kind(MessageDialogKind::Error)
            .buttons(MessageDialogButtons::OkCancelCustom(
                "Выбрать копию…".into(),
                "Закрыть".into(),
            ))
            .blocking_show()
        {
            super::startup::dismiss(&app);
            let Some(chosen) = app
                .dialog()
                .file()
                .set_title("Выберите папку резервной копии MyWork")
                .set_directory(if backups.is_dir() { &backups } else { &data })
                .blocking_pick_folder()
            else {
                break;
            };
            let Ok(path) = chosen.into_path() else {
                question = "Не удалось открыть путь. Выберите папку на этом компьютере.".into();
                continue;
            };
            let result = tauri::async_runtime::block_on(confirm_copy(&data, &path, |text| {
                app.dialog()
                    .message(text)
                    .title("Восстановить мастерскую?")
                    .kind(MessageDialogKind::Warning)
                    .buttons(MessageDialogButtons::OkCancelCustom(
                        "Восстановить".into(),
                        "Отмена".into(),
                    ))
                    .blocking_show()
            }));
            match result {
                Ok(true) => {
                    // При штатном выходе освобождается замок. Следующий запуск применит
                    // отметку до открытия базы, сбросит сеансы и запишет результат в журнал.
                    app.request_restart();
                    return;
                }
                Ok(false) => break,
                Err(reason) => {
                    question = format!(
                        "Восстановление не начато. {reason}\n\nПапка — {}",
                        path.display()
                    );
                    if !local_only(&data) {
                        super::startup_failed(&app, &question, Some(&logs));
                        return;
                    }
                }
            }
        }
        app.exit(1);
    });
}

fn message(error: CoreError) -> String {
    match error {
        CoreError::Validation(fields) if !fields.is_empty() => fields[0].message_ru().to_owned(),
        other => other.to_string(),
    }
}

async fn confirm_copy(
    data: &Path,
    path: &Path,
    confirm: impl FnOnce(String) -> bool,
) -> Result<bool, String> {
    const LOCAL_REQUIRED: &str =
        "Проверьте сетевой режим и незавершённое восстановление. Доступна только локальная база.";
    let check_local = || local_only(data).then_some(()).ok_or(LOCAL_REQUIRED);
    check_local()?;
    let source = RestoreSource::inspect(data, path).await.map_err(message)?;
    let copy = source.copy();
    let kind = match copy.kind {
        BackupKind::Auto => "Автокопия",
        BackupKind::Manual => "Ручная копия",
        BackupKind::BeforeRestore => "Перед восстановлением",
        BackupKind::BeforeImport => "Перед импортом",
    };
    if !confirm(format!(
        "{kind} от {}, MyWork {}\n{}\nФайлов вложений — {}.\n\n\
         После перезапуска MyWork заменит базу и вложения в папке {}. \
         Прежние данные сохранятся отдельно в {}. Войти потребуется заново.",
        copy.created_at.format("%d.%m.%Y %H:%M"),
        copy.app_version,
        path.display(),
        copy.files,
        data.display(),
        data.join(DEFAULT_DIR).display(),
    )) {
        return Ok(false);
    }
    check_local()?;
    // У аварийно недоступной базы нельзя прочитать часовой пояс. Как в CLI, используем UTC.
    source
        .schedule(
            SystemClock.now_utc().naive_utc(),
            "Восстановление при запуске",
        )
        .map_err(message)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn recovery_verifies_the_copy_before_confirmation_and_rechecks_local_mode() {
        for (backend, _) in mw_db::testing::all_backends().await {
            if backend != "sqlite" {
                continue;
            }
            let root = tempfile::tempdir().unwrap();
            let data = root.path();
            // Для автономного восстановления нужна файловая база, как при старте программы.
            let db = mw_db::connect(&mw_db::sqlite_url(&data.join("mywork.db")))
                .await
                .unwrap();
            mw_db::migrate(&db).await.unwrap();
            let core =
                mw_core::Core::open(db.clone(), std::sync::Arc::new(mw_core::SystemClock), "UTC")
                    .await
                    .unwrap()
                    .with_attachments_dir(data.to_owned())
                    .with_backups();
            let copy = core
                .create_backup(&mw_core::Actor::unrestricted("Тест"), BackupKind::Manual)
                .await
                .unwrap();
            drop(core);
            db.close().await.unwrap();
            let path = data.join(DEFAULT_DIR).join(&copy.name);
            let marker = data.join(RESTORE_MARKER);
            std::fs::write(data.join("mywork.db"), b"broken").unwrap();
            assert!(
                confirm_copy(data, &data.join("missing"), |_| panic!("нет копии"))
                    .await
                    .is_err()
            );
            assert!(
                !confirm_copy(data, &path, |text| {
                    assert!(text.contains(&copy.name));
                    assert!(text.contains(&copy.created_at.format("%d.%m.%Y").to_string()));
                    false
                })
                .await
                .unwrap()
            );
            assert!(!marker.exists());
            let network = data.join("network.json");
            assert!(
                confirm_copy(data, &path, |_| {
                    std::fs::write(&network, br#"{"host":8443}"#).unwrap();
                    true
                })
                .await
                .is_err()
            );
            assert!(!marker.exists());
            std::fs::remove_file(network).unwrap();
            assert!(confirm_copy(data, &path, |_| true).await.unwrap());
            assert!(marker.exists());
            assert_eq!(std::fs::read(data.join("mywork.db")).unwrap(), b"broken");
            let result = mw_core::backups::apply_pending_restore(data)
                .await
                .unwrap()
                .unwrap();
            assert!(result.ok);
            let saved = data.join(DEFAULT_DIR).join(result.safety.unwrap());
            assert_eq!(std::fs::read(saved.join("mywork.db")).unwrap(), b"broken");
        }
    }
}
