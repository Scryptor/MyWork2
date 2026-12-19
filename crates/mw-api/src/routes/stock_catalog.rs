//! Предложения поставщиков и создание позиции с защитой от повторной отправки.
use crate::{
    auth::CurrentActor,
    dto::VersionParam,
    error::ApiError,
    extract::{Json, Path, Query},
    state::AppState,
};
use axum::extract::State;
use axum::http::StatusCode;
use mw_core::{
    StockEntryCommand, StockEntryResult, StockOffer, StockOfferLink, StockOfferPage,
    StockOfferPatch, StockOfferQuery,
};

/// Отказ стандартного извлекателя может процитировать артикул, значение ячейки
/// или ключ повтора. Сохраняем статус и код, в журнал клиента уходит только причина.
pub(super) fn stock_input<T>(input: Result<T, impl Into<ApiError>>) -> Result<T, ApiError> {
    input.map_err(|err| {
        let mut error = err.into();
        error.body.message = match error.status {
            StatusCode::PAYLOAD_TOO_LARGE => "Запрос слишком большой. Разделите данные на части",
            StatusCode::UNSUPPORTED_MEDIA_TYPE => "Проверьте тип содержимого запроса",
            _ => "Некорректный запрос. Проверьте параметры и формат данных",
        }
        .into();
        error
    })
}

/// Поиск предложений поставщиков и просмотр связей позиции. Требуется право `stock_view`.
#[utoipa::path(
    post, path="/api/v1/stock/catalog/search", tag="Склад", security(("bearer"=[])),
    request_body=StockOfferQuery,
    responses((status=200,description="Страница справочника",body=StockOfferPage))
)]
pub(super) async fn list_stock_offers(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    body: Result<Json<StockOfferQuery>, ApiError>,
) -> Result<Json<StockOfferPage>, ApiError> {
    let Json(query) = stock_input(body)?;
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
    path: Result<Path<i64>, ApiError>,
    query: Result<Query<VersionParam>, ApiError>,
    body: Result<Json<StockOfferPatch>, ApiError>,
) -> Result<Json<StockOffer>, ApiError> {
    let Path(id) = stock_input(path)?;
    let Query(version) = stock_input(query)?;
    let Json(patch) = stock_input(body)?;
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
    path: Result<Path<i64>, ApiError>,
    body: Result<Json<StockOfferLink>, ApiError>,
) -> Result<Json<StockOffer>, ApiError> {
    let Path(id) = stock_input(path)?;
    let Json(cmd) = stock_input(body)?;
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
    body: Result<Json<StockEntryCommand>, ApiError>,
) -> Result<Json<StockEntryResult>, ApiError> {
    let Json(cmd) = stock_input(body)?;
    Ok(Json(state.core.create_stock_entry(&actor, cmd).await?))
}
