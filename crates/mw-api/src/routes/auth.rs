//! Вход, выход, текущий пользователь, смена пароля.

use std::net::IpAddr;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use mw_core::CoreError;
use mw_domain::search::normalize_search;

use crate::auth::{ClientIp, CurrentActor, bearer_token};
use crate::dto::{ChangePasswordRequest, CurrentUser, LoginRequest, LoginResponse};
use crate::error::ApiError;
use crate::extract::Json;
use crate::limiter::Admission;
use crate::state::AppState;

/// Наибольшая часть логина в ключе ограничителя (длинные логины не раздувают память).
const LOGIN_KEY_CHARS: usize = 64;

/// Адреса IPv6 внутри одной подсети /64 делят лимит. IPv4 учитывается по адресу.
pub(super) fn ip_key(ip: IpAddr) -> String {
    match ip.to_canonical() {
        IpAddr::V4(addr) => format!("ip:{addr}"),
        IpAddr::V6(addr) => format!("ip:{:016x}/64", addr.to_bits() >> 64),
    }
}

struct Attempt<'a> {
    account: Option<Admission<'a>>,
    ip: Admission<'a>,
}

/// Если один ключ заблокирован, допуск по второму освободится при выходе из функции.
fn begin_attempt<'a>(
    state: &'a AppState,
    account_key: Option<&'a str>,
    ip_key: &'a str,
) -> Result<Attempt<'a>, ApiError> {
    let now = state.core.now_utc();
    let account = account_key
        .map(|key| state.config.limits.accounts.begin(key, now))
        .transpose();
    let ip = state.config.limits.ips.begin(ip_key, now);
    match (account, ip) {
        (Ok(account), Ok(ip)) => Ok(Attempt { account, ip }),
        (account, ip) => {
            let secs = account.err().into_iter().chain(ip.err()).max().unwrap_or(1);
            Err(ApiError::too_many_attempts(secs))
        }
    }
}

impl Attempt<'_> {
    fn started(&mut self) {
        self.ip.started();
        if let Some(account) = &mut self.account {
            account.started();
        }
    }

    fn forgive(mut self) {
        self.ip.forgive();
        if let Some(account) = &mut self.account {
            account.forgive();
        }
    }

    fn succeed(mut self) {
        self.ip.forgive();
        if let Some(account) = &mut self.account {
            account.reset();
        }
    }
}

/// Вход по логину и паролю. Выдаёт токен для заголовка `Authorization: Bearer`.
///
/// После 5 неудач для одного логина или 20 неудач с одного IPv4-адреса либо из одной
/// подсети IPv6 /64 за 15 минут вход блокируется (429 с `Retry-After`). Пока блокировка
/// действует, пароль не проверяется.
#[utoipa::path(
    post,
    path = "/api/v1/auth/login",
    tag = "Вход",
    request_body = LoginRequest,
    responses(
        (status = 200, description = "Вход выполнен", body = LoginResponse),
        (status = 401, description = "Неверный логин или пароль", body = crate::ErrorBody),
        (status = 429, description = "Слишком много неудачных попыток", body = crate::ErrorBody)
    )
)]
pub(super) async fn login(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Json(req): Json<LoginRequest>,
) -> Result<Json<LoginResponse>, ApiError> {
    let normalized = normalize_search(&req.login);
    let login_key = format!(
        "login:{}",
        normalized.chars().take(LOGIN_KEY_CHARS).collect::<String>()
    );
    let ip_key = ip_key(ip);
    let mut attempt = begin_attempt(&state, Some(&login_key), &ip_key)?;
    match state
        .core
        .login_with_check(&req.login, &req.password, &req.device_label, || {
            attempt.started()
        })
        .await
    {
        Ok(session) => {
            attempt.succeed();
            Ok(Json(LoginResponse {
                token: session.token,
                user: session.user,
                permissions: session.permissions,
            }))
        }
        Err(CoreError::InvalidCredentials) => Err(CoreError::InvalidCredentials.into()),
        Err(e) => {
            attempt.forgive();
            Err(e.into())
        }
    }
}

/// Выход: сеанс с токеном из заголовка закрывается. Без токена ничего не делает; ответ всегда 204.
#[utoipa::path(
    post,
    path = "/api/v1/auth/logout",
    tag = "Вход",
    security(("bearer" = [])),
    responses((status = 204, description = "Готово"))
)]
pub(super) async fn logout(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    if let Ok(Some(token)) = bearer_token(&headers) {
        state.core.logout(token).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Кто сейчас делает запросы и какие у него права.
#[utoipa::path(
    get,
    path = "/api/v1/auth/me",
    tag = "Вход",
    security(("bearer" = [])),
    responses((status = 200, description = "Текущий пользователь", body = CurrentUser))
)]
pub(super) async fn me(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Json<CurrentUser> {
    let interrupted_import = state
        .config
        .interrupted_import
        .as_ref()
        .filter(|_| {
            state.core.check_import_rights(&actor).is_ok() && state.import.current().is_none()
        })
        .cloned();
    Json(CurrentUser {
        interrupted_import,
        user_id: actor.user_id(),
        name: actor.name().to_owned(),
        permissions: actor.permissions().clone(),
        open_mode: actor.user_id().is_none(),
    })
}

/// Смена собственного пароля. Все сеансы пользователя закрываются, нужен новый вход.
///
/// Неверный текущий пароль считается неудачной попыткой. После 5 неудач для одного
/// пользователя или 20 неудач с одного IPv4-адреса либо из одной подсети IPv6 /64
/// за 15 минут приходит 429 с `Retry-After`.
#[utoipa::path(
    post,
    path = "/api/v1/auth/password",
    tag = "Вход",
    security(("bearer" = [])),
    request_body = ChangePasswordRequest,
    responses(
        (status = 204, description = "Пароль изменён"),
        (status = 422, description = "Неверный текущий или слишком короткий новый пароль", body = crate::ErrorBody),
        (status = 429, description = "Слишком много неудачных попыток", body = crate::ErrorBody)
    )
)]
pub(super) async fn change_password(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    ClientIp(ip): ClientIp,
    Json(req): Json<ChangePasswordRequest>,
) -> Result<StatusCode, ApiError> {
    let user_key = actor.user_id().map(|id| format!("user:{id}"));
    let ip_key = ip_key(ip);
    let mut attempt = begin_attempt(&state, user_key.as_deref(), &ip_key)?;
    match state
        .core
        .change_own_password_with_check(&actor, &req.current_password, &req.new_password, || {
            attempt.started()
        })
        .await
    {
        Ok(()) => {
            attempt.succeed();
            Ok(StatusCode::NO_CONTENT)
        }
        Err(CoreError::Validation(fields)) => {
            if fields.iter().any(|f| f.field == "current_password") {
                attempt.started();
            } else {
                attempt.forgive();
            }
            Err(CoreError::Validation(fields).into())
        }
        Err(e) => {
            attempt.forgive();
            Err(e.into())
        }
    }
}
