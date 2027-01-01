//! Печатные документы: данные из заказа, клиента и настроек и рендер в фоне.
//!
//! Значения полей (`mw_docs::fields`) собираются здесь как текст; в разметку Typst они не попадают —
//! генератор читает их из `data.json` внутри документа.

mod checklist;

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::time::Duration;

use chrono::{Datelike, NaiveDate};
use mw_db::entity::{client, order, service_point};
use mw_docs::fields::{LEGACY_LINKS, LINK_KEY_PREFIX, LINK_SAMPLES};
use mw_docs::{
    DocsError, DocumentData, FontSources, Job, JobBytes, JobLimits, JobOutput, JobResult,
    RenderOptions, RenderPool, WorkerLimits, sample_data, standard_template,
};
use mw_domain::act_terms::{TermsGroup, TermsValue};
use mw_domain::document_regions::EditorPage;
use mw_domain::document_template::{Layout, Template};
use mw_domain::documents::DocumentKind;
use mw_domain::money::{Money, doc_text, format_money_doc};
use mw_domain::pages::PageSelection;
use mw_domain::pattern::pattern_text;
use mw_domain::permission::Permission;
use mw_domain::settlement::SettlementKind;
use mw_domain::stock_place::cell_code;
use mw_domain::validation::FieldError;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use crate::core::CodeRenderer;
use crate::document_templates::PrintSource;
use crate::money_text::currency_symbol;
use crate::orders::{PaymentSums, device_line, payment_sums_by_order};
use crate::{Actor, AppSettings, Client, Core, CoreError, Order, OrderSettlement};

/// Сколько документов строится одновременно; остальные ждут своей очереди.
pub(crate) const MAX_CONCURRENT_RENDERS: usize = 2;

/// Допустимые размер наклейки (мм по стороне), смещение (мм по оси) и разрешение (точек на дюйм)
/// принтера и растра. Границы проверяет ядро, чтобы никакой вызывающий не заставил его строить
/// огромную страницу или растр.
const LABEL_MM: std::ops::RangeInclusive<f32> = 15.0..=200.0;
const OFFSET_MM: std::ops::RangeInclusive<f32> = -10.0..=10.0;
const RASTER_DPI: std::ops::RangeInclusive<u32> = 72..=600;
const PRINTER_DPI: std::ops::RangeInclusive<u32> = 72..=600;
/// Страниц в одном документе не больше: больше значит шаблон, который никто не печатает.
const MAX_PAGES: usize = 50;
/// Страниц во всей пачке заказов не больше.
const MAX_BATCH_PAGES: usize = 200;
/// Заказов в одной пачке не больше (после удаления повторов).
const MAX_BATCH_ORDERS: usize = 100;
/// Пикселей на одну страницу растра: A4 при 600 dpi (около 35 млн) проходит, 420 × 420 мм — нет.
const MAX_RASTER_PIXELS: f64 = 36_000_000.0;
/// Сколько может строиться одно задание рендера (документ или пачка) после запуска.
pub const RENDER_BUDGET: Duration = Duration::from_secs(25);
/// Сколько может компилироваться один документ шаблона со своим Typst-кодом: от отправки задания
/// процессу-рендереру или от готовности предыдущего документа пачки. Дольше — процесс убивается.
pub const CODE_DOCUMENT_LIMIT: Duration = Duration::from_secs(5);
/// Сколько может запускаться процесс-рендерер (книга шрифтов системы на медленном Windows); не
/// входит ни в [`CODE_DOCUMENT_LIMIT`], ни в [`RENDER_BUDGET`].
pub const WORKER_STARTUP_LIMIT: Duration = Duration::from_secs(60);
/// Ошибок своего кода в ответе не больше.
const MAX_CODE_DIAGNOSTICS: usize = 20;
/// Ответ, когда шаблон со своим кодом строить негде: процесс-рендерер не настроен или не запустился.
const NO_CODE_RENDERER: &str = "Документы со своим Typst-кодом сейчас не строятся";

/// Пул для своего Typst-кода с пределами ядра: `program` — программа, которая понимает аргумент
/// процесса-рендерера (`mw_docs::WORKER_ARG`); `fonts` — запасные шрифты, их каждый процесс собирает
/// сам при запуске.
pub fn code_render_pool(program: PathBuf, fonts: FontSources) -> RenderPool {
    RenderPool::new(
        program,
        fonts,
        WorkerLimits {
            startup: WORKER_STARTUP_LIMIT,
            per_document: CODE_DOCUMENT_LIMIT,
        },
    )
}

/// Пределы задания рендера ядра; `max_total_pages` — страниц во всём задании.
fn job_limits(max_total_pages: usize) -> JobLimits {
    JobLimits {
        max_pages: MAX_PAGES,
        max_total_pages,
        max_raster_pixels: MAX_RASTER_PIXELS,
        budget: RENDER_BUDGET,
    }
}

/// Ошибка рендера как ошибка ядра.
fn docs_error(e: DocsError, kind: DocumentKind) -> CoreError {
    let summary = docs_error_summary(&e);
    crate::support::render_failure(kind.as_str(), &summary);
    match e {
        DocsError::Dpi(_) => CoreError::Validation(vec![FieldError::new("dpi", "out_of_range")]),
        DocsError::TooManyPages(_) => {
            CoreError::Validation(vec![FieldError::new("template", "too_many_pages")])
        }
        DocsError::TooManyPixels => {
            CoreError::Validation(vec![FieldError::new("dpi", "too_many_pixels")])
        }
        DocsError::TooSlow => CoreError::Validation(vec![FieldError::new("documents", "too_slow")]),
        DocsError::Code(mut diagnostics) => {
            diagnostics.truncate(MAX_CODE_DIAGNOSTICS);
            CoreError::TemplateCode(diagnostics)
        }
        DocsError::CodeTimeout => {
            CoreError::Validation(vec![FieldError::new("template", "code_timeout")])
        }
        DocsError::WorkerCrashed => {
            CoreError::Validation(vec![FieldError::new("template", "code_crashed")])
        }
        DocsError::WorkerUnavailable(reason) => {
            tracing::error!(
                "документ «{}» не построен: процесс-рендерер недоступен: {reason}",
                kind.as_str()
            );
            CoreError::Unavailable(NO_CODE_RENDERER)
        }
        // Без общей ветки: новый вариант `DocsError` не соберётся, пока его здесь нет.
        // Тексты ошибок PDF и PNG могут нести значения из заказа — в ошибку не попадают.
        DocsError::Pdf(_) => CoreError::Internal(format!(
            "документ «{}» не построен: не собран PDF",
            kind.as_str()
        )),
        DocsError::Png(_) => CoreError::Internal(format!(
            "документ «{}» не построен: не собран PNG",
            kind.as_str()
        )),
        DocsError::QrIcon => CoreError::Validation(vec![FieldError::new("qr_icon", "unreadable")]),
        DocsError::NoPages => CoreError::Validation(vec![FieldError::new("pages", "out_of_range")]),
        DocsError::Compile(_) | DocsError::BadFileName(_) => CoreError::Internal(format!(
            "документ «{}» не построен: {summary}",
            kind.as_str()
        )),
    }
}

/// Почему задание рендера не построено.
#[derive(Debug)]
enum JobFailure {
    /// Сбой ограничителя рендера.
    Core(CoreError),
    /// Ошибка рендера.
    Docs(DocsError),
    /// Шаблон со своим Typst-кодом, а процесса-рендерера у ядра нет.
    NoCodeRenderer,
}

impl From<CoreError> for JobFailure {
    fn from(e: CoreError) -> Self {
        Self::Core(e)
    }
}

impl std::fmt::Display for JobFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&refusal_summary(self))
    }
}

impl JobFailure {
    /// Отказ своего кода шаблона с блоками кода (решение 7 плана): ошибки компиляции, предел
    /// документа, падение процесса, процесс недоступен или не настроен, а также PDF или PNG, которые
    /// не собрались: у typst-pdf есть ошибки только выгрузки (файл приложен дважды, ссылки), а превью
    /// в редакторе — PNG, и автор их не видит. Пределы страниц, пикселей и времени задания — не
    /// отказ кода.
    fn is_code_refusal(&self) -> bool {
        matches!(
            self,
            Self::NoCodeRenderer
                | Self::Docs(
                    DocsError::Code(_)
                        | DocsError::CodeTimeout
                        | DocsError::WorkerCrashed
                        | DocsError::WorkerUnavailable(_)
                        | DocsError::Pdf(_)
                        | DocsError::Png(_)
                )
        )
    }

    fn is_transient(&self) -> bool {
        matches!(
            self,
            Self::NoCodeRenderer
                | Self::Docs(
                    DocsError::CodeTimeout
                        | DocsError::WorkerCrashed
                        | DocsError::WorkerUnavailable(_)
                )
        )
    }

    /// Своему коду негде строиться: процесс-рендерер не настроен или не запустился. На пути печати
    /// это `error!`, как и у превью: иначе печать стандартным шаблоном прошла бы незамеченной.
    fn renderer_missing(&self) -> bool {
        matches!(
            self,
            Self::NoCodeRenderer | Self::Docs(DocsError::WorkerUnavailable(_))
        )
    }

    fn into_core(self, kind: DocumentKind) -> CoreError {
        match self {
            Self::Core(e) => e,
            Self::Docs(e) => docs_error(e, kind),
            Self::NoCodeRenderer => {
                crate::support::render_failure(kind.as_str(), Self::NoCodeRenderer);
                CoreError::Unavailable(NO_CODE_RENDERER)
            }
        }
    }
}

/// Отказ для журнала печати: без текстов ошибок Typst — в них может быть значение поля
/// (`#panic(v("client.name"))`) или строка любой длины. Ошибки своего кода — их число и места
/// (блок, строка, знак); остальное — вид отказа; причина недоступности процесса — наша, от пула.
fn refusal_summary(failure: &JobFailure) -> String {
    match failure {
        JobFailure::NoCodeRenderer => "процесс-рендерер не настроен".to_owned(),
        JobFailure::Core(_) => "сбой ограничителя рендера".to_owned(),
        JobFailure::Docs(error) => docs_error_summary(error),
    }
}

fn docs_error_summary(error: &DocsError) -> String {
    match error {
        DocsError::Code(diagnostics) => {
            let places: Vec<String> = diagnostics
                .iter()
                .map(|d| match &d.place {
                    Some(p) => {
                        let block: Vec<String> = p.block.iter().map(usize::to_string).collect();
                        format!(
                            "блок {}, строка {}, знак {}",
                            block.join("."),
                            p.line,
                            p.column
                        )
                    }
                    None => "без места".to_owned(),
                })
                .collect();
            format!(
                "ошибок в своём коде: {} ({})",
                diagnostics.len(),
                places.join("; ")
            )
        }
        DocsError::Compile(lines) => format!("не компилируется, ошибок: {}", lines.len()),
        DocsError::Pdf(lines) => format!("PDF не собран, ошибок: {}", lines.len()),
        DocsError::Png(_) => "PNG не собран".to_owned(),
        DocsError::BadFileName(_) => "неверное имя виртуального файла".to_owned(),
        // Тексты этих — свои, без данных; у `WorkerUnavailable` — причина от пула.
        DocsError::Dpi(_)
        | DocsError::TooManyPages(_)
        | DocsError::TooManyPixels
        | DocsError::TooSlow
        | DocsError::CodeTimeout
        | DocsError::WorkerCrashed
        | DocsError::WorkerUnavailable(_)
        | DocsError::QrIcon
        | DocsError::NoPages => error.to_string(),
    }
}

/// Размер наклейки, смещение и DPI принтера в границах; поля названы как параметры запроса API.
fn check_options(options: &RenderOptions) -> Result<(), CoreError> {
    let mut errors = Vec::new();
    let mut check = |field: &str, ok: bool| {
        if !ok {
            errors.push(FieldError::new(field, "out_of_range"));
        }
    };
    if let Some((w, h)) = options.label_mm {
        check("label_w_mm", LABEL_MM.contains(&w));
        check("label_h_mm", LABEL_MM.contains(&h));
    }
    check("offset_x_mm", OFFSET_MM.contains(&options.offset_mm.0));
    check("offset_y_mm", OFFSET_MM.contains(&options.offset_mm.1));
    if let Some(dpi) = options.dpi {
        check("printer_dpi", PRINTER_DPI.contains(&dpi));
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(CoreError::Validation(errors))
    }
}

/// Локальная подмена одного договора на время предпросмотра.
#[derive(Clone, PartialEq, Eq, serde::Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TermsDraft {
    pub group: TermsGroup,
    pub value: TermsValue,
}

impl std::fmt::Debug for TermsDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TermsDraft")
            .field("group", &self.group)
            .field("formatted", &self.value.formatted)
            .finish_non_exhaustive()
    }
}

impl TermsDraft {
    fn apply(self, data: &mut DocumentData) {
        let (key, formatted) = match self.group {
            TermsGroup::Intake => ("firm.intake_terms", &mut data.intake_terms_formatted),
            TermsGroup::Issue => ("firm.issue_terms", &mut data.issue_terms_formatted),
        };
        // Та же подготовка текста, что в firm_values и format_fields при печати.
        let mut text = plain_text(&self.value.text);
        if let Cow::Owned(converted) = doc_text(&text) {
            text = converted;
        }
        data.values.insert(key.to_owned(), text);
        *formatted = self.value.formatted;
    }
}

/// Что напечатать.
#[derive(Debug, Clone, PartialEq)]
pub struct DocumentRequest {
    pub kind: DocumentKind,
    /// Заказ, из которого печатается документ ([`DocumentKind::for_order`]); у пустого акта приёма
    /// и калибровки не учитывается.
    pub order_id: Option<i64>,
    /// Образец — для видов из заказа без `order_id`: заказ, клиент и дата — примеры
    /// (`mw_docs::sample_data`), фирма и точка — из настроек, где они заданы.
    pub sample: bool,
    /// Размер наклейки, смещение и DPI принтера — как пришли.
    pub options: RenderOptions,
    /// Несохранённый шаблон для предпросмотра в редакторе; нужен `SettingsManage`. Без него — сохранённый
    /// шаблон предприятия, а при его отсутствии стандартный.
    pub draft: Option<Template>,
    /// Области для редактора. Только вместе с черновиком и всеми страницами PNG.
    pub include_regions: bool,
    /// Несохранённые условия одной группы, независимо от вида бланка.
    pub terms_draft: Option<TermsDraft>,
    /// Какие страницы выгрузить; `None` — все. Страницы, которой нет в документе, —
    /// `pages`/`out_of_range`.
    pub pages: Option<PageSelection>,
}

/// Какие наклейки склада напечатать.
#[derive(Debug, Clone, PartialEq)]
pub struct CellStickerRequest {
    /// Шкаф.
    pub rack_id: i64,
    /// Одна ячейка (полка, ячейка); `None` — наклейка шкафа и затем всех его ячеек.
    pub cell: Option<(i32, i32)>,
    /// Размер наклейки, смещение и DPI принтера — как пришли.
    pub options: RenderOptions,
    /// Какие страницы выгрузить; `None` — все.
    pub pages: Option<PageSelection>,
}

/// Документ одним PDF на несколько заказов.
#[derive(Debug, Clone, PartialEq)]
pub struct DocumentBatchRequest {
    /// Вид из заказа ([`DocumentKind::for_order`]).
    pub kind: DocumentKind,
    /// Номера заказов; повторы убираются с сохранением порядка.
    pub order_ids: Vec<i64>,
    /// Размер наклейки, смещение и DPI принтера — как пришли.
    pub options: RenderOptions,
}

/// В каком виде выгрузить документ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentOutput {
    Pdf,
    /// Страницы PNG с разрешением `dpi` (растр для печати или предпросмотра).
    Png {
        dpi: u32,
    },
}

impl From<DocumentOutput> for JobOutput {
    fn from(output: DocumentOutput) -> Self {
        match output {
            DocumentOutput::Pdf => Self::Pdf,
            DocumentOutput::Png { dpi } => Self::Png { dpi },
        }
    }
}

/// Готовый документ: PDF или PNG по странице.
#[derive(Clone, PartialEq, Eq)]
pub enum DocumentBytes {
    Pdf(Vec<u8>),
    Png(Vec<Vec<u8>>),
}

/// В отладочном выводе — размеры, а не байты.
impl std::fmt::Debug for DocumentBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pdf(pdf) => write!(f, "Pdf({} байт)", pdf.len()),
            Self::Png(pages) => {
                let sizes: Vec<usize> = pages.iter().map(Vec::len).collect();
                write!(f, "Png({sizes:?} байт)")
            }
        }
    }
}

/// Выгруженный документ.
#[derive(Debug, Clone, PartialEq)]
pub struct DocumentFile {
    /// Раскладка фактически напечатанного шаблона, включая замену на стандартный.
    pub layout: Layout,
    /// Размер первой страницы, мм (ширина, высота).
    pub page_size_mm: (f64, f64),
    pub page_count: usize,
    /// Акты с двумя экземплярами рядом, занявшие больше листа до отбора страниц.
    pub split_acts: u32,
    pub bytes: DocumentBytes,
    /// Области в порядке изображений PNG, только по запросу редактора.
    pub editor_pages: Option<Vec<EditorPage>>,
    /// Штрихкод не поместился, на его месте напечатан текст.
    pub barcode_text_only: bool,
    /// Рекомендуемая сторона слишком мелкого QR-кода на выбранных наклейках, мм.
    pub qr_min_size_mm: Option<u16>,
    /// Сохранённый шаблон оказался непригоден, документ построен по стандартному.
    pub standard_fallback: bool,
}

impl DocumentFile {
    fn from_job(result: JobResult, layout: Layout) -> Self {
        Self {
            layout,
            page_size_mm: result.page_size_mm,
            page_count: result.page_count,
            split_acts: result.split_acts,
            editor_pages: result.editor_pages,
            barcode_text_only: result.barcode_text_only,
            qr_min_size_mm: result.qr_min_size_mm,
            standard_fallback: false,
            bytes: match result.bytes {
                JobBytes::Pdf(pdf) => DocumentBytes::Pdf(pdf),
                JobBytes::Png(pages) => DocumentBytes::Png(pages),
            },
        }
    }
}

impl Core {
    /// Документ в PDF или PNG. API документов зовёт только этот метод: рендер и выгрузка в байты
    /// идут одним заданием ([`mw_docs::run_job`]) под ограничителем рендера (растр A4 тяжелее самой
    /// компиляции). Данные и проверки — те же, что у `Core::render_document` (он только для
    /// тестов). Неверный `dpi` у PNG — ошибка проверки поля `dpi`; дольше [`RENDER_BUDGET`] —
    /// `documents`/`too_slow`. С `pages` в файле только выбранные страницы (`page_count` — их
    /// число); страницы нет в документе — `pages`/`out_of_range`.
    ///
    /// Шаблон со своим Typst-кодом строится процессом-рендерером. Превью черновика показывает отказ
    /// своего кода: ошибки компиляции — [`CoreError::TemplateCode`], документ дольше
    /// [`CODE_DOCUMENT_LIMIT`] — `template`/`code_timeout`, процесс упал — `template`/`code_crashed`,
    /// процесса нет — [`CoreError::Unavailable`]. Сохранённый шаблон при отказе своего кода
    /// печатается стандартным.
    pub async fn export_document(
        &self,
        actor: &Actor,
        req: DocumentRequest,
        output: DocumentOutput,
    ) -> Result<DocumentFile, CoreError> {
        if let DocumentOutput::Png { dpi } = output
            && !RASTER_DPI.contains(&dpi)
        {
            return Err(CoreError::Validation(vec![FieldError::new(
                "dpi",
                "out_of_range",
            )]));
        }
        if req.draft.is_none()
            || req.pages.is_some()
            || !matches!(output, DocumentOutput::Png { .. })
        {
            let mut errors = Vec::new();
            if req.include_regions {
                errors.push(FieldError::new("include_regions", "not_allowed"));
            }
            if req.terms_draft.is_some() {
                errors.push(FieldError::new("terms_draft", "not_allowed"));
            }
            if !errors.is_empty() {
                return Err(CoreError::Validation(errors));
            }
        }
        let settings = self.settings();
        let ((template, source), mut data) = self.prepared(actor, &req, &settings).await?;
        if let Some(terms) = req.terms_draft {
            terms.apply(&mut data);
        }
        let job = Job {
            template,
            link_icons: link_icons(settings),
            options: req.options,
            logo: data.logo.take(),
            docs: vec![data],
            output: output.into(),
            include_regions: req.include_regions,
            limits: job_limits(MAX_PAGES),
            pages: req.pages.clone(),
        };
        self.print_job(job, source).await
    }

    /// Документы нескольких заказов одним PDF, по заказу подряд. Вид должен печататься из заказа
    /// (`kind`/`not_allowed`); заказов от 1 до 100 после удаления повторов (`order_ids`/`required`,
    /// `order_ids`/`too_many`). Данные каждого заказа собираются как у документа одного заказа
    /// (нет заказа — `NotFound` с его номером); шаблон и логотип читаются один раз. Вся пачка —
    /// одно задание под ограничителем рендера; больше 50 страниц у заказа или больше 200 во всей
    /// пачке — `template`/`too_many_pages`, дольше [`RENDER_BUDGET`] — `documents`/`too_slow`. Отказ
    /// своего кода сохранённого шаблона — вся пачка стандартным шаблоном.
    pub async fn export_documents(
        &self,
        actor: &Actor,
        req: DocumentBatchRequest,
    ) -> Result<DocumentFile, CoreError> {
        self.export_order_batch(actor, req, DocumentOutput::Pdf, None)
            .await
    }

    pub(crate) async fn export_order_batch(
        &self,
        actor: &Actor,
        req: DocumentBatchRequest,
        output: DocumentOutput,
        pages: Option<PageSelection>,
    ) -> Result<DocumentFile, CoreError> {
        if let DocumentOutput::Png { dpi } = output
            && !RASTER_DPI.contains(&dpi)
        {
            return Err(CoreError::Validation(vec![FieldError::new(
                "dpi",
                "out_of_range",
            )]));
        }
        let DocumentBatchRequest {
            kind,
            order_ids,
            options,
        } = req;
        if !kind.for_order() {
            return Err(CoreError::Validation(vec![FieldError::new(
                "kind",
                "not_allowed",
            )]));
        }
        let mut seen = std::collections::HashSet::new();
        let ids: Vec<i64> = order_ids
            .into_iter()
            .filter(|id| seen.insert(*id))
            .collect();
        if ids.is_empty() {
            return Err(CoreError::Validation(vec![FieldError::required(
                "order_ids",
            )]));
        }
        if ids.len() > MAX_BATCH_ORDERS {
            return Err(CoreError::Validation(vec![FieldError::new(
                "order_ids",
                "too_many",
            )]));
        }
        check_options(&options)?;
        let (template, source) = self.template_for_print(kind).await?;
        let settings = self.settings();
        let mut docs = self.order_documents(actor, kind, &ids, &settings).await?;
        docs.iter_mut().for_each(Self::format_fields);
        let job = Job {
            template,
            link_icons: link_icons(settings),
            options,
            logo: self.firm_logo_png().await,
            docs,
            output: output.into(),
            include_regions: false,
            limits: job_limits(MAX_BATCH_PAGES),
            pages,
        };
        self.print_job(job, source).await
    }

    /// Наклейки шкафа или одной ячейки в PDF или PNG (право `stock_view`): задание и пределы как у
    /// [`Core::export_documents`], шаблон — сохранённый «Наклейки ячейки» или стандартный. Нет
    /// шкафа — `NotFound`; ячейки нет в сетке — `cell`/`no_such_place`; неверный `dpi` у PNG — ошибка
    /// проверки поля `dpi`. Без ячейки сначала наклейка шкафа (код шкафа и подпись; у шкафа 1×1 её
    /// нет, ячейка и шкаф — одно место), затем ячейки полка за полкой.
    pub async fn export_cell_stickers(
        &self,
        actor: &Actor,
        req: CellStickerRequest,
        output: DocumentOutput,
    ) -> Result<DocumentFile, CoreError> {
        if let DocumentOutput::Png { dpi } = output
            && !RASTER_DPI.contains(&dpi)
        {
            return Err(CoreError::Validation(vec![FieldError::new(
                "dpi",
                "out_of_range",
            )]));
        }
        let settings = self.settings();
        let ((template, source), docs, logo, options, pages) =
            self.cell_stickers_prepared(actor, req, &settings).await?;
        let job = Job {
            template,
            link_icons: link_icons(settings),
            options,
            logo,
            docs,
            output: output.into(),
            include_regions: false,
            limits: job_limits(MAX_BATCH_PAGES),
            pages,
        };
        self.print_job(job, source).await
    }

    /// Код для имени файла наклеек: ячейки или, без неё, шкафа (право `stock_view`).
    pub async fn cell_sticker_code(
        &self,
        actor: &Actor,
        rack_id: i64,
        cell: Option<(i32, i32)>,
    ) -> Result<String, CoreError> {
        actor.require(Permission::StockView)?;
        let rack = crate::stock::racks::load(&self.db, rack_id).await?;
        Ok(match cell {
            Some((shelf, cell)) => {
                cell_code(&rack.code, crate::stock::racks::grid(&rack), shelf, cell)
            }
            None => rack.code,
        })
    }

    /// Те же наклейки без выгрузки, для текста в тестах (`Rendered::text`).
    #[cfg(any(test, feature = "testing"))]
    pub async fn render_cell_stickers(
        &self,
        actor: &Actor,
        req: CellStickerRequest,
    ) -> Result<mw_docs::Rendered, CoreError> {
        let settings = self.settings();
        let ((template, _), docs, _, options, _) =
            self.cell_stickers_prepared(actor, req, &settings).await?;
        let icons = link_icons(settings);
        self.render_gate
            .run(move || {
                let mut pages = Vec::with_capacity(docs.len());
                let mut total = 0;
                for data in &docs {
                    let doc = mw_docs::render_with_link_icons(&template, data, &options, &icons)?;
                    total += doc.page_count();
                    if total > MAX_BATCH_PAGES {
                        return Err(DocsError::TooManyPages(total));
                    }
                    pages.push(doc);
                }
                Ok(mw_docs::merge(pages))
            })
            .await?
            .map_err(|e| docs_error(e, DocumentKind::CellSticker))
    }

    /// Шаблон, данные каждой наклейки, логотип, размеры и выбор страниц.
    #[allow(clippy::type_complexity)]
    async fn cell_stickers_prepared(
        &self,
        actor: &Actor,
        req: CellStickerRequest,
        settings: &AppSettings,
    ) -> Result<
        (
            (Template, PrintSource),
            Vec<DocumentData>,
            Option<std::sync::Arc<[u8]>>,
            RenderOptions,
            Option<PageSelection>,
        ),
        CoreError,
    > {
        actor.require(Permission::StockView)?;
        check_options(&req.options)?;
        let rack = crate::stock::racks::load(&self.db, req.rack_id).await?;
        let grid = crate::stock::racks::grid(&rack);
        let point = self.document_point(rack.service_point_id).await?;
        let today = self.now().date();
        let mut base = own_values(settings, point.as_ref(), today);
        base.insert("cell.rack".to_owned(), rack.label.clone());
        let sticker = |code: String, shelf: String, number: String| {
            let mut values = base.clone();
            values.insert("cell.code".to_owned(), code.clone());
            values.insert("cell.shelf".to_owned(), shelf);
            values.insert("cell.number".to_owned(), number);
            let mut data = DocumentData {
                values,
                barcode: Some(code),
                ..Default::default()
            };
            Self::format_fields(&mut data);
            data
        };
        let cell_sticker = |shelf: i32, cell: i32| {
            sticker(
                cell_code(&rack.code, grid, shelf, cell),
                shelf.to_string(),
                cell.to_string(),
            )
        };
        let docs = match req.cell {
            Some((shelf, cell)) => {
                if !grid.contains(shelf, cell) {
                    return Err(CoreError::Validation(vec![FieldError::new(
                        "cell",
                        "no_such_place",
                    )]));
                }
                vec![cell_sticker(shelf, cell)]
            }
            None => {
                let single = grid.shelves == 1 && grid.cells_per_shelf == 1;
                let rack_sticker =
                    (!single).then(|| sticker(rack.code.clone(), String::new(), String::new()));
                rack_sticker
                    .into_iter()
                    .chain(grid.cells().map(|(s, c)| cell_sticker(s, c)))
                    .collect()
            }
        };
        let template = self.template_for_print(DocumentKind::CellSticker).await?;
        Ok((
            template,
            docs,
            self.firm_logo_png().await,
            req.options,
            req.pages,
        ))
    }

    /// Строит документ. Из заказа — с теми же правами, что и просмотр заказа (`get_order`): нужен
    /// `order_id` (он важнее `sample`) или `sample`, иначе ошибка проверки. Пустой акт приёма и
    /// калибровка — всегда без заказа. Рендер идёт вне рабочих потоков, не больше
    /// [`MAX_CONCURRENT_RENDERS`] одновременно. Для текста документа (`Rendered::text`) в тестах;
    /// байты для печати отдаёт [`Core::export_document`].
    #[cfg(any(test, feature = "testing"))]
    pub async fn render_document(
        &self,
        actor: &Actor,
        req: DocumentRequest,
    ) -> Result<mw_docs::Rendered, CoreError> {
        let settings = self.settings();
        let ((template, _), data) = self.prepared(actor, &req, &settings).await?;
        let icons = link_icons(settings);
        let (options, kind) = (req.options, req.kind);
        self.render_gate
            .run(move || {
                let doc = mw_docs::render_with_link_icons(&template, &data, &options, &icons)?;
                if doc.page_count() > MAX_PAGES {
                    return Err(DocsError::TooManyPages(doc.page_count()));
                }
                Ok(doc)
            })
            .await?
            .map_err(|e| docs_error(e, kind))
    }

    /// Модель и данные документа после проверки размера наклейки, смещения и DPI принтера.
    async fn prepared(
        &self,
        actor: &Actor,
        req: &DocumentRequest,
        settings: &AppSettings,
    ) -> Result<((Template, PrintSource), DocumentData), CoreError> {
        check_options(&req.options)?;
        let template = self.template_to_render(actor, req).await?;
        let data = self
            .document_data_with_settings(actor, req, settings)
            .await?;
        Ok((template, data))
    }

    /// Задание рендера; его ошибка — ошибка ядра.
    async fn render_job(&self, job: Job, kind: DocumentKind) -> Result<DocumentFile, CoreError> {
        let layout = job.options.layout(&job.template);
        self.build(job)
            .await
            .map(|result| DocumentFile::from_job(result, layout))
            .map_err(|e| e.into_core(kind))
    }

    /// Задание печати сохранённого шаблона (решение 7 плана): при отказе своего кода документы
    /// строятся стандартным шаблоном вида в процессе ядра — с теми же данными, настройками,
    /// логотипом и пределами. В журнал — вид документа и [`refusal_summary`], без текстов ошибок
    /// Typst. Остальные ошибки — как у [`Core::render_job`].
    async fn print_job(&self, job: Job, source: PrintSource) -> Result<DocumentFile, CoreError> {
        let kind = job.template.kind;
        let PrintSource::Custom(version) = source else {
            let mut file = self.render_job(job, kind).await?;
            file.standard_fallback = matches!(source, PrintSource::Unusable);
            if file.standard_fallback {
                crate::support::render_failure(
                    kind.as_str(),
                    "сохранённый шаблон непригоден, выбран стандартный",
                );
            }
            return Ok(file);
        };
        if !job.template.has_code() {
            return self.render_job(job, kind).await;
        }
        let standard = Job {
            template: standard_template(kind),
            ..job.clone()
        };
        let layout = job.options.layout(&job.template);
        match self.build(job).await {
            Ok(result) => {
                self.print_warnings.clear_transient(kind, version);
                Ok(DocumentFile::from_job(result, layout))
            }
            Err(e) if e.is_code_refusal() => {
                let (kind_name, summary) = (kind.as_str(), refusal_summary(&e));
                crate::support::render_failure(kind_name, &summary);
                if e.renderer_missing() {
                    tracing::error!(
                        "документ «{kind_name}» напечатан стандартным шаблоном: свой Typst-код не построен: {summary}"
                    );
                } else {
                    tracing::warn!(
                        "документ «{kind_name}» напечатан стандартным шаблоном: свой Typst-код не построен: {summary}"
                    );
                }
                let mut file = self.render_job(standard, kind).await?;
                file.standard_fallback = true;
                self.print_warnings
                    .record(kind, version, summary, e.is_transient());
                Ok(file)
            }
            Err(e) => Err(e.into_core(kind)),
        }
    }

    /// Строит задание под ограничителем рендера. Шаблон без своего кода — в процессе ядра;
    /// со своим кодом — процессом-рендерером пула (в тестах — в процессе, `with_code_in_process`),
    /// а без пула не строится.
    async fn build(&self, job: Job) -> Result<JobResult, JobFailure> {
        let in_process = |job: Job| move || mw_docs::run_job(&job, &mut |_| {});
        let result = if !job.template.has_code() {
            self.render_gate.run(in_process(job)).await?
        } else {
            match &self.code_renderer {
                CodeRenderer::Missing => return Err(JobFailure::NoCodeRenderer),
                CodeRenderer::Pool { pool, workers } => {
                    let pool = pool.clone();
                    self.render_gate
                        .run_prepared(workers, move || pool.prepare(job))
                        .await?
                }
                #[cfg(any(test, feature = "testing"))]
                CodeRenderer::InProcess => self.render_gate.run(in_process(job)).await?,
            }
        };
        result.map_err(JobFailure::Docs)
    }

    /// Модель для рендера: черновик, иначе сохранённая, иначе стандартная (калибровка — всегда
    /// стандартная). Черновик проверяется до рендера.
    async fn template_to_render(
        &self,
        actor: &Actor,
        req: &DocumentRequest,
    ) -> Result<(Template, PrintSource), CoreError> {
        let Some(draft) = &req.draft else {
            return self.template_for_print(req.kind).await;
        };
        actor.require(Permission::SettingsManage)?;
        if !req.kind.editable() {
            return Err(CoreError::Validation(vec![FieldError::new(
                "kind",
                "not_editable",
            )]));
        }
        if draft.kind != req.kind {
            return Err(CoreError::Validation(vec![FieldError::new(
                "kind", "mismatch",
            )]));
        }
        draft.validate().map_err(CoreError::Validation)?;
        Ok((draft.clone(), PrintSource::Draft))
    }

    #[cfg(test)]
    async fn document_data(
        &self,
        actor: &Actor,
        req: &DocumentRequest,
    ) -> Result<DocumentData, CoreError> {
        self.document_data_with_settings(actor, req, &self.settings())
            .await
    }

    /// Значения полей документа; знаки валют, которых нет в шрифте, в них — словами ([`doc_text`]).
    async fn document_data_with_settings(
        &self,
        actor: &Actor,
        req: &DocumentRequest,
        settings: &AppSettings,
    ) -> Result<DocumentData, CoreError> {
        let mut data = self.field_values(actor, req, settings).await?;
        Self::format_fields(&mut data);
        // Логотип фирмы — для блоков «Логотип» любого вида документа, в том числе образца и черновика;
        // битый файл печатается как отсутствующий логотип.
        data.logo = self.firm_logo_png().await;
        Ok(data)
    }

    fn format_fields(data: &mut DocumentData) {
        for (key, value) in &mut data.values {
            // В QR должен попасть исходный адрес, даже если в нём есть знак валюты.
            if !is_firm_link(key)
                && let Cow::Owned(text) = doc_text(value)
            {
                *value = text;
            }
        }
    }

    /// Платежи, заказ и связанные карточки читаем в одном снимке, который не держим во время рендера.
    /// Удалённый заказ доступен для печати, но без ссылки на публичный статус.
    async fn order_documents(
        &self,
        _actor: &Actor,
        kind: DocumentKind,
        ids: &[i64],
        settings: &AppSettings,
    ) -> Result<Vec<DocumentData>, CoreError> {
        let today = self.now().date();
        let issue = matches!(
            kind,
            DocumentKind::IssueAct | DocumentKind::WarrantyIssueAct
        );
        let point_id = |row: &order::Model| {
            if issue {
                row.pickup_point_id.or(row.service_point_id)
            } else {
                row.service_point_id
            }
        };
        let tx = crate::core::read_snapshot(&self.db).await?;
        let mut rows: HashMap<_, _> = order::Entity::find()
            .filter(order::Column::Id.is_in(ids.iter().copied()))
            .all(&tx)
            .await?
            .into_iter()
            .map(|row| (row.id, row))
            .collect();
        let mut devices = crate::orders::devices::references(&tx, ids).await?;
        let clients = client::Entity::find()
            .filter(client::Column::Id.is_in(rows.values().map(|row| row.client_id)))
            .filter(client::Column::DeletedAt.is_null())
            .all(&tx)
            .await?;
        let clients: HashMap<_, _> = crate::clients::with_phones(&tx, clients)
            .await?
            .into_iter()
            .map(|c| (c.id, c))
            .collect();
        let points: HashMap<_, _> = service_point::Entity::find()
            .filter(service_point::Column::Id.is_in(rows.values().filter_map(point_id)))
            .all(&tx)
            .await?
            .into_iter()
            .map(|point| (point.id, point))
            .collect();
        let mut sums = payment_sums_by_order(&tx, ids).await?;
        tx.commit().await?;

        // Обходим номера в исходном порядке и сообщаем номер первой отсутствующей строки.
        let mut docs = Vec::with_capacity(ids.len());
        for &id in ids {
            let row = rows.remove(&id).ok_or(CoreError::NotFound {
                entity: "заказ",
                id,
            })?;
            if issue && row.settlement_kind == SettlementKind::Buyout.as_str() {
                return Err(CoreError::Validation(vec![FieldError::with_message(
                    "kind",
                    "not_allowed",
                    "При выкупе устройства сервисом акт выдачи клиенту недоступен",
                )]));
            }
            let status_url = match &row.status_token {
                Some(key) if !settings.status_url.is_empty() && row.deleted_at.is_none() => {
                    format!("{}/status?key={key}", settings.status_url)
                }
                _ => String::new(),
            };
            let client = clients.get(&row.client_id).ok_or(CoreError::NotFound {
                entity: "клиент",
                id: row.client_id,
            })?;
            let point = point_id(&row).and_then(|id| points.get(&id));
            let mut order = Order::from(row);
            order.device = devices.remove(&id);
            let mut data = order_data(
                kind,
                &order,
                sums.remove(&id).unwrap_or_default(),
                client,
                point,
                settings,
                today,
            )?;
            data.values.insert("order.status_url".into(), status_url);
            docs.push(data);
        }
        Ok(docs)
    }

    async fn field_values(
        &self,
        actor: &Actor,
        req: &DocumentRequest,
        settings: &AppSettings,
    ) -> Result<DocumentData, CoreError> {
        let today = self.now().date();
        match req.kind {
            DocumentKind::Calibration => Ok(DocumentData::default()),
            // Наклейка ячейки печатается через `export_cell_stickers`; здесь — образец (превью шаблона).
            DocumentKind::CellSticker => self.sample_values(req.kind, settings).await,
            // Бланк заполняют от руки: поля заказа и клиента остаются линиями, свои — из настроек.
            DocumentKind::BlankIntakeAct => {
                let point = self
                    .document_point(settings.default_service_point_id)
                    .await?;
                Ok(DocumentData {
                    values: own_values(settings, point.as_ref(), today),
                    blank: true,
                    ..with_terms_format(DocumentData::default(), settings)
                })
            }
            DocumentKind::IntakeAct
            | DocumentKind::IssueAct
            | DocumentKind::WarrantyIntakeAct
            | DocumentKind::WarrantyIssueAct
            | DocumentKind::Sticker => match (req.order_id, req.sample) {
                (Some(id), _) => self
                    .order_documents(actor, req.kind, &[id], settings)
                    .await?
                    .pop()
                    .ok_or(CoreError::NotFound {
                        entity: "заказ",
                        id,
                    }),
                // Образец — на своих реквизитах: фирма и точка из настроек, где они заданы.
                (None, true) => self.sample_values(req.kind, settings).await,
                (None, false) => Err(CoreError::Validation(vec![FieldError::required(
                    "order_id",
                )])),
            },
        }
    }

    /// Образец документа `kind` на своих реквизитах: фирма и точка из настроек, где они заданы.
    async fn sample_values(
        &self,
        kind: DocumentKind,
        settings: &AppSettings,
    ) -> Result<DocumentData, CoreError> {
        let point = self
            .document_point(settings.default_service_point_id)
            .await?;
        let mut data = sample_data(kind);
        // Ссылки образца — из настроек: выключенных нет, у включённых без адреса пример.
        data.values.retain(|key, _| !is_firm_link(key));
        // Если адрес или график заданы, на второй строке не должно остаться примера.
        if point
            .as_ref()
            .is_some_and(|p| !p.address.is_empty() || !p.hours.is_empty())
            || !settings.firm_details.trim().is_empty()
        {
            data.values.insert("point.address".into(), String::new());
            data.values.insert("point.hours".into(), String::new());
        }
        // Пустой договор — явный выбор мастерской. Образец не должен
        // подставлять в него даже демонстрационные условия.
        let own = link_values(settings, true)
            .into_iter()
            .chain(firm_values(settings, point.as_ref()))
            .filter(|(key, value)| {
                matches!(key.as_str(), "firm.intake_terms" | "firm.issue_terms")
                    || !value.trim().is_empty()
            });
        data.values.extend(own);
        Ok(with_terms_format(data, settings))
    }

    /// В старом заказе точка может уже быть в архиве.
    async fn document_point(
        &self,
        id: Option<i64>,
    ) -> Result<Option<service_point::Model>, CoreError> {
        let Some(id) = id else {
            return Ok(None);
        };
        Ok(service_point::Entity::find_by_id(id).one(&self.db).await?)
    }
}

fn is_firm_link(key: &str) -> bool {
    key.starts_with(LINK_KEY_PREFIX) || LEGACY_LINKS.iter().any(|link| link.key == key)
}

/// Значки из того же снимка настроек, что и адреса. Не передаём их как текстовые поля.
fn link_icons(settings: AppSettings) -> BTreeMap<String, String> {
    settings
        .firm_links
        .into_iter()
        .filter(|link| link.enabled)
        .filter_map(|link| Some((format!("{LINK_KEY_PREFIX}{}", link.id), link.qr_icon?)))
        .collect()
}

/// Значения ссылок фирмы: `link.<id>` для каждой включённой ссылки (выключенных нет) и три старых
/// ключа `firm.*` (пусто, если ссылка выключена или её нет). С `examples` у включённой ссылки без
/// адреса стоит пример из `LINK_SAMPLES`, если он есть, — для образца.
fn link_values(settings: &AppSettings, examples: bool) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    for link in settings.firm_links.iter().filter(|l| l.enabled) {
        let url = if link.url.is_empty() && examples {
            LINK_SAMPLES
                .iter()
                .find(|(id, _)| *id == link.id)
                .map_or("", |(_, url)| *url)
        } else {
            link.url.as_str()
        };
        values.insert(format!("{LINK_KEY_PREFIX}{}", link.id), url.to_owned());
    }
    for legacy in LEGACY_LINKS {
        let url = values
            .get(&format!("{LINK_KEY_PREFIX}{}", legacy.id))
            .cloned()
            .unwrap_or_default();
        values.insert(legacy.key.to_owned(), url);
    }
    values
}

/// Оформление относится к договору, а не к списку текстовых подстановок.
fn with_terms_format(data: DocumentData, settings: &AppSettings) -> DocumentData {
    DocumentData {
        intake_terms_formatted: settings.intake_terms_formatted,
        issue_terms_formatted: settings.issue_terms_formatted,
        ..data
    }
}

/// Поля фирмы и точки: реквизиты и договоры — простым текстом ([`plain_text`]); сохранённые
/// настройки не меняются.
fn firm_values(
    settings: &AppSettings,
    point: Option<&service_point::Model>,
) -> BTreeMap<String, String> {
    // Общие сведения об адресе и часах хранятся одним текстом. Подставляем его только
    // при отсутствии обоих полей точки, чтобы не смешать адреса разных филиалов.
    let firm_details = plain_text(&settings.firm_details);
    let firm_phone = plain_text(&settings.firm_phone);
    let (address, hours) = match point {
        Some(p) if !p.address.is_empty() || !p.hours.is_empty() => {
            (p.address.clone(), p.hours.clone())
        }
        _ => (firm_details.clone(), String::new()),
    };
    let phone = point
        .filter(|p| !p.phone.is_empty())
        .map_or_else(|| firm_phone.clone(), |p| p.phone.clone());
    [
        ("firm.name", plain_text(&settings.firm_name)),
        ("firm.phone", firm_phone),
        ("firm.details", firm_details),
        ("firm.legal", plain_text(&settings.firm_legal_details)),
        ("firm.intake_terms", plain_text(&settings.intake_terms)),
        ("firm.issue_terms", plain_text(&settings.issue_terms)),
        (
            "point.name",
            point.map(|p| p.name.clone()).unwrap_or_default(),
        ),
        ("point.address", address),
        ("point.hours", hours),
        ("point.phone", phone),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .chain(link_values(settings, false))
    .collect()
}

/// Свои поля документа: фирма, точка и дата документа.
fn own_values(
    settings: &AppSettings,
    point: Option<&service_point::Model>,
    today: NaiveDate,
) -> BTreeMap<String, String> {
    let mut values = firm_values(settings, point);
    values.insert("doc.date".to_owned(), date_ru(today));
    values
}

/// Оговорка нужна при печати, но не должна менять текст, по которому считается срок.
fn issue_warranty(order: &Order, settings: &AppSettings) -> String {
    let Some(name) = &order.client_part else {
        return order.warranty.clone();
    };
    let part = if name.is_empty() {
        "Запчасть предоставил клиент.".to_owned()
    } else {
        format!("Запчасть «{name}» предоставил клиент.")
    };
    let note = format!("{part} {}", settings.client_part_warranty);
    if order.warranty.is_empty() {
        return note;
    }
    if order.warranty_term.is_some_and(|term| term.value > 0)
        && !mw_domain::report::is_without_repair(&order.work_done)
    {
        // У распознанного срока перед числом бывает слово «Гарантия».
        // Число без единиц измерения программа считает днями.
        let term = order
            .warranty
            .trim_start_matches(|c: char| !c.is_ascii_digit());
        if let Ok(days) = term.trim_end_matches('.').parse::<u16>() {
            return format!("На выполненные работы — {days} дн.\n{note}");
        }
        return format!("На выполненные работы — {term}\n{note}");
    }
    format!("{}\n{note}", order.warranty)
}

/// Все поля реестра: свои — из настроек, остальные — из заказа и клиента. Пустая сумма (нет
/// предоплаты, скидки, итога) — пустое значение: строку скрывает шаблон.
fn order_data(
    kind: DocumentKind,
    order: &Order,
    sums: PaymentSums,
    client: &Client,
    point: Option<&service_point::Model>,
    settings: &AppSettings,
    today: NaiveDate,
) -> Result<DocumentData, CoreError> {
    // Как в интерфейсе (`setCurrencySymbol`): знак без пробелов по краям, пустой — «₽».
    let symbol = currency_symbol(settings);
    let money = |m: Money| format_money_doc(m, symbol);
    let open = OrderSettlement::default();
    let settlement = order.settlement.as_ref().unwrap_or(&open);
    let totals = settlement.totals(
        order.final_price,
        order.urgency_fee,
        order.discount,
        sums.paid,
    )?;
    let due = totals
        .due(sums.prepayment)
        .map_err(|e| CoreError::Internal(e.to_string()))?;
    let remaining = if settlement.kind == SettlementKind::Historical {
        "—".to_owned()
    } else {
        totals.balance.map(money).unwrap_or_default()
    };
    let positive = |m: Money| {
        if m > Money::ZERO {
            money(m)
        } else {
            String::new()
        }
    };
    let phones: Vec<String> = client
        .phones
        .iter()
        .map(crate::ClientPhone::display)
        .collect();
    let warranty = order.device.as_ref().filter(|d| d.warranty_state.is_some());
    let source = warranty
        .and_then(|d| d.related_order_id)
        .map(|id| format!("№ {id}"))
        .unwrap_or_default();
    let decision = warranty
        .and_then(|d| {
            d.warranty_state
                .filter(|s| *s != mw_domain::warranty::WarrantyState::Pending)
                .map(|s| format!("{}. {}", s.label(), d.conclusion))
        })
        .unwrap_or_default();
    let mut values = own_values(settings, point, today);
    values.extend(
        [
            ("order.warranty_source", source),
            ("order.warranty_decision", decision),
            ("order.number", order.id.to_string()),
            ("order.barcode", order.barcode.clone()),
            ("order.received", date_ru(order.received_at.date())),
            (
                "order.received_time",
                order.received_at.format("%H:%M").to_string(),
            ),
            (
                "order.issued",
                order
                    .issued_at
                    .map(|at| date_ru(at.date()))
                    .unwrap_or_default(),
            ),
            (
                "order.device",
                device_line(&order.device_type, &order.brand, &order.model),
            ),
            ("order.device_type", order.device_type.clone()),
            ("order.brand", order.brand.clone()),
            ("order.model", order.model.clone()),
            ("order.serial", order.serial.clone()),
            ("order.password", order.device_password.clone()),
            ("order.pattern", pattern_text(&order.device_pattern)),
            ("order.color", order.color.clone()),
            ("order.completeness", order.completeness.clone()),
            ("order.condition", order.device_condition.clone()),
            ("order.malfunction", order.malfunction.clone()),
            ("order.work_done", order.work_done.clone()),
            ("order.master", order.master.clone()),
            (
                "order.estimate",
                estimate_text(order.estimate_from, order.estimate_to, symbol),
            ),
            ("order.prepayment", positive(sums.prepayment)),
            ("order.discount", positive(totals.discount)),
            ("order.waiver", positive(settlement.waiver)),
            ("order.urgency_fee", positive(order.urgency_fee)),
            (
                "order.price",
                order.final_price.map(money).unwrap_or_default(),
            ),
            (
                "order.due",
                due.map(|due| {
                    if due < Money::ZERO && mw_domain::report::is_without_repair(&order.work_done) {
                        let excess = Money::from_kopecks(due.kopecks().saturating_neg());
                        format!("{} (переплата {})", money(Money::ZERO), money(excess))
                    } else {
                        money(due)
                    }
                })
                .unwrap_or_default(),
            ),
            ("order.paid", positive(sums.paid)),
            ("order.remaining", remaining),
            (
                "order.warranty",
                match kind {
                    DocumentKind::IssueAct | DocumentKind::WarrantyIssueAct => {
                        issue_warranty(order, settings)
                    }
                    _ => order.warranty.clone(),
                },
            ),
            ("client.name", client.full_name.clone()),
            ("client.phone", phones.first().cloned().unwrap_or_default()),
            ("client.phones", phones.join(", ")),
            ("client.address", client.address.clone().unwrap_or_default()),
        ]
        .map(|(key, value)| (key.to_owned(), value)),
    );
    Ok(DocumentData {
        values,
        barcode: Some(order.barcode.clone()).filter(|code| !code.is_empty()),
        ..with_terms_format(DocumentData::default(), settings)
    })
}

const MONTHS_GENITIVE: [&str; 12] = [
    "января",
    "февраля",
    "марта",
    "апреля",
    "мая",
    "июня",
    "июля",
    "августа",
    "сентября",
    "октября",
    "ноября",
    "декабря",
];

/// «22 ноября 2026».
fn date_ru(date: NaiveDate) -> String {
    let month = MONTHS_GENITIVE
        .get(date.month0() as usize)
        .copied()
        .unwrap_or_default();
    format!("{} {month} {}", date.day(), date.year())
}

/// «от 1 000 до 2 500 руб.»; одна граница или равные — одна сумма; без оценки — пусто. Как
/// `estimateText` в `apps/ui/src/lib/orders/view.ts`, но словами.
fn estimate_text(from: Option<Money>, to: Option<Money>, symbol: &str) -> String {
    match (from, to) {
        (Some(from), Some(to)) if from != to => format!(
            "от {} до {}",
            format_money_doc(from, ""),
            format_money_doc(to, symbol)
        ),
        (Some(one), _) | (None, Some(one)) => format_money_doc(one, symbol),
        (None, None) => String::new(),
    }
}

/// Текст из настроек для печати: HTML из MyWork 2 — простым текстом с переносами строк, обычный
/// текст — как есть.
///
/// Тег — только знакомый элемент HTML (`HTML_ELEMENTS`, без учёта регистра), за именем которого
/// пробел, `/` или `>`: `<info@service.ru>`, `<https://…>` и `<Важно>` — текст. `<br>` и конец
/// `p`, `div`, `li`, `tr`, `h1`–`h6` — перевод строки, начало `p`, `div`, `li`, `tr`, `h1`–`h6` —
/// тоже, если строка уже начата (перевод строки сразу за ними в исходном тексте с ним сливается:
/// MyWork 2 вставлял текст в HTML, где он ничего не значил); остальные теги, комментарии и
/// инструкции `<?…?>` убираются (без `?>` дальше по тексту `<?` — текст); имя тега может быть с
/// пространством имён из одних букв (`<o:p>`, `<v:shape>`) — такой тег строчный и тоже убирается;
/// `<10:30>` — текст. `&nbsp; &amp; &lt; &gt; &quot; &apos; &laquo; &raquo; &mdash; &ndash; &hellip;
/// &copy; &#NNN; &#xHH;` раскрываются, незнакомое остаётся как написано. Строка из одних пробелов и
/// табуляций пуста: пробелы выбрасываются; больше двух переводов строк подряд — два, края
/// обрезаются. Время — линейное от длины текста.
pub fn plain_text(html_or_text: &str) -> String {
    let text = html_or_text.replace("\r\n", "\n").replace('\r', "\n");
    // Комментарий без конца дальше по тексту — не комментарий; так `<!--` не ищет `-->` до конца
    // текста раз за разом.
    let last_comment_end = text.rfind("-->");
    // То же для инструкции `<?…?>`.
    let last_instruction_end = text.rfind("?>");
    let mut out = Lines::default();
    let mut rest = text.as_str();
    while let Some(at) = rest.find(['<', '&']) {
        out.push(&rest[..at]);
        rest = &rest[at..];
        let offset = text.len() - rest.len();
        let comment_may_end = last_comment_end.is_some_and(|end| end >= offset + "<!--".len());
        let instruction_may_end =
            last_instruction_end.is_some_and(|end| end >= offset + "<?".len());
        if let Some((len, kind)) = tag(rest, comment_may_end, instruction_may_end) {
            rest = &rest[len..];
            match kind {
                TagKind::Inline => {}
                TagKind::LineBreak => out.line_break(),
                TagKind::Block => {
                    if !out.at_line_start {
                        out.line_break();
                    }
                }
            }
            if kind != TagKind::Inline {
                rest = after_source_line_break(rest);
            }
        } else if let Some((len, c)) = entity(rest) {
            out.push(c.encode_utf8(&mut [0; 4]));
            rest = &rest[len..];
        } else {
            // `<` или `&`, за которыми нет разметки, — обычный знак (оба однобайтовые).
            out.push(&rest[..1]);
            rest = &rest[1..];
        }
    }
    out.push(rest);
    at_most_two_line_breaks(out.text.trim())
}

/// Простой текст и признак «строка ещё не начата» (в ней одни пробелы).
struct Lines {
    text: String,
    at_line_start: bool,
}

impl Default for Lines {
    fn default() -> Self {
        Self {
            text: String::new(),
            at_line_start: true,
        }
    }
}

impl Lines {
    fn push(&mut self, s: &str) {
        self.text.push_str(s);
        if let Some(last) = s.trim_end_matches([' ', '\t']).chars().last() {
            self.at_line_start = last == '\n';
        }
    }

    fn line_break(&mut self) {
        self.push("\n");
    }
}

/// Элементы HTML, которые встречаются в текстах MyWork 2, через пробел; `<` с другим словом —
/// обычный текст. Элементы-строки: их начало и конец — граница строки.
const HTML_ELEMENTS: &str = "a b big blockquote body br center div em font h1 h2 h3 h4 h5 h6 head \
    hr html i img li meta nobr ol p pre s small span strike strong sub sup table tbody td tfoot th \
    thead title tr u ul wbr !doctype code";
const LINE_ELEMENTS: &str = "p div li tr h1 h2 h3 h4 h5 h6";

/// Дальше этого тег не ищет свой `>`, сущность — свою `;` (байты).
const TAG_WINDOW: usize = 1024;
const ENTITY_WINDOW: usize = 10;

#[derive(Clone, Copy, PartialEq, Eq)]
enum TagKind {
    /// Убирается.
    Inline,
    /// `<br>` и конец элемента-строки: перевод строки.
    LineBreak,
    /// Начало элемента-строки: перевод строки, если строка уже начата.
    Block,
}

/// Начало `s` не длиннее `max` байт, по границе знака.
fn window(s: &str, max: usize) -> &str {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Тег или комментарий в начале `s`: его длина и что он значит для строк. `comment_may_end` —
/// дальше в тексте есть `-->`.
fn tag(s: &str, comment_may_end: bool, instruction_may_end: bool) -> Option<(usize, TagKind)> {
    let body = s.strip_prefix('<')?;
    if let Some(instruction) = body.strip_prefix('?') {
        if !instruction_may_end {
            return None;
        }
        let end = instruction.find("?>")?;
        return Some(("<?".len() + end + "?>".len(), TagKind::Inline));
    }
    if let Some(comment) = body.strip_prefix("!--") {
        if !comment_may_end {
            return None;
        }
        let end = comment.find("-->")?;
        return Some(("<!--".len() + end + "-->".len(), TagKind::Inline));
    }
    let (closing, name_start) = match body.strip_prefix('/') {
        Some(name_start) => (true, name_start),
        None => (false, body),
    };
    let name_len = name_start
        .bytes()
        .take(12)
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(*b, b'!' | b':'))
        .count();
    let (name, after_name) = name_start.split_at(name_len);
    let known = |list: &str| list.split(' ').any(|e| e.eq_ignore_ascii_case(name));
    // `<o:p>`, `<v:shape>` из Word: пространство имён и имя — только буквы (`<10:30>` и
    // `<https://…>` — текст).
    let namespaced = name.split_once(':').is_some_and(|(space, local)| {
        !space.is_empty()
            && !local.is_empty()
            && space.bytes().all(|b| b.is_ascii_alphabetic())
            && local.bytes().all(|b| b.is_ascii_alphabetic())
    });
    if !(known(HTML_ELEMENTS) || namespaced)
        || !after_name.starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>')
    {
        return None;
    }
    // До своего `>`, не через другой `<`.
    let end = window(after_name, TAG_WINDOW)
        .find(['<', '>'])
        .filter(|&end| after_name[end..].starts_with('>'))?;
    let len = s.len() - after_name.len() + end + ">".len();
    let kind = if name.eq_ignore_ascii_case("br") || (closing && known(LINE_ELEMENTS)) {
        TagKind::LineBreak
    } else if known(LINE_ELEMENTS) {
        TagKind::Block
    } else {
        TagKind::Inline
    };
    Some((len, kind))
}

/// Знакомая HTML-сущность в начале `s`: её длина и знак. Управляющие знаки, кроме перевода строки
/// и табуляции, не раскрываются.
fn entity(s: &str) -> Option<(usize, char)> {
    let body = s.strip_prefix('&')?;
    let end = window(body, ENTITY_WINDOW).find(';')?;
    let name = &body[..end];
    let c = match name {
        "nbsp" => '\u{a0}',
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "laquo" => '«',
        "raquo" => '»',
        "mdash" => '—',
        "ndash" => '–',
        "hellip" => '…',
        "copy" => '©',
        _ => {
            let code = name.strip_prefix('#')?;
            let value = match code.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => code.parse().ok()?,
            };
            char::from_u32(value).filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))?
        }
    };
    Some(("&".len() + end + ";".len(), c))
}

/// Перевод строки исходного текста сразу за тегом-переносом (пробелы перед ним не в счёт) уже
/// учтён тегом.
fn after_source_line_break(rest: &str) -> &str {
    rest.trim_start_matches([' ', '\t'])
        .strip_prefix('\n')
        .unwrap_or(rest)
}

fn at_most_two_line_breaks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = 0;
    // Пробелы и табуляции после перевода строки: выбрасываются, если строка осталась пустой.
    let mut pending = String::new();
    for c in text.chars() {
        if matches!(c, ' ' | '\t') && run > 0 {
            pending.push(c);
            continue;
        }
        if c == '\n' {
            pending.clear();
            run += 1;
        } else {
            out.push_str(&pending);
            pending.clear();
            run = 0;
        }
        if c != '\n' || run <= 2 {
            out.push(c);
        }
    }
    out.push_str(&pending);
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use std::collections::BTreeSet;
    use std::sync::Arc;

    use chrono::{TimeZone, Utc};
    use mw_db::entity::role;
    use mw_docs::fields::fields_for;
    use mw_domain::act_terms::initial_terms;
    use mw_domain::document_template::{CodeDiagnostic, CodePlace};
    use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

    use super::*;
    use crate::{
        ClientPhone, ClientRef, FixedClock, NewClient, NewOrder, NewUser, OrderPatch,
        SettingsPatch, TermsGuard,
    };

    #[test]
    fn internal_render_errors_carry_no_document_text() {
        for e in [
            DocsError::Pdf(vec!["ЗНАЧЕНИЕ-ИЗ-ЗАКАЗА".into()]),
            DocsError::Png("ЗНАЧЕНИЕ-ИЗ-ЗАКАЗА".into()),
            DocsError::Compile(vec!["ЗНАЧЕНИЕ-ИЗ-ЗАКАЗА".into()]),
            DocsError::BadFileName("ЗНАЧЕНИЕ-ИЗ-ЗАКАЗА".into()),
        ] {
            let CoreError::Internal(text) = docs_error(e, DocumentKind::IntakeAct) else {
                panic!()
            };
            assert!(!text.contains("ЗНАЧЕНИЕ-ИЗ-ЗАКАЗА"), "{text}");
            assert!(text.contains("intake_act"), "{text}");
        }
    }

    async fn core_on_22_november(db: sea_orm::DatabaseConnection) -> Core {
        let clock = Arc::new(FixedClock::new(
            Utc.with_ymd_and_hms(2026, 11, 22, 9, 0, 0).unwrap(),
        ));
        Core::open(db, clock, "UTC").await.unwrap()
    }

    fn admin() -> Actor {
        Actor::unrestricted("Тест")
    }

    fn request(kind: DocumentKind, order_id: Option<i64>) -> DocumentRequest {
        DocumentRequest {
            kind,
            order_id,
            sample: false,
            options: RenderOptions::default(),
            draft: None,
            include_regions: false,
            terms_draft: None,
            pages: None,
        }
    }

    fn phone(digits: &str) -> ClientPhone {
        ClientPhone {
            country: None,
            phone: digits.into(),
            note: "мама".into(),
        }
    }

    async fn master(core: &Core, name: &str) -> i64 {
        let role_id = role::Entity::find()
            .filter(role::Column::Name.eq("Мастер"))
            .one(&core.db)
            .await
            .unwrap()
            .unwrap()
            .id;
        let user = NewUser {
            login: String::new(),
            display_name: name.into(),
            role_id,
            password: String::new(),
            can_sign_in: false,
            is_master: true,
        };
        core.create_user(&admin(), user).await.unwrap().id
    }

    /// Список ссылок с адресами для трёх старых полей документа (Google Карты — своя ссылка).
    fn links_with_urls() -> Vec<mw_domain::links::FirmLink> {
        let mut list = mw_domain::links::default_links();
        list[0].url = "https://yandex.ru/maps/?text=example".into();
        list[2].url = "https://t.me/example_service".into();
        list.push(mw_domain::links::FirmLink {
            id: "google_maps".into(),
            name: "Google Карты".into(),
            url: "https://maps.google.com/?q=example".into(),
            enabled: true,
            qr_icon: None,
        });
        list
    }

    /// Старые поля `firm.*` берутся из списка ссылок; выключенная ссылка даёт пустое значение.
    #[tokio::test]
    async fn firm_values_come_from_the_link_list() {
        let mut settings = AppSettings {
            firm_links: links_with_urls(),
            ..AppSettings::default()
        };
        let v = firm_values(&settings, None);
        assert_eq!(v["firm.telegram"], "https://t.me/example_service");
        assert_eq!(v["firm.google_maps"], "https://maps.google.com/?q=example");
        assert_eq!(
            v["firm.yandex_maps"],
            "https://yandex.ru/maps/?text=example"
        );
        settings.firm_links[2].enabled = false;
        settings.firm_links.remove(4);
        let v = firm_values(&settings, None);
        assert_eq!(v["firm.telegram"], "");
        assert_eq!(v["firm.google_maps"], "");
    }

    #[test]
    fn currency_words_do_not_change_firm_qr_urls() {
        // На границе вместимости QR со значком «руб.» вместо ₽ делает ссылку непечатаемой.
        let url = format!("https://x/{}₽", "測".repeat(420));
        assert_eq!(url.len(), 1273);
        let mut links = links_with_urls();
        links[2].url = url.clone();
        links[2].qr_icon = Some("telegram".into());
        let settings = AppSettings {
            firm_links: mw_domain::links::normalize_links(links).unwrap(),
            firm_details: "Стоимость 100 ₽".into(),
            ..AppSettings::default()
        };
        let mut data = DocumentData {
            values: firm_values(&settings, None),
            ..Default::default()
        };
        Core::format_fields(&mut data);
        assert_eq!(data.values["firm.details"], "Стоимость 100 руб.");
        for key in ["link.telegram", "firm.telegram"] {
            assert!(
                data.values[key] == url,
                "{key} должен содержать исходный адрес"
            );
        }
    }

    /// Ключи реестра и ключи ссылок: `link.<id>` включённых ссылок и старые `firm.*` из `legacy`.
    fn keys_with_links(links: &[&str], legacy: &[&str]) -> BTreeSet<String> {
        fields_for(DocumentKind::IntakeAct)
            .map(|f| f.key.to_owned())
            .chain(links.iter().map(|id| format!("link.{id}")))
            .chain(legacy.iter().map(|id| format!("firm.{id}")))
            .collect()
    }

    #[tokio::test]
    async fn list_and_act_take_both_sums_from_the_same_payment_rows() -> Result<(), CoreError> {
        use mw_db::entity::order;
        use sea_orm::sea_query::Expr;

        for (label, db) in mw_db::testing::all_backends().await {
            let core = core_on_22_november(db).await;
            let order = core
                .create_order(
                    &admin(),
                    NewOrder {
                        client: ClientRef::New(NewClient {
                            full_name: "Тест".into(),
                            ..Default::default()
                        }),
                        device_type: "Телефон".into(),
                        brand: "Тест".into(),
                        model: "Тест".into(),
                        malfunction: "Не включается".into(),
                        prepayment: Money::from_rubles(500),
                        request_key: Some(uuid::Uuid::new_v4().to_string()),
                        ..Default::default()
                    },
                )
                .await?;
            // Снимок заказа до приёма платежа, а строки платежей уже после его приёма.
            let tx = core.begin_write().await?;
            order::Entity::update_many()
                .col_expr(order::Column::Prepayment, Expr::value(0_i64))
                .filter(order::Column::Id.eq(order.id))
                .exec(&tx)
                .await?;
            tx.commit().await?;

            let items = core
                .find_orders_by_barcode(&admin(), &order.barcode)
                .await?;
            let fields = core
                .document_data(&admin(), &request(DocumentKind::IntakeAct, Some(order.id)))
                .await?
                .values;
            assert_eq!(
                (
                    items[0].prepayment,
                    items[0].paid,
                    &*fields["order.prepayment"],
                    &*fields["order.paid"]
                ),
                (
                    Money::from_rubles(500),
                    Money::from_rubles(500),
                    "500\u{a0}руб.",
                    "500\u{a0}руб."
                ),
                "{label}"
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn linked_warranty_acts_take_only_the_new_complaint_and_decision() -> Result<(), CoreError>
    {
        for (_, db) in mw_db::testing::all_backends().await {
            let c = core_on_22_november(db).await;
            let a = &admin();
            c.update_settings(
                a,
                crate::SettingsPatch {
                    issue_required: Some(vec![]),
                    ..Default::default()
                },
            )
            .await?;
            let first = c
                .create_order(
                    a,
                    NewOrder {
                        client: ClientRef::New(NewClient {
                            full_name: "Тест".into(),
                            ..Default::default()
                        }),
                        device_type: "Телефон".into(),
                        brand: "Тест".into(),
                        model: "Тест".into(),
                        malfunction: "Разбит экран".into(),
                        device_password: "ПинА".into(),
                        ..Default::default()
                    },
                )
                .await?;
            let first = c.issue_order(a, first.id, first.version).await?;
            let device = first.device.as_ref().unwrap();
            let order = c
                .accept_warranty_case(
                    a,
                    first.id,
                    first.version,
                    crate::NewWarrantyCase {
                        complaint: "Нет изображения".into(),
                        at: None,
                        request_key: "new-case".into(),
                        device_id: device.device_id.clone(),
                        device_version: device.device_version,
                        confirm_open: false,
                    },
                )
                .await?;
            let fields = c
                .document_data(a, &request(DocumentKind::WarrantyIntakeAct, Some(order.id)))
                .await?
                .values;
            assert_eq!(fields["order.malfunction"], "Нет изображения");
            assert_eq!(fields["order.number"], order.id.to_string());
            assert_eq!(fields["order.warranty_source"], format!("№ {}", first.id));
            assert_eq!(fields["order.warranty_decision"], "");
            assert_eq!(fields["order.password"], "");
            let order = c
                .decide_warranty(
                    a,
                    order.id,
                    order.version,
                    crate::WarrantyDecision {
                        state: mw_domain::warranty::WarrantyState::Rejected,
                        conclusion: "Следы жидкости".into(),
                    },
                )
                .await?;
            let fields = c
                .document_data(a, &request(DocumentKind::IssueAct, Some(order.id)))
                .await?
                .values;
            assert_eq!(
                fields["order.warranty_decision"],
                "Негарантийный случай. Следы жидкости"
            );
            assert_eq!(fields["order.warranty_source"], format!("№ {}", first.id));
            let original = c
                .document_data(a, &request(DocumentKind::IssueAct, Some(first.id)))
                .await?
                .values;
            assert_eq!(original["order.warranty_source"], "");
            assert_eq!(original["order.malfunction"], "Разбит экран");
        }
        Ok(())
    }

    #[tokio::test]
    async fn client_part_exclusion_is_only_for_received_parts_on_issue_acts()
    -> Result<(), CoreError> {
        for (_, db) in mw_db::testing::all_backends().await {
            let core = core_on_22_november(db).await;
            let a = &admin();
            let order = core
                .create_order(
                    a,
                    NewOrder {
                        client: ClientRef::New(NewClient {
                            full_name: "Тест".into(),
                            ..Default::default()
                        }),
                        device_type: "Телефон".into(),
                        brand: "Тест".into(),
                        model: "Тест".into(),
                        malfunction: "Разбит экран".into(),
                        warranty: "30 дней".into(),
                        client_part: Some("Дисплей".into()),
                        ..Default::default()
                    },
                )
                .await?;
            let warranty = async |kind| {
                core.document_data(a, &request(kind, Some(order.id)))
                    .await
                    .unwrap()
                    .values["order.warranty"]
                    .clone()
            };
            for kind in [DocumentKind::IssueAct, DocumentKind::WarrantyIssueAct] {
                assert_eq!(
                    warranty(kind).await,
                    "На выполненные работы — 30 дней\nЗапчасть «Дисплей» предоставил клиент. На эту запчасть гарантия сервисного центра не распространяется."
                );
            }
            for kind in [
                DocumentKind::IntakeAct,
                DocumentKind::WarrantyIntakeAct,
                DocumentKind::Sticker,
            ] {
                assert_eq!(warranty(kind).await, "30 дней");
            }
            let original = core.get_order(a, order.id).await?;
            assert_eq!(original.warranty, "30 дней");
            assert_eq!(
                original.warranty_term,
                Some(mw_domain::warranty::WarrantyTerm::days(30))
            );
            let patch = SettingsPatch {
                client_part_warranty: Some("Свои условия #text[для детали].".into()),
                ..Default::default()
            };
            core.update_settings(a, patch).await?;
            let mut version = order.version;
            for (term, prefix) in [
                ("Гарантия: 14 дн.", "На выполненные работы — 14 дн.\n"),
                ("90", "На выполненные работы — 90 дн.\n"),
                ("3 месяца", "На выполненные работы — 3 месяца\n"),
                ("0", "0\n"),
                ("Без гарантии", "Без гарантии\n"),
                ("", ""),
                ("Срок по договору", "Срок по договору\n"),
            ] {
                version = core
                    .update_order(
                        a,
                        order.id,
                        version,
                        OrderPatch {
                            warranty: Some(term.into()),
                            client_part: Some(Some(String::new())),
                            ..Default::default()
                        },
                    )
                    .await?
                    .version;
                assert_eq!(
                    warranty(DocumentKind::IssueAct).await,
                    format!("{prefix}Запчасть предоставил клиент. Свои условия #text[для детали].")
                );
                assert_eq!(core.get_order(a, order.id).await?.warranty, term);
            }
            for info in [
                Some(crate::ClientPartInfo {
                    name: "Дисплей".into(),
                    pending: true,
                }),
                None,
            ] {
                version = core
                    .update_order(
                        a,
                        order.id,
                        version,
                        OrderPatch {
                            warranty: Some("30 дней".into()),
                            client_part_info: Some(info),
                            ..Default::default()
                        },
                    )
                    .await?
                    .version;
                assert_eq!(warranty(DocumentKind::IssueAct).await, "30 дней");
            }
        }
        Ok(())
    }

    #[tokio::test]
    async fn no_repair_act_names_result_warranty_and_overpayment() -> Result<(), CoreError> {
        for (label, db) in mw_db::testing::all_backends().await {
            let core = core_on_22_november(db).await;
            let order = core
                .create_order(
                    &admin(),
                    NewOrder {
                        client: ClientRef::New(NewClient {
                            full_name: "Тест".into(),
                            ..Default::default()
                        }),
                        device_type: "Телефон".into(),
                        brand: "Тест".into(),
                        model: "Тест".into(),
                        malfunction: "Не включается".into(),
                        prepayment: Money::from_rubles(500),
                        request_key: Some(uuid::Uuid::new_v4().to_string()),
                        ..Default::default()
                    },
                )
                .await?;
            core.issue_order_with(
                &admin(),
                order.id,
                order.version,
                crate::IssueRequest {
                    without_repair: Some(crate::WithoutRepair {
                        outcome: crate::NoRepairOutcome::Declined,
                        reason: "Не подошёл срок".into(),
                        diagnostic_price: Money::ZERO,
                        master_user_id: None,
                    }),
                    ..Default::default()
                },
            )
            .await?;
            let fields = core
                .document_data(&admin(), &request(DocumentKind::IssueAct, Some(order.id)))
                .await?
                .values;
            assert_eq!(
                fields["order.work_done"], "Без ремонта\nОтказ клиента. Не подошёл срок",
                "{label}"
            );
            assert_eq!(fields["order.warranty"], "Без гарантии");
            assert_eq!(fields["order.price"], "0\u{a0}руб.");
            assert_eq!(fields["order.due"], "0\u{a0}руб. (переплата 500\u{a0}руб.)");
            assert_eq!(fields["order.remaining"], "−500\u{a0}руб.");
        }
        Ok(())
    }

    /// Не выводим ссылку с ключом доступа даже при ошибке сравнения.
    fn check_document_fields(label: &str, data: &DocumentData, expected: &BTreeMap<&str, &str>) {
        for (&key, &value) in expected {
            let actual = data.values.get(key).map(String::as_str);
            if key == "order.status_url" {
                assert!(actual == Some(value), "{label}: {key}");
            } else {
                assert_eq!(actual, Some(value), "{label}: {key}");
            }
        }
        assert_eq!(data.values.len(), expected.len(), "{label}");
    }

    /// Пропущенный ключ отличается от пустой строки. Состав задан независимо от реестра.
    fn initial_own_fields() -> BTreeMap<&'static str, &'static str> {
        BTreeMap::from([
            ("firm.name", ""),
            ("firm.phone", ""),
            ("firm.details", ""),
            ("firm.legal", ""),
            ("firm.intake_terms", mw_domain::act_terms::TERMS_V1),
            ("firm.issue_terms", mw_domain::act_terms::TERMS_V1),
            ("point.name", ""),
            ("point.address", ""),
            ("point.hours", ""),
            ("point.phone", ""),
            ("doc.date", "22 ноября 2026"),
            ("link.yandex_maps", ""),
            ("link.2gis", ""),
            ("link.telegram", ""),
            ("link.max", ""),
            ("firm.telegram", ""),
            ("firm.google_maps", ""),
            ("firm.yandex_maps", ""),
        ])
    }

    /// Приём, выдача и печать в разные дни. Частичная оплата при выдаче отличает
    /// предоплату от всех платежей и сумму к оплате от остатка.
    #[tokio::test]
    async fn document_fields_exact_full_order() {
        for (label, db) in mw_db::testing::all_backends().await {
            let clock = Arc::new(FixedClock::new(
                Utc.with_ymd_and_hms(2026, 11, 22, 9, 17, 58).unwrap(),
            ));
            let core = Core::open(db, clock.clone(), "UTC").await.unwrap();
            let point = core
                .create_service_point(&admin(), "Центральная")
                .await
                .unwrap();
            core.update_service_point(
                &admin(),
                point.id,
                crate::ServicePointPatch {
                    address: Some("ул. Садовая, 17".into()),
                    hours: Some("Ежедневно".into()),
                    phone: Some("11-22-33".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
            let mut links = links_with_urls();
            links[1].url = "https://2gis.ru/workshop".into();
            links[3].url = "https://max.ru/workshop".into();
            let firm = SettingsPatch {
                status_url: Some("https://shop.example".into()),
                firm_name: Some("Сервис".into()),
                firm_phone: Some("+7 900 000-00-01".into()),
                firm_details: Some("ул. Мастеров, 5".into()),
                firm_legal_details: Some("ИНН 000000000000".into()),
                firm_links: Some(links),
                intake_terms: Some("Принято.<br>Диагностика.".into()),
                intake_terms_guard: Some(TermsGuard {
                    expected: initial_terms(None),
                    formatted: true,
                }),
                issue_terms: Some("Претензий нет.".into()),
                issue_terms_guard: Some(TermsGuard {
                    expected: initial_terms(None),
                    formatted: true,
                }),
                ..Default::default()
            };
            core.update_settings(&admin(), firm).await.unwrap();
            let master_id = master(&core, "Мастер Тестов").await;
            let new = NewOrder {
                client: ClientRef::New(NewClient {
                    full_name: "Ирина Тестова".into(),
                    phones: vec![phone("89000000000"), phone("200000")],
                    address: "ул. Парковая, 72".into(),
                    ..Default::default()
                }),
                service_point_id: Some(point.id),
                device_type: "Планшет".into(),
                brand: "Гамма".into(),
                model: "X71".into(),
                serial: "S-9273".into(),
                color: "Синий".into(),
                device_password: "0000".into(),
                device_pattern: "1236".into(),
                completeness: "Кабель".into(),
                device_condition: "Потёртости".into(),
                malfunction: "Не заряжается".into(),
                master_user_id: Some(master_id),
                estimate_from: Some(Money::from_rubles(1000)),
                estimate_to: Some(Money::from_rubles(2500)),
                prepayment: Money::from_rubles(500),
                request_key: Some(uuid::Uuid::new_v4().to_string()),
                warranty: "93 дня".into(),
                ..Default::default()
            };
            let order = core.create_order(&admin(), new).await.unwrap();
            let patch = OrderPatch {
                final_price: Some(Some(Money::from_rubles(2000))),
                discount: Some(Money::from_rubles(200)),
                urgency_rule: Some(mw_domain::money::PriceAdjustment::PercentBps(500)),
                work_done: Some("Замена гнезда".into()),
                ..Default::default()
            };
            let order = core
                .update_order(&admin(), order.id, order.version, patch)
                .await
                .unwrap();
            clock.advance(chrono::Duration::days(1));
            let order = core
                .issue_order_with(
                    &admin(),
                    order.id,
                    order.version,
                    crate::IssueRequest {
                        payment: Some(Money::from_rubles(350)),
                        expected_paid: Some(Money::from_rubles(500)),
                        settlement: Some(crate::IssueSettlement {
                            kind: crate::IssueDecision::Collectible,
                            reason: None,
                        }),
                        ..Default::default()
                    },
                )
                .await
                .unwrap();
            clock.advance(chrono::Duration::days(2));

            let key = core
                .get_order_model(&admin(), order.id)
                .await
                .unwrap()
                .status_token
                .unwrap();
            assert_eq!(key.len(), 32);
            assert_eq!(
                core.public_order_status(&key).await.unwrap().as_deref(),
                Some("Выдан")
            );
            assert!(!serde_json::to_string(&order).unwrap().contains(&key));
            let url = format!("https://shop.example/status?key={key}");
            let expected = BTreeMap::from([
                ("order.number", "1"),
                ("order.warranty_source", ""),
                ("order.warranty_decision", ""),
                ("order.barcode", "200000000011"),
                ("order.status_url", url.as_str()),
                ("order.received", "22 ноября 2026"),
                ("order.received_time", "09:17"),
                ("order.issued", "23 ноября 2026"),
                ("order.device", "Планшет Гамма X71"),
                ("order.device_type", "Планшет"),
                ("order.brand", "Гамма"),
                ("order.model", "X71"),
                ("order.serial", "S-9273"),
                ("order.password", "0000"),
                ("order.pattern", "1 · 2 · 3 · 6"),
                ("order.color", "Синий"),
                ("order.completeness", "Кабель"),
                ("order.condition", "Потёртости"),
                ("order.malfunction", "Не заряжается"),
                ("order.work_done", "Замена гнезда"),
                ("order.master", "Мастер Тестов"),
                (
                    "order.estimate",
                    "от 1\u{202f}000 до 2\u{202f}500\u{a0}руб.",
                ),
                ("order.prepayment", "500\u{a0}руб."),
                ("order.waiver", ""),
                ("order.discount", "200\u{a0}руб."),
                ("order.urgency_fee", "100\u{a0}руб."),
                ("order.price", "2\u{202f}000\u{a0}руб."),
                ("order.due", "1\u{202f}400\u{a0}руб."),
                ("order.paid", "850\u{a0}руб."),
                ("order.remaining", "1\u{202f}050\u{a0}руб."),
                ("order.warranty", "93 дня"),
                ("client.name", "Ирина Тестова"),
                ("client.phone", "+7 900 000-00-00"),
                ("client.phones", "+7 900 000-00-00, 20-00-00"),
                ("client.address", "ул. Парковая, 72"),
                ("firm.name", "Сервис"),
                ("firm.phone", "+7 900 000-00-01"),
                ("firm.details", "ул. Мастеров, 5"),
                ("firm.legal", "ИНН 000000000000"),
                ("firm.intake_terms", "Принято.\nДиагностика."),
                ("firm.issue_terms", "Претензий нет."),
                ("firm.telegram", "https://t.me/example_service"),
                ("firm.google_maps", "https://maps.google.com/?q=example"),
                ("firm.yandex_maps", "https://yandex.ru/maps/?text=example"),
                ("link.2gis", "https://2gis.ru/workshop"),
                ("link.max", "https://max.ru/workshop"),
                ("link.telegram", "https://t.me/example_service"),
                ("link.google_maps", "https://maps.google.com/?q=example"),
                ("link.yandex_maps", "https://yandex.ru/maps/?text=example"),
                ("point.name", "Центральная"),
                ("point.address", "ул. Садовая, 17"),
                ("point.phone", "11-22-33"),
                ("point.hours", "Ежедневно"),
                ("doc.date", "25 ноября 2026"),
            ]);
            for kind in [
                DocumentKind::IntakeAct,
                DocumentKind::IssueAct,
                DocumentKind::WarrantyIntakeAct,
                DocumentKind::WarrantyIssueAct,
                DocumentKind::Sticker,
            ] {
                let data = core
                    .document_data(&admin(), &request(kind, Some(order.id)))
                    .await
                    .unwrap();
                check_document_fields(&format!("{label}: {kind:?}"), &data, &expected);
                assert!(!format!("{data:?}").contains(&key));
                assert_eq!(data.barcode.as_deref(), Some("200000000011"));
                assert!(!data.blank, "{label}");
            }
        }
    }

    #[tokio::test]
    async fn document_fields_exact_minimal_order() {
        for (label, db) in mw_db::testing::all_backends().await {
            let core = core_on_22_november(db).await;
            let order = core
                .create_order(
                    &admin(),
                    NewOrder {
                        client: ClientRef::New(NewClient {
                            full_name: "Тест".into(),
                            ..Default::default()
                        }),
                        device_type: "Телефон".into(),
                        brand: "Тест".into(),
                        model: "А7".into(),
                        malfunction: "Нет связи".into(),
                        ..Default::default()
                    },
                )
                .await
                .unwrap();
            let mut expected = initial_own_fields();
            expected.extend([
                ("order.number", "1"),
                ("order.warranty_source", ""),
                ("order.warranty_decision", ""),
                ("order.barcode", "200000000011"),
                ("order.status_url", ""),
                ("order.received", "22 ноября 2026"),
                ("order.received_time", "09:00"),
                ("order.issued", ""),
                ("order.device", "Телефон Тест А7"),
                ("order.device_type", "Телефон"),
                ("order.brand", "Тест"),
                ("order.model", "А7"),
                ("order.serial", ""),
                ("order.password", ""),
                ("order.pattern", ""),
                ("order.color", ""),
                ("order.completeness", ""),
                ("order.condition", ""),
                ("order.malfunction", "Нет связи"),
                ("order.work_done", ""),
                ("order.master", ""),
                ("order.estimate", ""),
                ("order.prepayment", ""),
                ("order.waiver", ""),
                ("order.discount", ""),
                ("order.urgency_fee", ""),
                ("order.price", ""),
                ("order.due", ""),
                ("order.paid", ""),
                ("order.remaining", ""),
                ("order.warranty", ""),
                ("client.name", "Тест"),
                ("client.phone", ""),
                ("client.phones", ""),
                ("client.address", ""),
            ]);
            let data = core
                .document_data(&admin(), &request(DocumentKind::IntakeAct, Some(order.id)))
                .await
                .unwrap();
            check_document_fields(label, &data, &expected);
            assert_eq!(data.barcode.as_deref(), Some("200000000011"));
            assert!(!data.blank, "{label}");
        }
    }

    #[tokio::test]
    async fn document_fields_exact_rack_and_cells() {
        for (label, db) in mw_db::testing::all_backends().await {
            let core = core_on_22_november(db).await;
            let mut settings = core.settings();
            settings.firm_links[2].url = "https://example.org/?price=250₽".into();
            settings.firm_links[2].qr_icon = Some("telegram".into());
            let rack = core
                .create_stock_rack(
                    &admin(),
                    crate::NewStockRack {
                        code: "Q7".into(),
                        label: "Шлейфы".into(),
                        shelves: 2,
                        cells_per_shelf: 3,
                        service_point_id: None,
                    },
                )
                .await
                .unwrap();
            let (_, docs, _, _, _) = core
                .cell_stickers_prepared(
                    &admin(),
                    CellStickerRequest {
                        rack_id: rack.id,
                        cell: None,
                        options: RenderOptions::default(),
                        pages: None,
                    },
                    &settings,
                )
                .await
                .unwrap();
            let cases = [
                ("Q7", "", ""),
                ("Q7-1-1", "1", "1"),
                ("Q7-1-2", "1", "2"),
                ("Q7-1-3", "1", "3"),
                ("Q7-2-1", "2", "1"),
                ("Q7-2-2", "2", "2"),
                ("Q7-2-3", "2", "3"),
            ];
            assert_eq!(docs.len(), cases.len(), "{label}");
            for (data, (code, shelf, number)) in docs.iter().zip(cases) {
                let mut expected = initial_own_fields();
                expected.extend([
                    ("link.telegram", "https://example.org/?price=250₽"),
                    ("firm.telegram", "https://example.org/?price=250₽"),
                    ("cell.rack", "Шлейфы"),
                    ("cell.code", code),
                    ("cell.shelf", shelf),
                    ("cell.number", number),
                ]);
                check_document_fields(&format!("{label}: {code}"), data, &expected);
                assert_eq!(data.barcode.as_deref(), Some(code));
                assert!(!data.blank, "{label}");
            }
        }
    }

    /// Пароль устройства — как записан, графический ключ — точками через «·».
    #[tokio::test]
    async fn password_and_pattern_reach_the_document_data() {
        for (label, db) in mw_db::testing::all_backends().await {
            let core = core_on_22_november(db).await;
            let device = NewOrder {
                device_type: "Смартфон".into(),
                brand: "Samsung".into(),
                model: "Galaxy A52".into(),
                malfunction: "Не включается".into(),
                ..Default::default()
            };
            let new = NewOrder {
                client: ClientRef::New(NewClient {
                    full_name: "Петров Пётр".into(),
                    ..Default::default()
                }),
                device_password: "0000".into(),
                device_pattern: "1236".into(),
                ..device.clone()
            };
            let order = core.create_order(&admin(), new).await.unwrap();
            for kind in [DocumentKind::IntakeAct, DocumentKind::IssueAct] {
                let data = core
                    .document_data(&admin(), &request(kind, Some(order.id)))
                    .await
                    .unwrap();
                assert_eq!(data.values["order.password"], "0000", "{label}: {kind:?}");
                assert_eq!(
                    data.values["order.pattern"], "1 · 2 · 3 · 6",
                    "{label}: {kind:?}"
                );
            }
            // Без пароля и ключа — пусто.
            let new = NewOrder {
                client: ClientRef::Existing(order.client_id),
                ..device
            };
            let bare = core.create_order(&admin(), new).await.unwrap();
            let data = core
                .document_data(&admin(), &request(DocumentKind::IntakeAct, Some(bare.id)))
                .await
                .unwrap();
            assert_eq!(data.values["order.password"], "", "{label}");
            assert_eq!(data.values["order.pattern"], "", "{label}");
        }
    }

    /// Пустой акт: только свои поля фирмы, точка по умолчанию и дата; поля заказа и клиента — линии.
    #[tokio::test]
    async fn document_fields_exact_blank_and_calibration() {
        for (label, db) in mw_db::testing::all_backends().await {
            let core = core_on_22_november(db).await;
            let point = core
                .create_service_point(&admin(), "Центральная")
                .await
                .unwrap();
            let settings = SettingsPatch {
                firm_name: Some("Сервис".into()),
                default_service_point_id: Some(Some(point.id)),
                ..Default::default()
            };
            core.update_settings(&admin(), settings).await.unwrap();
            let data = core
                .document_data(&admin(), &request(DocumentKind::BlankIntakeAct, None))
                .await
                .unwrap();
            let mut expected = initial_own_fields();
            expected.extend([("firm.name", "Сервис"), ("point.name", "Центральная")]);
            check_document_fields(label, &data, &expected);
            assert!(data.blank && data.barcode.is_none(), "{label}");

            let calibration = core
                .document_data(&admin(), &request(DocumentKind::Calibration, Some(1)))
                .await
                .unwrap();
            assert_eq!(calibration, DocumentData::default(), "{label}");
        }
    }

    /// Образец: заказ, клиент и дата — примеры; фирма и точка — из настроек, где они заданы.
    #[tokio::test]
    async fn sample_takes_the_firm_and_the_point_from_the_settings_where_set() {
        for (label, db) in mw_db::testing::all_backends().await {
            let clock = Arc::new(FixedClock::new(
                Utc.with_ymd_and_hms(2027, 3, 8, 9, 0, 0).unwrap(),
            ));
            let core = Core::open(db, clock, "UTC").await.unwrap();
            let point = core
                .create_service_point(&admin(), "Северная")
                .await
                .unwrap();
            let settings = SettingsPatch {
                firm_name: Some("Сервис".into()),
                intake_terms: Some("Принято.<br>Без вскрытия.".into()),
                intake_terms_guard: Some(TermsGuard {
                    expected: initial_terms(None),
                    formatted: true,
                }),
                default_service_point_id: Some(Some(point.id)),
                ..Default::default()
            };
            core.update_settings(&admin(), settings).await.unwrap();
            let sample = DocumentRequest {
                sample: true,
                ..request(DocumentKind::IssueAct, None)
            };
            let data = core.document_data(&admin(), &sample).await.unwrap();
            let expected = sample_data(DocumentKind::IssueAct);
            let keys: BTreeSet<String> = data.values.keys().cloned().collect();
            // Ссылки по умолчанию включены; Google Карт в списке нет, значит, нет и `firm.google_maps`.
            let all = keys_with_links(
                &["yandex_maps", "2gis", "telegram", "max"],
                &["telegram", "yandex_maps"],
            );
            assert_eq!(keys, all, "{label}");
            for (key, value) in &data.values {
                let wanted = match key.as_str() {
                    "firm.name" => "Сервис",
                    "firm.intake_terms" => "Принято.\nБез вскрытия.",
                    "firm.issue_terms" => mw_domain::act_terms::TERMS_V1,
                    "point.name" => "Северная",
                    _ => expected.values[key].as_str(),
                };
                assert_eq!(value, wanted, "{label}: {key}");
            }
            assert_eq!(data.values["doc.date"], "27 ноября 2026", "{label}");
            assert_eq!(data.barcode, expected.barcode, "{label}");
            assert!(!data.blank, "{label}");
        }
    }

    /// Выбранной страницы нет в документе — ошибка поля `pages`, а не внутренняя.
    #[test]
    fn missing_pages_are_a_field_error() {
        let e = docs_error(DocsError::NoPages, DocumentKind::IntakeAct);
        assert!(
            matches!(&e, CoreError::Validation(f) if *f == vec![FieldError::new("pages", "out_of_range")]),
            "{e:?}"
        );
    }

    #[test]
    fn unsafe_qr_icon_is_a_field_error() {
        let e = docs_error(DocsError::QrIcon, DocumentKind::IntakeAct);
        assert!(
            matches!(&e, CoreError::Validation(f) if *f == vec![FieldError::new("qr_icon", "unreadable")]),
            "{e:?}"
        );
    }

    /// Задание дольше бюджета — ошибка проверки, а не внутренняя.
    #[test]
    fn too_slow_is_a_validation_error() {
        let e = docs_error(DocsError::TooSlow, DocumentKind::IntakeAct);
        assert!(
            matches!(&e, CoreError::Validation(f) if *f == vec![FieldError::new("documents", "too_slow")]),
            "{e:?}"
        );
    }

    /// Отказы своего кода: предел документа и падение процесса — ошибки шаблона, недоступный
    /// процесс — 503, ошибки компиляции — `TemplateCode`, не больше 20.
    #[test]
    fn code_failures_map_to_core_errors() {
        let kind = DocumentKind::IntakeAct;
        let fields = |e: CoreError| match e {
            CoreError::Validation(fields) => fields,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            fields(docs_error(DocsError::CodeTimeout, kind)),
            [FieldError::new("template", "code_timeout")]
        );
        assert_eq!(
            fields(docs_error(DocsError::WorkerCrashed, kind)),
            [FieldError::new("template", "code_crashed")]
        );
        let e = docs_error(DocsError::WorkerUnavailable("нет программы".into()), kind);
        assert!(
            matches!(e, CoreError::Unavailable(NO_CODE_RENDERER)),
            "{e:?}"
        );
        let many: Vec<CodeDiagnostic> = (0..21)
            .map(|i| CodeDiagnostic {
                place: None,
                message: format!("ошибка {i}"),
                hints: Vec::new(),
            })
            .collect();
        match docs_error(DocsError::Code(many.clone()), kind) {
            CoreError::TemplateCode(d) => assert_eq!(d, many[..20]),
            other => panic!("{other:?}"),
        }
    }

    /// Запасной путь печати шаблона со своим кодом — только для отказов своего кода, в том числе
    /// PDF и PNG, которые не собрались (у typst-pdf есть ошибки только выгрузки: файл приложен
    /// дважды, ссылки); пределы страниц, пикселей и времени задания отвечают ошибкой, как раньше.
    #[test]
    fn only_code_refusals_print_the_standard() {
        for refusal in [
            JobFailure::NoCodeRenderer,
            JobFailure::Docs(DocsError::Code(Vec::new())),
            JobFailure::Docs(DocsError::CodeTimeout),
            JobFailure::Docs(DocsError::WorkerCrashed),
            JobFailure::Docs(DocsError::WorkerUnavailable("нет программы".into())),
            JobFailure::Docs(DocsError::Pdf(vec![
                "attempted to attach file a.txt twice".into(),
            ])),
            JobFailure::Docs(DocsError::Png("сбой кодировщика".into())),
        ] {
            assert!(refusal.is_code_refusal(), "{refusal}");
        }
        for other in [
            JobFailure::Docs(DocsError::TooManyPages(51)),
            JobFailure::Docs(DocsError::TooManyPixels),
            JobFailure::Docs(DocsError::TooSlow),
            JobFailure::Docs(DocsError::Dpi(1)),
            JobFailure::Docs(DocsError::BadFileName("../x".into())),
            JobFailure::Docs(DocsError::NoPages),
            JobFailure::Docs(DocsError::QrIcon),
            JobFailure::Core(CoreError::Internal("сбой".into())),
        ] {
            assert!(!other.is_code_refusal(), "{other}");
        }
    }

    /// В журнал отказа своего кода не попадают тексты ошибок Typst: в них может быть значение поля
    /// (`#panic(v("client.name"))`) или строка любой длины. Только число ошибок и их места, вид
    /// отказа и наша причина недоступности процесса.
    #[test]
    fn refusal_summary_has_no_diagnostic_text() {
        let secret = "Иван Секретов";
        let code = DocsError::Code(vec![
            CodeDiagnostic {
                place: Some(CodePlace {
                    block: vec![1, 0, 2],
                    line: 3,
                    column: 7,
                }),
                message: format!("panicked with: \"{secret}\""),
                hints: vec![secret.to_owned()],
            },
            CodeDiagnostic {
                place: None,
                message: secret.repeat(10_000),
                hints: Vec::new(),
            },
        ]);
        let summary = refusal_summary(&JobFailure::Docs(code));
        assert!(!summary.contains("Секретов"), "{summary}");
        assert!(summary.contains("ошибок в своём коде: 2"), "{summary}");
        assert!(
            summary.contains("блок 1.0.2, строка 3, знак 7"),
            "{summary}"
        );
        assert!(summary.len() < 200, "{summary}");

        for failure in [
            DocsError::Pdf(vec![format!("attempted to attach file {secret} twice")]),
            DocsError::Png(secret.to_owned()),
            DocsError::Compile(vec![secret.to_owned()]),
            DocsError::BadFileName(secret.to_owned()),
        ] {
            let summary = refusal_summary(&JobFailure::Docs(failure));
            assert!(!summary.contains("Секретов"), "{summary}");
            assert!(!summary.is_empty());
        }
        let summary = refusal_summary(&JobFailure::Docs(DocsError::WorkerUnavailable(
            "не готов за 60 с".into(),
        )));
        assert!(summary.contains("не готов за 60 с"), "{summary}");
        let kinds: BTreeSet<String> = [
            JobFailure::NoCodeRenderer,
            JobFailure::Docs(DocsError::CodeTimeout),
            JobFailure::Docs(DocsError::WorkerCrashed),
        ]
        .iter()
        .map(refusal_summary)
        .collect();
        assert_eq!(kinds.len(), 3, "{kinds:?}");
    }

    /// Недоступный или не настроенный процесс-рендерер — `error!` и на пути печати; остальные отказы
    /// своего кода — `warn!`.
    #[test]
    fn missing_renderer_is_an_error_on_the_print_path() {
        assert!(JobFailure::NoCodeRenderer.renderer_missing());
        assert!(JobFailure::Docs(DocsError::WorkerUnavailable("нет".into())).renderer_missing());
        for other in [
            DocsError::CodeTimeout,
            DocsError::WorkerCrashed,
            DocsError::Code(Vec::new()),
            DocsError::Pdf(Vec::new()),
        ] {
            assert!(!JobFailure::Docs(other).renderer_missing());
        }
    }

    #[test]
    fn dates_name_the_month_in_the_genitive() {
        let date = |y, m, d| NaiveDate::from_ymd_opt(y, m, d).unwrap();
        assert_eq!(date_ru(date(2026, 11, 22)), "22 ноября 2026");
        assert_eq!(date_ru(date(2027, 1, 1)), "1 января 2027");
        assert_eq!(date_ru(date(2026, 5, 9)), "9 мая 2026");
        assert_eq!(date_ru(date(2026, 12, 31)), "31 декабря 2026");
    }

    #[test]
    fn device_joins_type_brand_and_model_present() {
        assert_eq!(
            device_line("Смартфон", "Samsung", "Galaxy A52"),
            "Смартфон Samsung Galaxy A52"
        );
        assert_eq!(device_line("", " Apple ", "iPhone"), "Apple iPhone");
        assert_eq!(device_line("Ноутбук", "", ""), "Ноутбук");
        assert_eq!(device_line("", "", ""), "");
    }

    #[test]
    fn estimate_is_a_range_one_sum_or_nothing() {
        let rub = |r| Some(Money::from_rubles(r));
        assert_eq!(
            estimate_text(rub(1000), rub(2500), "₽"),
            "от 1\u{202f}000 до 2\u{202f}500\u{a0}руб."
        );
        assert_eq!(
            estimate_text(rub(1000), None, "₽"),
            "1\u{202f}000\u{a0}руб."
        );
        assert_eq!(estimate_text(None, rub(2500), "$"), "2\u{202f}500\u{a0}$");
        assert_eq!(estimate_text(rub(800), rub(800), "₽"), "800\u{a0}руб.");
        assert_eq!(estimate_text(None, None, "₽"), "");
    }

    #[test]
    fn amount_due_and_remaining_include_discounts_and_actual_payments() -> Result<(), CoreError> {
        let rub = Money::from_rubles;
        let settlement = OrderSettlement::default();
        for (price, discount, paid, expected) in [
            (Some(rub(2000)), rub(200), rub(500), Some(rub(1300))),
            (Some(rub(1000)), Money::ZERO, rub(1500), Some(rub(-500))),
            (Some(rub(1000)), Money::ZERO, rub(1300), Some(rub(-300))),
            (
                Some(Money::ZERO),
                Money::ZERO,
                Money::ZERO,
                Some(Money::ZERO),
            ),
            (None, rub(200), rub(500), None),
        ] {
            let totals = settlement.totals(price, Money::ZERO, discount, paid)?;
            assert_eq!(totals.due(paid).unwrap(), expected);
            assert_eq!(totals.balance, expected);
        }
        Ok(())
    }
}
