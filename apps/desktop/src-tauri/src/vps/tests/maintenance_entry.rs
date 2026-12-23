#![allow(clippy::unwrap_used)]

use super::super::{Controller, Network, Profile, vps_maintain};
use std::sync::Arc;
use tauri::Manager;

pub(super) async fn workstation(data: &std::path::Path) -> tauri::App<tauri::test::MockRuntime> {
    let net = Network::start(data, data, None, crate::network::Settings::default()).await;
    let app = tauri::test::mock_app();
    app.manage(net);
    app.manage(Arc::new(Controller::default()));
    app
}

#[tokio::test]
async fn vps_status_job_stays_small() {
    let temp = tempfile::tempdir().unwrap();
    let app = workstation(temp.path()).await;
    let net = app.state::<Arc<Network>>();
    let state = app.state::<Arc<Controller>>();
    let id = "aa".repeat(16);
    let task = state.status_job(&net, Some("sample"), &id);
    let bytes = std::mem::size_of_val(&task);
    eprintln!("status_job — {bytes} байт");
    assert!(bytes <= 1024, "Размер status_job — {bytes} байт");
}

#[tokio::test]
async fn vps_maintain_stays_small() {
    let temp = tempfile::tempdir().unwrap();
    let app = workstation(temp.path()).await;
    // Tauri передаёт задачу из окна ещё до чтения профиля, даже если его нет.
    let task = vps_maintain(app.state(), app.state(), "sample".into());
    let bytes = std::mem::size_of_val(&task);
    eprintln!("vps_maintain — {bytes} байт");
    assert!(bytes <= 4096, "Размер vps_maintain — {bytes} байт");
}

#[tokio::test]
async fn vps_maintain_busy_then_no_profile() {
    let temp = tempfile::tempdir().unwrap();
    let app = workstation(temp.path()).await;
    let state = app.state::<Arc<Controller>>();
    let maintain = || vps_maintain(app.state(), app.state(), "sample".into());

    let guard = state.task.try_lock().unwrap();
    assert_eq!(maintain().await, Err("busy".into()));
    drop(guard);
    for _ in 0..2 {
        assert_eq!(maintain().await, Ok(false));
    }
    assert!(Profile::read(temp.path()).unwrap().is_none());
}
