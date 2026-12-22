//! Отчёты: отчёт по выданным заказам, его файл Excel и отчёт о перемещениях.

use axum::extract::State;
use axum::response::Response;
use mw_core::{
    DebtReport, FinanceChange, FinanceHistory, MovesReport, OrderReport, OrderReportDetails,
    ReceiptsReport,
};
use utoipa::IntoParams;
use utoipa::openapi::{
    Required,
    path::{Parameter, ParameterIn},
};

use super::headers::export_response;
use crate::auth::CurrentActor;
use crate::dto::{HandoffDetailsQuery, HandoffPage, HandoffReportQuery};
use crate::dto::{MovesReportQuery, OrderReportQuery, ReceiptsReportQuery};
use crate::error::ApiError;
use crate::extract::{Json, Query};
use crate::state::AppState;

/// Приём и выдача устройств по сотрудникам за период (право reports_view).
#[utoipa::path(
    get,
    path = "/api/v1/reports/handoffs",
    tag = "Отчёты",
    security(("bearer" = [])),
    params(HandoffReportQuery),
    responses((status = 200, description = "Итоги по сотрудникам", body = mw_core::HandoffReport))
)]
pub(super) async fn handoff_report(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<HandoffReportQuery>,
) -> Result<Json<mw_core::HandoffReport>, ApiError> {
    Ok(Json(state.core.handoff_report(&actor, &q.into()).await?))
}

/// Принятые и выданные сотрудником устройства (право reports_view).
#[utoipa::path(
    get,
    path = "/api/v1/reports/handoffs/details",
    tag = "Отчёты",
    security(("bearer" = [])),
    params(HandoffDetailsQuery),
    responses((status = 200, description = "Страница действий", body = HandoffPage))
)]
pub(super) async fn handoff_details(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<HandoffDetailsQuery>,
) -> Result<Json<HandoffPage>, ApiError> {
    let page = mw_core::PageRequest {
        limit: q.limit.unwrap_or(crate::DEFAULT_PAGE_LIMIT),
        offset: q.offset.unwrap_or_default(),
    };
    let result = state
        .core
        .handoff_details(&actor, &q.into_selection()?, page)
        .await?;
    Ok(Json(HandoffPage {
        items: result.items,
        total: result.total,
    }))
}

/// Отчёт по выданным заказам: итоги, группы по разрезу и шкала времени (право `reports_view`).
#[utoipa::path(
    get,
    path = "/api/v1/reports/orders",
    tag = "Отчёты",
    security(("bearer" = [])),
    params(OrderReportQuery),
    responses((status = 200, description = "Отчёт по заказам", body = OrderReport))
)]
pub(super) async fn order_report(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<OrderReportQuery>,
) -> Result<Json<OrderReport>, ApiError> {
    Ok(Json(state.core.order_report(&actor, &q.filter()).await?))
}

/// Пересчитать отчёт с предложенными правилами без записи в базу.
#[utoipa::path(
    post,
    path = "/api/v1/reports/orders/finance/preview",
    tag = "Отчёты",
    security(("bearer" = [])),
    params(OrderReportQuery),
    request_body = FinanceChange,
    responses(
        (status = 200, description = "Предпросмотр итогов мастерской", body = OrderReport),
        (status = 403, description = "Нужны права на отчёты, кассу и настройку программы"),
        (status = 409, description = "Правила изменены другим сотрудником")
    )
)]
pub(super) async fn preview_order_finance(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<OrderReportQuery>,
    Json(change): Json<FinanceChange>,
) -> Result<Json<OrderReport>, ApiError> {
    Ok(Json(
        state
            .core
            .preview_order_finance(&actor, &q.filter(), change)
            .await?,
    ))
}

/// Сохранить историю правил и резервов только для отчёта по заказам.
#[utoipa::path(
    put,
    path = "/api/v1/reports/orders/finance",
    tag = "Отчёты",
    security(("bearer" = [])),
    request_body = FinanceChange,
    responses(
        (status = 200, description = "Сохранённые правила и резервы", body = FinanceHistory),
        (status = 403, description = "Нужны права на отчёты, кассу и настройку программы"),
        (status = 409, description = "Правила изменены другим сотрудником")
    )
)]
pub(super) async fn save_order_finance(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(change): Json<FinanceChange>,
) -> Result<Json<FinanceHistory>, ApiError> {
    Ok(Json(state.core.save_order_finance(&actor, change).await?))
}

/// В расшифровке действуют фильтры отчёта, но обе границы периода обязательны.
struct DetailParams;

impl IntoParams for DetailParams {
    fn into_params(location: impl Fn() -> Option<ParameterIn>) -> Vec<Parameter> {
        let mut params = OrderReportQuery::into_params(location);
        for param in &mut params {
            let description = match param.name.as_str() {
                "from" => "Первый день выбранного столбика, включительно.",
                "to" => "Последний день выбранного столбика, в том же месяце, включительно.",
                _ => continue,
            };
            param.required = Required::True;
            param.description = Some(description.into());
        }
        params
    }
}

/// Заказы одного столбика отчёта (право `reports_view`). Обе даты входят в один календарный месяц.
#[utoipa::path(
    get,
    path = "/api/v1/reports/orders/details",
    tag = "Отчёты",
    security(("bearer" = [])),
    params(DetailParams),
    responses((status = 200, description = "Выданные заказы и их итоги", body = OrderReportDetails))
)]
pub(super) async fn order_report_details(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<OrderReportQuery>,
) -> Result<Json<OrderReportDetails>, ApiError> {
    Ok(Json(
        state.core.order_report_details(&actor, &q.filter()).await?,
    ))
}

/// Отчёт по заказам файлом Excel: листы «Итоги», разрез и «Заказы» (право `reports_view`).
/// Больше 50 000 заказов — 422 `rows`/`too_many_rows`.
#[utoipa::path(
    get,
    path = "/api/v1/reports/orders/xlsx",
    tag = "Отчёты",
    security(("bearer" = [])),
    params(OrderReportQuery),
    responses((status = 200, description = "Файл Excel", content(
        (Vec<u8> = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet")
    )))
)]
pub(super) async fn order_report_xlsx(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<OrderReportQuery>,
) -> Result<Response, ApiError> {
    Ok(export_response(
        state.core.order_report_xlsx(&actor, &q.filter()).await?,
    ))
}

/// Перемещения заказов между точками за период: маршруты со счётом и последние 500 перемещений
/// (право `reports_view`).
#[utoipa::path(
    get,
    path = "/api/v1/reports/moves",
    tag = "Отчёты",
    security(("bearer" = [])),
    params(MovesReportQuery),
    responses((status = 200, description = "Отчёт о перемещениях", body = MovesReport))
)]
pub(super) async fn moves_report(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<MovesReportQuery>,
) -> Result<Json<MovesReport>, ApiError> {
    Ok(Json(state.core.moves_report(&actor, &q.filter()).await?))
}

/// Задолженность клиентов по выданным заказам на всех точках (право `reports_view`).
#[utoipa::path(
    get,
    path = "/api/v1/reports/debts",
    tag = "Отчёты",
    security(("bearer" = [])),
    responses((status = 200, description = "Суммы долгов и заказы клиентов", body = DebtReport))
)]
pub(super) async fn debt_report(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Json<DebtReport>, ApiError> {
    Ok(Json(state.core.debt_report(&actor).await?))
}

/// Поступления по неудалённым заказам по дням оплаты и способам (право `reports_view`).
#[utoipa::path(
    get,
    path = "/api/v1/reports/receipts",
    tag = "Отчёты",
    security(("bearer" = [])),
    params(ReceiptsReportQuery),
    responses((status = 200, description = "Поступления за период", body = ReceiptsReport))
)]
pub(super) async fn receipts_report(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<ReceiptsReportQuery>,
) -> Result<Json<ReceiptsReport>, ApiError> {
    Ok(Json(
        state
            .core
            .receipts_report(&actor, q.from, q.to, q.service_point_id)
            .await?,
    ))
}
