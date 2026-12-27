//! Документы заказа в PDF и PNG.

use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use mw_core::CoreError;
use mw_core::documents::{DocumentBatchRequest, DocumentBytes, DocumentOutput, DocumentRequest};
use mw_docs::{IntakeCopies, RenderOptions};
use mw_domain::documents::DocumentKind;
use mw_domain::pages::PageSelection;
use mw_domain::validation::FieldError;

use crate::auth::CurrentActor;
use crate::dto::{DocumentBatch, DocumentFormat, DocumentPages, DocumentQuery};
use crate::error::ApiError;
use crate::extract::{Json, Path, Query};
use crate::state::AppState;

use super::headers::{Disposition, no_store, with_disposition};

/// Разрешение растра PNG по умолчанию: хватает для предпросмотра на экране.
pub(super) const DEFAULT_PNG_DPI: u32 = 110;

/// Документ заказа: акт приёма или выдачи, гарантийный акт, наклейка (достаточно войти; права те же,
/// что у просмотра заказа). Пустой акт приёма и калибровка заказа не используют.
#[utoipa::path(
    get,
    path = "/api/v1/orders/{id}/documents/{kind}",
    tag = "Документы",
    security(("bearer" = [])),
    params(
        ("id" = i64, Path, description = "Номер заказа"),
        ("kind" = DocumentKind, Path, description = "Вид документа"),
        DocumentQuery
    ),
    responses(
        (status = 200, description = "PDF или, для `format=png`, страницы PNG", content(
            (Vec<u8> = "application/pdf"),
            (DocumentPages = "application/json")
        ), headers(("X-MW-Split-Acts" = u32, description = "В PDF — число актов с переносом экземпляров до выбора страниц")))
    )
)]
pub(super) async fn order_document(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path((id, kind)): Path<(i64, DocumentKind)>,
    Query(q): Query<DocumentQuery>,
) -> Result<Response, ApiError> {
    respond(&state, &actor, kind, Some(id), q).await
}

/// Документ без заказа: пустой акт приёма и калибровочная этикетка как есть, остальные виды —
/// образец на примерных данных и своих реквизитах (достаточно войти).
#[utoipa::path(
    get,
    path = "/api/v1/documents/{kind}",
    tag = "Документы",
    security(("bearer" = [])),
    params(
        ("kind" = DocumentKind, Path, description = "Вид документа"),
        DocumentQuery
    ),
    responses(
        (status = 200, description = "PDF или, для `format=png`, страницы PNG", content(
            (Vec<u8> = "application/pdf"),
            (DocumentPages = "application/json")
        ), headers(("X-MW-Split-Acts" = u32, description = "В PDF — число актов с переносом экземпляров до выбора страниц")))
    )
)]
pub(super) async fn sample_document(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(kind): Path<DocumentKind>,
    Query(q): Query<DocumentQuery>,
) -> Result<Response, ApiError> {
    respond(&state, &actor, kind, None, q).await
}

/// Документы нескольких заказов одним PDF (вид из заказа; не больше 100 заказов, 50 страниц на
/// заказ и 200 всего). Права те же, что у документа одного заказа.
#[utoipa::path(
    post,
    path = "/api/v1/documents/{kind}/batch",
    tag = "Документы",
    security(("bearer" = [])),
    params(("kind" = DocumentKind, Path, description = "Вид документа")),
    request_body = DocumentBatch,
    responses((status = 200, description = "PDF", content((Vec<u8> = "application/pdf")),
        headers(("X-MW-Split-Acts" = u32, description = "Число актов с переносом экземпляров в пачке"))))
)]
pub(super) async fn batch_document(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(kind): Path<DocumentKind>,
    Json(body): Json<DocumentBatch>,
) -> Result<Response, ApiError> {
    let options = render_options(
        (body.label_w_mm, body.label_h_mm),
        (body.offset_x_mm, body.offset_y_mm),
        body.printer_dpi,
    )?;
    // Число заказов в имени файла — после удаления повторов.
    let count = body
        .order_ids
        .iter()
        .collect::<std::collections::HashSet<_>>()
        .len();
    let request = DocumentBatchRequest {
        kind,
        order_ids: body.order_ids,
        options,
    };
    let file = state
        .core
        .export_documents(&actor, request)
        .await
        .map_err(|e| match e {
            CoreError::NotFound {
                entity: "заказ",
                id,
            } => ApiError::order_not_found(id),
            e => e.into(),
        })?;
    let DocumentBytes::Pdf(pdf) = file.bytes else {
        return Err(CoreError::Internal("пачка документов вернула не PDF".into()).into());
    };
    Ok(no_store(document_pdf(
        pdf,
        &format!("{}-{count}.pdf", file_base(kind)),
        file.split_acts,
    )))
}

async fn respond(
    state: &AppState,
    actor: &mw_core::Actor,
    kind: DocumentKind,
    order_id: Option<i64>,
    q: DocumentQuery,
) -> Result<Response, ApiError> {
    let ParsedQuery {
        options,
        pages,
        output,
        raster_dpi,
    } = parse_query(&q, order_id.map(|_| kind))?;
    let request = DocumentRequest {
        kind,
        order_id,
        sample: order_id.is_none() && kind.for_order(),
        options,
        draft: None,
        include_regions: false,
        terms_draft: None,
        pages,
    };
    let file = state.core.export_document(actor, request, output).await?;
    let response = match file.bytes {
        DocumentBytes::Pdf(pdf) => {
            let name = file_name(kind, order_id.filter(|_| kind.for_order()));
            document_pdf(pdf, &name, file.split_acts)
        }
        DocumentBytes::Png(_) => png_response(file, raster_dpi)?,
    };
    Ok(no_store(response))
}

/// Параметры запроса документа: отрисовка, страницы и вид выгрузки.
pub(super) struct ParsedQuery {
    pub(super) options: RenderOptions,
    pub(super) pages: Option<PageSelection>,
    pub(super) output: DocumentOutput,
    pub(super) raster_dpi: u32,
}

pub(super) fn parse_query(
    q: &DocumentQuery,
    order_kind: Option<DocumentKind>,
) -> Result<ParsedQuery, ApiError> {
    let format = q.format.unwrap_or_default();
    if format == DocumentFormat::Pdf && q.dpi.is_some() {
        return Err(ApiError::bad_request(
            "Параметр dpi задаёт разрешение растра и нужен только для формата png",
        ));
    }
    let mut options = render_options(
        (q.label_w_mm, q.label_h_mm),
        (q.offset_x_mm, q.offset_y_mm),
        q.printer_dpi,
    )?;
    options.intake_copies = match (order_kind, q.intake_copies) {
        (_, None) => None,
        (Some(DocumentKind::IntakeAct), Some(1)) => Some(IntakeCopies::Client),
        (Some(DocumentKind::IntakeAct), Some(2)) => Some(IntakeCopies::Both),
        _ => {
            return Err(CoreError::Validation(vec![FieldError::with_message(
                "intake_copies",
                "invalid",
                "Выберите 1 или 2 экземпляра только для акта приёма заказа",
            )])
            .into());
        }
    };
    let pages = q
        .pages
        .as_deref()
        .map(PageSelection::parse)
        .transpose()
        .map_err(|message| {
            CoreError::Validation(vec![FieldError::with_message("pages", "invalid", message)])
        })?;
    let raster_dpi = q.dpi.unwrap_or(DEFAULT_PNG_DPI);
    let output = match format {
        DocumentFormat::Pdf => DocumentOutput::Pdf,
        DocumentFormat::Png => DocumentOutput::Png { dpi: raster_dpi },
    };
    Ok(ParsedQuery {
        options,
        pages,
        output,
        raster_dpi,
    })
}

fn document_pdf(pdf: Vec<u8>, name: &str, split_acts: u32) -> Response {
    let mut response = pdf_response(pdf, name);
    response
        .headers_mut()
        .insert("x-mw-split-acts", split_acts.into());
    response
}

/// PDF с именем файла для показа в окне.
pub(super) fn pdf_response(pdf: Vec<u8>, name: &str) -> Response {
    with_disposition(
        ([(header::CONTENT_TYPE, "application/pdf")], pdf).into_response(),
        Disposition::Inline,
        name,
    )
}

/// Параметры отрисовки из запроса: размер наклейки — только парой.
pub(super) fn render_options(
    label_mm: (Option<f32>, Option<f32>),
    offset_mm: (Option<f32>, Option<f32>),
    printer_dpi: Option<u32>,
) -> Result<RenderOptions, ApiError> {
    let label_mm = match label_mm {
        (Some(w), Some(h)) => Some((w, h)),
        (None, None) => None,
        _ => {
            return Err(ApiError::bad_request(
                "Размер наклейки задаётся парой: укажите label_w_mm и label_h_mm вместе",
            ));
        }
    };
    Ok(RenderOptions {
        intake_copies: None,
        label_mm,
        offset_mm: (offset_mm.0.unwrap_or(0.0), offset_mm.1.unwrap_or(0.0)),
        dpi: printer_dpi,
    })
}

/// Страницы PNG как `DocumentPages` (base64).
pub(super) fn png_response(
    file: mw_core::documents::DocumentFile,
    dpi: u32,
) -> Result<Response, ApiError> {
    png_response_with_version(file, dpi, None)
}

fn png_response_with_version(
    file: mw_core::documents::DocumentFile,
    dpi: u32,
    checklist_version: Option<i64>,
) -> Result<Response, ApiError> {
    let DocumentBytes::Png(pages) = file.bytes else {
        return Err(CoreError::Internal("Превью вернуло не PNG".into()).into());
    };
    let engine = base64::engine::general_purpose::STANDARD;
    Ok(Json(DocumentPages {
        checklist_version,
        split_acts: file.split_acts,
        layout: file.layout,
        editor_pages: file.editor_pages,
        barcode_text_only: file.barcode_text_only,
        qr_min_size_mm: file.qr_min_size_mm,
        standard_fallback: file.standard_fallback,
        dpi,
        width_mm: file.page_size_mm.0 as f32,
        height_mm: file.page_size_mm.1 as f32,
        pages: pages.iter().map(|png| engine.encode(png)).collect(),
    })
    .into_response())
}

/// Основа имени файла: латиница и цифры, чтобы заголовок остался ASCII.
pub(super) fn file_base(kind: DocumentKind) -> &'static str {
    match kind {
        DocumentKind::IntakeAct => "akt-priema",
        DocumentKind::IssueAct => "akt-vydachi",
        DocumentKind::WarrantyIntakeAct => "akt-priema-garantiya",
        DocumentKind::WarrantyIssueAct => "akt-vydachi-garantiya",
        DocumentKind::BlankIntakeAct => "akt-priema-pustoj",
        DocumentKind::Sticker => "naklejka",
        DocumentKind::Calibration => "kalibrovka",
        DocumentKind::CellSticker => "naklejka-yachejki",
    }
}

/// Имя файла PDF.
fn file_name(kind: DocumentKind, order_number: Option<i64>) -> String {
    let base = file_base(kind);
    match order_number {
        Some(number) => format!("{base}-{number}.pdf"),
        None => format!("{base}.pdf"),
    }
}

/// Чек-лист заказа. Сводка помещается на один лист A4, фрагменты фото идут приложением.
#[utoipa::path(
    get,
    path = "/api/v1/orders/{id}/checklist/{stage}/document",
    tag = "Документы",
    security(("bearer" = [])),
    params(
        ("id" = i64, Path, description = "Номер заказа"),
        ("stage" = String, Path, description = "Этап проверки — intake при приёме, outgoing при выдаче"),
        DocumentQuery
    ),
    responses(
        (status = 200, description = "PDF или, для format=png, страницы PNG", content(
            (Vec<u8> = "application/pdf"),
            (DocumentPages = "application/json")
        )),
        (status = 404, description = "Нет заказа или сохранённого чек-листа на этом этапе"),
        (status = 409, description = "Версия заказа отличается от версии при предпросмотре", body = crate::ErrorBody)
    )
)]
pub(super) async fn checklist_document(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path((id, stage)): Path<(i64, String)>,
    Query(q): Query<DocumentQuery>,
) -> Result<Response, ApiError> {
    let outgoing = match stage.as_str() {
        "intake" => false,
        "outgoing" => true,
        _ => {
            return Err(ApiError::bad_request(
                "Укажите этап проверки intake или outgoing",
            ));
        }
    };
    let parsed = parse_query(&q, None)?;
    let (file, actual, version) = state
        .core
        .export_checklist(
            &actor,
            (id, q.checklist_version),
            outgoing,
            parsed.options,
            parsed.pages,
            parsed.output,
        )
        .await?;
    Ok(no_store(match actual {
        DocumentOutput::Pdf => {
            let DocumentBytes::Pdf(pdf) = file.bytes else {
                return Err(CoreError::Internal("Чек-лист вернул не PDF".into()).into());
            };
            pdf_response(pdf, &format!("checklist-{stage}-{id}.pdf"))
        }
        DocumentOutput::Png { dpi } => png_response_with_version(file, dpi, Some(version))?,
    }))
}
