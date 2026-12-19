//! Чтение исходной таблицы, предпросмотр и запись подтверждённой части.
use super::stock_catalog::stock_input;
use crate::{
    auth::CurrentActor,
    error::ApiError,
    extract::{Json, Query},
    state::AppState,
};
use axum::{
    body::Bytes,
    extract::{State, rejection::BytesRejection},
};
use mw_core::{
    StockLoadBatch, StockLoadInput, StockLoadPreview, StockLoadResult, StockSourceOptions,
    StockSourceTable,
};

pub(super) const SOURCE_LIMIT: usize = 8 * 1024 * 1024;
pub(super) const PREVIEW_LIMIT: usize = 16 * 1024 * 1024;

/// Вставка, CSV или XLSX без имени файла, до 8 МиБ. Список листов доступен
/// отдельно с `sheets_only=true`. Нужны `stock_view` и право добавления или изменения.
#[utoipa::path(
    post, path="/api/v1/stock/load/read", tag="Склад", security(("bearer"=[])),
    params(StockSourceOptions),
    request_body(content=Vec<u8>,content_type="application/octet-stream"),
    responses((status=200,description="Исходная таблица до 16 МиБ или список листов XLSX",body=StockSourceTable))
)]
pub(super) async fn read_stock_source(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    query: Result<Query<StockSourceOptions>, ApiError>,
    body: Result<Bytes, BytesRejection>,
) -> Result<Json<StockSourceTable>, ApiError> {
    let Query(options) = stock_input(query)?;
    let bytes = stock_input(body)?;
    Ok(Json(
        state
            .core
            .read_stock_source(&actor, options, bytes.into())
            .await?,
    ))
}

/// Проверка всей загрузки без записи, до 16 МиБ JSON.
/// Нужны `stock_view` и право добавления или изменения.
#[utoipa::path(
    post, path="/api/v1/stock/load/preview", tag="Склад", security(("bearer"=[])),
    request_body=StockLoadInput,
    responses((status=200,description="Решения и контрольные значения строк",body=StockLoadPreview))
)]
pub(super) async fn preview_stock_load(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    body: Result<Json<StockLoadInput>, ApiError>,
) -> Result<Json<StockLoadPreview>, ApiError> {
    let Json(input) = stock_input(body)?;
    Ok(Json(state.core.preview_stock_load(&actor, input).await?))
}

/// Запись до 500 подтверждённых строк одной транзакцией, до 1 МиБ JSON.
/// Нужны `stock_view` и права на каждое действие, в том числе при повторе.
/// Повтор с тем же ключом и телом возвращает прежний результат.
#[utoipa::path(
    post, path="/api/v1/stock/load/apply", tag="Склад", security(("bearer"=[])),
    request_body=StockLoadBatch,
    responses((status=200,description="Счётчики и номера записей части",body=StockLoadResult))
)]
pub(super) async fn apply_stock_load(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    body: Result<Json<StockLoadBatch>, ApiError>,
) -> Result<Json<StockLoadResult>, ApiError> {
    let Json(batch) = stock_input(body)?;
    Ok(Json(state.core.apply_stock_load(&actor, batch).await?))
}
