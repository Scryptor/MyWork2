//! Перезапуск установленного пакета через Launch Services после выхода старой версии.
use super::{Installing, mac_bundle};
use std::ffi::OsString;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

pub(super) fn prepare(app: &AppHandle) -> Result<Command, String> {
    // Установщик берёт тот же сохранённый Tauri путь. После обмена пакетами
    // искать .app по ещё работающему исполняемому файлу уже поздно.
    let exe = tauri::utils::platform::current_exe()
        .map_err(|_| "Не удалось определить путь к программе. Используйте ручную установку.")?;
    let bundle = mac_bundle(&exe).ok_or("Перенесите MyWork в «Программы» и откройте оттуда.")?;
    Ok(command(
        bundle,
        std::process::id(),
        Path::new("/usr/bin/lsappinfo"),
        Path::new("/usr/bin/open"),
        app.env().args_os.get(1..).unwrap_or_default(),
    ))
}

fn command(bundle: &Path, pid: u32, lookup: &Path, open: &Path, args: &[OsString]) -> Command {
    // Пути и аргументы передаём отдельно, без подстановки в текст сценария.
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", include_str!("relaunch-macos.sh"), "mw-relaunch"])
        .arg(pid.to_string())
        .arg(lookup)
        .arg(open)
        .arg(bundle)
        .env_remove("ENV")
        .env_remove("BASH_ENV")
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if !args.is_empty() {
        command.arg("--args").args(args);
    }
    command
}

pub(super) fn restart(app: AppHandle, mut relaunch: Command, busy: Installing<'_>) {
    // request_restart в Tauri запускает open -n до выхода старой копии.
    // Помощник ждёт завершения процесса, в том числе RunEvent::Exit.
    let helper = relaunch.spawn();
    drop(busy); // Разрешаем штатный exit(0). Блокировки записи остаются в committed.
    if let Err(error) = helper {
        tracing::error!("не удалось запустить помощник обновления: {error}");
        let handle = app.clone();
        app.dialog()
            .message(
                "Обновление установлено. После закрытия MyWork откройте его снова из папки «Программы».",
            )
            .title("Обновление MyWork")
            .show(move |_| handle.exit(0));
    } else {
        app.exit(0);
    }
}

#[cfg(test)]
mod tests {
    use super::command;
    use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Stdio, time::Duration};
    use tokio::{process::Command, time::timeout};

    #[tokio::test]
    async fn mac_relaunch_waits_for_exit_and_launch_services_before_opening_the_same_app_once() {
        let temp = tempfile::tempdir().unwrap();
        let script = |name: &str, body: &str| {
            let path = temp.path().join(name);
            fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
            path
        };
        // После завершения процесса macOS ещё один раз возвращает его регистрацию.
        let lookup = script(
            "lsappinfo",
            r#"
            [ "$1" = find ] && [ "$2" = "pid=$OLD_PID" ] || exit 1
            if kill -0 "$OLD_PID" 2>/dev/null; then exit 1; fi
            if [ ! -f registered ]; then
                touch registered
                echo 'ASN:0x0-0x1234-"MyWork":'
            else
                touch gone
            fi"#,
        );
        let open = script(
            "open",
            r#"
            if kill -0 "$OLD_PID" 2>/dev/null || [ ! -f gone ]; then exit 1; fi
            printf '%s\n' "$@" >> opened"#,
        );
        let mut old = Command::new("/bin/cat")
            .stdin(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let pid = old.id().unwrap();
        let bundle = temp
            .path()
            .join("Applications/Мой 'MyWork' $(echo bad).app");
        let mut helper = Command::from(command(
            &bundle,
            pid,
            &lookup,
            &open,
            &["--example".into(), "один аргумент".into()],
        ))
        .current_dir(temp.path())
        .env("OLD_PID", pid.to_string())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
        assert!(
            timeout(Duration::from_millis(300), helper.wait())
                .await
                .is_err()
        );
        drop(old.stdin.take());
        old.wait().await.unwrap();
        let status = timeout(Duration::from_secs(5), helper.wait())
            .await
            .unwrap()
            .unwrap();
        assert!(status.success());
        assert_eq!(
            fs::read_to_string(temp.path().join("opened")).unwrap(),
            format!("{}\n--args\n--example\nодин аргумент\n", bundle.display())
        );
    }

    #[test]
    fn mac_relaunch_opens_just_the_bundle_if_launch_services_lookup_is_unavailable() {
        let mut old = std::process::Command::new("/usr/bin/true").spawn().unwrap();
        old.wait().unwrap();
        let bundle = Path::new("/Applications/MyWork.app");
        let result = command(
            bundle,
            old.id(),
            Path::new("/usr/bin/false"),
            Path::new("/bin/echo"),
            &[],
        )
        .stdout(Stdio::piped())
        .output()
        .unwrap();
        assert!(result.status.success());
        assert_eq!(result.stdout, b"/Applications/MyWork.app\n");
    }
}
