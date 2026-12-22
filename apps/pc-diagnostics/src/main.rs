#![cfg_attr(windows, windows_subsystem = "windows")]

use pcd::ui::{LaunchMode, launch};

fn main() -> std::process::ExitCode {
    if let Err(error) = LaunchMode::parse(std::env::args_os().skip(1)).and_then(launch) {
        #[cfg(windows)]
        {
            use windows_sys::{Win32::UI::WindowsAndMessaging::*, w};
            let text: Vec<_> = error.to_string().encode_utf16().chain([0]).collect();
            unsafe {
                MessageBoxW(
                    std::ptr::null_mut(),
                    text.as_ptr(),
                    w!("MyWork Diagnostics"),
                    MB_ICONERROR | MB_OK,
                );
            }
        }
        #[cfg(not(windows))]
        eprintln!("{error}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
