//! Свободные остатки и перемещения между точками.
use crate::{
    auth::CurrentActor,
    error::ApiError,
    extract::{Json, Path},
    state::AppState,
};
use axum::{extract::State, http::StatusCode};
use mw_core::{StockBalanceUpdate, StockItem, StockPointAssignment, StockTransfer};

/// Установить фактический остаток и порог на одной точке (права `stock_edit` и `stock_view`).
#[utoipa::path(put,path="/api/v1/stock/{id}/balance",tag="Склад",security(("bearer"=[])),
 params(("id"=i64,Path,description="Номер позиции")),request_body=StockBalanceUpdate,
 responses((status=200,description="Позиция после изменения",body=StockItem)))]
pub(super) async fn save_stock_balance(
    State(s): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Json(cmd): Json<StockBalanceUpdate>,
) -> Result<Json<StockItem>, ApiError> {
    Ok(Json(s.core.save_stock_balance(&actor, id, cmd).await?))
}

/// Переместить количество между точками, включая остаток без точки (права `stock_edit` и `stock_view`).
#[utoipa::path(post,path="/api/v1/stock/{id}/transfer",tag="Склад",security(("bearer"=[])),
 params(("id"=i64,Path,description="Номер позиции")),request_body=StockTransfer,
 responses((status=200,description="Позиция после перемещения",body=StockItem)))]
pub(super) async fn transfer_stock(
    State(s): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Json(cmd): Json<StockTransfer>,
) -> Result<Json<StockItem>, ApiError> {
    Ok(Json(s.core.transfer_stock(&actor, id, cmd).await?))
}

/// Назначить точку неразложенным остаткам без точки, до 500 позиций.
#[utoipa::path(post,path="/api/v1/stock/assign-point",tag="Склад",security(("bearer"=[])),
 request_body=StockPointAssignment,responses((status=204,description="Точка назначена")))]
pub(super) async fn assign_stock_point(
    State(s): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(cmd): Json<StockPointAssignment>,
) -> Result<StatusCode, ApiError> {
    s.core.assign_stock_point(&actor, cmd).await?;
    Ok(StatusCode::NO_CONTENT)
}
