use std::path::{Path, PathBuf};

/// Отдельная программа с переносной папкой, чтобы тест не затронул установленную MyWork.
pub fn portable(root: &Path) -> PathBuf {
    let exe = Path::new(env!("CARGO_BIN_EXE_mw-desktop"));
    let program = root.join(exe.file_name().unwrap());
    if std::fs::hard_link(exe, &program).is_err() {
        std::fs::copy(exe, &program).unwrap();
    }
    std::fs::write(root.join(mw_server::PORTABLE_FILE), b"").unwrap();
    program
}
