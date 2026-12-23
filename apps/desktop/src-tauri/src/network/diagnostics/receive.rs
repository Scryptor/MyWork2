use super::{LocalAddress, Receiver};
use axum::{
    Json,
    body::Body,
    extract::{ConnectInfo, Request},
    http::{HeaderMap, StatusCode, Version, header},
    response::{IntoResponse, Response},
};
use mw_core::diagnostic_rejection;
use pcd::{
    Uuid,
    delivery::wire::{self, Failure, Offer, Proof, Rejection},
};
use std::{future::poll_fn, net::SocketAddr, pin::Pin, time::Duration};
use tokio::time::timeout;

fn reject(error: Rejection) -> Response {
    let code = match error {
        Rejection::Version => StatusCode::UNPROCESSABLE_ENTITY,
        Rejection::Intent | Rejection::Archive => StatusCode::BAD_REQUEST,
        Rejection::OrderConflict | Rejection::ContentConflict => StatusCode::CONFLICT,
        Rejection::Full => StatusCode::INSUFFICIENT_STORAGE,
        Rejection::Busy => StatusCode::TOO_MANY_REQUESTS,
        Rejection::Denied => StatusCode::FORBIDDEN,
        Rejection::Unknown => StatusCode::NOT_FOUND,
    };
    (code, Json(Failure { error })).into_response()
}

fn one<'a>(headers: &'a HeaderMap, name: &str) -> Result<&'a str, Rejection> {
    let mut values = headers.get_all(name).iter();
    let value = values.next().ok_or(Rejection::Intent)?;
    if values.next().is_some() {
        return Err(Rejection::Intent);
    }
    value.to_str().map_err(|_| Rejection::Intent)
}

fn check(request: &Request, authority: &str, upload: bool) -> Result<usize, Rejection> {
    let headers = request.headers();
    let uri = request.uri();
    if request.version() != Version::HTTP_11
        || uri.query().is_some()
        || uri.authority().is_some()
        || one(headers, "host")? != authority
        || headers.keys().any(|key| {
            !(matches!(
                key.as_str(),
                "host" | "connection" | "content-length" | "content-type"
            ) || upload && key == wire::GRANT_HEADER)
        })
    {
        return Err(Rejection::Denied);
    }
    let (mime, limit) = if upload {
        ("application/octet-stream", wire::MAX_UPLOAD)
    } else {
        ("application/json", wire::MAX_METADATA)
    };
    if one(headers, "content-type")? != mime {
        return Err(Rejection::Intent);
    }
    let length = one(headers, "content-length")?
        .parse::<usize>()
        .map_err(|_| Rejection::Intent)?;
    if !(1..=limit).contains(&length) {
        return Err(Rejection::Intent);
    }
    Ok(length)
}

/// Один ограниченный буфер до проверки и записи. Не собираем второй экземпляр архива.
async fn read(mut body: Body, length: usize) -> Result<Vec<u8>, Rejection> {
    let mut data = Vec::new();
    data.try_reserve_exact(length)
        .map_err(|_| Rejection::Busy)?;
    while let Some(frame) =
        poll_fn(|cx| hyper::body::Body::poll_frame(Pin::new(&mut body), cx)).await
    {
        let part = frame
            .map_err(|_| Rejection::Intent)?
            .into_data()
            .map_err(|_| Rejection::Intent)?;
        if part.len() > length - data.len() {
            return Err(Rejection::Intent);
        }
        data.extend_from_slice(&part);
    }
    if data.len() != length {
        return Err(Rejection::Intent);
    }
    Ok(data)
}

impl Receiver {
    pub(super) async fn answer(self, path: &str, request: Request) -> Response {
        let mut response = self.exchange(path, request).await.unwrap_or_else(reject);
        let headers = response.headers_mut();
        headers.insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("no-store"),
        );
        headers.insert(
            header::CONNECTION,
            header::HeaderValue::from_static("close"),
        );
        response
    }

    async fn exchange(&self, path: &str, request: Request) -> Result<Response, Rejection> {
        let exts = request.extensions();
        let &ConnectInfo(peer) = exts
            .get::<ConnectInfo<SocketAddr>>()
            .ok_or(Rejection::Denied)?;
        let &LocalAddress(local) = exts.get::<LocalAddress>().ok_or(Rejection::Denied)?;
        let now = self.core.now_utc();
        let (subnet, ip, cancel) = self.active(|state| {
            let ip = state.subnet.sender(local, peer).ok_or(Rejection::Denied)?;
            state.limits.charge(ip, now)?;
            Ok((state.subnet, ip, state.cancel.clone()))
        })?;
        let upload = path == wire::UPLOAD;
        let length = check(&request, &format!("{}:{}", subnet.ip, local.port()), upload)?;
        if !subnet.current() {
            cancel.cancel();
            return Err(Rejection::Denied);
        }
        let (slots, seconds) = if upload {
            let grant = one(request.headers(), wire::GRANT_HEADER)
                .ok()
                .and_then(|s| Uuid::parse_str(s).ok())
                .ok_or(Rejection::Denied)?;
            self.active(|state| {
                if cancel.is_cancelled() {
                    return Err(Rejection::Denied);
                }
                state.limits.take(ip, grant, self.core.now_utc())
            })?;
            (&self.uploads, 75)
        } else {
            (&self.small, 5)
        };
        let _slot = slots.try_acquire().map_err(|_| Rejection::Busy)?;
        let _access = self
            .core
            .try_hold_api_access()
            .map_err(|_| Rejection::Busy)?;
        let mut bytes = tokio::select! {
            biased;
            _=cancel.cancelled()=>return Err(Rejection::Denied),
            result=timeout(Duration::from_secs(seconds),read(request.into_body(),length))=>result.map_err(|_|Rejection::Busy)??,
        };
        if cancel.is_cancelled() || !subnet.current() {
            cancel.cancel();
            return Err(Rejection::Denied);
        }
        match path {
            wire::OFFER => {
                let offer: Offer =
                    serde_json::from_slice(&bytes).map_err(|_| Rejection::Version)?;
                if offer != Offer::current() {
                    return Err(Rejection::Version);
                }
                let grant = self.active(|state| {
                    if cancel.is_cancelled() {
                        return Err(Rejection::Denied);
                    }
                    state.limits.issue(ip, self.core.now_utc())
                })?;
                Ok(Json(grant).into_response())
            }
            wire::STATUS => {
                let proof: Proof =
                    serde_json::from_slice(&bytes).map_err(|_| Rejection::Unknown)?;
                if !proof.valid() {
                    return Err(Rejection::Unknown);
                }
                let reply = self
                    .core
                    .diagnostic_status(proof)
                    .await
                    .map_err(|e| diagnostic_rejection(&e))?;
                Ok(Json(reply).into_response())
            }
            wire::UPLOAD => {
                let (intent, archive) = wire::unpack(&bytes)?;
                let size = archive.len();
                bytes.copy_within(length - size.., 0);
                bytes.truncate(size);
                let reply = self
                    .core
                    .receive_diagnostic(intent, bytes)
                    .await
                    .map_err(|e| diagnostic_rejection(&e))?;
                Ok(Json(reply).into_response())
            }
            _ => Err(Rejection::Denied),
        }
    }
}
