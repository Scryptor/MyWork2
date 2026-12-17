//! Физический аппарат, прошлые ремонты и проверка гарантии.
use crate::auth::CurrentActor;
use crate::error::ApiError;
use crate::extract::{Json, Path, Query};
use crate::state::AppState;
use crate::{DEFAULT_PAGE_LIMIT, DeviceHistoryQuery, DeviceListQuery, DevicePage, VersionParam};
use axum::extract::State;
use mw_core::{DeviceChange, DeviceFilter, DeviceHistory, Order, PageRequest, WarrantyDecision};
use mw_core::{TacQuery, TacResult};

/// Проверить марку и модель по первым восьми цифрам IMEI при приёме заказа.
#[utoipa::path(post,path="/api/v1/devices/tac-lookup",tag="Заказы",security(("bearer"=[])),
    request_body=TacQuery,
    responses((status=200,description="Варианты из справочника TAC",body=TacResult),
        (status=403,description="Нужно право приёма заказов",body=crate::ErrorBody),
        (status=422,description="Некорректный TAC",body=crate::ErrorBody)))]
pub(super) async fn lookup_tac(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(query): Json<TacQuery>,
) -> Result<Json<TacResult>, ApiError> {
    Ok(Json(state.core.lookup_tac(&actor, query)?))
}

/// Страница устройств с совпадениями по старым и новым номерам.
#[utoipa::path(get,path="/api/v1/devices",tag="Заказы",security(("bearer"=[])),
    params(DeviceListQuery),responses((status=200,description="Устройства",body=DevicePage)))]
pub(super) async fn list_devices(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<DeviceListQuery>,
) -> Result<Json<DevicePage>, ApiError> {
    let page = state
        .core
        .list_devices(
            &actor,
            &DeviceFilter {
                client_id: q.client_id,
                query: q.q.unwrap_or_default(),
                serial_only: q.serial_only.unwrap_or(false),
            },
            PageRequest {
                limit: q.limit.unwrap_or(DEFAULT_PAGE_LIMIT),
                offset: q.offset.unwrap_or_default(),
            },
        )
        .await?;
    Ok(Json(DevicePage {
        items: page.items,
        total: page.total,
    }))
}

/// История устройства с подробностями по выбранному клиенту.
#[utoipa::path(get,path="/api/v1/orders/{id}/device",tag="Заказы",security(("bearer"=[])),
    params(("id"=i64,Path,description="Номер заказа"),DeviceHistoryQuery),
    responses((status=200,description="Карточка устройства",body=DeviceHistory)))]
pub(super) async fn device_history(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(q): Query<DeviceHistoryQuery>,
) -> Result<Json<DeviceHistory>, ApiError> {
    Ok(Json(
        state
            .core
            .device_history_for(&actor, id, q.client_id)
            .await?,
    ))
}

/// Сохранить заметку, исправить привязку или объединить две карточки.
#[utoipa::path(post,path="/api/v1/orders/{id}/device",tag="Заказы",security(("bearer"=[])),
    params(("id"=i64,Path,description="Номер заказа"),VersionParam),request_body=DeviceChange,
    responses((status=200,description="Заказ с актуальной привязкой",body=Order),
        (status=409,description="Заказ или устройство изменились",body=crate::ErrorBody)))]
pub(super) async fn change_device(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(q): Query<VersionParam>,
    Json(change): Json<DeviceChange>,
) -> Result<Json<Order>, ApiError> {
    Ok(Json(
        state
            .core
            .change_device(&actor, id, q.version, change)
            .await?,
    ))
}

/// Зафиксировать результат проверки гарантии и заключение мастера.
#[utoipa::path(post,path="/api/v1/orders/{id}/warranty-decision",tag="Заказы",security(("bearer"=[])),
    params(("id"=i64,Path,description="Номер обращения"),VersionParam),request_body=WarrantyDecision,
    responses((status=200,description="Обращение с решением",body=Order),
        (status=409,description="Заказ изменился",body=crate::ErrorBody)))]
pub(super) async fn decide_warranty(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(q): Query<VersionParam>,
    Json(decision): Json<WarrantyDecision>,
) -> Result<Json<Order>, ApiError> {
    Ok(Json(
        state
            .core
            .decide_warranty(&actor, id, q.version, decision)
            .await?,
    ))
}
