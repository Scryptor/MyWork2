//! Интерфейс сотрудника. Защищённые маршруты приёмника локальной сети принадлежат хосту.
use super::headers;
use crate::{
    DEFAULT_PAGE_LIMIT,
    auth::CurrentActor,
    dto::{
        DiagnosticCompareQuery, DiagnosticListQuery, DiagnosticOrderQuery, DiagnosticSeriesQuery,
    },
    error::ApiError,
    extract::{Json, Path, Query},
    state::AppState,
};
use axum::{
    body::Bytes,
    extract::{FromRequest, Request, State},
    response::Response,
};
use mw_core::{
    CoreError, DiagnosticComparison, DiagnosticDecision, DiagnosticFilter, DiagnosticPage,
    DiagnosticReceipt, DiagnosticSeries, DiagnosticTarget, DiagnosticView, ExportFile,
};

fn positive(id: i64) -> Result<i64, ApiError> {
    if id <= 0 {
        return Err(ApiError::bad_request("Укажите положительный номер"));
    }
    Ok(id)
}

/// Входящие или история одного заказа. Требуется право `orders_edit`.
#[utoipa::path(
    get,path="/api/v1/diagnostics",tag="Диагностика ПК",security(("bearer"=[])),
    params(DiagnosticListQuery),
    responses((status=200,description="Страница отчётов и предложения для карточки",body=DiagnosticPage))
)]
pub(super) async fn list_diagnostics(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<DiagnosticListQuery>,
) -> Result<Json<DiagnosticPage>, ApiError> {
    let filter = DiagnosticFilter {
        order_id: q.order_id.map(positive).transpose()?,
        limit: q.limit.unwrap_or(DEFAULT_PAGE_LIMIT),
        offset: q.offset.unwrap_or_default(),
    };
    Ok(Json(state.core.diagnostics(&actor, filter).await?))
}

/// Передать файл .mwdiag во входящие. При совпадении байтов и цели возвращается прежняя квитанция.
#[utoipa::path(
    post,path="/api/v1/diagnostics/import",tag="Диагностика ПК",security(("bearer"=[])),
    params(DiagnosticOrderQuery),
    request_body(content=Vec<u8>,content_type="application/octet-stream"),
    responses(
        (status=200,description="Полученная или существующая квитанция",body=DiagnosticReceipt),
        (status=413,description="Превышен предел 64 МиБ",body=crate::ErrorBody),
        (status=415,description="Нужен application/octet-stream",body=crate::ErrorBody),
        (status=422,description="Не удалось проверить архив, цель или свободное место",body=crate::ErrorBody)
    )
)]
pub(super) async fn import_diagnostic(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<DiagnosticOrderQuery>,
    req: Request,
) -> Result<Json<DiagnosticReceipt>, ApiError> {
    state.core.check_diagnostics_access(&actor)?;
    let order_id = q.order_id.map(positive).transpose()?;
    let _slot = state
        .config
        .limits
        .diagnostic_uploads
        .try_acquire()
        .map_err(|_| {
            CoreError::Unavailable("Уже загружаются два отчёта. Повторите попытку через минуту")
        })?;
    let body = Bytes::from_request(req, &state).await?;
    Ok(Json(
        state
            .core
            .import_diagnostic(&actor, order_id, body.into())
            .await?,
    ))
}

/// Открыть результаты проверок, инвентаризацию, события и список каналов.
#[utoipa::path(
    get,path="/api/v1/diagnostics/{id}",tag="Диагностика ПК",security(("bearer"=[])),
    params(("id"=i64,Path,description="Номер квитанции")),
    responses((status=200,description="Снимок без исходного архива и точек графика",body=DiagnosticView))
)]
pub(super) async fn diagnostic_view(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
) -> Result<Json<DiagnosticView>, ApiError> {
    Ok(Json(
        state.core.diagnostic_view(&actor, positive(id)?).await?,
    ))
}

/// Сверить предложение или выбранный вручную заказ перед принятием или переносом.
#[utoipa::path(
    get,path="/api/v1/diagnostics/{id}/target",tag="Диагностика ПК",security(("bearer"=[])),
    params(("id"=i64,Path,description="Номер квитанции"),DiagnosticOrderQuery),
    responses((status=200,description="Совпадения, версии и предупреждения для сверки",body=DiagnosticTarget))
)]
pub(super) async fn diagnostic_target(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(q): Query<DiagnosticOrderQuery>,
) -> Result<Json<DiagnosticTarget>, ApiError> {
    Ok(Json(
        state
            .core
            .diagnostic_target(&actor, positive(id)?, q.order_id.map(positive).transpose()?)
            .await?,
    ))
}

/// Принять, отклонить или перенести отчёт. Перенос требует права `orders_delete` и причины.
#[utoipa::path(
    post,path="/api/v1/diagnostics/{id}/decision",tag="Диагностика ПК",security(("bearer"=[])),
    params(("id"=i64,Path,description="Номер квитанции")),request_body=DiagnosticDecision,
    responses((status=200,description="Результат решения",body=DiagnosticReceipt))
)]
pub(super) async fn decide_diagnostic(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Json(input): Json<DiagnosticDecision>,
) -> Result<Json<DiagnosticReceipt>, ApiError> {
    match &input {
        DiagnosticDecision::Accept { order_id, .. } => {
            positive(*order_id)?;
        }
        DiagnosticDecision::Move {
            order_id,
            from_order_id,
            ..
        } => {
            positive(*order_id)?;
            positive(*from_order_id)?;
        }
        DiagnosticDecision::Reject { .. } => {}
    }
    Ok(Json(
        state
            .core
            .decide_diagnostic(&actor, positive(id)?, input)
            .await?,
    ))
}

/// Скачать точную копию файла .mwdiag после сверки контрольной суммы.
#[utoipa::path(
    get,path="/api/v1/diagnostics/{id}/original",tag="Диагностика ПК",security(("bearer"=[])),
    params(("id"=i64,Path,description="Номер квитанции")),
    responses((status=200,description="Оригинал отчёта",body=Vec<u8>,content_type="application/octet-stream"))
)]
pub(super) async fn diagnostic_original(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
) -> Result<Response, ApiError> {
    let bytes = state
        .core
        .diagnostic_original(&actor, positive(id)?)
        .await?;
    Ok(headers::export_response(ExportFile {
        bytes,
        content_type: "application/octet-stream",
        ascii_name: "diagnostic.mwdiag",
        name: format!("Диагностика-{id}.mwdiag"),
    }))
}

/// Получить измерения одного канала. Пропущенные показания имеют значение null.
#[utoipa::path(
    get,path="/api/v1/diagnostics/{id}/series",tag="Диагностика ПК",security(("bearer"=[])),
    params(("id"=i64,Path,description="Номер квитанции"),DiagnosticSeriesQuery),
    responses((status=200,description="Фазы и показания от начала прогона",body=DiagnosticSeries))
)]
pub(super) async fn diagnostic_series(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(q): Query<DiagnosticSeriesQuery>,
) -> Result<Json<DiagnosticSeries>, ApiError> {
    Ok(Json(
        state
            .core
            .diagnostic_series(&actor, positive(id)?, q.channel)
            .await?,
    ))
}

/// Сравнить принятый снимок с другим отчётом заказа или с открытым входящим.
#[utoipa::path(
    get,path="/api/v1/diagnostics/{id}/compare",tag="Диагностика ПК",security(("bearer"=[])),
    params(("id"=i64,Path,description="Номер исходной квитанции"),DiagnosticCompareQuery),
    responses((status=200,description="Изменения и условия сопоставимости измерений",body=DiagnosticComparison))
)]
pub(super) async fn diagnostic_comparison(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(q): Query<DiagnosticCompareQuery>,
) -> Result<Json<DiagnosticComparison>, ApiError> {
    Ok(Json(
        state
            .core
            .diagnostic_comparison(
                &actor,
                positive(id)?,
                positive(q.after)?,
                positive(q.order_id)?,
            )
            .await?,
    ))
}
