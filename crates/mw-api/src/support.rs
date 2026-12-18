//! Отдельный журнал ошибок HTTP для этой установки.
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex, OnceLock, Weak},
    time::Instant,
};

use axum::{
    extract::{MatchedPath, Request, State},
    http::HeaderMap,
    middleware::Next,
    response::Response,
};
use mw_core::{Core, CoreError};
use serde_json::json;

use crate::{
    SupportDetail, SupportQuery, SupportReport,
    auth::{CurrentActor, bearer_token},
    error::ApiError,
    extract::Json,
    state::AppState,
    support_store::Archive,
};

pub(crate) const HEADER: &str = "x-mw-request-id";
pub(crate) const SCOPE: &str = "x-mw-support-scope";
pub(crate) fn set_scope(response: &mut Response, scope: &str) {
    if let Ok(value) = scope.parse() {
        response.headers_mut().insert(SCOPE, value);
    }
}
pub(crate) const PATH: &str = "/api/v1/support/diagnostics";
#[derive(Clone)]
pub(crate) struct Detail(pub String);

/// Имя устанавливает только обработчик успешной аутентификации. Токен не копируется.
#[derive(Default, Clone)]
pub(crate) struct Participant(Arc<OnceLock<(Option<i64>, String)>>);

impl Participant {
    pub(crate) fn authenticated(&self, actor: &mw_core::Actor) {
        let _ = self.0.set((actor.user_id(), actor.name().to_owned()));
    }
}

/// Оба слушателя одного приложения используют одну блокировку файлов.
pub(crate) fn archive(core: &Core) -> Option<Arc<Archive>> {
    static ARCHIVES: LazyLock<Mutex<HashMap<PathBuf, Weak<Archive>>>> =
        LazyLock::new(Default::default);
    let path = core.data_dir_path()?.join("support-server");
    let mut archives = ARCHIVES.lock().ok()?;
    archives.retain(|_, entry| entry.strong_count() > 0);
    if let Some(archive) = archives.get(&path).and_then(Weak::upgrade) {
        return Some(archive);
    }
    let archive = Arc::new(Archive::new(path.clone()));
    archives.insert(path, Arc::downgrade(&archive));
    Some(archive)
}

fn valid(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub(crate) fn request_id(headers: &HeaderMap) -> String {
    let mut values = headers.get_all(HEADER).iter();
    if let Some(value) = values.next().and_then(|v| v.to_str().ok())
        && values.next().is_none()
        && valid(value)
    {
        return value.to_owned();
    }
    uuid::Uuid::new_v4().simple().to_string()
}

/// Запоминаем базу перед обработчиком. Старт импорта может сменить её до ответа,
/// а вход в систему, наоборот, ждёт окончания замены до вызова этого слоя.
pub(crate) async fn record(
    core: &Core,
    archive: Option<Arc<Archive>>,
    mut req: Request,
    next: Next,
) -> Response {
    let scope = core.support_scope();
    let route = req.extensions().get::<MatchedPath>().cloned();
    let uri = req.uri().clone();
    let id = request_id(req.headers());
    let method = req.method().clone();
    let peer = req
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|addr| addr.0);
    let participant = Participant::default();
    req.extensions_mut().insert(participant.clone());
    let started = Instant::now();
    let (mut response, render) = mw_core::support::with_render_detail(next.run(req)).await;
    set_scope(&mut response, &scope);
    let status = response.status();
    let detail = response.extensions_mut().remove::<Detail>();
    let hidden = render.is_some() || detail.is_some();
    if status.is_success() && hidden {
        response.headers_mut().insert(
            "x-mw-support-error",
            axum::http::HeaderValue::from_static("1"),
        );
    }
    if let (Some(archive), Some(route)) = (archive, route)
        && route.as_str() != PATH
        && (!status.is_success() || hidden)
        && scope == core.support_scope()
    {
        let mut message = format!(
            "{method} {} → HTTP {} за {} мс · MyWork {} · {} {}",
            uri.path(),
            status.as_u16(),
            started.elapsed().as_millis(),
            mw_domain::product_version(),
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        if let Some(peer) = peer {
            message.push_str(&format!(" · TCP {peer}"));
        }
        if let Some((id, name)) = participant.0.get() {
            if let Some(id) = id {
                message.push_str(&format!(" · Сотрудник {name} №{id}"));
            } else {
                message.push_str(&format!(" · {name}"));
            }
        }
        for reason in [detail.map(|d| d.0), render].into_iter().flatten() {
            message.push_str(&format!("\n{reason}"));
        }
        append(core, archive, &id, &scope, message).await;
    }
    response
}

pub(crate) async fn append(
    core: &Core,
    archive: Arc<Archive>,
    id: &str,
    scope: &str,
    message: String,
) {
    let now = core.now_utc().timestamp_millis();
    let entry = json!({"at":now,"request_id":id,"scope":scope,"message":message});
    if !matches!(
        tokio::task::spawn_blocking(move || archive.append(&[entry], now)).await,
        Ok(Ok(()))
    ) {
        tracing::warn!("Не удалось записать диагностику сервера");
    }
}

/// Причины сбоев выбранных запросов. Нужны права управления настройками и пользователями.
#[utoipa::path(
    post,
    path="/api/v1/support/diagnostics",
    tag="Сервер",
    security(("bearer"=[])),
    request_body=SupportQuery,
    responses((status=200,description="Подробности запросов",body=SupportReport))
)]
pub(crate) async fn diagnostics(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    headers: HeaderMap,
    Json(query): Json<SupportQuery>,
) -> Result<Json<SupportReport>, ApiError> {
    state.core.check_support_access(&actor)?;
    if query.request_ids.len() > 100 || query.request_ids.iter().any(|id| !valid(id)) {
        return Err(ApiError::bad_request(
            "Укажите до 100 номеров запросов по 32 шестнадцатеричные цифры",
        ));
    }
    let unavailable = CoreError::Unavailable("Не удалось прочитать журнал сервера");
    let archive = state
        .support
        .ok_or(CoreError::Unavailable("Не задана папка журнала сервера"))?;
    let now = state.core.now_utc().timestamp_millis();
    let original_scope = state.core.support_scope();
    let scope = original_scope.clone();
    let entries = tokio::task::spawn_blocking(move || {
        let mut found = HashMap::new();
        for row in archive.read(now)? {
            if row["scope"] != scope {
                continue;
            }
            if let (Some(id), Some(at_ms), Some(message)) = (
                row["request_id"].as_str(),
                row["at"].as_i64(),
                row["message"].as_str(),
            ) && query.request_ids.iter().any(|s| s == id)
            {
                found.insert(
                    id.to_owned(),
                    SupportDetail {
                        request_id: id.to_owned(),
                        at_ms,
                        message: message.to_owned(),
                    },
                );
            }
        }
        Ok::<Vec<_>, std::io::Error>(
            query
                .request_ids
                .iter()
                .filter_map(|id| found.remove(id))
                .collect(),
        )
    })
    .await
    .ok()
    .and_then(Result::ok)
    .ok_or(unavailable)?;
    // Пока читали журнал, могли отозвать полномочия или выключить режим без входа.
    match bearer_token(&headers)? {
        Some(token) => state
            .core
            .check_support_access(&state.core.authenticate(token).await?)?,
        None if !state.core.is_open_mode().await? => return Err(CoreError::Unauthenticated.into()),
        None => {}
    }
    if original_scope != state.core.support_scope() {
        return Err(CoreError::Unavailable("База изменилась во время чтения журнала").into());
    }
    Ok(Json(SupportReport { entries }))
}
