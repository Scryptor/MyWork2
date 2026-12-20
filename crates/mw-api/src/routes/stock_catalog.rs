//! Предложения поставщиков и создание позиции с защитой от повторной отправки.
use crate::{
    auth::CurrentActor,
    dto::VersionParam,
    error::ApiError,
    extract::{Json, Path, Query},
    state::AppState,
};
use axum::extract::State;
use mw_core::{
    StockEntryCommand, StockEntryResult, StockOffer, StockOfferLink, StockOfferPage,
    StockOfferPatch, StockOfferQuery,
};

/// Поиск предложений поставщиков и просмотр связей позиции. Требуется право `stock_view`.
#[utoipa::path(
    post, path="/api/v1/stock/catalog/search", tag="Склад", security(("bearer"=[])),
    request_body=StockOfferQuery,
    responses((status=200,description="Страница справочника",body=StockOfferPage))
)]
pub(super) async fn list_stock_offers(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(query): Json<StockOfferQuery>,
) -> Result<Json<StockOfferPage>, ApiError> {
    Ok(Json(state.core.stock_offers(&actor, query).await?))
}

/// Непустые названия известных поставщиков. Требуется право `stock_view`.
#[utoipa::path(
    get, path="/api/v1/stock/catalog/suppliers", tag="Склад", security(("bearer"=[])),
    responses((status=200,description="Названия поставщиков",body=Vec<String>))
)]
pub(super) async fn stock_suppliers(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Json<Vec<String>>, ApiError> {
    Ok(Json(state.core.stock_suppliers(&actor).await?))
}

/// Изменение, скрытие или возврат предложения. Требуются `stock_view` и `stock_edit`.
#[utoipa::path(
    patch, path="/api/v1/stock/catalog/{id}", tag="Склад", security(("bearer"=[])),
    params(("id"=i64,Path,description="Номер предложения"),VersionParam),
    request_body=StockOfferPatch,
    responses((status=200,description="Предложение после правки",body=StockOffer))
)]
pub(super) async fn update_stock_offer(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(version): Query<VersionParam>,
    Json(patch): Json<StockOfferPatch>,
) -> Result<Json<StockOffer>, ApiError> {
    Ok(Json(
        state
            .core
            .update_stock_offer(&actor, id, version.version, patch)
            .await?,
    ))
}

/// Привязка к существующей позиции или явная отвязка. Требуются `stock_view` и `stock_edit`.
#[utoipa::path(
    put, path="/api/v1/stock/catalog/{id}/link", tag="Склад", security(("bearer"=[])),
    params(("id"=i64,Path,description="Номер предложения")),
    request_body=StockOfferLink,
    responses((status=200,description="Предложение с текущей связью",body=StockOffer))
)]
pub(super) async fn set_stock_offer_link(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Json(cmd): Json<StockOfferLink>,
) -> Result<Json<StockOffer>, ApiError> {
    Ok(Json(
        state.core.set_stock_offer_link(&actor, id, cmd).await?,
    ))
}

/// Создание позиции с возможностью привязать предложение. Требуются `stock_view` и
/// `stock_create`. Повтор с тем же ключом и телом возвращает прежний результат.
#[utoipa::path(
    post, path="/api/v1/stock/entries", tag="Склад", security(("bearer"=[])),
    request_body=StockEntryCommand,
    responses((status=200,description="Номер созданной позиции",body=StockEntryResult))
)]
pub(super) async fn create_stock_entry(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(cmd): Json<StockEntryCommand>,
) -> Result<Json<StockEntryResult>, ApiError> {
    Ok(Json(state.core.create_stock_entry(&actor, cmd).await?))
}
