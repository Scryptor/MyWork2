//! Содержание макетов и разрешения передаём только в теле запроса или ответа.
//! У страниц печати и загруженных изображений нет публичных ссылок.
use super::headers::no_store;
use crate::{
    auth::CurrentActor,
    dto::VersionParam,
    error::ApiError,
    extract::{Json, Path, Query},
    state::AppState,
};
use axum::{
    body::Bytes,
    extract::{FromRequestParts, State, rejection::BytesRejection},
    http::{StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
};
use mw_core::{CoreError, VersionedId, labels::*};
use mw_domain::labels::LabelSpec;

#[derive(serde::Deserialize, ts_rs::TS, utoipa::ToSchema, utoipa::IntoParams)]
#[into_params(parameter_in=Query)]
#[serde(deny_unknown_fields)]
pub(crate) struct LabelIconSearch {
    #[ts(optional)]
    query: Option<String>,
    #[ts(optional)]
    offset: Option<u32>,
    #[ts(optional)]
    limit: Option<u32>,
}

#[derive(serde::Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct LabelSize {
    width_mm: f64,
    height_mm: f64,
}

#[derive(serde::Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct LabelPage {
    token: String,
    index: u32,
}

#[derive(serde::Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct LabelId {
    id: i64,
}

#[derive(serde::Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct LabelCancel {
    id: i64,
    reason: String,
}

#[derive(serde::Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct LabelResume {
    id: i64,
    #[schema(required = true)]
    proof: Option<String>,
}

#[derive(serde::Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct LabelChallenge {
    id: i64,
    purpose: LabelPurpose,
}

#[derive(serde::Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct LabelLocal {
    id: i64,
    proof: String,
}

#[derive(serde::Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct LabelPairRequest {
    id: i64,
    version: i64,
    #[serde(default)]
    system: bool,
}

#[derive(serde::Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct LabelPair {
    ticket: String,
    device_key: String,
}

#[derive(serde::Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct LabelTicket {
    ticket: String,
}

#[derive(serde::Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct LabelResult {
    claim: LabelClaim,
    outcome: LabelOutcome,
}

#[derive(serde::Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct LabelServiceResult {
    nonce: String,
    success: bool,
}

#[derive(serde::Deserialize, ts_rs::TS, utoipa::ToSchema, utoipa::IntoParams)]
#[into_params(parameter_in=Query)]
#[serde(deny_unknown_fields)]
pub(crate) struct LabelMeasure {
    id: i64,
    version: i64,
    rotate: u16,
}

pub(super) struct Executor(String);
impl FromRequestParts<AppState> for Executor {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, _: &AppState) -> Result<Self, ApiError> {
        let key = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|h| h.to_str().ok())
            .and_then(|v| v.strip_prefix("Label "))
            .filter(|v| v.len() == 64 && v.bytes().all(|c| c.is_ascii_hexdigit()))
            .ok_or(CoreError::Unauthenticated)?;
        Ok(Self(key.into()))
    }
}

/// Состояние раздела в этой мастерской.
#[utoipa::path(
    get,path="/api/v1/labels/state",tag="Этикетки",security(("bearer"=[])),
    responses((status=200,body=LabelState))
)]
pub(super) async fn label_state(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Response, ApiError> {
    let result = state.core.label_state(&actor).await?;
    Ok(no_store(Json(result).into_response()))
}

#[derive(serde::Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct LabelSwitch {
    enabled: bool,
}

/// Включить раздел или снять ожидающие задания и выключить раздел.
#[utoipa::path(
    put,path="/api/v1/labels/state",tag="Этикетки",security(("bearer"=[])),
    request_body=LabelSwitch,responses((status=200,body=LabelState))
)]
pub(super) async fn enable_labels(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<LabelSwitch>,
) -> Result<Response, ApiError> {
    let result = state.core.enable_labels(&actor, body.enabled).await?;
    Ok(no_store(Json(result).into_response()))
}

/// Встроенные формы, шрифты и размеры рулонов.
#[utoipa::path(
    get,path="/api/v1/labels/catalog",tag="Этикетки",security(("bearer"=[])),
    responses((status=200,body=LabelCatalog))
)]
pub(super) async fn label_catalog(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Response, ApiError> {
    let result = state.core.label_catalog(&actor).await?;
    Ok(no_store(Json(result).into_response()))
}

/// Найти иконки, включая пиктограммы мастерской.
#[utoipa::path(
    get,path="/api/v1/labels/icons",tag="Этикетки",security(("bearer"=[])),
    params(LabelIconSearch),responses((status=200,body=Vec<LabelIcon>))
)]
pub(super) async fn label_icons(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(body): Query<LabelIconSearch>,
) -> Result<Response, ApiError> {
    let result = state
        .core
        .label_icons(
            &actor,
            body.query.unwrap_or_default(),
            body.offset.unwrap_or_default(),
            body.limit.unwrap_or(48),
        )
        .await?;
    Ok(no_store(Json(result).into_response()))
}

/// Редактируемый пример со схемой в заданном размере.
#[utoipa::path(
    post,path="/api/v1/labels/example",tag="Этикетки",security(("bearer"=[])),
    request_body=LabelSize,responses((status=200,body=LabelSpec))
)]
pub(super) async fn label_example(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<LabelSize>,
) -> Result<Response, ApiError> {
    let result = state
        .core
        .label_example(&actor, body.width_mm, body.height_mm)
        .await?;
    Ok(no_store(Json(result).into_response()))
}

/// Проверить выбранные файлы Термопринта без записи в библиотеку.
#[utoipa::path(
    post,path="/api/v1/labels/import",tag="Этикетки",security(("bearer"=[])),
    request_body=LabelImportInput,responses((status=200,body=LabelImportReview))
)]
pub(super) async fn inspect_label_import(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<LabelImportInput>,
) -> Result<Response, ApiError> {
    let result = state.core.inspect_label_import(&actor, body).await?;
    Ok(no_store(Json(result).into_response()))
}

/// Личные и общие макеты.
#[utoipa::path(
    get,path="/api/v1/labels/templates",tag="Этикетки",security(("bearer"=[])),
    responses((status=200,body=Vec<LabelTemplate>))
)]
pub(super) async fn label_templates(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Response, ApiError> {
    let result = state.core.label_templates(&actor).await?;
    Ok(no_store(Json(result).into_response()))
}

/// Сохранить макет с проверкой версии.
#[utoipa::path(
    post,path="/api/v1/labels/templates",tag="Этикетки",security(("bearer"=[])),
    request_body=LabelTemplateEdit,responses((status=200,body=LabelTemplate))
)]
pub(super) async fn save_label_template(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<LabelTemplateEdit>,
) -> Result<Response, ApiError> {
    let result = state.core.save_label_template(&actor, body).await?;
    Ok(no_store(Json(result).into_response()))
}

/// Удалить макет.
#[utoipa::path(
    delete,path="/api/v1/labels/templates/{id}",tag="Этикетки",security(("bearer"=[])),
    params(("id"=i64,Path),VersionParam),responses((status=204))
)]
pub(super) async fn delete_label_template(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(v): Query<VersionParam>,
) -> Result<Response, ApiError> {
    state
        .core
        .delete_label_template(&actor, id, v.version)
        .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// Библиотека рулонов.
#[utoipa::path(
    get,path="/api/v1/labels/rolls",tag="Этикетки",security(("bearer"=[])),
    responses((status=200,body=Vec<LabelRoll>))
)]
pub(super) async fn label_rolls(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Response, ApiError> {
    let result = state.core.label_rolls(&actor).await?;
    Ok(no_store(Json(result).into_response()))
}

/// Сохранить параметры рулона в библиотеке.
#[utoipa::path(
    post,path="/api/v1/labels/rolls",tag="Этикетки",security(("bearer"=[])),
    request_body=LabelRollEdit,responses((status=200,body=LabelRoll))
)]
pub(super) async fn save_label_roll(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<LabelRollEdit>,
) -> Result<Response, ApiError> {
    let result = state.core.save_label_roll(&actor, body).await?;
    Ok(no_store(Json(result).into_response()))
}

/// Удалить рулон из библиотеки.
#[utoipa::path(
    delete,path="/api/v1/labels/rolls/{id}",tag="Этикетки",security(("bearer"=[])),
    params(("id"=i64,Path),VersionParam),responses((status=204))
)]
pub(super) async fn delete_label_roll(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(v): Query<VersionParam>,
) -> Result<Response, ApiError> {
    state.core.delete_label_roll(&actor, id, v.version).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// Загрузить PNG или JPEG до 10 МиБ.
#[utoipa::path(
    post,path="/api/v1/labels/images",tag="Этикетки",security(("bearer"=[])),
    request_body(content=Vec<u8>,content_type="application/octet-stream"),responses((status=200,body=LabelImage))
)]
pub(super) async fn upload_label_image(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, ApiError> {
    let result = state
        .core
        .upload_label_image(&actor, body?.to_vec())
        .await?;
    Ok(no_store(Json(result).into_response()))
}

/// Измерить поля по фотографии без её сохранения.
#[utoipa::path(
    post,path="/api/v1/labels/measure",tag="Этикетки",security(("bearer"=[])),
    params(LabelMeasure),request_body(content=Vec<u8>,content_type="application/octet-stream"),responses((status=200,body=Measurement))
)]
pub(super) async fn measure_label_photo(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<LabelMeasure>,
    body: Result<Bytes, BytesRejection>,
) -> Result<Response, ApiError> {
    let result = state
        .core
        .measure_label_photo(
            &actor,
            VersionedId {
                id: q.id,
                version: q.version,
            },
            q.rotate,
            body?.to_vec(),
        )
        .await?;
    Ok(no_store(Json(result).into_response()))
}

/// Загруженный рисунок по его идентификатору.
#[utoipa::path(
    get,path="/api/v1/labels/images/{id}",tag="Этикетки",security(("bearer"=[])),
    params(("id"=String,Path),),responses((status=200,body=Vec<u8>,content_type="image/png"))
)]
pub(super) async fn label_image_bytes(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    Ok(no_store(
        (
            [(header::CONTENT_TYPE, "image/png")],
            state.core.label_image_bytes(&actor, &id).await?,
        )
            .into_response(),
    ))
}

/// Отказаться от неиспользуемого рисунка.
#[utoipa::path(
    delete,path="/api/v1/labels/images/{id}",tag="Этикетки",security(("bearer"=[])),
    params(("id"=String,Path),),responses((status=204))
)]
pub(super) async fn discard_label_image(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<String>,
) -> Result<Response, ApiError> {
    state.core.discard_label_image(&actor, &id).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// Подготовить полное задание и показать первую этикетку.
#[utoipa::path(
    post,path="/api/v1/labels/preview",tag="Этикетки",security(("bearer"=[])),
    request_body=LabelRequest,responses((status=200,body=LabelPreview))
)]
pub(super) async fn preview_label(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<LabelRequest>,
) -> Result<Response, ApiError> {
    let result = state.core.preview_label(&actor, body).await?;
    Ok(no_store(Json(result).into_response()))
}

/// Показать другую страницу той же серии. Нумерация с нуля.
#[utoipa::path(
    post,path="/api/v1/labels/preview/page",tag="Этикетки",security(("bearer"=[])),
    request_body=LabelPage,responses((status=200,body=LabelPreview))
)]
pub(super) async fn label_preview_page(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<LabelPage>,
) -> Result<Response, ApiError> {
    let result = state
        .core
        .label_preview_page(&actor, &body.token, body.index)
        .await?;
    Ok(no_store(Json(result).into_response()))
}

/// Поставить подтверждённый вариант в очередь или вернуть прежний результат по ключу.
#[utoipa::path(
    post,path="/api/v1/labels/jobs",tag="Этикетки",security(("bearer"=[])),
    request_body=LabelSubmission,responses((status=200,body=LabelJob))
)]
pub(super) async fn submit_label(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<LabelSubmission>,
) -> Result<Response, ApiError> {
    let result = state.core.submit_label(&actor, body).await?;
    Ok(no_store(Json(result).into_response()))
}

/// Собственные активные и последние 300 завершённых заданий.
#[utoipa::path(
    get,path="/api/v1/labels/history",tag="Этикетки",security(("bearer"=[])),
    responses((status=200,body=Vec<LabelJob>))
)]
pub(super) async fn label_history(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Response, ApiError> {
    let result = state.core.label_history(&actor).await?;
    Ok(no_store(Json(result).into_response()))
}

/// Очистить свою историю завершённых заданий.
#[utoipa::path(
    delete,path="/api/v1/labels/history",tag="Этикетки",security(("bearer"=[])),
    responses((status=204))
)]
pub(super) async fn clear_label_history(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Response, ApiError> {
    state.core.clear_label_history(&actor).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// Вернуть запрос для нового просмотра с одной копией.
#[utoipa::path(
    post,path="/api/v1/labels/jobs/repeat",tag="Этикетки",security(("bearer"=[])),
    request_body=LabelId,responses((status=200,body=LabelRequest))
)]
pub(super) async fn repeat_label(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<LabelId>,
) -> Result<Response, ApiError> {
    let result = state.core.repeat_label(&actor, body.id).await?;
    Ok(no_store(Json(result).into_response()))
}

/// Снять задание до передачи. Ответственный указывает причину для чужого задания.
#[utoipa::path(
    post,path="/api/v1/labels/jobs/cancel",tag="Этикетки",security(("bearer"=[])),
    request_body=LabelCancel,responses((status=200,body=LabelJob))
)]
pub(super) async fn cancel_label_job(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<LabelCancel>,
) -> Result<Response, ApiError> {
    let result = state
        .core
        .cancel_label_job(&actor, body.id, &body.reason)
        .await?;
    Ok(no_store(Json(result).into_response()))
}

/// Продолжить своё задание после проверки готовности.
#[utoipa::path(
    post,path="/api/v1/labels/jobs/resume",tag="Этикетки",security(("bearer"=[])),
    request_body=LabelResume,responses((status=200,body=LabelJob))
)]
pub(super) async fn resume_label_job(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<LabelResume>,
) -> Result<Response, ApiError> {
    let result = state
        .core
        .resume_label_job(&actor, body.id, body.proof)
        .await?;
    Ok(no_store(Json(result).into_response()))
}

/// Очередь принтера без доступа к содержимому.
#[utoipa::path(
    post,path="/api/v1/labels/queue",tag="Этикетки",security(("bearer"=[])),
    request_body=LabelId,responses((status=200,body=Vec<LabelJob>))
)]
pub(super) async fn label_queue(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<LabelId>,
) -> Result<Response, ApiError> {
    let result = state.core.label_queue(&actor, body.id).await?;
    Ok(no_store(Json(result).into_response()))
}

/// Общие принтеры и устройства, доступные для управления.
#[utoipa::path(
    get,path="/api/v1/labels/printers",tag="Этикетки",security(("bearer"=[])),
    responses((status=200,body=Vec<LabelPrinter>))
)]
pub(super) async fn label_printers(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Response, ApiError> {
    let result = state.core.label_printers(&actor).await?;
    Ok(no_store(Json(result).into_response()))
}

/// Добавить устройство или изменить название и общий доступ.
#[utoipa::path(
    post,path="/api/v1/labels/printers",tag="Этикетки",security(("bearer"=[])),
    request_body=LabelPrinterEdit,responses((status=200,body=LabelPrinter))
)]
pub(super) async fn save_label_printer(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<LabelPrinterEdit>,
) -> Result<Response, ApiError> {
    let result = state.core.save_label_printer(&actor, body).await?;
    Ok(no_store(Json(result).into_response()))
}

/// Отключить принтер и снять ожидающие задания.
#[utoipa::path(
    delete,path="/api/v1/labels/printers/{id}",tag="Этикетки",security(("bearer"=[])),
    params(("id"=i64,Path),VersionParam),responses((status=204))
)]
pub(super) async fn delete_label_printer(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(v): Query<VersionParam>,
) -> Result<Response, ApiError> {
    state
        .core
        .delete_label_printer(&actor, id, v.version)
        .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// Запросить одноразовую привязку рабочего места.
#[utoipa::path(
    post,path="/api/v1/labels/pair",tag="Этикетки",security(("bearer"=[])),
    request_body=LabelPairRequest,responses((status=200,body=String,content_type="application/json"))
)]
pub(super) async fn label_pair_ticket(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<LabelPairRequest>,
) -> Result<Response, ApiError> {
    let printer = VersionedId {
        id: body.id,
        version: body.version,
    };
    let result = state
        .core
        .label_pair_ticket(&actor, printer, body.system)
        .await?;
    Ok(no_store(Json(result).into_response()))
}

/// Отозвать удостоверение рабочего места.
#[utoipa::path(
    post,path="/api/v1/labels/revoke",tag="Этикетки",security(("bearer"=[])),
    request_body=VersionedId,responses((status=200,body=LabelPrinter))
)]
pub(super) async fn revoke_label_executor(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<VersionedId>,
) -> Result<Response, ApiError> {
    let result = state.core.revoke_label_executor(&actor, body).await?;
    Ok(no_store(Json(result).into_response()))
}

/// Запросить разовое подтверждение на рабочем месте.
#[utoipa::path(
    post,path="/api/v1/labels/challenge",tag="Этикетки",security(("bearer"=[])),
    request_body=LabelChallenge,responses((status=200,body=String,content_type="application/json"))
)]
pub(super) async fn label_challenge(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<LabelChallenge>,
) -> Result<Response, ApiError> {
    let result = state
        .core
        .label_challenge(&actor, body.id, body.purpose)
        .await?;
    Ok(no_store(Json(result).into_response()))
}

/// Получить закрытый принтер по разовому подтверждению.
#[utoipa::path(
    post,path="/api/v1/labels/local",tag="Этикетки",security(("bearer"=[])),
    request_body=LabelLocal,responses((status=200,body=LabelPrinter))
)]
pub(super) async fn local_label_printer(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<LabelLocal>,
) -> Result<Response, ApiError> {
    let result = state
        .core
        .local_label_printer(&actor, body.id, &body.proof)
        .await?;
    Ok(no_store(Json(result).into_response()))
}

/// Подтвердить проверку ленты на месте после потери ответа.
#[utoipa::path(
    post,path="/api/v1/labels/inspect",tag="Этикетки",security(("bearer"=[])),
    request_body=LabelLocal,responses((status=200,body=LabelPrinter))
)]
pub(super) async fn confirm_label_inspection(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<LabelLocal>,
) -> Result<Response, ApiError> {
    let result = state
        .core
        .confirm_label_inspection(&actor, body.id, &body.proof)
        .await?;
    Ok(no_store(Json(result).into_response()))
}

/// Разрешить одну сервисную операцию на месте.
#[utoipa::path(
    post,path="/api/v1/labels/service",tag="Этикетки",security(("bearer"=[])),
    request_body=LabelServiceRequest,responses((status=200,body=String,content_type="application/json"))
)]
pub(super) async fn label_service_ticket(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(body): Json<LabelServiceRequest>,
) -> Result<Response, ApiError> {
    let result = state.core.label_service_ticket(&actor, body).await?;
    Ok(no_store(Json(result).into_response()))
}

/// Подтвердить привязку с новым удостоверением.
#[utoipa::path(
    post,path="/api/v1/labels/executor/pair",tag="Этикетки",security(("label_executor"=[])),
    request_body=LabelPair,responses((status=200,body=LabelPrinter))
)]
pub(super) async fn pair_label_executor(
    State(state): State<AppState>,
    Executor(key): Executor,
    Json(body): Json<LabelPair>,
) -> Result<Response, ApiError> {
    let result = state
        .core
        .pair_label_executor(&body.ticket, &body.device_key, &key)
        .await?;
    Ok(no_store(Json(result).into_response()))
}

/// Проверить привязку до обращения к оборудованию.
#[utoipa::path(
    post,path="/api/v1/labels/executor/enabled",tag="Этикетки",security(("label_executor"=[])),
    responses((status=200,body=bool,content_type="application/json"))
)]
pub(super) async fn label_executor_enabled(
    State(state): State<AppState>,
    Executor(key): Executor,
) -> Result<Response, ApiError> {
    let result = state.core.label_executor_enabled(&key).await?;
    Ok(no_store(Json(result).into_response()))
}

/// Сообщить состояние устройства.
#[utoipa::path(
    post,path="/api/v1/labels/executor/heartbeat",tag="Этикетки",security(("label_executor"=[])),
    request_body=LabelDeviceState,responses((status=200,body=LabelPrinter))
)]
pub(super) async fn label_heartbeat(
    State(state): State<AppState>,
    Executor(key): Executor,
    Json(body): Json<LabelDeviceState>,
) -> Result<Response, ApiError> {
    let result = state.core.label_heartbeat(&key, body).await?;
    Ok(no_store(Json(result).into_response()))
}

/// Подтвердить действие с привязанного компьютера.
#[utoipa::path(
    post,path="/api/v1/labels/executor/prove",tag="Этикетки",security(("label_executor"=[])),
    request_body=LabelTicket,responses((status=200,body=String,content_type="application/json"))
)]
pub(super) async fn prove_label_presence(
    State(state): State<AppState>,
    Executor(key): Executor,
    Json(body): Json<LabelTicket>,
) -> Result<Response, ApiError> {
    let result = state.core.prove_label_presence(&key, &body.ticket).await?;
    Ok(no_store(Json(result).into_response()))
}

/// Забрать первое задание своего принтера без разрешения отправки.
#[utoipa::path(
    post,path="/api/v1/labels/executor/reserve",tag="Этикетки",security(("label_executor"=[])),
    responses((status=200,body=Option<LabelWork>))
)]
pub(super) async fn reserve_label_job(
    State(state): State<AppState>,
    Executor(key): Executor,
) -> Result<Response, ApiError> {
    let result = state.core.reserve_label_job(&key).await?;
    Ok(no_store(Json(result).into_response()))
}

/// Однократно разрешить начало передачи.
#[utoipa::path(
    post,path="/api/v1/labels/executor/start",tag="Этикетки",security(("label_executor"=[])),
    request_body=LabelClaim,responses((status=204))
)]
pub(super) async fn start_label_job(
    State(state): State<AppState>,
    Executor(key): Executor,
    Json(body): Json<LabelClaim>,
) -> Result<Response, ApiError> {
    state.core.start_label_job(&key, &body).await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// Сообщить исход передачи.
#[utoipa::path(
    post,path="/api/v1/labels/executor/finish",tag="Этикетки",security(("label_executor"=[])),
    request_body=LabelResult,responses((status=204))
)]
pub(super) async fn finish_label_job(
    State(state): State<AppState>,
    Executor(key): Executor,
    Json(body): Json<LabelResult>,
) -> Result<Response, ApiError> {
    state
        .core
        .finish_label_job(&key, &body.claim, body.outcome)
        .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// Записать состояние перед сервисной командой.
#[utoipa::path(
    post,path="/api/v1/labels/executor/service",tag="Этикетки",security(("label_executor"=[])),
    request_body=LabelTicket,responses((status=200,body=LabelServiceWork))
)]
pub(super) async fn begin_label_service(
    State(state): State<AppState>,
    Executor(key): Executor,
    Json(body): Json<LabelTicket>,
) -> Result<Response, ApiError> {
    let result = state.core.begin_label_service(&key, &body.ticket).await?;
    Ok(no_store(Json(result).into_response()))
}

/// Подтвердить результат сервисной команды.
#[utoipa::path(
    post,path="/api/v1/labels/executor/confirm",tag="Этикетки",security(("label_executor"=[])),
    request_body=LabelServiceResult,responses((status=200,body=LabelPrinter))
)]
pub(super) async fn finish_label_service(
    State(state): State<AppState>,
    Executor(key): Executor,
    Json(body): Json<LabelServiceResult>,
) -> Result<Response, ApiError> {
    let result = state
        .core
        .finish_label_service(&key, &body.nonce, body.success)
        .await?;
    Ok(no_store(Json(result).into_response()))
}
