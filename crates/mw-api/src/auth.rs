//! Кто делает запрос: токен из заголовка, режим без входа, адрес клиента.

use std::net::{IpAddr, SocketAddr};

use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::HeaderMap;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use mw_core::{Actor, CoreError};

use crate::error::ApiError;
use crate::state::AppState;

/// Имя «пользователя» в журнале действий в режиме без входа.
pub const OPEN_MODE_ACTOR: &str = "Без входа";
/// Неудач на одну учётную запись за окно, после которых вход блокируется.
pub const ACCOUNT_FAILURE_LIMIT: u32 = 5;
/// Неудач с одного адреса за окно, после которых вход с него блокируется.
pub const IP_FAILURE_LIMIT: u32 = 20;
/// Длина окна подсчёта неудач, секунды.
pub const FAILURE_WINDOW_SECS: i64 = 900;

/// Токен из заголовка `Authorization: Bearer <токен>`.
/// `Ok(None)` — заголовка нет; заголовок другого вида — `unauthenticated`.
pub(crate) fn bearer_token(headers: &HeaderMap) -> Result<Option<&str>, ApiError> {
    let Some(value) = headers.get(AUTHORIZATION) else {
        return Ok(None);
    };
    let text = value
        .to_str()
        .map_err(|_| ApiError::from(CoreError::Unauthenticated))?;
    match text.split_once(' ') {
        Some((scheme, token)) if scheme.eq_ignore_ascii_case("Bearer") => Ok(Some(token)),
        _ => Err(CoreError::Unauthenticated.into()),
    }
}

/// Пользователь запроса: по токену или, в режиме без входа, `Actor` с полными правами.
pub(crate) struct CurrentActor(pub(crate) Actor);

pub(crate) async fn actor_for_token(
    state: &AppState,
    token: Option<&str>,
) -> Result<Actor, ApiError> {
    match token {
        Some(token) => Ok(state.core.authenticate(token).await?),
        None if state.config.loopback() && state.core.is_open_mode().await? => {
            Ok(Actor::unrestricted(OPEN_MODE_ACTOR))
        }
        None => Err(CoreError::Unauthenticated.into()),
    }
}

impl FromRequestParts<AppState> for CurrentActor {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let actor = actor_for_token(state, bearer_token(&parts.headers)?).await?;
        if let Some(participant) = parts.extensions.get::<crate::support::Participant>() {
            participant.authenticated(&actor);
        }
        Ok(CurrentActor(actor))
    }
}

/// Адрес клиента из `ConnectInfo`.
pub(crate) struct ClientIp(pub(crate) IpAddr);

/// Идём от своего соединения вглубь цепочки прокси. Берём первый адрес,
/// за который поручился доверенный прокси. Всё левее мог вписать клиент.
fn client_ip(headers: &HeaderMap, peer: IpAddr, trusted: &[IpAddr]) -> IpAddr {
    let mut ip = peer.to_canonical();
    if trusted.contains(&ip) {
        let fields: Vec<_> = headers.get_all("x-forwarded-for").iter().collect();
        for field in fields.into_iter().rev() {
            let Ok(value) = field.to_str() else { break };
            for raw in value.rsplit(',') {
                if !trusted.contains(&ip) {
                    return ip;
                }
                let Ok(next) = raw.trim().parse::<IpAddr>() else {
                    return ip;
                };
                ip = next.to_canonical();
            }
        }
    }
    ip
}

impl FromRequestParts<AppState> for ClientIp {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        match parts.extensions.get::<ConnectInfo<SocketAddr>>() {
            Some(ConnectInfo(addr)) => Ok(ClientIp(client_ip(
                &parts.headers,
                addr.ip(),
                &state.config.trusted_proxies,
            ))),
            None => Err(CoreError::Internal("нет адреса клиента в запросе".into()).into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_trusted_peer_can_extend_the_address_chain() {
        let local = IpAddr::from([127, 0, 0, 1]);
        let proxy = IpAddr::from([10, 0, 0, 2]);
        let public = IpAddr::from([192, 0, 2, 1]);
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            "198.51.100.1, 192.0.2.1, 10.0.0.2".parse().unwrap(),
        );
        assert_eq!(client_ip(&headers, local, &[]), local);
        assert_eq!(client_ip(&headers, local, &[local]), proxy);
        assert_eq!(client_ip(&headers, local, &[local, proxy]), public);
        headers.append("x-forwarded-for", "broken".parse().unwrap());
        assert_eq!(client_ip(&headers, local, &[local, proxy]), local);
    }
}
