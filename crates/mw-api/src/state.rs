//! Состояние приложения и настройки HTTP-слоя.

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Bytes;
use chrono::Duration;
use mw_core::Core;
use mw_legacy::{ImportJob, ImportStage};

use crate::auth::{ACCOUNT_FAILURE_LIMIT, FAILURE_WINDOW_SECS, IP_FAILURE_LIMIT};
use crate::limiter::LoginLimiter;

/// Настройки HTTP-слоя.
#[derive(Debug, Clone)]
pub struct ApiConfig {
    pub(crate) vps_id: Option<String>,
    /// Сервер слушает только loopback-адрес: включает проверку `Host` и режим без входа.
    loopback: bool,
    pub(crate) trusted_proxies: Vec<IpAddr>,
    pub(crate) disconnect: tokio_util::sync::CancellationToken,
    /// Копии конфигурации одного хоста разделяют попытки входа даже при смене порта.
    pub(crate) limits: Arc<Limits>,
    /// Папка собранного интерфейса; пусто — интерфейс не раздаётся.
    ui_dir: Option<PathBuf>,
    pub(crate) interrupted_import: Option<ImportJob>,
}

impl ApiConfig {
    /// Идентификатор установки VPS. Никогда не заменяет проверку сессии.
    pub fn with_vps_id(mut self, id: String) -> Self {
        self.vps_id = Some(id);
        self
    }

    /// Настройки по фактическому адресу, на котором сервер слушает.
    pub fn for_listen_addr(addr: SocketAddr) -> ApiConfig {
        ApiConfig {
            loopback: addr.ip().is_loopback(),
            vps_id: None,
            trusted_proxies: vec![],
            disconnect: Default::default(),
            limits: Arc::new(Limits::new()),
            ui_dir: None,
            interrupted_import: None,
        }
    }

    /// При запуске обнаружена запись переноса и соответствующая ей промежуточная папка.
    pub fn with_interrupted_import(mut self, id: i64, placed: bool) -> ApiConfig {
        self.interrupted_import = Some(ImportJob {
            stage: if placed { ImportStage::Done } else { ImportStage::Placing },
            percent: if placed { 100 } else { 0 },
            error: (!placed).then(|| "База перенесена, но не все вложения удалось поставить на место. Проверьте папку вложений и журнал сервера.".to_owned()),
            import_id: Some(id),
        });
        self
    }

    /// Раздавать интерфейс из этой папки (в ней должен быть `index.html`).
    pub fn with_ui_dir(mut self, dir: Option<PathBuf>) -> ApiConfig {
        self.ui_dir = dir;
        self
    }

    /// Любой явно указанный прокси отключает локальные привилегии, даже если он
    /// передаёт запросы на 127.0.0.1 без заголовков.
    pub fn with_trusted_proxies(mut self, proxies: Vec<IpAddr>) -> ApiConfig {
        self.trusted_proxies = proxies.into_iter().map(|ip| ip.to_canonical()).collect();
        self
    }

    /// Закрыть подписки только этого слушателя, не останавливая соседнее локальное окно.
    pub fn with_disconnect(mut self, disconnect: tokio_util::sync::CancellationToken) -> ApiConfig {
        self.disconnect = disconnect;
        self
    }

    /// Прямой локальный доступ без обратного прокси.
    pub fn loopback(&self) -> bool {
        self.loopback && self.trusted_proxies.is_empty()
    }

    /// Папка интерфейса, если он раздаётся.
    pub fn ui_dir(&self) -> Option<&std::path::Path> {
        self.ui_dir.as_deref()
    }
}

/// Общее состояние обработчиков.
#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) core: Core,
    pub(crate) support: Option<Arc<crate::support::Journal>>,
    pub(crate) config: ApiConfig,
    /// Готовый документ OpenAPI (JSON), чтобы не собирать его на каждый запрос.
    pub(crate) openapi_json: Bytes,
    pub(crate) downloads: Arc<crate::tickets::Tickets<crate::routes::folders::Download>>,
    pub(crate) order_tickets: Arc<crate::tickets::Tickets<String>>,
    /// Импорт из MyWork 2, запущенный из интерфейса.
    pub(crate) import: Arc<ImportJobs>,
}

/// Импорт из MyWork 2 из интерфейса: одна задача на сервер; последний итог хранится до нового запуска.
#[derive(Default)]
pub(crate) struct ImportJobs {
    current: std::sync::Mutex<ImportState>,
}

#[derive(Default, Clone)]
pub(crate) struct ImportState {
    pub job: Option<ImportJob>,
    pub detail: Option<String>,
}

impl ImportJobs {
    fn lock(&self) -> std::sync::MutexGuard<'_, ImportState> {
        self.current.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Ход текущего или последнего импорта.
    pub(crate) fn current(&self) -> Option<ImportJob> {
        self.lock().job.clone()
    }

    pub(crate) fn snapshot(&self) -> ImportState {
        self.lock().clone()
    }

    /// Начинает новый импорт; `None`, если прежний ещё идёт.
    pub(crate) fn try_start(&self) -> Option<ImportJob> {
        let mut current = self.lock();
        if current.job.as_ref().is_some_and(ImportJob::is_running) {
            return None;
        }
        let job = ImportJob::started();
        *current = ImportState {
            job: Some(job.clone()),
            detail: None,
        };
        Some(job)
    }

    /// Ход по этапам. «Готово» ставит только `finish`: вместе с номером импорта.
    pub(crate) fn progress(&self, stage: ImportStage, percent: u8) {
        if stage == ImportStage::Done {
            return;
        }
        if let Some(job) = self.lock().job.as_mut().filter(|job| job.is_running()) {
            job.stage = stage;
            job.percent = percent;
        }
    }

    /// Итог: номер записанного импорта и ошибка (её нет — импорт готов).
    pub(crate) fn finish(
        &self,
        import_id: Option<i64>,
        error: Option<String>,
        detail: Option<String>,
    ) {
        let mut current = self.lock();
        if let Some(job) = current.job.as_mut().filter(|job| job.is_running()) {
            job.import_id = import_id;
            match error {
                Some(error) => job.error = Some(error),
                None => {
                    job.stage = ImportStage::Done;
                    job.percent = 100;
                }
            }
            current.detail = detail;
        }
    }
}

/// Ограничители по учётной записи (логину или пользователю) и по адресу клиента.
pub(crate) struct Limits {
    pub(crate) accounts: LoginLimiter,
    pub(crate) ips: LoginLimiter,
    /// Одновременно читаем в память не более двух файлов диагностики.
    pub(crate) diagnostic_uploads: tokio::sync::Semaphore,
}

// Ключи ограничителей содержат имена пользователей и сетевые адреса.
impl std::fmt::Debug for Limits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Limits").finish_non_exhaustive()
    }
}

impl Limits {
    pub(crate) fn new() -> Self {
        let window = Duration::seconds(FAILURE_WINDOW_SECS);
        Limits {
            accounts: LoginLimiter::new(ACCOUNT_FAILURE_LIMIT, window),
            ips: LoginLimiter::new(IP_FAILURE_LIMIT, window),
            diagnostic_uploads: tokio::sync::Semaphore::new(2),
        }
    }
}
