//! Заказы.

use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use mw_core::{
    IssueRequest, NewOrder, NewOrderComment, NewOrderPart, NewWarrantyCase, Order, OrderComment,
    OrderListItem, OrderParts, OrderPatch, OrderStatusLink, OrderSummary, OrderWarrantyCase,
    PageRequest,
};

use crate::DEFAULT_PAGE_LIMIT;
use crate::auth::CurrentActor;
use crate::dto::{
    AuditPage, BarcodeQuery, HistoryQuery, NextOrderNumber, OrderCommentPage, OrderCommentQuery,
    OrderDeleteQuery, OrderListQuery, OrderPage, OrderSummaryQuery, OrderValuesQuery, StatusChange,
    VersionParam,
};
use crate::error::ApiError;
use crate::extract::{Json, Path, Query};
use crate::state::AppState;

/// Список заказов с фильтрами, сортировкой и страницами (достаточно войти;
/// `include_deleted` требует права `orders_delete`).
#[utoipa::path(
    get,
    path = "/api/v1/orders",
    tag = "Заказы",
    security(("bearer" = [])),
    params(OrderListQuery),
    responses((status = 200, description = "Страница заказов", body = OrderPage))
)]
pub(super) async fn list_orders(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<OrderListQuery>,
) -> Result<Json<OrderPage>, ApiError> {
    let limit = q.limit.unwrap_or(DEFAULT_PAGE_LIMIT);
    let offset = q.offset.unwrap_or(0);
    let (filter, sort) = q.into_filter_and_sort()?;
    let page = state
        .core
        .list_orders(&actor, &filter, sort, limit, offset)
        .await?;
    Ok(Json(page.into()))
}

/// Участники приёма и выдачи в действующих заказах.
#[utoipa::path(
    get,
    path = "/api/v1/orders/handoff-people",
    tag = "Заказы",
    security(("bearer" = [])),
    responses((status = 200, description = "Сотрудники для фильтров", body = [mw_core::HandoffPerson]))
)]
pub(super) async fn handoff_people(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Json<Vec<mw_core::HandoffPerson>>, ApiError> {
    Ok(Json(state.core.handoff_people(&actor).await?))
}

/// Сводка: заказы по статусам и сколько требуют внимания (достаточно войти).
#[utoipa::path(
    get,
    path = "/api/v1/orders/summary",
    tag = "Заказы",
    security(("bearer" = [])),
    params(OrderSummaryQuery),
    responses((status = 200, description = "Сводка по заказам", body = OrderSummary))
)]
pub(super) async fn order_summary(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<OrderSummaryQuery>,
) -> Result<Json<OrderSummary>, ApiError> {
    Ok(Json(
        state.core.order_summary(&actor, q.service_point_id).await?,
    ))
}

/// Подсказки значений поля заказа: самые частые, не больше 20 (достаточно войти).
#[utoipa::path(
    get,
    path = "/api/v1/orders/values",
    tag = "Заказы",
    security(("bearer" = [])),
    params(OrderValuesQuery),
    responses((status = 200, description = "Значения", body = Vec<String>))
)]
pub(super) async fn order_values(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<OrderValuesQuery>,
) -> Result<Json<Vec<String>>, ApiError> {
    Ok(Json(
        state
            .core
            .order_values(
                &actor,
                q.field,
                q.query.as_deref().unwrap_or_default(),
                q.brand.as_deref(),
            )
            .await?,
    ))
}

/// Заказы по штрихкоду со сканера (достаточно войти).
#[utoipa::path(
    get,
    path = "/api/v1/orders/by-barcode",
    tag = "Заказы",
    security(("bearer" = [])),
    params(BarcodeQuery),
    responses((status = 200, description = "Найденные заказы", body = Vec<OrderListItem>))
)]
pub(super) async fn orders_by_barcode(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<BarcodeQuery>,
) -> Result<Json<Vec<OrderListItem>>, ApiError> {
    Ok(Json(
        state.core.find_orders_by_barcode(&actor, &q.code).await?,
    ))
}

/// Задать номер следующего заказа (право `settings_manage`).
#[utoipa::path(
    put,
    path = "/api/v1/orders/next-number",
    tag = "Заказы",
    security(("bearer" = [])),
    request_body = NextOrderNumber,
    responses((status = 204, description = "Номер задан"))
)]
pub(super) async fn set_next_order_number(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<NextOrderNumber>,
) -> Result<StatusCode, ApiError> {
    state.core.set_next_order_number(&actor, body.next).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Номер, который получит следующий заказ (право `settings_manage`).
#[utoipa::path(
    get,
    path = "/api/v1/orders/next-number",
    tag = "Заказы",
    security(("bearer" = [])),
    responses((status = 200, description = "Следующий номер", body = NextOrderNumber))
)]
pub(super) async fn get_next_order_number(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Json<NextOrderNumber>, ApiError> {
    Ok(Json(NextOrderNumber {
        next: state.core.next_order_number(&actor).await?,
    }))
}

/// Карточка заказа (достаточно войти).
#[utoipa::path(
    get,
    path = "/api/v1/orders/{id}",
    tag = "Заказы",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер заказа")),
    responses((status = 200, description = "Заказ", body = Order))
)]
pub(super) async fn get_order(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
) -> Result<Json<Order>, ApiError> {
    Ok(Json(state.core.get_order(&actor, id).await?))
}

/// Ссылка на статус для клиента. Доступна на тех же условиях, что карточка заказа.
#[utoipa::path(
    get,
    path = "/api/v1/orders/{id}/status-link",
    tag = "Заказы",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер заказа")),
    responses(
        (status = 200, description = "Ссылка на статус", body = OrderStatusLink),
        (status = 404, description = "Заказ не найден", body = crate::ErrorBody)
    )
)]
pub(super) async fn order_status_link(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
) -> Result<Json<OrderStatusLink>, ApiError> {
    Ok(Json(state.core.order_status_link(&actor, id).await?))
}

/// Приём устройства: новый заказ (право `orders_create`).
#[utoipa::path(
    post,
    path = "/api/v1/orders",
    tag = "Заказы",
    security(("bearer" = [])),
    request_body = NewOrder,
    responses((
        status = 201,
        description = "Заказ создан. Повтор с тем же `request_key` отвечает тем же заказом \
            и заголовком `X-MW-Replayed: 1`",
        body = Order,
        headers(("X-MW-Replayed" = String, description = "`1` — заказ уже был создан раньше"))
    ))
)]
pub(super) async fn create_order(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(new): Json<NewOrder>,
) -> Result<(StatusCode, HeaderMap, Json<Order>), ApiError> {
    let (order, replayed) = state.core.create_order_marked(&actor, new).await?;
    Ok((StatusCode::CREATED, replay_headers(replayed), Json(order)))
}

fn replay_headers(replayed: bool) -> HeaderMap {
    let mut headers = HeaderMap::new();
    if replayed {
        headers.insert("x-mw-replayed", HeaderValue::from_static("1"));
    }
    headers
}

/// Изменение заказа по версии записи. Правка без различий успешна и версию не проверяет.
#[utoipa::path(
    patch,
    path = "/api/v1/orders/{id}",
    tag = "Заказы",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер заказа"), VersionParam),
    request_body = OrderPatch,
    responses((status = 200, description = "Заказ после изменения", body = Order))
)]
pub(super) async fn update_order(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(v): Query<VersionParam>,
    Json(patch): Json<OrderPatch>,
) -> Result<Json<Order>, ApiError> {
    Ok(Json(
        state
            .core
            .update_order(&actor, id, v.version, patch)
            .await?,
    ))
}

/// Смена статуса заказа по версии записи.
#[utoipa::path(
    post,
    path = "/api/v1/orders/{id}/status",
    tag = "Заказы",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер заказа"), VersionParam),
    request_body = StatusChange,
    responses((status = 200, description = "Заказ после смены статуса", body = Order))
)]
pub(super) async fn change_order_status(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(v): Query<VersionParam>,
    Json(body): Json<StatusChange>,
) -> Result<Json<Order>, ApiError> {
    if let Some(version) = body.undo_issue_version {
        return Ok(Json(
            state
                .core
                .undo_issue(&actor, id, v.version, body.status_id, version)
                .await?,
        ));
    }
    Ok(Json(
        state
            .core
            .change_status_with(&actor, id, v.version, body.status_id, body.stamp_issued_at)
            .await?,
    ))
}

/// Выдача заказа клиенту по версии записи. Тело обязательно: `{}` — выдача без оплаты; `payment`
/// — принятая при выдаче сумма, `status_id` — выдающий статус. Если передан `expected_paid`
/// и общая сумма платежей изменилась, новая выдача вернёт 422 (`payment` / `paid_changed`)
/// даже без нового платежа.
/// Если заказ уже в выбранном статусе выдачи, запрос вернёт 200 и `X-MW-Replayed: 1`
/// без проверки версии и суммы предыдущих платежей. Новый платёж при этом не добавляется.
#[utoipa::path(
    post,
    path = "/api/v1/orders/{id}/issue",
    tag = "Заказы",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер заказа"), VersionParam),
    request_body = IssueRequest,
    responses((
        status = 200,
        description = "Заказ после выдачи или уже выданный заказ при повторе",
        body = Order,
        headers(("X-MW-Replayed" = String, description = "`1` — заказ уже выдан, новый платёж не добавлен"))
    ))
)]
pub(super) async fn issue_order(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(v): Query<VersionParam>,
    Json(body): Json<IssueRequest>,
) -> Result<(HeaderMap, Json<Order>), ApiError> {
    let (order, replayed) = state
        .core
        .issue_order_marked(&actor, id, v.version, body)
        .await?;
    Ok((replay_headers(replayed), Json(order)))
}

/// Подтвердить расчёт по выданному заказу или отменить выкуп.
#[utoipa::path(
    post,
    path="/api/v1/orders/{id}/settlement",
    tag="Заказы",security(("bearer"=[])),
    params(("id"=i64, Path, description="Номер заказа"),VersionParam),
    request_body=mw_core::SettlementRequest,
    responses((status=200,description="Заказ после сверки",body=Order))
)]
pub(super) async fn resolve_settlement(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(v): Query<VersionParam>,
    Json(body): Json<mw_core::SettlementRequest>,
) -> Result<Json<Order>, ApiError> {
    Ok(Json(
        state
            .core
            .resolve_order_settlement(&actor, id, v.version, body)
            .await?,
    ))
}

/// История заказа: записи журнала, новые сверху. Права на журнал не нужно, достаточно войти.
#[utoipa::path(
    get,
    path = "/api/v1/orders/{id}/history",
    tag = "Заказы",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер заказа"), HistoryQuery),
    responses((status = 200, description = "Страница истории заказа", body = AuditPage))
)]
pub(super) async fn order_history(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(q): Query<HistoryQuery>,
) -> Result<Json<AuditPage>, ApiError> {
    let page = PageRequest {
        limit: q.limit.unwrap_or(DEFAULT_PAGE_LIMIT),
        offset: q.offset.unwrap_or(0),
    };
    let before = match (q.before_at, q.before_id) {
        (Some(at), Some(b)) => Some((at, b)),
        (None, None) => None,
        (at, _) => {
            let missing = if at.is_none() {
                "before_at"
            } else {
                "before_id"
            };
            return Err(mw_core::CoreError::Validation(vec![
                mw_domain::validation::FieldError::new(missing, "required"),
            ])
            .into());
        }
    };
    Ok(Json(
        state
            .core
            .order_history_before(&actor, id, page, before)
            .await?
            .into(),
    ))
}

/// Гарантийные обращения по заказу с жалобами клиента. Достаточно войти.
/// Для удалённого заказа список сохраняется, для неизвестного номера возвращается 404.
#[utoipa::path(
    get,
    path = "/api/v1/orders/{id}/warranty-cases",
    tag = "Заказы",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер заказа")),
    responses(
        (status = 200, description = "Гарантийные обращения по заказу", body = Vec<OrderWarrantyCase>),
        (status = 401, description = "Нужно войти", body = crate::ErrorBody),
        (status = 404, description = "Заказ не найден", body = crate::ErrorBody)
    )
)]
pub(super) async fn order_warranty_cases(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
) -> Result<Json<Vec<OrderWarrantyCase>>, ApiError> {
    Ok(Json(state.core.order_warranty_cases(&actor, id).await?))
}

/// Создать отдельный заказ проверки гарантии. Номер в ответе принадлежит новому заказу.
#[utoipa::path(
    post,
    path = "/api/v1/orders/{id}/warranty-case",
    tag = "Заказы",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер заказа"), VersionParam),
    request_body = NewWarrantyCase,
    responses((status = 200, description = "Новый заказ по гарантии или его повтор по ключу", body = Order))
)]
pub(super) async fn accept_warranty_case(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(v): Query<VersionParam>,
    Json(body): Json<NewWarrantyCase>,
) -> Result<Json<Order>, ApiError> {
    Ok(Json(
        state
            .core
            .accept_warranty_case(&actor, id, v.version, body)
            .await?,
    ))
}

/// Удаление заказа по версии записи (право `orders_delete`).
#[utoipa::path(
    delete,
    path = "/api/v1/orders/{id}",
    tag = "Заказы",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер заказа"), OrderDeleteQuery),
    responses((status = 204, description = "Заказ удалён"),
              (status = 409, description = "Изменился заказ, сумма оплаты или состав списаний"))
)]
pub(super) async fn delete_order(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(v): Query<OrderDeleteQuery>,
) -> Result<StatusCode, ApiError> {
    if v.expected_paid.is_none() && v.expected_part_ids.is_some() {
        return Err(ApiError::bad_request(
            "Для сверки запчастей укажите также сумму оплаты",
        ));
    }
    let confirmed = v
        .expected_paid
        .map(|paid| (paid, v.expected_part_ids.unwrap_or_default()));
    state
        .core
        .delete_order_checked(&actor, id, v.version, confirmed)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Лента комментариев заказа, новые сверху.
#[utoipa::path(get, path = "/api/v1/orders/{id}/comments", tag = "Заказы", security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер заказа"), OrderCommentQuery),
    responses((status = 200, description = "Страница комментариев", body = OrderCommentPage)))]
pub(super) async fn order_comments(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(q): Query<OrderCommentQuery>,
) -> Result<Json<OrderCommentPage>, ApiError> {
    let page = state
        .core
        .order_comments(
            &actor,
            id,
            PageRequest {
                limit: q.limit.unwrap_or(DEFAULT_PAGE_LIMIT),
                offset: q.offset.unwrap_or(0),
            },
            q.before_id,
        )
        .await?;
    Ok(Json(OrderCommentPage {
        items: page.items,
        total: page.total,
    }))
}

/// Добавление комментария (право `orders_edit`). Повтор с тем же ключом возвращает прежнюю запись.
#[utoipa::path(post, path = "/api/v1/orders/{id}/comments", tag = "Заказы", security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер заказа")), request_body = NewOrderComment,
    responses((status = 201, description = "Комментарий заказа", body = OrderComment)))]
pub(super) async fn add_order_comment(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Json(new): Json<NewOrderComment>,
) -> Result<(StatusCode, Json<OrderComment>), ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(state.core.add_order_comment(&actor, id, new).await?),
    ))
}

/// Запчасти заказа со склада по времени списания и их сумма (права — как у самого заказа).
#[utoipa::path(
    get,
    path = "/api/v1/orders/{id}/parts",
    tag = "Заказы",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер заказа")),
    responses((status = 200, description = "Запчасти заказа", body = OrderParts))
)]
pub(super) async fn order_parts(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
) -> Result<Json<OrderParts>, ApiError> {
    Ok(Json(state.core.list_order_parts(&actor, id).await?))
}

/// Списание позиции склада в заказ (права `orders_edit` и `stock_view`). Нехватка — 422,
/// поле `quantity`, код `not_enough_stock`. Повтор с тем же `request_key` и тем же содержимым
/// не списывает ещё раз; с другим — 422, поле `request_key`, код `duplicate`. Версия заказа не
/// меняется, версия позиции — меняется.
#[utoipa::path(
    post,
    path = "/api/v1/orders/{id}/parts",
    tag = "Заказы",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер заказа")),
    request_body = NewOrderPart,
    responses((status = 200, description = "Запчасти заказа после списания", body = OrderParts))
)]
pub(super) async fn add_order_part(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Json(new): Json<NewOrderPart>,
) -> Result<Json<OrderParts>, ApiError> {
    Ok(Json(state.core.add_order_part(&actor, id, new).await?))
}

/// Возврат запчасти на склад (права `orders_edit` и `stock_view`): строка снимается, остаток
/// живой позиции растёт. Строка другого заказа или уже возвращённая — 404.
#[utoipa::path(
    delete,
    path = "/api/v1/orders/{id}/parts/{part_id}",
    tag = "Заказы",
    security(("bearer" = [])),
    params(
        ("id" = i64, Path, description = "Номер заказа"),
        ("part_id" = i64, Path, description = "Номер строки запчасти")
    ),
    responses((status = 200, description = "Оставшиеся запчасти заказа", body = OrderParts))
)]
pub(super) async fn return_order_part(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path((id, part_id)): Path<(i64, i64)>,
) -> Result<Json<OrderParts>, ApiError> {
    Ok(Json(
        state.core.return_order_part(&actor, id, part_id).await?,
    ))
}
