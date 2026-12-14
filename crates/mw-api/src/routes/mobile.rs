//! Для выпуска и отзыва нужен сеанс сотрудника, в том числе на loopback.
//! Для обмена одноразового кода и загрузки снимков разрешение всегда своё.

use axum::body::Bytes;
use axum::extract::{FromRequest, Request, State};
use axum::http::{HeaderMap, StatusCode};
use mw_core::{
    CoreError, MobileCamera, MobileCode, MobileLogin, MobileTarget, MobileTicket,
    MobileTicketStatus,
};

use crate::auth::{ClientIp, bearer_token};
use crate::dto::LoginResponse;
use crate::error::ApiError;
use crate::extract::Json;
use crate::state::AppState;

fn token(headers: &HeaderMap) -> Result<&str, ApiError> {
    bearer_token(headers)?.ok_or_else(|| CoreError::Unauthenticated.into())
}

/// Приглашение для телефона. Показывайте PIN отдельно от QR-кода.
#[utoipa::path(post,path="/api/v1/mobile/tickets",tag="Телефон",security(("bearer"=[])),
    request_body=MobileTarget,
    responses(
        (status=200,description="Приглашение на 90 секунд",body=MobileTicket),
        (status=401,description="Нужен сеанс сотрудника",body=crate::ErrorBody),
        (status=403,description="Нет прав на добавление снимков",body=crate::ErrorBody),
        (status=404,description="Заказ не найден",body=crate::ErrorBody),
        (status=422,description="Неверный ключ черновика",body=crate::ErrorBody),
        (status=503,description="Слишком много активных кодов",body=crate::ErrorBody)
    ))]
pub(super) async fn issue_mobile_ticket(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(target): Json<MobileTarget>,
) -> Result<Json<MobileTicket>, ApiError> {
    Ok(Json(
        state
            .core
            .issue_mobile_ticket(token(&headers)?, target)
            .await?,
    ))
}

/// Результат подключения видит только выдавший приглашение сеанс.
/// Код передаётся в теле запроса, чтобы он не попал в журнал адресов.
#[utoipa::path(post,path="/api/v1/mobile/status",tag="Телефон",security(("bearer"=[])),
    request_body=MobileCode,
    responses(
        (status=200,description="Состояние приглашения без токена телефона",body=MobileTicketStatus),
        (status=401,description="Нужен сеанс сотрудника",body=crate::ErrorBody)
    ))]
pub(super) async fn mobile_ticket_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<MobileCode>,
) -> Result<Json<MobileTicketStatus>, ApiError> {
    Ok(Json(
        state
            .core
            .mobile_ticket_status(token(&headers)?, &body.code)
            .await?,
    ))
}

/// Неверный код или PIN не даёт отличить просроченный QR от уже использованного.
/// Ограничитель учитывает неудачи вместе с обычным входом по адресу клиента.
async fn exchange<T>(
    state: &AppState,
    client: ClientIp,
    action: impl Future<Output = Result<T, CoreError>>,
) -> Result<T, ApiError> {
    let key = super::auth::ip_key(client.0);
    let mut slot = state
        .config
        .limits
        .ips
        .begin(&key, state.core.now_utc())
        .map_err(ApiError::too_many_attempts)?;
    slot.started();
    let result = action.await;
    if !matches!(result, Err(CoreError::Unauthenticated)) {
        slot.forgive();
    }
    Ok(result?)
}

/// Одноразовый вход. При неверном PIN нужно показать новый QR-код.
#[utoipa::path(post,path="/api/v1/mobile/login",tag="Телефон",request_body=MobileLogin,
    responses(
        (status=200,description="Новый независимый сеанс сотрудника",body=LoginResponse),
        (status=401,description="Не удалось подтвердить вход",body=crate::ErrorBody),
        (status=429,description="Слишком много попыток",body=crate::ErrorBody)
    ))]
pub(super) async fn login_mobile(
    State(state): State<AppState>,
    client: ClientIp,
    Json(body): Json<MobileLogin>,
) -> Result<Json<LoginResponse>, ApiError> {
    let session = exchange(&state, client, state.core.login_mobile(body)).await?;
    Ok(Json(LoginResponse {
        token: session.token,
        user: session.user,
        permissions: session.permissions,
    }))
}

/// Однократный обмен QR-кода на право отправить до 10 снимков одному получателю.
#[utoipa::path(post,path="/api/v1/mobile/camera",tag="Телефон",request_body=MobileCode,
    responses(
        (status=200,description="Разрешение на съёмку на 10 минут",body=MobileCamera),
        (status=401,description="Код недействителен",body=crate::ErrorBody),
        (status=429,description="Слишком много попыток",body=crate::ErrorBody)
    ))]
pub(super) async fn open_mobile_camera(
    State(state): State<AppState>,
    client: ClientIp,
    Json(body): Json<MobileCode>,
) -> Result<Json<MobileCamera>, ApiError> {
    Ok(Json(
        exchange(&state, client, state.core.open_mobile_camera(&body.code)).await?,
    ))
}

/// В Authorization передаётся только токен камеры. Направление задаёт сотрудник при выдаче QR.
#[utoipa::path(post,path="/api/v1/mobile/photos",tag="Телефон",security(("bearer"=[])),
    request_body(content=Vec<u8>,content_type="application/octet-stream"),
    responses(
        (status=201,description="Снимок добавлен"),
        (status=401,description="Съёмка завершена или доступ отозван",body=crate::ErrorBody),
        (status=413,description="Слишком большой запрос",body=crate::ErrorBody),
        (status=415,description="Нужен application/octet-stream",body=crate::ErrorBody),
        (status=422,description="Неверный формат или исчерпан лимит черновика",body=crate::ErrorBody),
        (status=503,description="Уже обрабатываются другие снимки",body=crate::ErrorBody)
    ))]
pub(super) async fn upload_mobile_photo(
    State(state): State<AppState>,
    req: Request,
) -> Result<StatusCode, ApiError> {
    let upload = state
        .core
        .start_mobile_upload(token(req.headers())?)
        .await?;
    let data = Bytes::from_request(req, &state).await?;
    state.core.save_mobile_photo(upload, data.to_vec()).await?;
    Ok(StatusCode::CREATED)
}

/// Закрытие приглашения и камеры выдавшим их сеансом. Повторный отзыв безопасен.
#[utoipa::path(post,path="/api/v1/mobile/revoke",tag="Телефон",security(("bearer"=[])),request_body=MobileCode,
    responses(
        (status=204,description="Готово"),
        (status=401,description="Нужен сеанс сотрудника",body=crate::ErrorBody)
    ))]
pub(super) async fn revoke_mobile_ticket(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<MobileCode>,
) -> Result<StatusCode, ApiError> {
    state
        .core
        .revoke_mobile_ticket(token(&headers)?, &body.code)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
