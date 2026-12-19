//! Поступление и списание вне заказа. Права на запас, оплату и отчёт проверяет ядро.
use crate::{
    auth::CurrentActor,
    error::ApiError,
    extract::{Json, Path, Query},
    state::AppState,
};
use axum::extract::State;
use mw_core::{StockItem, StockOpenReturn, StockOperationCommand, StockReport, StockReportFilter};

/// Одна операция на точке. Повтор с тем же ключом и телом возвращает текущую позицию.
#[utoipa::path(post,path="/api/v1/stock/{id}/operations",tag="Склад",security(("bearer"=[])),
    params(("id"=i64,Path,description="Номер позиции")),request_body=StockOperationCommand,
    responses((status=200,description="Позиция после операции",body=StockItem)))]
pub(super) async fn post_stock_operation(
    State(s): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Json(cmd): Json<StockOperationCommand>,
) -> Result<Json<StockItem>, ApiError> {
    Ok(Json(s.core.post_stock_operation(&actor, id, cmd).await?))
}

/// Возвраты этой запчасти поставщику в ожидании решения.
#[utoipa::path(get,path="/api/v1/stock/{id}/returns",tag="Склад",security(("bearer"=[])),
    params(("id"=i64,Path,description="Номер позиции")),
    responses((status=200,description="Открытые возвраты",body=Vec<StockOpenReturn>)))]
pub(super) async fn stock_returns(
    State(s): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
) -> Result<Json<Vec<StockOpenReturn>>, ApiError> {
    Ok(Json(s.core.stock_returns(&actor, id).await?))
}

/// Движение запаса вне заказов за период и все открытые возвраты выбранной точки.
#[utoipa::path(get,path="/api/v1/reports/stock",tag="Отчёты",security(("bearer"=[])),
    params(StockReportFilter),
    responses((status=200,description="Складские операции",body=StockReport)))]
pub(super) async fn stock_report(
    State(s): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(f): Query<StockReportFilter>,
) -> Result<Json<StockReport>, ApiError> {
    Ok(Json(s.core.stock_report(&actor, &f).await?))
}
