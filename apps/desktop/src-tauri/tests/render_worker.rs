//! Настоящая программа должна выбрать режим рендерера до открытия базы и окна.
#![allow(clippy::unwrap_used)]

mod common;

use std::process::Stdio;
use std::time::Duration;

#[tokio::test]
async fn desktop_render_worker_stops_at_eof_without_opening_the_database() {
    let root = tempfile::tempdir().unwrap();
    let program = common::portable(root.path());
    let mut worker = tokio::process::Command::new(program);
    worker
        .arg(mw_server::RENDER_WORKER_ARG)
        .stdin(Stdio::null())
        .kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(10), worker.output())
        .await
        .unwrap()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(!root.path().join("data").exists());
}
