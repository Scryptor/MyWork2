//! Compiling Typst source and turning the result into PDF and PNG.

use std::num::NonZeroUsize;

use mw_domain::document_regions::EditorPage;
use mw_domain::pages::PageSelection;
use serde::{Deserialize, Serialize};
use typst::World;
use typst::diag::SourceDiagnostic;
use typst::layout::{Abs, PageRanges, Size};
use typst::utils::Scalar;
use typst_layout::PagedDocument;
use typst_pdf::PdfOptions;
use typst_render::RenderOptions;

use crate::fonts::FontSet;
use crate::model::CodeDiagnostic;
use crate::typst_gen::CodeSources;
use crate::typst_gen::markers::MarkerIndex;
use crate::world::DocsWorld;

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum DocsError {
    /// Typst rejected the source; one line per error.
    #[error("document does not compile: {}", .0.join("; "))]
    Compile(Vec<String>),
    /// The author's own Typst code does not compile: every error of a template with code blocks.
    #[error("own Typst code does not compile: {}", code_messages(.0))]
    Code(Vec<CodeDiagnostic>),
    #[error("cannot produce PDF: {}", .0.join("; "))]
    Pdf(Vec<String>),
    #[error("cannot produce PNG: {0}")]
    Png(String),
    #[error("invalid virtual file name: {0}")]
    BadFileName(String),
    #[error("invalid resolution: {0} dpi")]
    Dpi(u32),
    /// The caller refused a document with more pages than it allows.
    #[error("document has {0} pages, more than allowed")]
    TooManyPages(usize),
    /// The caller refused a raster larger than it allows.
    #[error("raster page is too large")]
    TooManyPixels,
    /// Истёк срок компиляции и формирования файла.
    #[error("rendering took longer than its budget")]
    TooSlow,
    /// A document of a template with the author's code compiled longer than the limit for one
    /// document; the render process was killed.
    #[error("a document took longer than the code time limit")]
    CodeTimeout,
    /// The render process exited or broke the protocol in the middle of a job.
    #[error("the render process stopped during the job")]
    WorkerCrashed,
    /// The render process did not start or did not get ready in time (the reason).
    #[error("the render process is unavailable: {0}")]
    WorkerUnavailable(String),
    #[error("{}", mw_qr::UNREADABLE)]
    QrIcon,
    /// A chosen page is not in the document.
    #[error("the chosen pages are not in the document")]
    NoPages,
}

/// [`DocsError`] на проводе процесса-рендерера (`wire`): те же варианты с теми же данными, в JSON —
/// внешний тег serde: `{"Code":[…]}`, `{"TooManyPages":3}`, `"TooSlow"`. Отдельный тип, чтобы
/// ошибка библиотеки не становилась форматом обмена; новый вариант `DocsError` не соберётся, пока
/// его нет здесь.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum WireError {
    Compile(Vec<String>),
    Code(Vec<CodeDiagnostic>),
    Pdf(Vec<String>),
    Png(String),
    BadFileName(String),
    Dpi(u32),
    TooManyPages(usize),
    TooManyPixels,
    TooSlow,
    CodeTimeout,
    WorkerCrashed,
    WorkerUnavailable(String),
    QrIcon,
    NoPages,
}

impl From<DocsError> for WireError {
    fn from(error: DocsError) -> Self {
        match error {
            DocsError::Compile(lines) => Self::Compile(lines),
            DocsError::Code(diagnostics) => Self::Code(diagnostics),
            DocsError::Pdf(lines) => Self::Pdf(lines),
            DocsError::Png(message) => Self::Png(message),
            DocsError::BadFileName(name) => Self::BadFileName(name),
            DocsError::Dpi(dpi) => Self::Dpi(dpi),
            DocsError::TooManyPages(pages) => Self::TooManyPages(pages),
            DocsError::TooManyPixels => Self::TooManyPixels,
            DocsError::TooSlow => Self::TooSlow,
            DocsError::CodeTimeout => Self::CodeTimeout,
            DocsError::WorkerCrashed => Self::WorkerCrashed,
            DocsError::WorkerUnavailable(reason) => Self::WorkerUnavailable(reason),
            DocsError::QrIcon => Self::QrIcon,
            DocsError::NoPages => Self::NoPages,
        }
    }
}

impl From<WireError> for DocsError {
    fn from(error: WireError) -> Self {
        match error {
            WireError::Compile(lines) => Self::Compile(lines),
            WireError::Code(diagnostics) => Self::Code(diagnostics),
            WireError::Pdf(lines) => Self::Pdf(lines),
            WireError::Png(message) => Self::Png(message),
            WireError::BadFileName(name) => Self::BadFileName(name),
            WireError::Dpi(dpi) => Self::Dpi(dpi),
            WireError::TooManyPages(pages) => Self::TooManyPages(pages),
            WireError::TooManyPixels => Self::TooManyPixels,
            WireError::TooSlow => Self::TooSlow,
            WireError::CodeTimeout => Self::CodeTimeout,
            WireError::WorkerCrashed => Self::WorkerCrashed,
            WireError::WorkerUnavailable(reason) => Self::WorkerUnavailable(reason),
            WireError::QrIcon => Self::QrIcon,
            WireError::NoPages => Self::NoPages,
        }
    }
}

fn code_messages(diagnostics: &[CodeDiagnostic]) -> String {
    let messages: Vec<&str> = diagnostics.iter().map(|d| d.message.as_str()).collect();
    messages.join("; ")
}

/// A compiled document.
pub struct Rendered {
    doc: PagedDocument,
    editor_pages: Option<Vec<EditorPage>>,
}

/// Размер без вылетов. Как в `typst_render::render`, до умножения переходим к
/// f32 и округляем каждую сторону в точках. Иначе на границе мог пройти больший растр.
pub(crate) fn check_raster(size: Size, dpi: u32, max_pixels: f64) -> Result<(), DocsError> {
    if dpi == 0 || dpi > 1200 {
        return Err(DocsError::Dpi(dpi));
    }
    let per_pt = (f64::from(dpi) / 72.0) as f32;
    let dots = |v: Abs| f64::from((per_pt * v.to_pt() as f32).round().max(1.0));
    if dots(size.x) * dots(size.y) > max_pixels {
        return Err(DocsError::TooManyPixels);
    }
    Ok(())
}

/// Typst memoizes layout results globally; without eviction a long-running server grows without bound.
pub(crate) fn evict_cache() {
    comemo::evict(30);
}

fn messages(errors: impl IntoIterator<Item = SourceDiagnostic>) -> Vec<String> {
    errors
        .into_iter()
        .map(|e| {
            let mut line = e.message.to_string();
            for hint in &e.hints {
                line.push_str(" (hint: ");
                line.push_str(&hint.v);
                line.push(')');
            }
            line
        })
        .collect()
}

/// Compiles `main` with the virtual `files` (name, bytes). `code` are the sources of a template with
/// the author's code: its errors, all of them, become [`DocsError::Code`].
pub(crate) fn compile(
    main: String,
    code: Option<CodeSources>,
    files: Vec<(String, Vec<u8>)>,
    fonts: &FontSet,
) -> Result<Rendered, DocsError> {
    compile_document(main, code, files, fonts, None)
}

pub(crate) fn compile_document(
    main: String,
    code: Option<CodeSources>,
    files: Vec<(String, Vec<u8>)>,
    fonts: &FontSet,
    marks: Option<MarkerIndex>,
) -> Result<Rendered, DocsError> {
    let sources = code.as_ref().map(CodeSources::sources).unwrap_or_default();
    let world = DocsWorld::new(main, sources, files, fonts)?;
    let output = typst::compile::<PagedDocument>(&world).output;
    evict_cache();
    match (output, code) {
        (Ok(doc), _) => {
            let editor_pages = marks.map(|mut marks| {
                marks.source = world.source(world.main()).ok();
                crate::regions::collect_regions(&doc, &marks)
            });
            Ok(Rendered { doc, editor_pages })
        }
        (Err(errors), Some(code)) => Err(DocsError::Code(code.diagnostics(&world, errors))),
        (Err(errors), None) => Err(DocsError::Compile(messages(errors))),
    }
}

/// Склеивает документы в один: страницы по порядку, сведения о документе (`info`) берутся у первого.
/// Страницы уже разложены и сохраняют свои номера. Пустой список даёт пустой документ без страниц.
pub fn merge(docs: Vec<Rendered>) -> Rendered {
    let mut info = typst::model::DocumentInfo::default();
    let mut pages = typst::diag::EcoVec::new();
    for (i, mut rendered) in docs.into_iter().enumerate() {
        if i == 0 {
            info = std::mem::take(rendered.doc.info_mut());
        }
        pages.extend(rendered.doc.pages().iter().cloned());
    }
    Rendered {
        doc: PagedDocument::new(pages, info),
        editor_pages: None,
    }
}

impl Rendered {
    /// Карта тех же листов, которые получит редактор. При печати и склейке её нет.
    pub fn editor_pages(&self) -> Option<&[EditorPage]> {
        self.editor_pages.as_deref()
    }

    /// Передаём карту в результат задания без копирования её областей.
    pub(crate) fn take_editor_pages(&mut self) -> Option<Vec<EditorPage>> {
        self.editor_pages.take()
    }

    /// The laid-out document, for tests that look at the positions of what is printed.
    #[cfg(any(test, feature = "testing"))]
    pub fn document(&self) -> &PagedDocument {
        &self.doc
    }

    /// Families of the fonts the text of the document is set in. Only with the `testing` feature.
    #[cfg(feature = "testing")]
    pub fn font_families(&self) -> std::collections::BTreeSet<String> {
        fn walk(frame: &typst::layout::Frame, out: &mut std::collections::BTreeSet<String>) {
            use typst::layout::FrameItem;
            for (_, item) in frame.items() {
                match item {
                    FrameItem::Text(text) => {
                        out.insert(text.font.info().family.clone());
                    }
                    FrameItem::Group(group) => walk(&group.frame, out),
                    _ => {}
                }
            }
        }
        let mut out = std::collections::BTreeSet::new();
        for page in self.doc.pages() {
            walk(&page.frame, &mut out);
        }
        out
    }

    pub fn page_count(&self) -> usize {
        self.doc.pages().len()
    }

    /// Предупреждение только по тем страницам, которые попадут в задание.
    pub(crate) fn qr_min_size_mm(&self, pages: Option<&PageSelection>, dpi: u32) -> Option<u16> {
        self.doc
            .pages()
            .iter()
            .enumerate()
            .filter(|(i, _)| pages.is_none_or(|p| p.contains(i + 1)))
            .filter_map(|(_, page)| crate::qr::recommended_size_mm(&page.frame, dpi))
            .max()
    }

    /// Size of the first page in millimetres (width, height); `(0, 0)` for a document without pages.
    pub fn page_size_mm(&self) -> (f64, f64) {
        self.page_size_mm_of(1)
    }

    /// Size of page `page` (from 1) in millimetres (width, height); `(0, 0)` when there is no such page.
    pub fn page_size_mm_of(&self, page: usize) -> (f64, f64) {
        page.checked_sub(1)
            .and_then(|i| self.doc.pages().get(i))
            .map(|p| {
                let size = p.frame.size();
                (size.x.to_mm(), size.y.to_mm())
            })
            .unwrap_or((0.0, 0.0))
    }

    /// PDF of the whole document.
    pub fn pdf(&self) -> Result<Vec<u8>, DocsError> {
        self.pdf_selected(None)
    }

    /// PDF of the pages `pages` (with `None` all of them): typst-pdf leaves the others out, links to
    /// them too. A chosen page beyond the document — [`DocsError::NoPages`]. The PDF of chosen pages
    /// is not tagged: typst-pdf builds the tags of the whole document only.
    pub fn pdf_selected(&self, pages: Option<&PageSelection>) -> Result<Vec<u8>, DocsError> {
        self.check_pages(pages)?;
        let options = PdfOptions {
            page_ranges: pages.map(page_ranges),
            tagged: pages.is_none(),
            ..PdfOptions::default()
        };
        let bytes = typst_pdf::pdf(&self.doc, &options).map_err(|e| DocsError::Pdf(messages(e)));
        evict_cache();
        bytes
    }

    /// One PNG per page at `dpi` dots per inch.
    pub fn png_pages(&self, dpi: u32) -> Result<Vec<Vec<u8>>, DocsError> {
        self.png_selected(dpi, None)
    }

    /// One PNG per page of `pages` (with `None` of every page) at `dpi` dots per inch. A chosen page
    /// beyond the document — [`DocsError::NoPages`].
    pub fn png_selected(
        &self,
        dpi: u32,
        pages: Option<&PageSelection>,
    ) -> Result<Vec<Vec<u8>>, DocsError> {
        self.png_checked(dpi, pages, f64::INFINITY, || Ok(()))
    }

    /// До выделения растров проверяем все выбранные листы по реальной геометрии.
    /// Проверка срока между листами позволяет остановиться посреди большой пачки.
    pub(crate) fn png_checked(
        &self,
        dpi: u32,
        pages: Option<&PageSelection>,
        max_pixels: f64,
        check_time: impl Fn() -> Result<(), DocsError>,
    ) -> Result<Vec<Vec<u8>>, DocsError> {
        if dpi == 0 || dpi > 1200 {
            return Err(DocsError::Dpi(dpi));
        }
        self.check_pages(pages)?;
        let options = RenderOptions {
            pixel_per_pt: Scalar::new(f64::from(dpi) / 72.0),
            render_bleed: false,
        };
        let selected = self
            .doc
            .pages()
            .iter()
            .enumerate()
            .filter(|(i, _)| pages.is_none_or(|p| p.contains(i + 1)));
        for (_, page) in selected.clone() {
            check_raster(page.frame.size(), dpi, max_pixels)?;
        }
        let pngs = selected
            .map(|(_, page)| {
                check_time()?;
                typst_render::render(page, &options)
                    .encode_png()
                    .map_err(|e| DocsError::Png(e.to_string()))
            })
            .collect();
        evict_cache();
        pngs
    }

    /// Every page of `pages` is in the document; otherwise [`DocsError::NoPages`]. `None` — all pages.
    pub fn check_pages(&self, pages: Option<&PageSelection>) -> Result<(), DocsError> {
        match pages.and_then(|p| p.as_slice().last()) {
            Some(&last) if usize::from(last) > self.page_count() => Err(DocsError::NoPages),
            _ => Ok(()),
        }
    }

    /// All text of the document, page by page, a new line where the baseline changes.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for page in self.doc.pages() {
            collect_text(&page.frame, &mut out);
            out.push('\n');
        }
        out
    }
}

/// The pages of `pages` for typst-pdf: a range of one page each (numbers from 1, never 0).
fn page_ranges(pages: &PageSelection) -> PageRanges {
    PageRanges::new(
        pages
            .as_slice()
            .iter()
            .map(|&page| {
                let page = NonZeroUsize::new(usize::from(page));
                page..=page
            })
            .collect(),
    )
}

/// Appends the text of a frame; group offsets are ignored (good enough for tests and checks).
fn collect_text(frame: &typst::layout::Frame, out: &mut String) {
    use typst::layout::FrameItem;
    let mut last_y = None;
    for (pos, item) in frame.items() {
        match item {
            FrameItem::Text(text) => {
                if last_y.is_some_and(|y| y != pos.y) {
                    out.push('\n');
                }
                last_y = Some(pos.y);
                out.push_str(&text.text);
            }
            FrameItem::Group(group) => collect_text(&group.frame, out),
            _ => {}
        }
    }
}
