//! Импорт из MyWork 2 из интерфейса: проверка папки, перенос фоновой задачей с ходом по этапам,
//! прошлые импорты с отчётами, перенос склада из прошлого импорта.
//!
//! Путь к папке — на диске сервера, поэтому проверка и перенос разрешены только серверу на loopback.
//! Права — как у самого импорта (`settings_manage` и `users_manage`, проверяет `mw-core`).

use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use mw_core::{Actor, Core, CoreError, LegacyStockState, StockImportSummary};
use mw_domain::money::Money;
use mw_legacy::{
    FolderCheck, ImportJob, ImportOptions, ImportReport, ImportReportView, LegacyError,
    LegacyImportItem, Progress, StartedFrom,
};

use crate::auth::CurrentActor;
use crate::dto::{LegacyImportCheck, LegacyImportStart};
use crate::error::ApiError;
use crate::extract::{Json, Path};
use crate::state::{AppState, ImportJobs};

/// Сервер слушает loopback, у пользователя есть права импорта; возвращает папку данных.
fn local_import_allowed(state: &AppState, actor: &Actor) -> Result<PathBuf, ApiError> {
    if !state.config.loopback() {
        return Err(ApiError::import_local_only());
    }
    state.core.check_import_rights(actor)?;
    state
        .core
        .data_dir_path()
        .map(FsPath::to_path_buf)
        .ok_or_else(ApiError::no_data_dir)
}

/// Проверка папки MyWork 2 без записи: что будет перенесено или что не так. Без замены база должна быть
/// пустой (иначе `replace_required` у SQLite), замена — только у SQLite. Время запроса не ограничено: на
/// большой папке проверка долгая (права `settings_manage` и `users_manage`, только сервер на этом компьютере).
#[utoipa::path(
    post,
    path = "/api/v1/legacy-import/check",
    tag = "Импорт из MyWork 2",
    security(("bearer" = [])),
    request_body = LegacyImportCheck,
    responses((status = 200, description = "Итог проверки", body = FolderCheck))
)]
pub(super) async fn check_legacy_folder(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<LegacyImportCheck>,
) -> Result<Json<FolderCheck>, ApiError> {
    let data_dir = local_import_allowed(&state, &actor)?;
    let replace = body.replace.unwrap_or(false);
    if let Some(problem) = mw_legacy::check_target(&state.core, replace).await? {
        return Ok(Json(problem));
    }
    let mut found = mw_legacy::check_folder(FsPath::new(&body.path), &data_dir, replace).await;
    // Без прав на сверку скрываем сумму и не предлагаем выбор в мастере переноса.
    if state.core.check_cash_review_rights(&actor).is_err() {
        found.prepayments = Money::ZERO;
    }
    Ok(Json(found))
}

/// Запуск переноса фоновой задачей; ход — `GET /legacy-import/current`. Одновременно идёт один
/// импорт: второй запуск — 409. Ошибка переноса приходит в ходе (`error`), а не ответом. Остановка
/// сервера до записи в базу прерывает импорт, во время записи — дожидается её
/// (права `settings_manage` и `users_manage`, только сервер на этом компьютере).
#[utoipa::path(
    post,
    path = "/api/v1/legacy-import",
    tag = "Импорт из MyWork 2",
    security(("bearer" = [])),
    request_body = LegacyImportStart,
    responses((status = 202, description = "Импорт запущен", body = ImportJob))
)]
pub(super) async fn start_legacy_import(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<LegacyImportStart>,
) -> Result<(StatusCode, Json<ImportJob>), ApiError> {
    let data_dir = local_import_allowed(&state, &actor)?;
    if body.include_prepayments_in_cash.is_some() {
        state.core.check_cash_review_rights(&actor)?;
    }
    let source = PathBuf::from(&body.path);
    if !source.is_absolute() {
        return Err(ApiError::bad_request(
            "Укажите полный путь к папке MyWork 2",
        ));
    }
    if state.import.current().is_some_and(|job| job.is_running()) {
        return Err(ApiError::import_running());
    }
    let replacement = body
        .replace
        .then(|| state.core.reserve_replacement())
        .transpose()?;
    let job = state
        .import
        .try_start()
        .ok_or_else(ApiError::import_running)?;
    tracing::info!(
        replace = body.replace,
        "импорт из MyWork 2 запущен из интерфейса"
    );
    // На трекере `Core`: остановка сервера отменяет импорт до записи в базу, а начатую запись ждёт.
    state.core.spawn_background(run_import(
        replacement,
        state.import.clone(),
        state.core.clone(),
        actor,
        ImportOptions {
            source,
            attachments_dir: data_dir.join("attachments"),
            backups_dir: mw_legacy::backups_dir(&data_dir),
            replace: body.replace,
            include_prepayments_in_cash: body.include_prepayments_in_cash,
            progress: None,
            cancel: Some(state.core.shutdown_token()),
        },
        data_dir,
    ));
    Ok((StatusCode::ACCEPTED, Json(job)))
}

/// Ход текущего или последнего импорта с запуска сервера; `null` — импорта не было
/// (права `settings_manage` и `users_manage`, только сервер на этом компьютере).
#[utoipa::path(
    get,
    path = "/api/v1/legacy-import/current",
    tag = "Импорт из MyWork 2",
    security(("bearer" = [])),
    responses((status = 200, description = "Ход импорта", body = Option<ImportJob>))
)]
pub(super) async fn current_legacy_import(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Response, ApiError> {
    local_import_allowed(&state, &actor)?;
    let snapshot = state.import.snapshot();
    let job = snapshot
        .job
        .or_else(|| state.config.interrupted_import.clone());
    let detail = snapshot
        .detail
        .or_else(|| job.as_ref().and_then(|job| job.error.clone()));
    let mut response = Json(job).into_response();
    if let Some(detail) = detail {
        response
            .extensions_mut()
            .insert(crate::support::Detail(detail));
    }
    Ok(response)
}

/// Прошлые импорты, новые первыми (права `settings_manage` и `users_manage`).
#[utoipa::path(
    get,
    path = "/api/v1/legacy-imports",
    tag = "Импорт из MyWork 2",
    security(("bearer" = [])),
    responses((status = 200, description = "Прошлые импорты", body = Vec<LegacyImportItem>))
)]
pub(super) async fn list_legacy_imports(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Json<Vec<LegacyImportItem>>, ApiError> {
    let records = state.core.list_legacy_imports(&actor).await?;
    Ok(Json(records.iter().map(mw_legacy::import_item).collect()))
}

/// Отчёт прошлого импорта: итоги, группы предупреждений с номерами заказов, полный текст
/// (права `settings_manage` и `users_manage`).
#[utoipa::path(
    get,
    path = "/api/v1/legacy-imports/{id}",
    tag = "Импорт из MyWork 2",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер импорта")),
    responses((status = 200, description = "Отчёт импорта", body = ImportReportView))
)]
pub(super) async fn get_legacy_import(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
) -> Result<Json<ImportReportView>, ApiError> {
    let record = state.core.legacy_import(&actor, id).await?;
    Ok(Json(mw_legacy::report_view(
        &record,
        state
            .core
            .data_dir_path()
            .map(|dir| dir.join("attachments"))
            .as_deref(),
    )))
}

/// Можно ли перенести склад MyWork 2 из прошлого импорта: последний импорт сохранил склад только
/// следами, а позиций склада и запчастей заказов в базе нет; `blocked_by_stock` — склад уже начат
/// вручную, и перенос закрыт (права `settings_manage` и `users_manage` или `stock_view`: «Склад»
/// предупреждает до первой позиции).
#[utoipa::path(
    get,
    path = "/api/v1/legacy-import/stock",
    tag = "Импорт из MyWork 2",
    security(("bearer" = [])),
    responses((status = 200, description = "Можно ли перенести склад", body = LegacyStockState))
)]
pub(super) async fn legacy_stock_state(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Json<LegacyStockState>, ApiError> {
    Ok(Json(state.core.legacy_stock_state(&actor).await?))
}

/// Перенос склада MyWork 2 из следов последнего импорта: позиции, запчасти заказов, «расходы» без
/// запчастей, дополненный отчёт импорта — одной транзакцией. Папка MyWork 2 не нужна. Переносить
/// нечего — 422 `stock` `not_available`; склад уже есть (и повтор) — 422 `stock` `not_empty`; идёт
/// импорт — 409 (права `settings_manage` и `users_manage`).
#[utoipa::path(
    post,
    path = "/api/v1/legacy-import/stock",
    tag = "Импорт из MyWork 2",
    security(("bearer" = [])),
    responses((status = 200, description = "Склад перенесён", body = StockImportSummary))
)]
pub(super) async fn migrate_legacy_stock(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Json<StockImportSummary>, ApiError> {
    state.core.check_import_rights(&actor)?;
    if state.import.current().is_some_and(|job| job.is_running()) {
        return Err(ApiError::import_running());
    }
    match mw_legacy::migrate_stock(&state.core, &actor).await {
        Ok(summary) => Ok(Json(summary)),
        Err(LegacyError::Core(e)) => Err(e.into()),
        Err(e) => Err(CoreError::Internal(e.to_string()).into()),
    }
}

/// Если задача импорта оборвалась (паника), ход не должен остаться «идёт» навсегда.
struct FinishOnDrop(Option<Arc<ImportJobs>>);

impl Drop for FinishOnDrop {
    fn drop(&mut self) {
        if let Some(jobs) = self.0.take() {
            jobs.finish(
                None,
                Some("Импорт прерван внутренней ошибкой сервера".into()),
                None,
            );
        }
    }
}

/// Фоновая задача: импорт, затем файлы отчёта в `<данные>/import-reports` и итог в `jobs`.
async fn run_import(
    _replacement: Option<tokio::sync::OwnedRwLockWriteGuard<()>>,
    jobs: Arc<ImportJobs>,
    core: Core,
    actor: Actor,
    mut options: ImportOptions,
    data_dir: PathBuf,
) {
    let mut guard = FinishOnDrop(Some(jobs.clone()));
    let progress: Progress = {
        let jobs = jobs.clone();
        Arc::new(move |stage, percent| jobs.progress(stage, percent))
    };
    options.progress = Some(progress);
    let (import_id, error, detail) = match mw_legacy::import_folder(&core, &actor, &options).await {
        Ok(report) => {
            let import_id = report.summary.import_id;
            write_reports(&core, data_dir, report).await;
            (Some(import_id), None, None)
        }
        Err(error) => {
            let message = mw_legacy::import_error_message(&error, StartedFrom::Interface);
            let detail = match &error {
                LegacyError::Core(error) | LegacyError::OutcomeUnknown { source: error, .. } => {
                    mw_core::support::error_detail(error)
                }
                error => error.to_string(),
            };
            tracing::warn!("импорт из интерфейса не удался: {detail}");
            // База уже записана, файлы остались в промежуточной папке: отчёт всё равно нужен.
            let import_id = match error {
                LegacyError::FilesNotPlaced { report, .. } => {
                    let import_id = report.summary.import_id;
                    write_reports(&core, data_dir, *report).await;
                    Some(import_id)
                }
                _ => None,
            };
            (import_id, Some(message), Some(detail))
        }
    };
    guard.0 = None;
    if error.is_none() {
        tracing::info!(import_id, "импорт из интерфейса завершён");
    }
    jobs.finish(import_id, error, detail);
}

/// Файлы отчёта, как у команды `import-legacy`. Отчёт есть и в базе (`GET /legacy-imports/{id}`),
/// поэтому неудача записи файлов только попадает в лог.
async fn write_reports(core: &Core, data_dir: PathBuf, report: ImportReport) {
    let at = core.now();
    let written =
        tokio::task::spawn_blocking(move || mw_legacy::write_report_files(&data_dir, at, &report))
            .await;
    match written {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => tracing::warn!("файлы отчёта об импорте не записаны: {e}"),
        Err(e) => tracing::warn!("файлы отчёта об импорте не записаны: {e}"),
    }
}
