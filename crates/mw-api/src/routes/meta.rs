//! Сведения о сервере и описание API.

use axum::body::Bytes;
use axum::extract::State;
use axum::http::header;
use axum::response::IntoResponse;

use crate::auth::CurrentActor;
use crate::dto::{AboutInfo, ServerInfo};
use crate::error::ApiError;
use crate::extract::Json;
use crate::state::AppState;

/// Сведения о сервере: версия и нужен ли вход. Вход не требуется.
#[utoipa::path(
    get,
    path = "/api/v1/server-info",
    tag = "Сервер",
    responses((status = 200, description = "Сведения о сервере", body = ServerInfo))
)]
pub(super) async fn server_info(
    State(state): State<AppState>,
) -> Result<Json<ServerInfo>, ApiError> {
    let open_mode = state.core.is_open_mode().await?;
    Ok(Json(ServerInfo {
        thermal_labels: true,
        firm_link_icons: true,
        cash_ledger: true,
        cash_opening: true,
        legacy_cash_review: true,
        status_visibility: true,
        serial_kind: true,
        warranty_refund: true,
        stock_operations: true,
        stock_catalog: true,
        stock_entry_purchase: true,
        vps_id: state.config.vps_id.clone(),
        app: "mw".into(),
        version: mw_domain::product_version().into(),
        api_version: crate::API_VERSION,
        auth_required: !(state.config.loopback() && open_mode),
        has_users: !open_mode,
        setup_required: state.core.setup_required().await?,
        server_time: state.core.now().format("%Y-%m-%dT%H:%M:%S").to_string(),
    }))
}

/// Описание API в формате OpenAPI 3.1. Вход не требуется.
#[utoipa::path(
    get,
    path = "/api/v1/openapi.json",
    tag = "Сервер",
    responses((status = 200, description = "Документ OpenAPI", content_type = "application/json", body = serde_json::Value))
)]
pub(super) async fn openapi_json(State(state): State<AppState>) -> impl IntoResponse {
    let body: Bytes = state.openapi_json.clone();
    ([(header::CONTENT_TYPE, "application/json")], body)
}

/// Сведения для окна «О программе»: версия, СУБД, папка данных, объём базы (право `settings_manage`).
#[utoipa::path(
    get,
    path = "/api/v1/about",
    tag = "Сервер",
    security(("bearer" = [])),
    responses((status = 200, description = "О программе", body = AboutInfo))
)]
pub(super) async fn about(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Json<AboutInfo>, ApiError> {
    let (orders, clients) = state.core.about_totals(&actor).await?;
    Ok(Json(AboutInfo {
        version: mw_domain::product_version().into(),
        database: state.core.database_label().into(),
        data_dir: state
            .core
            .data_dir_path()
            .map(|p| p.to_string_lossy().into_owned()),
        orders,
        clients,
    }))
}

/// Проверка права управлять выделенным сервером. Не выполняет команд на самом сервере.
#[utoipa::path(
    get,
    path = "/api/v1/vps/access",
    tag = "Сервер",
    security(("bearer" = [])),
    responses(
        (status = 204, description = "Управление разрешено"),
        (status = 401, description = "Нужен вход"),
        (status = 403, description = "Недостаточно прав")
    )
)]
pub(super) async fn vps_access(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<axum::http::StatusCode, ApiError> {
    state.core.check_vps_management(&actor)?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
