#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    #[cfg(windows)]
    {
        pcd::win::start_bootstrap().into()
    }
    #[cfg(not(windows))]
    std::process::ExitCode::FAILURE
}
