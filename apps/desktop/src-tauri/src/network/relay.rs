//! У рабочего места нет своей базы. Интерфейс остаётся установленным на компьютере,
//! к закреплённому адресу уходят только запросы API, включая подписки WebSocket.
use axum::body::{Body, to_bytes};
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use hyper_util::rt::TokioIo;
use std::net::SocketAddr;
use std::path::Path;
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
        ],
    );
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
    match &peer.vps {
        Some(Transport::Private { install_id, tunnel }) => {
            send_stream(peer, req, tunnel.open(install_id).await?).await
        }
        Some(Transport::Public { root, .. }) => {
            send_stream(
                peer,
                req,
                tls::connect_root(&peer.address, root, &peer.pin).await?,
            )
            .await
        }
        None => send_stream(peer, req, tls::connect(&peer.address, &peer.pin).await?).await,
    }
}

async fn send_stream(
    peer: &Peer,
    mut req: Request,
    socket: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
) -> Result<Response, String> {
    let (mut client, connection) = hyper::client::conn::http1::handshake(TokioIo::new(socket))
        .await
        .map_err(|_| ERROR)?;
    tokio::spawn(async move {
        let _ = connection.with_upgrades().await;
    });
    let websocket = req
        .headers()
        .get(header::UPGRADE)
        .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"websocket"));
    let incoming = websocket.then(|| hyper::upgrade::on(&mut req));
    let mut headers = copy(
        req.headers(),
        &["authorization", "content-type", "content-length"],
    );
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
    let mut response = timeout(
        mw_api::request_timeout(outgoing.method(), outgoing.uri().path()) + Duration::from_secs(5),
        client.send_request(outgoing),
    )
    .await
    .map_err(|_| ERROR)?
    .map_err(|_| ERROR)?;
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
    Ok(response.map(Body::new))
}

/// Проверяется после закрепления и при каждом открытии интерфейса. Запрещён автоматический
/// переход к базе без входа, в том числе если её восстановили из копии.
async fn check_info(peer: &Peer, response: Response) -> Result<Response, String> {
    if matches!(
        response.status(),
        StatusCode::BAD_GATEWAY | StatusCode::GATEWAY_TIMEOUT | StatusCode::SERVICE_UNAVAILABLE
    ) {
        return Err(ERROR.into());
    }
    if response.status() != StatusCode::OK {
        return Err(INVALID.into());
    }
    let (parts, body) = response.into_parts();
    let data = timeout(Duration::from_secs(6), to_bytes(body, 16384))
        .await
        .map_err(|_| ERROR)?
        .map_err(|_| INVALID)?;
    let info: mw_api::ServerInfo = serde_json::from_slice(&data).map_err(|_| INVALID)?;
    if peer
        .vps
        .as_ref()
        .is_some_and(|v| info.vps_id.as_deref() != Some(v.id()))
        || info.app != "mw"
        || info.api_version != mw_api::API_VERSION
        || !info.auth_required
        || !info.has_users
    {
        return Err(INVALID.into());
    }
    Ok(Response::from_parts(parts, Body::from(data)))
}

pub(super) async fn verify(peer: &Peer) -> Result<(), String> {
    let request = Request::get("/api/v1/server-info")
        .body(Body::empty())
        .map_err(|_| INVALID)?;
    check_info(peer, send(peer, request).await?).await?;
    Ok(())
}

async fn forward(peer: Peer, req: Request) -> Response {
    let info = req.uri().path() == "/api/v1/server-info";
    match async {
        let response = send(&peer, req).await?;
        if info {
            check_info(&peer, response).await
        } else {
            Ok(response)
        }
    }
    .await
    {
        Ok(response) => response,
        Err(message) => (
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
            .into_response(),
    }
}

pub(crate) async fn serve(
    listener: TcpListener,
    ui_dir: &Path,
    peer: Peer,
    stop: oneshot::Receiver<()>,
) -> Result<(), mw_server::ServerError> {
    let handler = axum::routing::any(move |req| forward(peer.clone(), req));
    let router = mw_api::workstation_router(ui_dir, handler);
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = stop.await;
    })
    .await
    .map_err(|source| mw_server::ServerError::Io {
        context: "Не удалось запустить рабочее место".into(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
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
