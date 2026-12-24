use super::{
    package::PackageInfo,
    settings::{DiagnosticConfig, DiagnosticStatus},
};
use crate::network::{Network, Session};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

const HOST: &str = "Сначала включите режим хоста на главном компьютере мастерской.";

impl Session {
    async fn diagnostic_status(&mut self) -> Result<DiagnosticStatus, String> {
        let config = self.settings.diagnostics.ok_or(HOST)?;
        let host = self.host.as_mut().ok_or(HOST)?;
        Ok(host.diagnostic_status(config).await)
    }
}

impl Network {
    pub(in crate::network) async fn diagnostics_status(
        &self,
        token: &str,
    ) -> Result<DiagnosticStatus, String> {
        let mut state = self.state.lock().await;
        let (_, _access) = self.manager(token).await?;
        state.diagnostic_status().await
    }

    pub(in crate::network) async fn configure_diagnostics(
        &self,
        token: &str,
        config: DiagnosticConfig,
    ) -> Result<DiagnosticStatus, String> {
        let _mode = self.change_mode()?;
        let mut state = self.state.lock().await;
        let (_, _access) = self.manager(token).await?;
        let mut settings = state.settings.clone();
        let host = state.host.as_mut().ok_or(HOST)?;
        let ready = host
            .prepare_diagnostics(config, settings.phone.as_ref().map(|p| p.port))
            .await?;
        settings.diagnostics = Some(config);
        settings.save_settings(&self.data)?;
        host.apply_diagnostics(ready, config.port).await;
        state.settings = settings;
        state.diagnostic_status().await
    }

    pub(in crate::network) async fn install_diagnostic_file(
        &self,
        token: &str,
        path: PathBuf,
    ) -> Result<DiagnosticStatus, String> {
        let _mode = self.change_mode()?;
        let mut state = self.state.lock().await;
        let (_, _access) = self.manager(token).await?;
        let host = state.host.as_ref().ok_or(HOST)?;
        let catalog = host.distribution.catalog.clone();
        let data = self.data.clone();
        tokio::task::spawn_blocking(move || catalog.replace(&data, &path))
            .await
            .map_err(|_| "Не удалось проверить архив диагностики.")??;
        state.diagnostic_status().await
    }

    pub(in crate::network) async fn diagnostics_url(&self, token: &str) -> Result<String, String> {
        self.diagnostics_status(token)
            .await?
            .page_url
            .ok_or_else(|| "Страница скачивания выключена или недоступна.".into())
    }
}

#[tauri::command]
pub(crate) async fn diagnostics_status(
    net: State<'_, Arc<Network>>,
    token: String,
) -> Result<DiagnosticStatus, String> {
    net.diagnostics_status(&token).await
}

#[tauri::command]
pub(crate) async fn configure_diagnostics(
    net: State<'_, Arc<Network>>,
    token: String,
    config: DiagnosticConfig,
) -> Result<DiagnosticStatus, String> {
    net.configure_diagnostics(&token, config).await
}

#[tauri::command]
pub(crate) async fn install_diagnostics_package(
    app: AppHandle,
    net: State<'_, Arc<Network>>,
    token: String,
) -> Result<Option<DiagnosticStatus>, String> {
    // Путь не принимаем из веб-интерфейса. После выбора заново проверяем
    // локальную сессию и режим компьютера перед записью файла.
    net.diagnostics_status(&token).await?;
    let selected = tokio::task::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_title("Выберите архив MyWork Diagnostics для Windows x64")
            .add_filter("Архив ZIP", &["zip"])
            .blocking_pick_file()
    })
    .await
    .map_err(|_| "Не удалось открыть окно выбора ZIP.")?;
    let Some(file) = selected else {
        return Ok(None);
    };
    let path = file
        .into_path()
        .map_err(|_| "Выберите файл на доступном диске.")?;
    net.install_diagnostic_file(&token, path).await.map(Some)
}

#[tauri::command]
pub(crate) async fn open_diagnostics_page(
    net: State<'_, Arc<Network>>,
    token: String,
) -> Result<(), String> {
    let url = net.diagnostics_url(&token).await?;
    tokio::task::spawn_blocking(move || open::that_detached(url))
        .await
        .map_err(|_| "Не удалось запустить браузер.")?
        .map_err(|_| "Не удалось открыть страницу. Скопируйте ссылку в браузер.".into())
}

// Публичный комплект принадлежит этой установке, в том числе в режиме
// рабочего места. Команды не открывают сеть и не меняют параметры хоста.
#[tauri::command]
pub(crate) fn diagnostics_kit(net: State<'_, Arc<Network>>) -> Option<PackageInfo> {
    net.kit.current().map(|kit| kit.info())
}

#[tauri::command]
pub(crate) async fn export_diagnostics_kit(
    app: AppHandle,
    net: State<'_, Arc<Network>>,
    unpack: bool,
) -> Result<Option<String>, String> {
    let package = net
        .kit
        .current()
        .ok_or("На этом компьютере нет проверенного комплекта диагностики.")?;
    tokio::task::spawn_blocking(move || {
        let title = if unpack {
            "Где создать папку MyWorkDiagnostics?"
        } else {
            "В какую папку сохранить ZIP диагностики?"
        };
        let Some(folder) = app.dialog().file().set_title(title).blocking_pick_folder() else {
            return Ok(None);
        };
        let path = folder
            .into_path()
            .map_err(|_| "Выберите папку на доступном диске.")?;
        let saved = package.export(&path, unpack)?;
        Ok(Some(saved.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|_| "Не удалось сохранить комплект диагностики.")?
}

#[tauri::command]
pub(crate) async fn update_diagnostics_kit(
    net: State<'_, Arc<Network>>,
) -> Result<PackageInfo, String> {
    net.kit.update(net.data.clone()).await
}
