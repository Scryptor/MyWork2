//! Работа с термопринтерами на этом компьютере.
mod http;
pub(super) mod system;
mod transport;
mod worker;
use std::sync::Arc;
mod registry;
#[cfg(test)]
mod tests;
use crate::{Desktop, locked};
use mw_core::{VersionedId, labels::LabelPrinter};
use mw_thermal::Result;
pub(crate) use registry::Registry;
use tauri::State;
#[cfg(test)]
pub(crate) use tests::check_remote_worker;
use transport::{Port, Target};
use worker::Report;

fn registry(app: &Desktop) -> Result<Arc<Registry>> {
    locked(&app.running)
        .as_ref()
        .map(|r| r.thermal.clone())
        .ok_or_else(|| "Рабочее место остановлено".into())
}

#[tauri::command]
pub(crate) async fn thermal_ports(desktop: State<'_, Desktop>, token: String) -> Result<Vec<Port>> {
    registry(&desktop)?.api.clone()?.management(&token).await?;
    tokio::task::spawn_blocking(transport::discover)
        .await
        .map_err(|_| "Не удалось опросить USB")?
}

#[tauri::command]
pub(crate) async fn thermal_bind(
    desktop: State<'_, Desktop>,
    token: String,
    printer: VersionedId,
    target: Target,
) -> Result<LabelPrinter> {
    registry(&desktop)?.pair(&token, printer, target).await
}

#[tauri::command]
pub(crate) async fn thermal_local(desktop: State<'_, Desktop>) -> Result<Vec<i64>> {
    registry(&desktop)?.ids().await
}

#[derive(serde::Serialize)]
pub(crate) struct LocalQueue {
    id: i64,
    name: String,
}

#[tauri::command]
pub(crate) async fn thermal_queues(
    desktop: State<'_, Desktop>,
    token: String,
) -> Result<Vec<LocalQueue>> {
    registry(&desktop)?.queues(&token).await
}

#[tauri::command]
pub(crate) async fn thermal_prove(
    desktop: State<'_, Desktop>,
    id: i64,
    ticket: String,
) -> Result<String> {
    registry(&desktop)?.worker(id).await?.prove(&ticket).await
}

#[tauri::command]
pub(crate) async fn thermal_service(
    desktop: State<'_, Desktop>,
    id: i64,
    ticket: String,
) -> Result<Report> {
    registry(&desktop)?.worker(id).await?.service(&ticket).await
}
