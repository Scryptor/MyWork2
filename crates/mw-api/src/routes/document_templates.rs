//! Шаблоны печатных документов: правка, превью черновика, файл `.mwtemplate`.

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use mw_core::documents::{DocumentOutput, DocumentRequest};
use mw_core::{
    DocumentField, DocumentTemplate, DocumentTemplateInfo, DocumentTermsInfo, LegacyTemplate,
    TemplateSave,
};
use mw_domain::document_template::{Template, TemplateFile};
use mw_domain::documents::DocumentKind;

use super::documents::{DEFAULT_PNG_DPI, file_base, png_response, render_options};
use super::headers::{Disposition, no_store, with_disposition};
use crate::auth::CurrentActor;
use crate::dto::{
    BlockCode, BlockCodeRequest, DocumentFieldsQuery, DocumentPages, TemplatePreview,
};
use crate::error::ApiError;
use crate::extract::{Json, Path, Query};
use crate::state::AppState;

/// Типовой текст и использование общих условий в шаблонах (право «настройки»).
#[utoipa::path(
    get,
    path = "/api/v1/document-terms",
    tag = "Документы",
    security(("bearer" = [])),
    responses((status = 200, body = DocumentTermsInfo))
)]
pub(super) async fn document_terms(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Response, ApiError> {
    let info = state.core.document_terms(&actor).await?;
    Ok(no_store(Json(info).into_response()))
}

/// Виды документов, шаблоны которых можно менять (достаточно войти).
#[utoipa::path(
    get,
    path = "/api/v1/document-templates",
    tag = "Документы",
    security(("bearer" = [])),
    responses((status = 200, body = Vec<DocumentTemplateInfo>))
)]
pub(super) async fn list_templates(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Json<Vec<DocumentTemplateInfo>>, ApiError> {
    Ok(Json(state.core.list_document_templates(&actor).await?))
}

/// Шаблон вида со стандартным образцом (достаточно войти). Калибровка не редактируется: 422.
#[utoipa::path(
    get,
    path = "/api/v1/document-templates/{kind}",
    tag = "Документы",
    security(("bearer" = [])),
    params(("kind" = DocumentKind, Path, description = "Вид документа")),
    responses((status = 200, body = DocumentTemplate))
)]
pub(super) async fn get_template(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(kind): Path<DocumentKind>,
) -> Result<Json<DocumentTemplate>, ApiError> {
    Ok(Json(state.core.get_document_template(&actor, kind).await?))
}

/// Текст старого шаблона акта MyWork 2 с метками, заменёнными полями (достаточно войти). 404 —
/// у вида нет старого файла или импорта не было.
#[utoipa::path(
    get,
    path = "/api/v1/document-templates/{kind}/legacy",
    tag = "Документы",
    security(("bearer" = [])),
    params(("kind" = DocumentKind, Path, description = "Вид документа")),
    responses((status = 200, body = LegacyTemplate))
)]
pub(super) async fn legacy_template(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(kind): Path<DocumentKind>,
) -> Result<Json<LegacyTemplate>, ApiError> {
    state
        .core
        .legacy_document_template(&actor, kind)
        .await?
        .map(Json)
        .ok_or_else(ApiError::no_legacy_template)
}

/// Сохраняет шаблон по номеру правки (право «настройки»). Модель, равная стандартной, сбрасывает
/// шаблон. Устаревшая `version` — 409, неверная модель — 422 по полям.
#[utoipa::path(
    put,
    path = "/api/v1/document-templates/{kind}",
    tag = "Документы",
    security(("bearer" = [])),
    params(("kind" = DocumentKind, Path, description = "Вид документа")),
    request_body = TemplateSave,
    responses((status = 200, body = DocumentTemplate))
)]
pub(super) async fn save_template(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(kind): Path<DocumentKind>,
    Json(save): Json<TemplateSave>,
) -> Result<Json<DocumentTemplate>, ApiError> {
    Ok(Json(
        state
            .core
            .save_document_template(&actor, kind, save)
            .await?,
    ))
}

/// Превью черновика шаблона в PNG, без сохранения (право «настройки»). Без `order_id` — образец.
#[utoipa::path(
    post,
    path = "/api/v1/document-templates/{kind}/preview",
    tag = "Документы",
    security(("bearer" = [])),
    params(("kind" = DocumentKind, Path, description = "Вид документа")),
    request_body = TemplatePreview,
    responses((status = 200, body = DocumentPages))
)]
pub(super) async fn preview_template(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(kind): Path<DocumentKind>,
    Json(body): Json<TemplatePreview>,
) -> Result<Response, ApiError> {
    let options = render_options(
        (body.label_w_mm, body.label_h_mm),
        (body.offset_x_mm, body.offset_y_mm),
        body.printer_dpi,
    )?;
    let dpi = body.dpi.unwrap_or(DEFAULT_PNG_DPI);
    let request = DocumentRequest {
        kind,
        order_id: body.order_id,
        sample: body.order_id.is_none() && kind.for_order(),
        options,
        draft: Some(body.template),
        include_regions: body.include_regions,
        terms_draft: body.terms_draft,
        pages: None,
    };
    let file = state
        .core
        .export_document(&actor, request, DocumentOutput::Png { dpi })
        .await?;
    Ok(no_store(png_response(file, dpi)?))
}

/// Typst-код, который печатает то же, что блок шаблона (право «настройки»). Блок, который в код не
/// превратить, или путь мимо блока — 422 по полю `path`.
#[utoipa::path(
    post,
    path = "/api/v1/document-templates/{kind}/block-code",
    tag = "Документы",
    security(("bearer" = [])),
    params(("kind" = DocumentKind, Path, description = "Вид документа")),
    request_body = BlockCodeRequest,
    responses((status = 200, body = BlockCode))
)]
pub(super) async fn block_code(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(kind): Path<DocumentKind>,
    Json(body): Json<BlockCodeRequest>,
) -> Result<Json<BlockCode>, ApiError> {
    let code = state
        .core
        .document_block_code(&actor, kind, body.template, body.path)
        .await?;
    Ok(Json(BlockCode { code }))
}

/// Шаблон как файл `.mwtemplate` (достаточно войти).
#[utoipa::path(
    get,
    path = "/api/v1/document-templates/{kind}/file",
    tag = "Документы",
    security(("bearer" = [])),
    params(("kind" = DocumentKind, Path, description = "Вид документа")),
    responses((status = 200, description = "Файл шаблона (вложение)", content(
        (TemplateFile = "application/json")
    )))
)]
pub(super) async fn export_template_file(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(kind): Path<DocumentKind>,
) -> Result<Response, ApiError> {
    let template = state.core.get_document_template(&actor, kind).await?;
    let name = format!("{}.mwtemplate", file_base(kind));
    Ok(with_disposition(
        Json(TemplateFile::new(template.template)).into_response(),
        Disposition::Attachment,
        &name,
    ))
}

/// Разбирает файл `.mwtemplate` для вида и возвращает модель; ничего не сохраняет (право
/// «настройки»). Ошибки формата — 422 по полям.
#[utoipa::path(
    post,
    path = "/api/v1/document-templates/{kind}/file",
    tag = "Документы",
    security(("bearer" = [])),
    params(("kind" = DocumentKind, Path, description = "Вид документа")),
    request_body = TemplateFile,
    responses((status = 200, body = Template))
)]
pub(super) async fn import_template_file(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(kind): Path<DocumentKind>,
    Json(file): Json<serde_json::Value>,
) -> Result<Json<Template>, ApiError> {
    Ok(Json(
        state
            .core
            .import_document_template(&actor, kind, file)
            .await?,
    ))
}

/// Поля подстановки для меню «вставить поле» (достаточно войти); `kind` — поля этого вида.
#[utoipa::path(
    get,
    path = "/api/v1/document-fields",
    tag = "Документы",
    security(("bearer" = [])),
    params(DocumentFieldsQuery),
    responses((status = 200, body = Vec<DocumentField>))
)]
pub(super) async fn list_fields(
    State(state): State<AppState>,
    CurrentActor(_actor): CurrentActor,
    Query(q): Query<DocumentFieldsQuery>,
) -> Json<Vec<DocumentField>> {
    Json(state.core.document_fields(q.kind))
}
