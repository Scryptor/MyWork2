//! Рабочие папки. Передаём большие файлы частями, без промежуточного Vec на размер файла.

use super::headers::{self, Disposition};
use crate::{
    auth::{CurrentActor, bearer_token},
    dto::{DownloadQuery, WorkFileQuery},
    error::ApiError,
    extract::{Json, Path, Query},
    state::AppState,
};
use axum::{
    body::Body,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::Response,
};
use chrono::{DateTime, Utc};
use http_body_util::BodyExt;
use mw_core::{CoreError, attachments::OrderFile};
use std::{collections::HashMap, sync::Mutex, time::Duration};
use tokio_util::io::ReaderStream;
use uuid::Uuid;

/// Номера заказов клиента для дерева папок, от новых к старым.
#[utoipa::path(get,path="/api/v1/clients/{id}/folders",tag="Вложения",security(("bearer"=[])),
    params(("id"=i64,Path,description="Номер клиента")),
    responses((status=200,description="Заказы клиента",body=Vec<i64>)))]
pub(super) async fn client_folders(
    State(s): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
) -> Result<Json<Vec<i64>>, ApiError> {
    Ok(Json(s.core.client_folder_orders(&actor, id).await?))
}

/// Дерево рабочих файлов одного заказа, включая пустые подпапки.
#[utoipa::path(get,path="/api/v1/orders/{id}/files",tag="Вложения",security(("bearer"=[])),
    params(("id"=i64,Path,description="Номер заказа")),
    responses((status=200,description="Папки и файлы",body=Vec<OrderFile>)))]
pub(super) async fn files(
    State(s): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
) -> Result<Json<Vec<OrderFile>>, ApiError> {
    Ok(Json(s.core.order_files(&actor, id).await?))
}

/// Создать подпапку в уже существующей папке заказа.
#[utoipa::path(post,path="/api/v1/orders/{id}/folders",tag="Вложения",security(("bearer"=[])),
    params(("id"=i64,Path,description="Номер заказа"),WorkFileQuery),
    responses((status=201,description="Папка создана",body=OrderFile)))]
pub(super) async fn create_folder(
    State(s): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(q): Query<WorkFileQuery>,
) -> Result<(StatusCode, Json<OrderFile>), ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(s.core.create_order_directory(&actor, id, &q.name).await?),
    ))
}

/// Добавить оригинал в папку заказа без перекодирования. Занятое имя даёт 409.
#[utoipa::path(post,path="/api/v1/orders/{id}/files",tag="Вложения",security(("bearer"=[])),
    params(("id"=i64,Path,description="Номер заказа"),WorkFileQuery),
    request_body(content=Vec<u8>,content_type="application/octet-stream"),
    responses((status=201,description="Файл добавлен",body=OrderFile)))]
pub(super) async fn upload(
    State(s): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(q): Query<WorkFileQuery>,
    mut body: Body,
) -> Result<(StatusCode, Json<OrderFile>), ApiError> {
    let mut upload = s.core.start_order_file(&actor, id, &q.name).await?;
    while let Some(frame) = tokio::time::timeout(Duration::from_secs(60), body.frame())
        .await
        .map_err(|_| ApiError::timed_out())?
    {
        let frame = frame.map_err(|_| ApiError::bad_request("Передача файла прервана"))?;
        if let Some(data) = frame.data_ref() {
            upload.write(data).await?;
        }
    }
    Ok((
        StatusCode::CREATED,
        Json(s.core.finish_order_file(&actor, upload).await?),
    ))
}

/// Удалить один файл или пустую подпапку.
#[utoipa::path(delete,path="/api/v1/orders/{id}/files",tag="Вложения",security(("bearer"=[])),
    params(("id"=i64,Path,description="Номер заказа"),WorkFileQuery),
    responses((status=204,description="Файл или папка удалены")))]
pub(super) async fn remove(
    State(s): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(q): Query<WorkFileQuery>,
) -> Result<StatusCode, ApiError> {
    s.core.delete_order_file(&actor, id, &q.name).await?;
    Ok(StatusCode::NO_CONTENT)
}

struct Download {
    expires: DateTime<Utc>,
    token: Option<String>,
    order_id: i64,
    name: String,
}

/// Одноразовые ссылки только для выгрузки одного оригинала. Браузер пишет на диск
/// сам, даже когда файл не помещается в Blob. Токен сеанса в URL не попадает.
#[derive(Default)]
pub(crate) struct Downloads(Mutex<HashMap<String, Download>>);

#[utoipa::path(post,path="/api/v1/orders/{id}/download",tag="Вложения",security(("bearer"=[])),
    params(("id"=i64,Path,description="Номер заказа"),WorkFileQuery),
    responses((status=200,description="Одноразовый билет на 30 секунд",content_type="application/json",body=String)))]
pub(super) async fn prepare_download(
    State(s): State<AppState>,
    CurrentActor(actor): CurrentActor,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Query(q): Query<WorkFileQuery>,
) -> Result<Json<String>, ApiError> {
    s.core.read_order_file(&actor, id, &q.name).await?;
    let token = bearer_token(&headers)?.map(str::to_owned);
    let now = s.core.now_utc();
    let mut tickets = s.downloads.0.lock().unwrap_or_else(|e| e.into_inner());
    tickets.retain(|_, item| item.expires > now);
    if tickets.len() >= 1024 {
        return Err(CoreError::Unavailable("Слишком много ожидающих скачиваний").into());
    }
    let ticket = Uuid::new_v4().to_string();
    tickets.insert(
        ticket.clone(),
        Download {
            expires: now + chrono::Duration::seconds(30),
            token,
            order_id: id,
            name: q.name,
        },
    );
    Ok(Json(ticket))
}

/// Передать файл браузеру. Билет погашается до открытия файла, сеанс проверяется повторно.
#[utoipa::path(get,path="/api/v1/orders/{id}/download",tag="Вложения",
    params(("id"=i64,Path,description="Номер заказа"),DownloadQuery),
    responses((status=200,description="Оригинал файла",content_type="application/octet-stream",body=Vec<u8>)))]
pub(super) async fn download(
    State(s): State<AppState>,
    Path(id): Path<i64>,
    Query(q): Query<DownloadQuery>,
) -> Result<Response, ApiError> {
    let item = s
        .downloads
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&q.ticket)
        .filter(|v| v.order_id == id && v.expires > s.core.now_utc())
        .ok_or(CoreError::Unauthenticated)?;
    let actor = match item.token {
        Some(token) => s.core.authenticate(&token).await?,
        None if s.config.loopback() && s.core.is_open_mode().await? => {
            mw_core::Actor::unrestricted(crate::OPEN_MODE_ACTOR)
        }
        None => return Err(CoreError::Unauthenticated.into()),
    };
    let opened = s.core.read_order_file(&actor, id, &item.name).await?;
    let len = opened
        .metadata()
        .map_err(|_| ApiError::file_missing())?
        .len();
    let mut response = Response::new(Body::from_stream(ReaderStream::with_capacity(
        tokio::fs::File::from_std(opened),
        128 * 1024,
    )));
    let name = item.name.rsplit('/').next().unwrap_or_default();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&headers::content_disposition(
            Disposition::Attachment,
            name,
            None,
        ))
        .map_err(|_| ApiError::bad_request("Некорректное имя файла"))?,
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("sandbox; default-src 'none'; frame-ancestors 'none'"),
    );
    headers.insert(
        "cross-origin-resource-policy",
        HeaderValue::from_static("same-origin"),
    );
    Ok(headers::no_store(response))
}
