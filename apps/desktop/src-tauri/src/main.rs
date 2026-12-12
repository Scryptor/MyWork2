// Без консольного окна на Windows в сборке для людей.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Режим процесса-рендерера — до Tauri и журнала: в stdout рендерер пишет только кадры протокола.
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == mw_server::RENDER_WORKER_ARG)
    {
        std::process::exit(mw_server::run_render_worker());
    }
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "create-admin")
    {
        #[cfg(all(windows, not(debug_assertions)))]
        attach_console();
        let args: Vec<_> = std::env::args_os().skip(2).collect();
        let result = parse_login(&args)
            .map_err(str::to_owned)
            .and_then(mw_desktop::create_import_admin);
        match result {
            Ok(login) => println!("Создан администратор «{login}»"),
            Err(error) => {
                eprintln!("Не удалось создать администратора. {error}");
                std::process::exit(1);
            }
        }
        return;
    }
    mw_desktop::run();
}

fn parse_login(args: &[std::ffi::OsString]) -> Result<&str, &'static str> {
    if let [option, value] = args
        && option == "--login"
        && let Some(login) = value.to_str().map(str::trim)
        && !login.is_empty()
        && !login.starts_with('-')
        && !login.chars().any(char::is_control)
    {
        return Ok(login);
    }
    Err("Запустите mw-desktop create-admin --login <новый логин>. Пароль введите по запросу.")
}

/// У программы с подсистемой Windows нет своей консоли. Если команду запустили
/// с перенаправленным вводом, оставляем его как есть.
#[cfg(all(windows, not(debug_assertions)))]
#[allow(unsafe_code, reason = "подключение родительской консоли Win32")]
#[deny(clippy::undocumented_unsafe_blocks)]
fn attach_console() {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};

    let handle = std::io::stdin().as_raw_handle();
    if handle.is_null() || handle as isize == -1 {
        // SAFETY: передаём константу Win32, нет указателей и заимствованных ресурсов.
        // При отсутствии консоли чтение stdin вернёт ошибку или пустую строку.
        let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_admin_accepts_only_a_new_login() {
        let args = |items: &[&str]| {
            items
                .iter()
                .map(std::ffi::OsString::from)
                .collect::<Vec<_>>()
        };
        assert_eq!(parse_login(&args(&["--login", "Владелец"])), Ok("Владелец"));
        for invalid in [
            &[][..],
            &["--login", " "],
            &["--login", "--password"],
            &["--login", "new", "--password", "hidden"],
            &["--login", "new", "--data-dir", "folder"],
            &["--login", "new", "--database-url", "db"],
        ] {
            assert!(parse_login(&args(invalid)).is_err());
        }
    }
}
