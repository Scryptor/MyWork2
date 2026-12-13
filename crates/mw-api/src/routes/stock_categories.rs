//! Дерево склада и распределение позиций без категории.

use axum::{extract::State, http::StatusCode};
use mw_core::{
    NewStockCategory, StockCategories, StockCategory, StockCategoryPatch, StockDistribution,
    StockDistributionRequest,
};

use crate::auth::CurrentActor;
use crate::dto::VersionParam;
use crate::error::ApiError;
use crate::extract::{Json, Path, Query};
use crate::state::AppState;

/// Дерево с количеством активных позиций в каждой ветке (право `stock_view`).
#[utoipa::path(get, path="/api/v1/stock/categories", tag="Склад", security(("bearer"=[])),
    responses((status=200,description="Категории склада",body=StockCategories)))]
pub(super) async fn list_stock_categories(
    State(s): State<AppState>,
    CurrentActor(a): CurrentActor,
) -> Result<Json<StockCategories>, ApiError> {
    Ok(Json(s.core.stock_categories(&a).await?))
}

/// Создать категорию (права `stock_view` и `stock_edit`).
#[utoipa::path(post,path="/api/v1/stock/categories",tag="Склад",security(("bearer"=[])),request_body=NewStockCategory,
    responses((status=201,description="Категория создана",body=StockCategory)))]
pub(super) async fn create_stock_category(
    State(s): State<AppState>,
    CurrentActor(a): CurrentActor,
    Json(new): Json<NewStockCategory>,
) -> Result<(StatusCode, Json<StockCategory>), ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(s.core.create_stock_category(&a, new).await?),
    ))
}

/// Переименовать или перенести ветку (права `stock_view` и `stock_edit`).
#[utoipa::path(patch,path="/api/v1/stock/categories/{id}",tag="Склад",security(("bearer"=[])),
    params(("id"=i64,Path,description="Номер категории"),VersionParam),request_body=StockCategoryPatch,
    responses((status=200,description="Категория после правки",body=StockCategory)))]
pub(super) async fn update_stock_category(
    State(s): State<AppState>,
    CurrentActor(a): CurrentActor,
    Path(id): Path<i64>,
    Query(v): Query<VersionParam>,
    Json(patch): Json<StockCategoryPatch>,
) -> Result<Json<StockCategory>, ApiError> {
    Ok(Json(
        s.core
            .update_stock_category(&a, id, v.version, patch)
            .await?,
    ))
}

/// Удалить пустую категорию (права `stock_view` и `stock_edit`).
#[utoipa::path(delete,path="/api/v1/stock/categories/{id}",tag="Склад",security(("bearer"=[])),
    params(("id"=i64,Path,description="Номер категории"),VersionParam),
    responses((status=204,description="Категория удалена")))]
pub(super) async fn delete_stock_category(
    State(s): State<AppState>,
    CurrentActor(a): CurrentActor,
    Path(id): Path<i64>,
    Query(v): Query<VersionParam>,
) -> Result<StatusCode, ApiError> {
    s.core.delete_stock_category(&a, id, v.version).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Проверить группы перед распределением (права `stock_view` и `stock_edit`).
#[utoipa::path(get,path="/api/v1/stock/categories/distribution",tag="Склад",security(("bearer"=[])),
    responses((status=200,description="Позиции без категории по типам устройств и запчастей",body=StockDistribution)))]
pub(super) async fn stock_distribution(
    State(s): State<AppState>,
    CurrentActor(a): CurrentActor,
) -> Result<Json<StockDistribution>, ApiError> {
    Ok(Json(s.core.stock_distribution(&a).await?))
}

/// Распределить выбранные группы из проверенного списка (права `stock_view` и `stock_edit`).
#[utoipa::path(post,path="/api/v1/stock/categories/distribution",tag="Склад",security(("bearer"=[])),request_body=StockDistributionRequest,
    responses((status=204,description="Категории назначены"),(status=422,description="Список устарел или содержит неверную группу")))]
pub(super) async fn distribute_stock(
    State(s): State<AppState>,
    CurrentActor(a): CurrentActor,
    Json(request): Json<StockDistributionRequest>,
) -> Result<StatusCode, ApiError> {
    s.core.distribute_stock(&a, request).await?;
    Ok(StatusCode::NO_CONTENT)
}
