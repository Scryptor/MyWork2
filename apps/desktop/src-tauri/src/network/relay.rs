//! У рабочего места нет своей базы. Интерфейс остаётся установленным на компьютере,
//! к закреплённому адресу уходят только запросы API, включая подписки WebSocket.
mod pool;

use axum::body::{Body, HttpBody, to_bytes};
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use hyper_util::rt::TokioIo;
use pool::{Client, Pool};
use std::net::SocketAddr;
use std::path::Path;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::time::timeout;

use super::{Peer, Transport, tls};

// Хост присылает ping каждые 30 с. Два пропущенных сигнала и запас на задержку сети.
const HOST_SILENCE: Duration = Duration::from_secs(75);
const ERROR: &str = "Нет ответа от мастерской. Проверьте соединение и включён ли хост";
pub(super) const INVALID: &str =
    "Нужен сервер MyWork с обязательным входом. Проверьте адрес и учётные записи на хосте";

fn copy(headers: &HeaderMap, names: &[&'static str]) -> HeaderMap {
    let mut result = HeaderMap::new();
    for &name in names {
        if let Some(value) = headers.get(name) {
            result.insert(name, value.clone());
        }
    }
    result
}

fn upgrade(headers: &mut HeaderMap) {
    headers.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
    headers.insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
}

fn accepts_gzip(value: &str) -> bool {
    let (encoding, parameter) = value.trim().split_once(';').unwrap_or((value, ""));
    if !encoding.trim().eq_ignore_ascii_case("gzip") {
        return false;
    }
    parameter.is_empty()
        || parameter
            .trim()
            .split_once('=')
            .is_some_and(|(key, value)| {
                key.trim().eq_ignore_ascii_case("q")
                    && value
                        .trim()
                        .parse::<f32>()
                        .is_ok_and(|q| q > 0.0 && q <= 1.0)
            })
}

pub(super) fn request_headers(req: &Request, websocket: bool) -> HeaderMap {
    let mut safe = copy(
        req.headers(),
        &[
            "authorization",
            "content-type",
            "content-length",
            "x-mw-request-id",
        ],
    );
    // Сведения о сервере реле само читает как JSON до передачи окну.
    if !websocket
        && req.method() == Method::GET
        && req.uri().path() != "/api/v1/server-info"
        && req
            .headers()
            .get_all(header::ACCEPT_ENCODING)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .any(accepts_gzip)
    {
        safe.insert(header::ACCEPT_ENCODING, HeaderValue::from_static("gzip"));
    }
    safe
}

/// Удалённый узел не определяет ни сценарии, ни перенаправления, ни cookies локального окна.
pub(super) fn response_headers(headers: &HeaderMap, ws: bool) -> HeaderMap {
    if ws {
        let mut safe = copy(headers, &["sec-websocket-accept", "sec-websocket-protocol"]);
        upgrade(&mut safe);
        return safe;
    }
    let mut safe = copy(
        headers,
        &[
            "date",
            "content-disposition",
            "retry-after",
            "x-mw-replayed",
            "x-mw-request-id",
            "x-mw-support-scope",
            "x-mw-support-error",
        ],
    );
    // У повторного заголовка нет однозначного владельца. Он не должен
    // выглядеть ни как первый верный номер, ни как старый сервер без номера.
    if headers
        .get_all("x-mw-support-scope")
        .iter()
        .nth(1)
        .is_some()
    {
        safe.insert("x-mw-support-scope", HeaderValue::from_static(""));
    }
    let mime = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .unwrap_or_default();
    let mime = match mime {
        "application/json" | "image/png" | "image/jpeg" | "image/gif" | "image/webp"
        | "image/bmp" | "application/pdf" => mime,
        _ => "application/octet-stream",
    };
    if let Ok(value) = HeaderValue::from_str(mime) {
        safe.insert(header::CONTENT_TYPE, value);
    }
    // Счётчик переносов относится к PDF. Повторные и составные значения отбрасываем.
    const SPLIT_ACTS: &str = "x-mw-split-acts";
    if mime == "application/pdf"
        && headers.get_all(header::CONTENT_TYPE).iter().count() == 1
        && headers.get_all(SPLIT_ACTS).iter().count() == 1
        && let Some(value) = headers.get(SPLIT_ACTS).and_then(|v| v.to_str().ok())
        && value.bytes().all(|b| b.is_ascii_digit())
        && let Ok(count) = value.parse::<u32>()
    {
        safe.insert(SPLIT_ACTS, count.into());
    }
    if headers.get_all(header::CONTENT_ENCODING).iter().count() == 1
        && headers
            .get(header::CONTENT_ENCODING)
            .is_some_and(|v| v == "gzip")
    {
        safe.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    }
    // У каждой мастерской своё хранилище окна. Срок кэша принимаем только
    // для разрешённых типов фото и при единственном ожидаемом заголовке.
    if mime.starts_with("image/")
        && headers.get_all(header::CONTENT_TYPE).iter().count() == 1
        && headers.get_all(header::CACHE_CONTROL).iter().count() == 1
        && let Some(cache) = headers.get(header::CACHE_CONTROL)
        && cache == mw_api::IMMUTABLE_ATTACHMENT_CACHE
    {
        safe.insert(header::CACHE_CONTROL, cache.clone());
    }
    safe.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'; sandbox"),
    );
    safe
}

/// Разрыв TCP после отключения питания может остаться незамеченным. Если
/// от хоста больше нет ни событий, ни ping, закрываем обе стороны. Интерфейс
/// получит close и сможет заново запросить билет и перечитать список.
pub(super) async fn bridge(
    local: impl AsyncRead + AsyncWrite + Unpin,
    upstream: impl AsyncRead + AsyncWrite + Unpin,
    silence: Duration,
) {
    let (mut client_read, mut client_write) = tokio::io::split(local);
    let (mut host_read, mut host_write) = tokio::io::split(upstream);
    let incoming = async {
        let mut buffer = [0; 8192];
        loop {
            let Ok(Ok(n)) = timeout(silence, host_read.read(&mut buffer)).await else {
                break;
            };
            if n == 0
                || !matches!(
                    timeout(silence, client_write.write_all(&buffer[..n])).await,
                    Ok(Ok(()))
                )
            {
                break;
            }
        }
    };
    tokio::select! {
        _ = tokio::io::copy(&mut client_read, &mut host_write) => {},
        _ = incoming => {},
    }
}

pub(super) async fn send(peer: &Peer, req: Request) -> Result<Response, String> {
    send_stream(peer, req, Source::Direct).await
}

enum Source {
    Direct,
    Inspected(Client),
    Workstation(Pool),
}

async fn connect(peer: &Peer) -> Result<Client, String> {
    match &peer.vps {
        Some(Transport::Private { install_id, tunnel }) => {
            let stream = tunnel.open(install_id).await.inspect_err(|error| {
                crate::support::network(
                    true,
                    format!(
                        "SSH {}:{} → 127.0.0.1:{} · {error}",
                        tunnel.proof.target.ip, tunnel.proof.target.port, tunnel.port
                    ),
                )
            })?;
            channel(peer, stream).await
        }
        Some(Transport::Public { root, .. }) => {
            channel(
                peer,
                tls::connect_root(&peer.address, root, &peer.pin).await?,
            )
            .await
        }
        None => channel(peer, tls::connect(&peer.address, &peer.pin).await?).await,
    }
}

struct HostBody {
    body: Body,
    reuse: Option<(Pool, Client)>,
    silence: Duration,
    waiting: Option<Pin<Box<tokio::time::Sleep>>>,
}

impl hyper::body::Body for HostBody {
    type Data = axum::body::Bytes;
    type Error = axum::Error;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<hyper::body::Frame<Self::Data>, Self::Error>>> {
        let this = self.get_mut();
        let frame = Pin::new(&mut this.body).poll_frame(cx);
        if frame.is_ready() {
            this.waiting = None;
            if matches!(frame, Poll::Ready(Some(Err(_)))) {
                this.reuse = None;
            } else if (matches!(frame, Poll::Ready(None)) || this.body.is_end_stream())
                && let Some((pool, client)) = this.reuse.take()
            {
                pool.put(client);
            }
            return frame;
        }
        // Пока окно не запросило следующий блок, медленное чтение простоем не считается.
        let timer = this
            .waiting
            .get_or_insert_with(|| Box::pin(tokio::time::sleep(this.silence)));
        if timer.as_mut().poll(cx).is_pending() {
            return Poll::Pending;
        }
        this.reuse = None;
        this.body = Body::empty();
        crate::support::network(
            true,
            format!(
                "Передача данных от мастерской остановилась · лимит {} мс",
                this.silence.as_millis()
            ),
        );
        Poll::Ready(Some(Err(axum::Error::new(std::io::Error::from(
            std::io::ErrorKind::TimedOut,
        )))))
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> hyper::body::SizeHint {
        self.body.size_hint()
    }
}

pub(super) fn limit_silence(body: Body, silence: Duration) -> Body {
    host_body(body, silence, None)
}

fn host_body(body: Body, silence: Duration, reuse: Option<(Pool, Client)>) -> Body {
    if body.is_end_stream() {
        if let Some((pool, client)) = reuse {
            pool.put(client);
        }
        return body;
    }
    Body::new(HostBody {
        body,
        reuse,
        silence,
        waiting: None,
    })
}

// Получив блок в буфер, ждём его доставки хосту и даём хосту время на ответ.
const UPLOAD_SILENCE: Duration = mw_api::transfer::TRANSFER_SILENCE
    .saturating_add(mw_api::REQUEST_TIMEOUT)
    .saturating_add(Duration::from_secs(5));

#[derive(Debug, PartialEq, Eq)]
enum Deadline {
    Total(Duration),
    Silence(Duration),
}

fn deadline(method: &Method, path: &str) -> Deadline {
    if mw_api::buffered_upload(method, path) {
        Deadline::Silence(UPLOAD_SILENCE)
    } else {
        Deadline::Total(mw_api::request_timeout(method, path) + Duration::from_secs(5))
    }
}

async fn channel(
    peer: &Peer,
    socket: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
) -> Result<Client, String> {
    let (client, connection) = hyper::client::conn::http1::handshake(TokioIo::new(socket))
        .await
        .map_err(|e| {
            crate::support::network(
                true,
                format!("HTTP {} · согласование протокола · {e}", peer.address),
            );
            ERROR
        })?;
    tokio::spawn(async move {
        let _ = connection.with_upgrades().await;
    });
    Ok(client)
}

type Reply =
    Result<hyper::Response<hyper::body::Incoming>, hyper::client::conn::TrySendError<Request>>;

async fn exchange(peer: &Peer, client: &mut Client, outgoing: Request) -> Result<Reply, String> {
    match deadline(outgoing.method(), outgoing.uri().path()) {
        Deadline::Total(limit) => timeout(limit, client.try_send_request(outgoing)).await.ok(),
        Deadline::Silence(limit) => {
            let (parts, body) = outgoing.into_parts();
            let (body, progress) = mw_api::transfer::track(body);
            let work = client.try_send_request(Request::from_parts(parts, body));
            mw_api::transfer::until_silent(&progress, limit, work).await
        }
    }
    .ok_or_else(|| {
        crate::support::network(
            true,
            format!("HTTP {} · превышен срок ответа", peer.address),
        );
        ERROR.to_owned()
    })
}

async fn send_stream(peer: &Peer, mut req: Request, source: Source) -> Result<Response, String> {
    let websocket = req
        .headers()
        .get(header::UPGRADE)
        .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"websocket"));
    let incoming = websocket.then(|| hyper::upgrade::on(&mut req));
    let mut headers = request_headers(&req, websocket);
    if websocket {
        headers.extend(copy(
            req.headers(),
            &[
                "sec-websocket-key",
                "sec-websocket-version",
                "sec-websocket-protocol",
            ],
        ));
        upgrade(&mut headers);
    }
    headers.insert(
        header::HOST,
        HeaderValue::from_str(&peer.address).map_err(|_| INVALID)?,
    );
    let path = req.uri().path_and_query().ok_or(INVALID)?.clone();
    let mut outgoing = Request::builder()
        .method(req.method())
        .uri(path.as_str())
        .body(req.into_body())
        .map_err(|_| INVALID)?;
    *outgoing.headers_mut() = headers;
    let (mut client, pool) = match source {
        Source::Inspected(client) => (client, None),
        Source::Workstation(pool) if !websocket => {
            let client = match pool.take().await {
                Some(client) => client,
                None => connect(peer).await?,
            };
            (client, Some(pool))
        }
        _ => (connect(peer).await?, None),
    };
    let (parts, body) = outgoing.into_parts();
    let read = (pool.is_some()
        && matches!(parts.method, Method::GET | Method::HEAD)
        && body.is_end_stream())
    .then(|| Request::from_parts(parts.clone(), Body::empty()));
    let response = exchange(peer, &mut client, Request::from_parts(parts, body)).await?;
    // Если hyper вернул запрос, отправка ещё не началась. После возможной
    // отправки разрешён ровно один повтор чтения, но никогда не записи.
    let mut response = match response {
        Err(mut error) if pool.is_some() => {
            if let Some(request) = error.take_message().or(read) {
                client = connect(peer).await?;
                exchange(peer, &mut client, request).await?
            } else {
                Err(error)
            }
        }
        result => result,
    }
    .map_err(|error| {
        crate::support::network(
            true,
            format!("HTTP {} · {}", peer.address, error.into_error()),
        );
        ERROR
    })?;
    let switching = response.status() == StatusCode::SWITCHING_PROTOCOLS;
    if switching {
        let from = incoming.ok_or(INVALID)?;
        let to = hyper::upgrade::on(&mut response);
        tokio::spawn(async move {
            if let Ok((from, to)) = tokio::try_join!(from, to) {
                bridge(TokioIo::new(from), TokioIo::new(to), HOST_SILENCE).await;
            }
        });
    } else if response.status().is_redirection() {
        return Err(INVALID.into());
    }
    *response.headers_mut() = response_headers(response.headers(), switching);
    Ok(response.map(|body| {
        let body = Body::new(body);
        if switching {
            body
        } else if let Some(pool) = pool {
            host_body(body, HOST_SILENCE, Some((pool, client)))
        } else {
            limit_silence(body, HOST_SILENCE)
        }
    }))
}

/// Проверяется после закрепления и при каждом открытии интерфейса. Запрещён автоматический
/// переход к базе без входа, в том числе если её восстановили из копии.
async fn check_info(peer: &Peer, response: Response) -> Result<Response, String> {
    checked_info(peer, response)
        .await
        .map(|(response, _)| response)
        .map_err(|(_, msg, _)| msg.into())
}

async fn checked_info(
    peer: &Peer,
    response: Response,
) -> Result<(Response, String), (&'static str, &'static str, Option<String>)> {
    if matches!(
        response.status(),
        StatusCode::BAD_GATEWAY | StatusCode::GATEWAY_TIMEOUT | StatusCode::SERVICE_UNAVAILABLE
    ) {
        return Err(("status", ERROR, None));
    }
    if response.status() != StatusCode::OK {
        return Err(("status", INVALID, None));
    }
    let (parts, body) = response.into_parts();
    let data = timeout(Duration::from_secs(6), to_bytes(body, 16384))
        .await
        .map_err(|_| ("timeout", ERROR, None))?
        .map_err(|_| ("body", INVALID, None))?;
    let info: mw_api::ServerInfo = serde_json::from_slice(&data).map_err(|e| {
        crate::support::network(
            true,
            format!("{} · /api/v1/server-info · ошибка JSON · {e}", peer.address),
        );
        ("json", INVALID, None)
    })?;
    if peer
        .vps
        .as_ref()
        .is_some_and(|v| info.vps_id.as_deref() != Some(v.id()))
        || info.app != "mw"
        || info.api_version != mw_api::API_VERSION
        || !info.auth_required
        || !info.has_users
    {
        crate::support::network(
            true,
            format!(
                "{} · проверка мастерской · ожидались mw, API {}, вход и пользователи, VPS {:?} · получены {:?}, API {}, вход {}, пользователи {}, VPS {:?}",
                peer.address,
                mw_api::API_VERSION,
                peer.vps.as_ref().map(Transport::id),
                info.app,
                info.api_version,
                info.auth_required,
                info.has_users,
                info.vps_id
            ),
        );
        return Err((
            "identity",
            INVALID,
            info.vps_id.filter(|v| crate::vps::valid_id(v)),
        ));
    }
    Ok((Response::from_parts(parts, Body::from(data)), info.version))
}

impl Peer {
    /// Используем те же проверки, что при входе сотрудника по приглашению.
    pub(crate) async fn check_public(&self) -> Result<(), crate::vps::Issue> {
        use crate::vps::Issue;
        use tls::FailedStep;
        let failure = |stage, code| Issue::client(stage, code, &self.address);
        let Some(Transport::Public { root, .. }) = &self.vps else {
            return Err(failure("tls", "invalid"));
        };
        let socket = tls::check_root(&self.address, root, &self.pin)
            .await
            .map_err(|step| match step {
                FailedStep::Tcp(std::io::ErrorKind::ConnectionRefused) => failure("tcp", "refused"),
                FailedStep::Timeout("TCP") | FailedStep::Tcp(std::io::ErrorKind::TimedOut) => {
                    failure("tcp", "timeout")
                }
                FailedStep::Tcp(_) => failure("tcp", "unreachable"),
                FailedStep::Timeout(_) => failure("tls", "timeout"),
                FailedStep::Expired => failure("tls", "expired"),
                FailedStep::Interrupted => failure("tls", "interrupted"),
                FailedStep::Rejected => failure("tls", "verify"),
                FailedStep::Invalid => failure("tls", "invalid"),
            })?;
        let request = Request::get("/api/v1/server-info")
            .body(Body::empty())
            .map_err(|_| failure("http", "request"))?;
        let response = timeout(Duration::from_secs(8), async {
            let client = channel(self, socket).await?;
            send_stream(self, request, Source::Inspected(client)).await
        })
        .await
        .map_err(|_| failure("http", "timeout"))?
        .map_err(|_| failure("http", "response"))?;
        let status = response.status();
        crate::support::network(
            !status.is_success(),
            format!(
                "HTTPS {} · GET /api/v1/server-info · HTTP {status}",
                self.address
            ),
        );
        checked_info(self, response)
            .await
            .map_err(|(code, _, actual)| {
                if code == "identity" {
                    let mut issue = failure("identity", "mismatch");
                    issue.expected = self.vps.as_ref().map(|v| v.id().to_owned());
                    issue.actual = actual;
                    return issue;
                }
                let mut issue = failure("http", code);
                issue.expected = Some("200".into());
                issue.actual = Some(status.as_u16().to_string());
                issue
            })?;
        Ok(())
    }
}

pub(super) async fn verify(peer: &Peer) -> Result<(), String> {
    verified_server(peer).await.map(|_| ())
}

pub(super) async fn verified_server(peer: &Peer) -> Result<(String, Option<HeaderValue>), String> {
    let request = Request::get("/api/v1/server-info")
        .body(Body::empty())
        .map_err(|_| INVALID)?;
    let response = send(peer, request).await?;
    let via = match &peer.vps {
        Some(Transport::Private { tunnel, .. }) => format!(
            "SSH {}:{} → 127.0.0.1:{}",
            tunnel.proof.target.ip, tunnel.proof.target.port, tunnel.port
        ),
        _ => format!("HTTPS {}", peer.address),
    };
    let status = response.status();
    let result = checked_info(peer, response)
        .await
        .map_err(|(_, message, _)| message.to_owned());
    crate::support::network(
        result.is_err(),
        format!(
            "{via} · GET /api/v1/server-info · HTTP {status} · {}",
            result
                .as_ref()
                .map(|_| "мастерская подтверждена")
                .unwrap_or_else(|e| e.as_str())
        ),
    );
    let (response, version) = result?;
    Ok((
        version,
        response.headers().get("x-mw-support-scope").cloned(),
    ))
}

async fn forward(peer: Peer, req: Request, pool: Pool) -> Response {
    let info = req.uri().path() == "/api/v1/server-info";
    let request_id = req
        .headers()
        .get("x-mw-request-id")
        .and_then(|v| v.to_str().ok())
        .filter(|id| crate::vps::valid_id(id))
        .map(str::to_owned);
    let diagnostics = req.uri().path() == "/api/v1/support/diagnostics";
    let trace = if diagnostics {
        None
    } else {
        request_id.as_deref()
    };
    // При недоступном сервере подтвердить права на архив невозможно.
    // Возвращаем клиенту только техническую причину его собственного запроса.
    let (result, details) = crate::support::capture(crate::support::connection(trace, async {
        let response = send_stream(&peer, req, Source::Workstation(pool)).await?;
        if info {
            check_info(&peer, response).await
        } else {
            Ok(response)
        }
    }))
    .await;
    match result {
        Ok(response) => {
            if let Some(profile) = peer.support_profile(response.headers()) {
                crate::support::observe_remote(&profile);
            }
            response
        }
        Err(mut message) => {
            if trace.is_some() && !details.is_empty() {
                message.push_str(" · ");
                message.push_str(&details);
            }
            let mut response = (
                StatusCode::BAD_GATEWAY,
                axum::Json(mw_api::ErrorBody {
                    code: mw_api::ErrorCode::Unavailable,
                    message,
                    fields: vec![],
                    current_version: None,
                    permission: None,
                    retry_after_secs: None,
                    diagnostics: vec![],
                }),
            )
                .into_response();
            if let Some(id) = request_id.and_then(|id| HeaderValue::from_str(&id).ok()) {
                response.headers_mut().insert("x-mw-request-id", id);
            }
            response
        }
    }
}

pub(crate) async fn serve(
    listener: TcpListener,
    ui_dir: &Path,
    peer: Peer,
    stop: oneshot::Receiver<()>,
    grace: Duration,
) -> Result<(), mw_server::ServerError> {
    let pool = Pool::default();
    let handler = axum::routing::any(move |req| forward(peer.clone(), req, pool.clone()));
    let router = mw_api::workstation_router(ui_dir, handler);
    let (signalled, on_signal) = oneshot::channel();
    let serving = axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        let _ = stop.await;
        let _ = signalled.send(());
    })
    .into_future();
    let deadline = async move {
        match on_signal.await {
            Ok(()) => tokio::time::sleep(grace).await,
            Err(_) => std::future::pending().await,
        }
    };
    tokio::select! {
        served = serving => served.map_err(|source| mw_server::ServerError::Io {
            context: "Не удалось запустить рабочее место".into(),
            source,
        }),
        () = deadline => {
            tracing::warn!("Запросы рабочего места не завершились за {} мс после сигнала остановки", grace.as_millis());
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    #[allow(clippy::unwrap_used)]
    async fn relay_only_recycles_fully_read_responses() {
        let pool = Pool::default();
        for finished in [false, true] {
            let (stream, _host) = tokio::io::duplex(128);
            let (client, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
                .await
                .unwrap();
            let task = tokio::spawn(connection);
            let response = host_body(Body::from("ok"), HOST_SILENCE, Some((pool.clone(), client)));
            if finished {
                assert_eq!(to_bytes(response, 8).await.unwrap(), "ok");
            } else {
                drop(response);
            }
            assert_eq!(pool.take().await.is_some(), finished);
            task.abort();
        }
    }

    #[test]
    fn relay_waits_for_uploads_by_silence() {
        assert_eq!(
            deadline(&Method::POST, "/api/v1/orders/3/attachments"),
            Deadline::Silence(Duration::from_secs(95))
        );
        assert_eq!(
            deadline(&Method::POST, "/api/v1/orders/3/files"),
            Deadline::Total(Duration::from_secs(24 * 3600 + 5))
        );
        assert_eq!(
            deadline(&Method::GET, "/api/v1/orders/3"),
            Deadline::Total(Duration::from_secs(35))
        );
        const {
            assert!(mw_api::transfer::TRANSFER_SILENCE.as_secs() < UPLOAD_SILENCE.as_secs());
            assert!(HOST_SILENCE.as_secs() < crate::order_file::FILE_SILENCE.as_secs());
        }
    }

    #[tokio::test]
    #[allow(clippy::unwrap_used)]
    async fn support_local_gateway_errors_keep_the_client_request_id() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let peer = Peer {
            address: listener.local_addr().unwrap().to_string(),
            pin: "A".repeat(64),
            vps: None,
        };
        drop(listener);
        let id = "ab".repeat(16);
        let req = Request::get("/api/v1/server-info")
            .header("x-mw-request-id", &id)
            .body(Body::empty())
            .unwrap();
        let address = peer.address.clone();
        let response = forward(peer, req, Pool::default()).await;
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(
            response
                .headers()
                .get("x-mw-request-id")
                .and_then(|v| v.to_str().ok()),
            Some(id.as_str())
        );
        let data = axum::body::to_bytes(response.into_body(), 8192)
            .await
            .unwrap();
        let text = std::str::from_utf8(&data).unwrap();
        assert!(text.contains("TCP") && text.contains(&address), "{text}");
    }
    #[test]
    fn support_remote_scope_depends_on_the_database_even_with_the_same_peer() {
        let peer = Peer {
            address: "127.0.0.1:8000".into(),
            pin: "a".repeat(64),
            vps: None,
        };
        let mut headers = HeaderMap::new();
        assert_eq!(peer.support_profile(&headers), None);
        headers.insert("x-mw-support-scope", HeaderValue::from_static("bad"));
        assert_eq!(peer.support_profile(&headers), None);
        headers.insert(
            "x-mw-support-scope",
            HeaderValue::from_static("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
        );
        let first = peer.support_profile(&headers).unwrap();
        headers.insert(
            "x-mw-support-scope",
            HeaderValue::from_static("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"),
        );
        assert_ne!(peer.support_profile(&headers).unwrap(), first);
    }

    #[test]
    fn split_acts_pdf_response_header() {
        let mut headers = HeaderMap::new();
        const COUNT: &str = "x-mw-split-acts";
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/pdf"),
        );
        headers.insert(COUNT, HeaderValue::from_static("1"));
        let filtered = response_headers(&headers, false);
        assert_eq!(filtered["x-mw-split-acts"], "1");
        assert!(!response_headers(&headers, true).contains_key(COUNT));

        headers.append(COUNT, HeaderValue::from_static("1"));
        assert!(!response_headers(&headers, false).contains_key(COUNT));
        for value in ["", "+1", "-1", "1.5", "1, 2", "4294967296"] {
            headers.insert(COUNT, HeaderValue::from_static(value));
            assert!(!response_headers(&headers, false).contains_key(COUNT));
        }
        headers.insert(COUNT, HeaderValue::from_static("0"));
        assert_eq!(response_headers(&headers, false)[COUNT], "0");
        headers.append(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        assert!(!response_headers(&headers, false).contains_key(COUNT));
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        assert!(!response_headers(&headers, false).contains_key(COUNT));
    }

    #[test]
    fn support_request_id_crosses_relay_without_copying_credentials() {
        let mut headers = HeaderMap::new();
        let id = HeaderValue::from_static("1234567890abcdef1234567890abcdef");
        headers.insert("x-mw-request-id", id.clone());
        headers.insert("x-mw-support-error", HeaderValue::from_static("1"));
        headers.insert("x-mw-support-scope", id.clone());
        headers.insert("cookie", HeaderValue::from_static("example=secret"));
        let response = response_headers(&headers, false);
        assert_eq!(
            response.get("x-mw-support-error"),
            Some(&HeaderValue::from_static("1"))
        );
        assert_eq!(response.get("x-mw-support-scope"), Some(&id));
        assert_eq!(response.get("x-mw-request-id"), Some(&id));
        assert!(!response.contains_key("cookie"));
        let mut req = Request::new(Body::empty());
        *req.headers_mut() = headers;
        let request = request_headers(&req, false);
        assert_eq!(request.get("x-mw-request-id"), Some(&id));
        assert!(!request.contains_key("cookie"));
    }
    #[tokio::test]
    async fn offline_gateway_is_recoverable_but_refused_access_and_another_id_are_not() {
        let peer = Peer {
            address: "192.0.2.3:8443".into(),
            pin: "AA".repeat(32),
            vps: Some(Transport::Public {
                install_id: "ab".repeat(16),
                root: vec![],
            }),
        };
        for code in [502, 503, 504, 401, 403, 200] {
            let Ok(response)=Response::builder().status(code).body(Body::from(serde_json::json!({
                "app":"mw","version":"0.1.6","api_version":1,"auth_required":true,"setup_required":false,
                "server_time":"2026-11-11T09:00:00","has_users":true,"vps_id":"cd".repeat(16)
            }).to_string())) else {panic!("не удалось собрать ответ")};
            let Err(error) = check_info(&peer, response).await else {
                panic!("сервер не должен пройти проверку")
            };
            assert_eq!(crate::network::identity_error(&error), code < 500);
        }
    }
}
