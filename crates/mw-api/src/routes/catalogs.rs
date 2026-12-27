//! Настройки, статусы, справочники и точки обслуживания.

use axum::extract::State;
use axum::http::StatusCode;
use mw_core::{
    AppSettings, CatalogUsage, ChecklistDevice, ChecklistTemplateUsage, ChecklistTemplates,
    DictionaryItem, DictionaryItemPatch, DictionaryMerge, DictionaryRename, DictionaryStockPreview,
    FrequentWorksQuery, MasterRateChange, MasterRateHistory, NewStatus, RewriteResult,
    ServicePoint, ServicePointPatch, SettingsPatch, Status, StatusPatch,
};
use mw_domain::dictionary::DictionaryKind;

use crate::auth::CurrentActor;
use crate::dto::{
    DictionaryListQuery, DictionaryValue, IncludeArchived, MasterRatesQuery, NewServicePoint,
    ReorderRequest,
};
use crate::error::ApiError;
use crate::extract::{Json, Path, Query};
use crate::state::AppState;

/// Настройки программы.
#[utoipa::path(
    get,
    path = "/api/v1/settings",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    responses((status = 200, description = "Настройки", body = AppSettings))
)]
pub(super) async fn get_settings(
    State(state): State<AppState>,
    CurrentActor(_actor): CurrentActor,
) -> Json<AppSettings> {
    Json(state.core.settings())
}

/// Изменение настроек (право `settings_manage`).
/// Для правки договора нужны текст и проверка его исходного текста и оформления.
/// Ответ с ошибкой отклоняет весь запрос. Повтор уже сохранённого значения допустим.
#[utoipa::path(
    patch,
    path = "/api/v1/settings",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    request_body = SettingsPatch,
    responses(
        (status = 200, description = "Настройки после изменения", body = AppSettings),
        (status = 409, description = "Договор изменён на другом рабочем месте", body = crate::ErrorBody),
        (status = 422, description = "Ошибка поля или нет исходного договора", body = crate::ErrorBody)
    )
)]
pub(super) async fn update_settings(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(patch): Json<SettingsPatch>,
) -> Result<Json<AppSettings>, ApiError> {
    Ok(Json(state.core.update_settings(&actor, patch).await?))
}

/// История ставок. Нужно право settings_manage, для личной ставки также users_manage.
#[utoipa::path(
    get,
    path = "/api/v1/master-rates",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    params(MasterRatesQuery),
    responses((status = 200, description = "История ставок", body = MasterRateHistory))
)]
pub(super) async fn master_rates(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<MasterRatesQuery>,
) -> Result<Json<MasterRateHistory>, ApiError> {
    Ok(Json(
        state.core.master_rates(&actor, q.master_user_id).await?,
    ))
}

/// Изменение ставки. Нужно право settings_manage, для личной ставки также users_manage.
#[utoipa::path(
    put,
    path = "/api/v1/master-rates",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    params(MasterRatesQuery),
    request_body = MasterRateChange,
    responses((status = 200, description = "История после изменения", body = MasterRateHistory))
)]
pub(super) async fn change_master_rate(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<MasterRatesQuery>,
    Json(change): Json<MasterRateChange>,
) -> Result<Json<MasterRateHistory>, ApiError> {
    Ok(Json(
        state
            .core
            .change_master_rate(&actor, q.master_user_id, change)
            .await?,
    ))
}

/// Шаблоны чек-листов предприятия, включая изменения встроенных.
#[utoipa::path(
    get,
    path = "/api/v1/checklist-templates",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    responses((status = 200, description = "Версия и шаблоны", body = ChecklistTemplates))
)]
pub(super) async fn checklist_templates(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Json<ChecklistTemplates>, ApiError> {
    Ok(Json(state.core.checklist_templates(&actor).await?))
}

/// Применения шаблонов при приёме указанной модели, по частоте и дате приёма.
/// Учитываются последние 500 неудалённых заказов этой модели с чек-листом приёма.
#[utoipa::path(
    get,
    path = "/api/v1/checklist-templates/usage",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    params(ChecklistDevice),
    responses((status = 200, description = "Шаблоны и число применений", body = Vec<ChecklistTemplateUsage>))
)]
pub(super) async fn checklist_template_usage(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(device): Query<ChecklistDevice>,
) -> Result<Json<Vec<ChecklistTemplateUsage>>, ApiError> {
    Ok(Json(
        state.core.checklist_template_usage(&actor, &device).await?,
    ))
}

/// Обновление библиотеки шаблонов с проверкой версии (право settings_manage).
#[utoipa::path(
    put,
    path = "/api/v1/checklist-templates",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    request_body = ChecklistTemplates,
    responses((status = 200, description = "Сохранённая версия", body = ChecklistTemplates))
)]
pub(super) async fn save_checklist_templates(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(data): Json<ChecklistTemplates>,
) -> Result<Json<ChecklistTemplates>, ApiError> {
    Ok(Json(
        state.core.save_checklist_templates(&actor, data).await?,
    ))
}

/// Список статусов заказов в заданном порядке.
#[utoipa::path(
    get,
    path = "/api/v1/statuses",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    params(IncludeArchived),
    responses((status = 200, description = "Статусы", body = Vec<Status>))
)]
pub(super) async fn list_statuses(
    State(state): State<AppState>,
    CurrentActor(_actor): CurrentActor,
    Query(q): Query<IncludeArchived>,
) -> Result<Json<Vec<Status>>, ApiError> {
    Ok(Json(
        state
            .core
            .list_statuses(q.include_archived.unwrap_or(false))
            .await?,
    ))
}

/// Новый статус (право `settings_manage`).
#[utoipa::path(
    post,
    path = "/api/v1/statuses",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    request_body = NewStatus,
    responses((status = 201, description = "Статус создан", body = Status))
)]
pub(super) async fn create_status(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(new): Json<NewStatus>,
) -> Result<(StatusCode, Json<Status>), ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(state.core.create_status(&actor, new).await?),
    ))
}

/// Изменение статуса: название, цвет, архивация (право `settings_manage`).
#[utoipa::path(
    patch,
    path = "/api/v1/statuses/{id}",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер статуса")),
    request_body = StatusPatch,
    responses((status = 200, description = "Статус после изменения", body = Status))
)]
pub(super) async fn update_status(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Json(patch): Json<StatusPatch>,
) -> Result<Json<Status>, ApiError> {
    Ok(Json(state.core.update_status(&actor, id, patch).await?))
}

/// Новый порядок статусов: нужны номера всех статусов, включая архивные.
#[utoipa::path(
    put,
    path = "/api/v1/statuses/order",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    request_body = ReorderRequest,
    responses((status = 204, description = "Порядок сохранён"))
)]
pub(super) async fn reorder_statuses(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(req): Json<ReorderRequest>,
) -> Result<StatusCode, ApiError> {
    state
        .core
        .reorder_statuses(&actor, &req.ordered_ids, req.seen_ids.as_deref())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Значения справочника в заданном порядке; без `archived=true` — без архивных. Неизвестный вид — 400.
#[utoipa::path(
    get,
    path = "/api/v1/dictionaries/{kind}",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    params(
        ("kind" = DictionaryKind, Path, description = "Вид справочника"),
        DictionaryListQuery
    ),
    responses((status = 200, description = "Значения", body = Vec<DictionaryItem>))
)]
pub(super) async fn list_dictionary(
    State(state): State<AppState>,
    CurrentActor(_actor): CurrentActor,
    Path(kind): Path<DictionaryKind>,
    Query(q): Query<DictionaryListQuery>,
) -> Result<Json<Vec<DictionaryItem>>, ApiError> {
    Ok(Json(
        state
            .core
            .list_dictionary(kind, q.archived.unwrap_or(false))
            .await?,
    ))
}

/// Новое значение справочника; доступно и при приёме заказа.
#[utoipa::path(
    post,
    path = "/api/v1/dictionaries/{kind}",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    params(("kind" = DictionaryKind, Path, description = "Вид справочника")),
    request_body = DictionaryValue,
    responses((status = 201, description = "Значение добавлено", body = DictionaryItem))
)]
pub(super) async fn add_dictionary_item(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(kind): Path<DictionaryKind>,
    Json(req): Json<DictionaryValue>,
) -> Result<(StatusCode, Json<DictionaryItem>), ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(
            state
                .core
                .add_dictionary_item(&actor, kind, &req.value)
                .await?,
        ),
    ))
}

/// Новый порядок значений справочника: нужны номера всех его значений.
#[utoipa::path(
    put,
    path = "/api/v1/dictionaries/{kind}/order",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    params(("kind" = DictionaryKind, Path, description = "Вид справочника")),
    request_body = ReorderRequest,
    responses((status = 204, description = "Порядок сохранён"))
)]
pub(super) async fn reorder_dictionary(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(kind): Path<DictionaryKind>,
    Json(req): Json<ReorderRequest>,
) -> Result<StatusCode, ApiError> {
    state
        .core
        .reorder_dictionary(&actor, kind, &req.ordered_ids, req.seen_ids.as_deref())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Изменение значения справочника: текст, архивация (право `settings_manage`).
#[utoipa::path(
    patch,
    path = "/api/v1/dictionary-items/{id}",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер значения")),
    request_body = DictionaryItemPatch,
    responses((status = 200, description = "Значение после изменения", body = DictionaryItem))
)]
pub(super) async fn update_dictionary_item(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Json(patch): Json<DictionaryItemPatch>,
) -> Result<Json<DictionaryItem>, ApiError> {
    Ok(Json(
        state.core.update_dictionary_item(&actor, id, patch).await?,
    ))
}

/// Позиции для замены бренда, цвета или типа устройства (права settings_manage и stock_view).
#[utoipa::path(
    post,
    path = "/api/v1/dictionary-items/{id}/stock-preview",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер значения")),
    request_body = DictionaryValue,
    responses((status = 200, description = "Затронутые позиции", body = DictionaryStockPreview))
)]
pub(super) async fn dictionary_stock_preview(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Json(req): Json<DictionaryValue>,
) -> Result<Json<DictionaryStockPreview>, ApiError> {
    Ok(Json(
        state
            .core
            .dictionary_stock_preview(&actor, id, &req.value)
            .await?,
    ))
}

/// Переименование значения справочника (право `settings_manage`).
/// При `in_orders` прежнее значение заменяется и в неудалённых заказах, «Откуда узнали» — в клиентах.
/// Для замены типа запчасти при `in_orders` и для замены на складе по `stock_preview`
/// дополнительно нужны `stock_view` и `stock_edit`.
#[utoipa::path(
    post,
    path = "/api/v1/dictionary-items/{id}/rename",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер значения")),
    request_body = DictionaryRename,
    responses((status = 200, description = "Значение после переименования и число изменённых записей", body = RewriteResult))
)]
pub(super) async fn rename_dictionary_item(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Json(req): Json<DictionaryRename>,
) -> Result<Json<RewriteResult>, ApiError> {
    Ok(Json(
        state
            .core
            .rename_dictionary_item_everywhere(&actor, id, req)
            .await?,
    ))
}

/// Объединение значений справочника (право `settings_manage`).
/// Источники удаляются, цель остаётся. При `in_orders` источники заменяются целью и в неудалённых
/// заказах, «Откуда узнали» — в клиентах. Для замены типа запчасти на складе при `in_orders`
/// дополнительно нужны `stock_view` и `stock_edit`.
#[utoipa::path(
    post,
    path = "/api/v1/dictionaries/{kind}/merge",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    params(("kind" = DictionaryKind, Path, description = "Вид справочника")),
    request_body = DictionaryMerge,
    responses((status = 200, description = "Оставшееся значение и число изменённых записей", body = RewriteResult))
)]
pub(super) async fn merge_dictionary_items(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(kind): Path<DictionaryKind>,
    Json(req): Json<DictionaryMerge>,
) -> Result<Json<RewriteResult>, ApiError> {
    Ok(Json(
        state.core.merge_dictionary_items(&actor, kind, req).await?,
    ))
}

/// Удаление значения справочника (право `settings_manage`).
#[utoipa::path(
    delete,
    path = "/api/v1/dictionary-items/{id}",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер значения")),
    responses((status = 204, description = "Значение удалено"))
)]
pub(super) async fn delete_dictionary_item(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    state.core.delete_dictionary_item(&actor, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Точки обслуживания в заданном порядке.
#[utoipa::path(
    get,
    path = "/api/v1/service-points",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    params(IncludeArchived),
    responses((status = 200, description = "Точки обслуживания", body = Vec<ServicePoint>))
)]
pub(super) async fn list_service_points(
    State(state): State<AppState>,
    CurrentActor(_actor): CurrentActor,
    Query(q): Query<IncludeArchived>,
) -> Result<Json<Vec<ServicePoint>>, ApiError> {
    Ok(Json(
        state
            .core
            .list_service_points(q.include_archived.unwrap_or(false))
            .await?,
    ))
}

/// Новая точка обслуживания (право `settings_manage`).
#[utoipa::path(
    post,
    path = "/api/v1/service-points",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    request_body = NewServicePoint,
    responses((status = 201, description = "Точка создана", body = ServicePoint))
)]
pub(super) async fn create_service_point(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(req): Json<NewServicePoint>,
) -> Result<(StatusCode, Json<ServicePoint>), ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(state.core.create_service_point(&actor, &req.name).await?),
    ))
}

/// Изменение точки обслуживания: название, архивация (право `settings_manage`).
#[utoipa::path(
    patch,
    path = "/api/v1/service-points/{id}",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер точки")),
    request_body = ServicePointPatch,
    responses((status = 200, description = "Точка после изменения", body = ServicePoint))
)]
pub(super) async fn update_service_point(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Json(patch): Json<ServicePointPatch>,
) -> Result<Json<ServicePoint>, ApiError> {
    Ok(Json(
        state.core.update_service_point(&actor, id, patch).await?,
    ))
}

/// Новый порядок точек: нужны номера всех точек, включая архивные.
#[utoipa::path(
    put,
    path = "/api/v1/service-points/order",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    request_body = ReorderRequest,
    responses((status = 204, description = "Порядок сохранён"))
)]
pub(super) async fn reorder_service_points(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(req): Json<ReorderRequest>,
) -> Result<StatusCode, ApiError> {
    state
        .core
        .reorder_service_points(&actor, &req.ordered_ids, req.seen_ids.as_deref())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Сколько заказов (клиентов) используют каждое значение справочника; значения без использования не
/// возвращаются (право `settings_manage`, `orders_create` или `orders_edit`).
#[utoipa::path(
    get,
    path = "/api/v1/dictionaries/{kind}/usage",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    params(("kind" = DictionaryKind, Path, description = "Вид справочника")),
    responses((status = 200, description = "Использование значений", body = Vec<CatalogUsage>))
)]
pub(super) async fn dictionary_usage(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(kind): Path<DictionaryKind>,
) -> Result<Json<Vec<CatalogUsage>>, ApiError> {
    Ok(Json(state.core.dictionary_usage(&actor, kind).await?))
}

/// До пяти частых работ для типа техники по всем неудалённым заказам мастерской.
/// Нужны права на настройку программы, приём или изменение заказов.
#[utoipa::path(
    get,
    path = "/api/v1/orders/frequent-works",
    tag = "Заказы",
    security(("bearer" = [])),
    params(FrequentWorksQuery),
    responses((status = 200, description = "Активные названия работ по убыванию частоты", body = Vec<String>))
)]
pub(super) async fn frequent_works(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<FrequentWorksQuery>,
) -> Result<Json<Vec<String>>, ApiError> {
    Ok(Json(
        state.core.frequent_works(&actor, &q.device_type).await?,
    ))
}

/// Сколько заказов в каждом статусе; пустые статусы не возвращаются (право `settings_manage`).
#[utoipa::path(
    get,
    path = "/api/v1/statuses/usage",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    responses((status = 200, description = "Использование статусов", body = Vec<CatalogUsage>))
)]
pub(super) async fn status_usage(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Json<Vec<CatalogUsage>>, ApiError> {
    Ok(Json(state.core.status_usage(&actor).await?))
}

/// Сколько заказов у каждой точки обслуживания; пустые точки не возвращаются (право `settings_manage`).
#[utoipa::path(
    get,
    path = "/api/v1/service-points/usage",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    responses((status = 200, description = "Использование точек", body = Vec<CatalogUsage>))
)]
pub(super) async fn service_point_usage(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Json<Vec<CatalogUsage>>, ApiError> {
    Ok(Json(state.core.service_point_usage(&actor).await?))
}
