//! Задание рендера: документы одного шаблона подряд в одном файле, с пределами страниц, пикселей и
//! времени. Задание — данные: его можно передать в JSON отдельному процессу, логотип идёт рядом
//! байтами.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use mw_domain::document_regions::EditorPage;
use mw_domain::pages::PageSelection;
use serde::{Deserialize, Serialize};

use crate::fonts::{FontSet, shared};
use crate::model::{Layout, Template};
use crate::render::{DocsError, check_raster, merge};
use crate::typst_gen::{DocumentData, RenderOptions, page_size, render_document};

/// Что построить: документы `docs` по шаблону `template`, подряд в одном файле.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub template: Template,
    pub options: RenderOptions,
    /// Логотип фирмы, один на всё задание; `DocumentData::logo` у `docs` не читается.
    #[serde(skip)]
    pub logo: Option<Arc<[u8]>>,
    /// Общие значки по ключам `link.<id>` передаются один раз на всю пачку.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub link_icons: BTreeMap<String, String>,
    /// Не пусто (проверяет вызывающий).
    pub docs: Vec<DocumentData>,
    pub output: JobOutput,
    pub limits: JobLimits,
    /// Какие страницы файла выгрузить; `None` — все. Поле появилось позже остальных: кадр задания
    /// без него читается как «все страницы».
    #[serde(default)]
    pub pages: Option<PageSelection>,
    /// Карта редактора — только для предпросмотра всех страниц одного документа.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub include_regions: bool,
}

impl Job {
    /// Заведомо невыполнимое задание отклоняется ещё до запуска процесса и компиляции.
    /// Реальное число и размеры листов дополнительно проверяются после вёрстки.
    pub(crate) fn check_limits(&self) -> Result<(), DocsError> {
        let sheets: usize = if self.template.layout == Layout::SheetPerCopy {
            2
        } else {
            1
        };
        if !self.docs.is_empty() && sheets > self.limits.max_pages {
            return Err(DocsError::TooManyPages(sheets));
        }
        let total = self.docs.len().saturating_mul(sheets);
        if total > self.limits.max_total_pages {
            return Err(DocsError::TooManyPages(total));
        }
        if let JobOutput::Png { dpi } = self.output {
            check_raster(
                page_size(&self.template, &self.options),
                dpi,
                self.limits.max_raster_pixels,
            )?;
        }
        Ok(())
    }
}

/// В шаблоне и самих документах могут быть личные сведения.
impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Job")
            .field("kind", &self.template.kind)
            .field("options", &self.options)
            .field("logo_bytes", &self.logo.as_deref().map(<[u8]>::len))
            .field("document_count", &self.docs.len())
            .field("output", &self.output)
            .field("limits", &self.limits)
            .field("pages", &self.pages)
            .finish()
    }
}

/// В каком виде отдать результат.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobOutput {
    Pdf,
    /// Страница PNG на каждый лист, `dpi` точек на дюйм.
    Png {
        dpi: u32,
    },
}

/// Пределы задания.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct JobLimits {
    /// Страниц в одном документе не больше.
    pub max_pages: usize,
    /// Страниц во всём задании не больше.
    pub max_total_pages: usize,
    /// Пикселей на страницу растра не больше (у [`JobOutput::Png`]).
    pub max_raster_pixels: f64,
    /// Сколько могут занять компиляция всех документов и формирование файла вместе.
    pub budget: Duration,
}

/// Построенный файл.
#[derive(Debug)]
pub struct JobResult {
    /// Страниц в файле: при выборе страниц — выбранных.
    pub page_count: usize,
    /// Сколько исходных актов с двумя экземплярами рядом не уместилось на один лист.
    pub split_acts: u32,
    /// Размер первой страницы файла, мм (ширина, высота).
    pub page_size_mm: (f64, f64),
    /// Среди выбранных документов есть штрихкод, который не поместился и напечатан текстом.
    pub barcode_text_only: bool,
    /// Рекомендуемая сторона слишком мелкого QR-кода на выбранных наклейках, мм.
    pub qr_min_size_mm: Option<u16>,
    /// По одной карте на каждую страницу PNG, в порядке изображений.
    pub editor_pages: Option<Vec<EditorPage>>,
    pub bytes: JobBytes,
}

/// PDF или PNG по странице.
pub enum JobBytes {
    Pdf(Vec<u8>),
    Png(Vec<Vec<u8>>),
}

/// В отладочном выводе — размеры, а не байты.
impl std::fmt::Debug for JobBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pdf(pdf) => write!(f, "Pdf({} bytes)", pdf.len()),
            Self::Png(pages) => {
                let sizes: Vec<usize> = pages.iter().map(Vec::len).collect();
                write!(f, "Png({sizes:?} bytes)")
            }
        }
    }
}

/// Выполняет `job` на общем наборе шрифтов ([`run_job_with_fonts`]).
pub fn run_job(job: &Job, on_compiled: &mut dyn FnMut(usize)) -> Result<JobResult, DocsError> {
    run_job_with_fonts(job, shared(), on_compiled)
}

/// Выполняет `job` на наборе шрифтов `fonts`. Документы компилируются по очереди; после каждого
/// проверяются пределы: страниц в нём больше `max_pages` — [`DocsError::TooManyPages`] с его
/// страницами, всего больше `max_total_pages` — то же со всеми; с начала задания прошло больше
/// `budget` — [`DocsError::TooSlow`]. Иначе зовётся `on_compiled` с номером документа. Один
/// документ берётся как есть, несколько склеиваются ([`merge`]). С выбором `pages` в файл идут
/// только эти страницы; выбранной страницы нет в документе — [`DocsError::NoPages`]. Проверяем
/// размер растра по параметрам до компиляции, затем по каждому выбранному листу.
pub fn run_job_with_fonts(
    job: &Job,
    fonts: &FontSet,
    on_compiled: &mut dyn FnMut(usize),
) -> Result<JobResult, DocsError> {
    let started = Instant::now();
    let limits = &job.limits;
    job.check_limits()?;
    let check_time = || {
        if started.elapsed() > limits.budget {
            Err(DocsError::TooSlow)
        } else {
            Ok(())
        }
    };
    let editor = job.include_regions
        && matches!(job.output, JobOutput::Png { .. })
        && job.docs.len() == 1
        && job.pages.is_none();
    let mut docs = Vec::with_capacity(job.docs.len());
    let mut total = 0;
    let two_across = job.options.layout(&job.template) == Layout::TwoAcross;
    let mut split_acts = 0;
    let mut barcode_text_only = false;
    for (i, data) in job.docs.iter().enumerate() {
        check_time()?;
        let (doc, text_only) = render_document(
            &job.template,
            data,
            job.logo.as_deref(),
            &job.options,
            fonts,
            editor,
            &job.link_icons,
        )?;
        let pages = doc.page_count();
        // Считаем один раз на акт до склейки и отбора страниц.
        if two_across && pages > 1 {
            split_acts += 1;
        }
        if text_only
            && job.pages.as_ref().is_none_or(|selection| {
                selection
                    .as_slice()
                    .iter()
                    .any(|&page| (total + 1..=total + pages).contains(&usize::from(page)))
            })
        {
            barcode_text_only = true;
        }
        total += pages;
        if pages > limits.max_pages {
            return Err(DocsError::TooManyPages(pages));
        }
        if total > limits.max_total_pages {
            return Err(DocsError::TooManyPages(total));
        }
        check_time()?;
        on_compiled(i);
        docs.push(doc);
    }
    let doc = match <[_; 1]>::try_from(docs) {
        Ok([one]) => one,
        Err(docs) => merge(docs),
    };
    let pages = job.pages.as_ref();
    let label_dpi = job
        .options
        .dpi
        .filter(|&dpi| dpi > 0 && job.template.kind.is_label());
    let mut result = export_rendered(
        doc,
        pages,
        job.output,
        limits,
        check_time,
        barcode_text_only,
        label_dpi,
    )?;
    result.split_acts = split_acts;
    Ok(result)
}

/// Для шаблонов и фиксированных форм действуют одни пределы и правила выбора страниц.
pub(crate) fn export_rendered(
    mut doc: crate::Rendered,
    pages: Option<&PageSelection>,
    output: JobOutput,
    limits: &JobLimits,
    check_time: impl Fn() -> Result<(), DocsError>,
    barcode_text_only: bool,
    label_dpi: Option<u32>,
) -> Result<JobResult, DocsError> {
    doc.check_pages(pages)?;
    let editor_pages = doc.take_editor_pages();
    let first = pages
        .and_then(|p| p.as_slice().first())
        .map_or(1, |&page| usize::from(page));
    let page_size_mm = doc.page_size_mm_of(first);
    // У растра предпросмотра своё разрешение, по нему оценивать наклейку нельзя.
    let qr_min_size_mm = label_dpi.and_then(|dpi| doc.qr_min_size_mm(pages, dpi));
    check_time()?;
    let bytes = match output {
        JobOutput::Pdf => JobBytes::Pdf(doc.pdf_selected(pages)?),
        JobOutput::Png { dpi } => {
            JobBytes::Png(doc.png_checked(dpi, pages, limits.max_raster_pixels, &check_time)?)
        }
    };
    check_time()?;
    Ok(JobResult {
        page_count: pages.map_or(doc.page_count(), |p| p.as_slice().len()),
        split_acts: 0,
        page_size_mm,
        barcode_text_only,
        qr_min_size_mm,
        editor_pages,
        bytes,
    })
}
