//! Личные настройки контекстных меню.

use axum::extract::State;
use axum::http::HeaderMap;
use mw_core::{ContextMenuPreferences, CoreError};

use crate::auth::{CurrentActor, bearer_token};
use crate::error::ApiError;
use crate::extract::Json;
use crate::state::AppState;

/// Контекстные меню текущего сотрудника. Требуется вход под своей учётной записью.
#[utoipa::path(
    get,
    path = "/api/v1/me/context-menus",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    responses(
        (status = 200, description = "Версия и настройки меню", body = ContextMenuPreferences),
        (status = 401, description = "Требуется вход", body = crate::ErrorBody)
    )
)]
pub(super) async fn context_menu_preferences(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Json<ContextMenuPreferences>, ApiError> {
    Ok(Json(state.core.context_menu_preferences(&actor).await?))
}

/// Сохранение личных меню. Повтор того же документа возвращает текущую версию.
#[utoipa::path(
    put,
    path = "/api/v1/me/context-menus",
    tag = "Настройки и справочники",
    security(("bearer" = [])),
    request_body = ContextMenuPreferences,
    responses(
        (status = 200, description = "Сохранённые настройки", body = ContextMenuPreferences),
        (status = 401, description = "Требуется вход", body = crate::ErrorBody),
        (status = 409, description = "Настройки изменились в другом окне", body = crate::ErrorBody),
        (status = 422, description = "Недопустимый формат или размер документа", body = crate::ErrorBody)
    )
)]
pub(super) async fn save_context_menu_preferences(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    headers: HeaderMap,
    Json(preferences): Json<ContextMenuPreferences>,
) -> Result<Json<ContextMenuPreferences>, ApiError> {
    let token = bearer_token(&headers)?.ok_or(CoreError::Unauthenticated)?;
    Ok(Json(
        state
            .core
            .save_context_menu_preferences(&actor, token, preferences)
            .await?,
    ))
}
