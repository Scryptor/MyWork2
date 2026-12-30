//! Касса по точкам. Доступ проверяется в mw-core.
use super::headers::export_response;
use crate::{
    auth::CurrentActor,
    error::ApiError,
    extract::{Json, Path, Query},
    state::AppState,
};
use axum::{extract::State, response::Response};
use mw_core::{
    CashBook, CashCommand, CashFilter, CashOpening, CashOpeningQuery, CashPosted,
    LegacyCashDecision, LegacyCashQuery, LegacyCashReview, WarrantyRefund,
};

/// Остатки и страница журнала за период, обе даты включительно (право cash_view).
#[utoipa::path(get,path="/api/v1/cash",tag="Касса",security(("bearer"=[])),params(CashFilter),
    responses((status=200,description="Касса",body=CashBook)))]
pub(super) async fn book(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(filter): Query<CashFilter>,
) -> Result<Json<CashBook>, ApiError> {
    Ok(Json(state.core.cash_book(&actor, &filter).await?))
}

/// Из чего сложился остаток на начало дня, включая сверки этого дня (право cash_view).
#[utoipa::path(get,path="/api/v1/cash/opening",tag="Касса",security(("bearer"=[])),params(CashOpeningQuery),
    responses((status=200,description="Состав остатка",body=CashOpening)))]
pub(super) async fn opening(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(filter): Query<CashOpeningQuery>,
) -> Result<Json<CashOpening>, ApiError> {
    Ok(Json(state.core.cash_opening(&actor, &filter).await?))
}

/// Предоплаты из MyWork 2 и остатки по точкам для сверки (cash_view и cash_manage).
#[utoipa::path(get,path="/api/v1/cash/legacy-review",tag="Касса",security(("bearer"=[])),params(LegacyCashQuery),
    responses((status=200,description="Состояние сверки и страница заказов",body=LegacyCashReview)))]
pub(super) async fn legacy_review(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(query): Query<LegacyCashQuery>,
) -> Result<Json<LegacyCashReview>, ApiError> {
    Ok(Json(state.core.legacy_cash_review(&actor, &query).await?))
}

/// Подтвердить остаток или исключить предоплаты по одной точке (cash_view и cash_manage).
#[utoipa::path(post,path="/api/v1/cash/legacy-review",tag="Касса",security(("bearer"=[])),request_body=LegacyCashDecision,
    responses((status=200,description="Состояние после сверки",body=LegacyCashReview)))]
pub(super) async fn resolve_legacy(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(decision): Json<LegacyCashDecision>,
) -> Result<Json<LegacyCashReview>, ApiError> {
    Ok(Json(
        state.core.resolve_legacy_cash(&actor, decision).await?,
    ))
}

/// Остатки оплат предыдущего ремонта для возврата по гарантийному обращению.
#[utoipa::path(get,path="/api/v1/cash/warranty-refund/{id}",tag="Касса",security(("bearer"=[])),
    params(("id" = i64, Path, description = "Номер гарантийного заказа")),
    responses((status=200,description="Доступные платежи",body=WarrantyRefund)))]
pub(super) async fn warranty_refund(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
) -> Result<Json<WarrantyRefund>, ApiError> {
    Ok(Json(state.core.warranty_refund(&actor, id).await?))
}

/// Запись операции. Точный повтор запроса возвращает прежний номер операции.
#[utoipa::path(post,path="/api/v1/cash",tag="Касса",security(("bearer"=[])),request_body=CashCommand,
    responses((status=200,description="Номер операции",body=CashPosted)))]
pub(super) async fn post_cash(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(command): Json<CashCommand>,
) -> Result<Json<CashPosted>, ApiError> {
    Ok(Json(CashPosted {
        id: state.core.post_cash(&actor, command).await?,
    }))
}

/// Книга Excel с итогами и всеми отобранными строками, до 50 000 (cash_view и data_export).
#[utoipa::path(get,path="/api/v1/cash/xlsx",tag="Касса",security(("bearer"=[])),params(CashFilter),
    responses((status=200,description="Касса в Excel",content(
        (Vec<u8> = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet")
    ))))]
pub(super) async fn book_xlsx(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(filter): Query<CashFilter>,
) -> Result<Response, ApiError> {
    Ok(export_response(
        state.core.cash_book_xlsx(&actor, &filter).await?,
    ))
}
