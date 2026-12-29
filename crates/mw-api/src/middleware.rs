//! Защитные слои: журнал запросов, ограничение времени, проверка `Host`,
//! `Content-Type` изменяющих методов, заголовки безопасности.

use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{ConnectInfo, Request};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, header};
use axum::middleware::{Next, from_fn};
use axum::response::{IntoResponse, Response};

use crate::error::ApiError;

#[derive(Clone, Copy)]
struct LargeText;

impl tower_http::compression::predicate::Predicate for LargeText {
    fn should_compress<B: http_body::Body>(&self, response: &axum::http::Response<B>) -> bool {
        let headers = response.headers();
        let length = response.body().size_hint().exact().or_else(|| {
            headers
                .get(header::CONTENT_LENGTH)?
                .to_str()
                .ok()?
                .parse()
                .ok()
        });
        let mime = headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next());
        length.is_some_and(|size| size > 1024)
            && matches!(
                mime,
                Some(
                    "application/json"
                        | "text/html"
                        | "text/css"
                        | "text/javascript"
                        | "application/javascript"
                        | "image/svg+xml"
                )
            )
    }
}

pub(crate) fn compress(router: Router) -> Router {
    router
        .layer(tower_http::compression::CompressionLayer::new().compress_when(LargeText))
        .layer(from_fn(|mut req: Request, next: Next| async move {
            // Секреты (токены входа и билеты) выдаём через POST без сжатия.
            if req.method() != Method::GET {
                req.headers_mut().remove(header::ACCEPT_ENCODING);
            }
            next.run(req).await
        }))
}

/// Журнал запроса: метод, путь без строки запроса, статус, длительность.
pub(crate) async fn request_log(
    axum::extract::State(core): axum::extract::State<mw_core::Core>,
    mut req: Request,
    next: Next,
) -> Response {
    let scope = core.support_scope();
    let participant = crate::support::Participant::default();
    req.extensions_mut().insert(participant.clone());
    let method = req.method().clone();
    let path = req.uri().path().to_owned();
    let started = Instant::now();
    let id = crate::support::request_id(req.headers());
    let header = HeaderValue::from_str(&id).unwrap_or_else(|_| HeaderValue::from_static("invalid"));
    req.headers_mut()
        .insert(crate::support::HEADER, header.clone());
    let mut response = next.run(req).await;
    if let Some(Interrupted(reason)) = response.extensions_mut().remove::<Interrupted>()
        && path.starts_with("/api/v1/")
        && path != crate::support::PATH
        && core.support_scope() == scope
        && let Some(archive) = crate::support::archive(&core)
    {
        let message = format!(
            "{method} {path} → HTTP {} за {} мс · {reason}",
            response.status().as_u16(),
            started.elapsed().as_millis()
        );
        crate::support::append(
            &core,
            archive,
            &id,
            &scope,
            message,
            participant.anonymous(),
        )
        .await;
    }
    // Отказ защитных слоёв или тайм-аут до получения ответа обработчика.
    if !response.headers().contains_key(crate::support::SCOPE) {
        crate::support::set_scope(&mut response, &scope);
    }
    response
        .headers_mut()
        .insert(crate::support::HEADER, header);
    tracing::info!(
        request_id = %id,
        method = %method,
        path = %path,
        status = response.status().as_u16(),
        ms = started.elapsed().as_millis() as u64,
        "запрос"
    );
    response
}

// Только отказы, которые не вернулись из обычного слоя записи в архив.
#[derive(Clone)]
struct Interrupted(String);

/// Не переносим полномочия, номер и версию заказа с одной базы на другую.
/// Оба слушателя пользуются одним ядром. Сам импорт держит исключительную блокировку
/// до конца фоновой задачи, а запросы хода переноса остаются доступны.
pub(crate) async fn guard_database_access(
    axum::extract::State((core, archive)): axum::extract::State<(
        mw_core::Core,
        Option<std::sync::Arc<crate::support::Journal>>,
    )>,
    req: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let path = req.uri().path();
    if !path.starts_with("/api/v1/") {
        return Ok(next.run(req).await);
    }
    if matches!(
        path,
        "/api/v1/legacy-import/current" | "/api/v1/server-info"
    ) || (req.method() == Method::POST && path == "/api/v1/legacy-import")
    {
        return Ok(crate::support::record(&core, archive, req, next).await);
    }
    let _guard = if path == "/api/v1/auth/login" {
        core.hold_api_access().await
    } else {
        match core.try_hold_api_access() {
            Ok(guard) => guard,
            Err(error) => {
                let reason = format!("Доступ к базе · {error}");
                let mut response = ApiError::from(error).into_response();
                response.extensions_mut().insert(Interrupted(reason));
                return Ok(response);
            }
        }
    };
    Ok(crate::support::record(&core, archive, req, next).await)
}

/// Срок ответа для сервера и сетевого рабочего места. Путь передаётся без строки запроса.
pub fn request_timeout(method: &Method, path: &str) -> Duration {
    time_limit(method, path, crate::REQUEST_TIMEOUT)
}

fn time_limit(method: &Method, path: &str, ordinary: Duration) -> Duration {
    use mw_core::documents::{RENDER_BUDGET, WORKER_STARTUP_LIMIT};

    let Some(path) = path.strip_prefix("/api/v1/") else {
        return ordinary;
    };
    let parts: Vec<_> = path.splitn(8, '/').collect();
    // Запись каждого следующего блока ограничена по времени в обработчике.
    // Сетевой клиент использует этот же срок ожидания ответа от главного компьютера.
    if method == Method::POST
        && matches!(parts.as_slice(), ["orders", id, "files"] if !id.is_empty())
    {
        return Duration::from_secs(24 * 60 * 60);
    }
    let render = matches!(
        (method, parts.as_slice()),
        (
            &Method::GET,
            ["orders", _, "documents", _]
                | ["orders", _, "checklist", "intake" | "outgoing", "document"]
                | ["documents", _]
                | ["stock", "racks", _, "stickers"]
                | ["stock", "racks", _, "cells", _, _, "sticker"]
        ) | (
            &Method::POST,
            ["documents", _, "batch"] | ["document-templates", _, "preview"]
        )
    );
    if render && !parts.contains(&"") {
        // Запуск, вся пачка, повтор стандартным шаблоном при отказе своего кода,
        // запас на остановку процесса и передачу результата.
        WORKER_STARTUP_LIMIT + RENDER_BUDGET * 2 + Duration::from_secs(5)
    } else {
        ordinary
    }
}

/// При превышении срока — 503 `timeout`. Две локальные проверки могут идти дольше.
pub(crate) fn with_timeout<S: Clone + Send + Sync + 'static>(
    router: Router<S>,
    limit: Duration,
    loopback: bool,
    silence: Duration,
) -> Router<S> {
    router.layer(from_fn(move |req: Request, next: Next| async move {
        if loopback
            && req.method() == Method::POST
            && matches!(
                req.uri().path(),
                UNTIMED_LEGACY_CHECK | UNTIMED_RESTORE_CHECK
            )
        {
            return next.run(req).await;
        }
        let (response, reason, deadline) = if buffered_upload(req.method(), req.uri().path()) {
            let (parts, body) = req.into_parts();
            let (body, progress) = crate::transfer::track(body);
            let work = next.run(Request::from_parts(parts, body));
            (
                crate::transfer::until_silent(&progress, silence, work).await,
                "Передача данных остановилась",
                silence,
            )
        } else {
            let deadline = time_limit(req.method(), req.uri().path(), limit);
            (
                tokio::time::timeout(deadline, next.run(req)).await.ok(),
                "Тайм-аут ожидания ответа",
                deadline,
            )
        };
        response.unwrap_or_else(|| {
            let mut response = ApiError::timed_out().into_response();
            response.extensions_mut().insert(Interrupted(format!(
                "{reason} · лимит {} мс",
                deadline.as_millis()
            )));
            response
        })
    }))
}

/// Проверка папки MyWork 2 без ограничения времени: она читает и разбирает всю старую базу и проверяет
/// каждый файл, на большой или медленной папке это дольше `REQUEST_TIMEOUT`. Маршрут только для сервера на
/// loopback и для того, у кого есть права импорта, и ничего не пишет.
pub(crate) const UNTIMED_LEGACY_CHECK: &str = "/api/v1/legacy-import/check";
/// Перед записью отметки восстановления читаются вся база и вложения для сверки SHA-256.
/// Только локальный сервер, с правами управления настройками и пользователями.
const UNTIMED_RESTORE_CHECK: &str = "/api/v1/backups/restore";

/// Имя хоста без порта и квадратных скобок, в нижнем регистре.
fn host_name(raw: &str) -> String {
    let name = match raw.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(""),
        None => raw.split(':').next().unwrap_or(""),
    };
    name.to_ascii_lowercase()
}

/// Защита от DNS rebinding: на loopback-сервере годятся только локальные имена.
pub(crate) async fn require_local_host(req: Request, next: Next) -> Response {
    let raw = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
        .or_else(|| req.uri().authority().map(|a| a.as_str().to_owned()));
    let allowed = raw
        .map(|r| matches!(host_name(&r).as_str(), "127.0.0.1" | "localhost" | "::1"))
        .unwrap_or(false);
    let local = req
        .extensions()
        .get::<ConnectInfo<std::net::SocketAddr>>()
        .is_some_and(|peer| peer.0.ip().to_canonical().is_loopback());
    // Подделанный заголовок никогда не расширяет доступ. Для настоящего прокси
    // оператор явно указывает его IP, сервер тогда всегда требует входа.
    let proxied = req.headers().keys().any(|name| {
        matches!(name.as_str(), "forwarded" | "x-real-ip" | "via")
            || name.as_str().starts_with("x-forwarded-")
    });
    if allowed && local && !proxied {
        next.run(req).await
    } else {
        ApiError::host_forbidden().into_response()
    }
}

/// Только маршруты загрузки файлов принимают `application/octet-stream`.
fn upload_route(method: &Method, path: &str) -> bool {
    if method == Method::PUT {
        return path == "/api/v1/settings/logo";
    }
    if method != Method::POST {
        return false;
    }
    if matches!(
        path,
        "/api/v1/mobile/photos"
            | "/api/v1/stock/load/read"
            | "/api/v1/diagnostics/import"
            | "/api/v1/labels/images"
            | "/api/v1/labels/measure"
    ) {
        return true;
    }
    [
        ("/api/v1/orders/", "/files"),
        ("/api/v1/orders/", "/attachments"),
        ("/api/v1/clients/", "/attachments"),
        ("/api/v1/intake-drafts/", "/attachments"),
        ("/api/v1/stock/", "/photos"),
    ]
    .iter()
    .filter_map(|(prefix, suffix)| path.strip_prefix(prefix)?.strip_suffix(suffix))
    .any(|id| !id.is_empty() && !id.contains('/'))
}

/// Рабочие файлы записываются по блокам и ограничивают ожидание в обработчике.
pub fn buffered_upload(method: &Method, path: &str) -> bool {
    upload_route(method, path) && !path.ends_with("/files")
}

/// Изменяющие методы принимают только JSON или байты на маршрутах загрузки,
/// чужая страница в браузере без разрешения CORS такой запрос не отправит.
pub(crate) async fn require_json_content_type(req: Request, next: Next) -> Response {
    let changing = matches!(
        *req.method(),
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    );
    if changing {
        let content_type = req
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .unwrap_or_default()
            .trim();
        if upload_route(req.method(), req.uri().path()) {
            if !content_type.eq_ignore_ascii_case("application/octet-stream") {
                return ApiError::octet_required().into_response();
            }
        } else if !content_type.eq_ignore_ascii_case("application/json") {
            return ApiError::json_required().into_response();
        }
    }
    next.run(req).await
}

/// Ставит `Cache-Control: no-store`, `X-Content-Type-Options: nosniff` и запрет показа
/// во фрейме чужого сайта (`X-Frame-Options` и `frame-ancestors` в `Content-Security-Policy`).
pub(crate) fn set_security_headers(headers: &mut HeaderMap) {
    // Отдача файлов задаёт свои `Cache-Control` и `Content-Security-Policy`: их не затираем.
    headers
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    headers.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers
        .entry(header::CONTENT_SECURITY_POLICY)
        .or_insert(HeaderValue::from_static("frame-ancestors 'none'"));
}

/// Заголовки безопасности у каждого ответа, прошедшего через слой.
/// Ответы-отказы внешних слоёв получают их в `ApiError::into_response`.
pub(crate) async fn security_headers(req: Request, next: Next) -> Response {
    let mut response = next.run(req).await;
    set_security_headers(response.headers_mut());
    response
}

/// Ответ на неизвестный путь.
pub(crate) async fn not_found_fallback() -> ApiError {
    ApiError::path_not_found()
}

/// Ответ на неподдерживаемый метод.
pub(crate) async fn method_not_allowed_fallback() -> ApiError {
    ApiError::method_not_allowed()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::routing::get;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[tokio::test]
    async fn compresses_only_large_text_responses_to_get() {
        for (method, mime, size, encoded) in [
            (Method::GET, "application/json", 1024, false),
            (Method::GET, "application/json", 1025, true),
            (Method::POST, "application/json", 2048, false),
            (Method::GET, "text/html; charset=utf-8", 2048, true),
            (Method::GET, "text/css", 2048, true),
            (Method::GET, "text/javascript", 2048, true),
            (Method::GET, "application/javascript", 2048, true),
            (Method::GET, "image/svg+xml", 2048, true),
            (Method::GET, "image/jpeg", 2048, false),
            (Method::GET, "application/pdf", 2048, false),
        ] {
            let router = Router::new().fallback(move || async move {
                ([(header::CONTENT_TYPE, mime)], vec![b'x'; size])
            });
            let app = compress(router);
            let request = Request::builder()
                .method(method.clone())
                .header(header::ACCEPT_ENCODING, "gzip")
                .body(Body::empty())
                .unwrap();
            let response = app.oneshot(request).await.unwrap();
            assert_eq!(
                response.headers().contains_key(header::CONTENT_ENCODING),
                encoded,
                "{method} {mime} {size}"
            );
        }
    }

    #[tokio::test]
    async fn uploads_are_limited_by_silence_not_by_total_time() {
        use futures::{StreamExt, stream};
        let app = with_timeout(
            Router::new()
                .fallback(|body: Body| async move { body.collect().await.unwrap().to_bytes() }),
            Duration::from_millis(20),
            false,
            Duration::from_millis(200),
        );
        let block = || Ok::<_, std::io::Error>("x");
        for (method, path, status) in [
            (Method::POST, "/api/v1/orders/3/attachments", 200),
            (Method::POST, "/api/v1/clients/3/attachments", 200),
            (Method::POST, "/api/v1/intake-drafts/k/attachments", 200),
            (Method::POST, "/api/v1/stock/3/photos", 200),
            (Method::POST, "/api/v1/mobile/photos", 200),
            (Method::POST, "/api/v1/stock/load/read", 200),
            (Method::POST, "/api/v1/diagnostics/import", 200),
            (Method::POST, "/api/v1/diagnostics/2/decision", 503),
            (Method::PUT, "/api/v1/settings/logo", 200),
            (Method::POST, "/api/v1/orders/3/attachments/x", 503),
        ] {
            let stream = stream::iter(0..6).then(move |_| async move {
                tokio::time::sleep(Duration::from_millis(60)).await;
                block()
            });
            let request = Request::builder()
                .method(method)
                .uri(path)
                .body(Body::from_stream(stream))
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status().as_u16(), status, "{path}");
            if status == 200 {
                assert_eq!(
                    response.into_body().collect().await.unwrap().to_bytes(),
                    "xxxxxx"
                );
            }
        }
        let paused = Body::from_stream(stream::iter([block()]).chain(stream::pending()));
        let request = Request::post("/api/v1/mobile/photos").body(paused).unwrap();
        let response = tokio::time::timeout(Duration::from_secs(3), app.oneshot(request))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(response.status(), 503);
        assert!(
            response
                .extensions()
                .get::<Interrupted>()
                .unwrap()
                .0
                .contains("Передача данных остановилась")
        );
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["code"], "timeout");
    }

    #[tokio::test]
    async fn journal_includes_handler_deadline_and_early_database_refusal() {
        for (_, db) in mw_db::testing::all_backends().await {
            let dir = tempfile::tempdir().unwrap();
            let core = mw_core::Core::open(db, std::sync::Arc::new(mw_core::SystemClock), "UTC")
                .await
                .unwrap()
                .with_attachments_dir(dir.path().to_owned());
            let archive = crate::support::archive(&core).unwrap();
            let routes = Router::new()
                .route(
                    "/api/v1/slow",
                    get(|| async { std::future::pending::<String>().await }),
                )
                .layer(axum::middleware::from_fn_with_state(
                    (core.clone(), Some(archive.clone())),
                    guard_database_access,
                ));
            let app = with_timeout(
                routes,
                Duration::from_millis(20),
                false,
                crate::transfer::TRANSFER_SILENCE,
            )
            .layer(axum::middleware::from_fn_with_state(
                core.clone(),
                request_log,
            ));
            for (busy, detail) in [(false, "20 мс"), (true, "замена базы")] {
                let _guard = busy.then(|| core.reserve_replacement().unwrap());
                let response = app
                    .clone()
                    .oneshot(Request::get("/api/v1/slow").body(Body::empty()).unwrap())
                    .await
                    .unwrap();
                assert_eq!(response.status(), 503);
                let id = response.headers()[crate::support::HEADER].to_str().unwrap();
                let rows = archive.read(core.now_utc().timestamp_millis()).unwrap();
                let matched: Vec<_> = rows.iter().filter(|r| r["request_id"] == id).collect();
                assert_eq!(matched.len(), 1, "{rows:?}");
                let message = matched[0]["message"].as_str().unwrap();
                for text in [detail, "GET /api/v1/slow", "503"] {
                    assert!(message.contains(text), "{message}");
                }
                assert_eq!(matched[0]["scope"], core.support_scope());
            }
        }
    }

    #[test]
    fn batch_deadline_covers_one_startup_and_two_whole_jobs() {
        assert_eq!(
            crate::request_timeout(&Method::POST, "/api/v1/documents/intake_act/batch"),
            Duration::from_secs(115)
        );
        assert_eq!(
            crate::request_timeout(&Method::GET, "/api/v1/orders/3"),
            Duration::from_secs(30)
        );
    }

    #[tokio::test]
    async fn only_render_requests_can_outlast_the_ordinary_deadline() {
        let slow = || async {
            tokio::time::sleep(Duration::from_millis(60)).await;
            "готово"
        };
        let app = with_timeout(
            Router::new().route("/{*path}", axum::routing::post(slow).get(slow)),
            Duration::from_millis(20),
            false,
            crate::transfer::TRANSFER_SILENCE,
        );
        for (method, path, status) in [
            (
                Method::GET,
                "/api/v1/orders/3/documents/intake_act?format=png",
                200,
            ),
            (
                Method::GET,
                "/api/v1/orders/3/checklist/intake/document?format=png",
                200,
            ),
            (
                Method::GET,
                "/api/v1/orders/3/checklist/outgoing/document",
                200,
            ),
            (
                Method::POST,
                "/api/v1/orders/3/checklist/intake/document",
                503,
            ),
            (Method::GET, "/api/v1/orders/3/checklist/intake", 503),
            (
                Method::GET,
                "/api/v1/orders/3/checklist/unknown/document",
                503,
            ),
            (Method::GET, "/api/v1/documents/intake_act", 200),
            (Method::POST, "/api/v1/documents/intake_act/batch", 200),
            (
                Method::POST,
                "/api/v1/document-templates/intake_act/preview",
                200,
            ),
            (Method::GET, "/api/v1/stock/racks/1/stickers", 200),
            (Method::GET, "/api/v1/stock/racks/1/cells/3/2/sticker", 200),
            (Method::GET, "/api/v1/documents/intake_act/batch", 503),
            (
                Method::POST,
                "/api/v1/document-templates/intake_act/block-code",
                503,
            ),
            (Method::GET, "/api/v1/orders/3", 503),
        ] {
            let request = Request::builder()
                .method(method)
                .uri(path)
                .body(Body::empty())
                .unwrap();
            let response = app.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status().as_u16(), status, "{path}");
        }
    }

    #[tokio::test]
    async fn slow_requests_answer_503_timeout() {
        let app = with_timeout(
            Router::new().route(
                "/",
                get(|| async {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    "поздно"
                }),
            ),
            Duration::from_millis(20),
            false,
            crate::transfer::TRANSFER_SILENCE,
        );
        let resp = app
            .oneshot(Request::get("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 503);
        assert_eq!(resp.headers()["cache-control"], "no-store");
        assert_eq!(resp.headers()["x-content-type-options"], "nosniff");
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["code"], "timeout");
    }

    #[tokio::test]
    async fn a_network_server_limits_every_request() {
        let slow = || async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            "готово"
        };
        let app = with_timeout(
            Router::new().route("/{*path}", axum::routing::post(slow)),
            Duration::from_millis(20),
            false,
            crate::transfer::TRANSFER_SILENCE,
        );
        for path in [UNTIMED_LEGACY_CHECK, UNTIMED_RESTORE_CHECK] {
            let response = app
                .clone()
                .oneshot(Request::post(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), 503, "{path}");
            let bytes = response.into_body().collect().await.unwrap().to_bytes();
            let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(body["code"], "timeout");
        }
    }

    #[tokio::test]
    async fn checking_a_legacy_folder_or_restore_is_not_limited_in_time() {
        let slow = || async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            "готово"
        };
        let app = with_timeout(
            Router::new()
                .route(UNTIMED_LEGACY_CHECK, axum::routing::post(slow).get(slow))
                .route(
                    "/api/v1/backups/restore",
                    axum::routing::post(slow).delete(slow),
                )
                .route("/api/v1/legacy-import", axum::routing::post(slow)),
            Duration::from_millis(20),
            true,
            crate::transfer::TRANSFER_SILENCE,
        );
        let status = |method: Method, path: &'static str| {
            let app = app.clone();
            async move {
                let request = Request::builder()
                    .method(method)
                    .uri(path)
                    .body(Body::empty())
                    .unwrap();
                app.oneshot(request).await.unwrap().status().as_u16()
            }
        };
        assert_eq!(status(Method::POST, UNTIMED_LEGACY_CHECK).await, 200);
        assert_eq!(status(Method::POST, "/api/v1/backups/restore").await, 200);
        // Только эти проверки и только POST. Отмена восстановления ограничена, как раньше.
        assert_eq!(status(Method::DELETE, "/api/v1/backups/restore").await, 503);
        assert_eq!(status(Method::GET, UNTIMED_LEGACY_CHECK).await, 503);
        assert_eq!(status(Method::POST, "/api/v1/legacy-import").await, 503);
    }

    #[test]
    fn both_local_checks_are_post_routes() {
        let api = crate::openapi();
        for path in [UNTIMED_LEGACY_CHECK, UNTIMED_RESTORE_CHECK] {
            let item = api.paths.paths.get(path).expect("маршрут проверки");
            assert!(item.post.is_some());
        }
    }

    #[test]
    fn host_names_are_normalized() {
        assert_eq!(host_name("LOCALHOST:1"), "localhost");
        assert_eq!(host_name("[::1]:8080"), "::1");
        assert_eq!(host_name("127.0.0.1"), "127.0.0.1");
    }
}
