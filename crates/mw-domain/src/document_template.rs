//! Модель шаблона документа — она же формат файла `.mwtemplate`: настройка страницы и вертикальный
//! поток блоков. Поток, а не холст: длинный текст сдвигает следующие блоки вниз, а не налезает на них.

mod print;

pub use crate::act_terms::{TermsGroup, TermsPart, TermsPartKind, TermsValue};
use crate::documents::DocumentKind;
use crate::validation::FieldError;
use print::PrintArea;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use utoipa::ToSchema;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Template {
    pub kind: DocumentKind,
    pub page: PageSetup,
    pub layout: Layout,
    /// Base text size.
    pub font_size_pt: f32,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PageSetup {
    pub size: PageSize,
    /// Swaps the width and the height of `size`.
    pub landscape: bool,
    pub margins_mm: Margins,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS, ToSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum PageSize {
    A4,
    A5,
    Custom { width_mm: f32, height_mm: f32 },
}

impl PageSize {
    /// Portrait (width, height) in mm.
    pub fn size_mm(self) -> (f32, f32) {
        match self {
            Self::A4 => (210.0, 297.0),
            Self::A5 => (148.0, 210.0),
            Self::Custom {
                width_mm,
                height_mm,
            } => (width_mm, height_mm),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Margins {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

/// How the copies of a document are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    /// One copy: blocks for a single copy (`Service`, `Client`) and `CopyLabel` are not printed.
    OnePerPage,
    /// The service copy in the upper half of the sheet, the client copy in the lower half, a dashed cut
    /// line between them. When a copy does not fit into its half, each copy gets its own sheet.
    TwoPerA4,
    /// Every copy on its own sheet of the template's page size: the service copy on the first, the
    /// client copy on the next. Not for stickers and calibration.
    SheetPerCopy,
    /// A4 landscape: the service copy on the left half, the client copy on the right, a vertical dashed
    /// cut line between them. When a copy does not fit into its half, each copy gets its own sheet
    /// (in the width of a half).
    TwoAcross,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Block {
    /// The copies the block is printed in.
    pub copies: CopyFilter,
    pub body: BlockBody,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub print: Option<BlockPrint>,
}

/// Параметры размещения одного блока в потоке бланка.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, TS, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct BlockPrint {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub before_mm: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub left_mm: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub right_mm: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cell_y_mm: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub gap_mm: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub leading_em: Option<f32>,
    pub band: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub picture: Option<PicturePosition>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub terms: Option<TermsPart>,
    pub keep_next: bool,
}

/// X от начала экземпляра, Y от верха участка, ширина места для рисунка.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PicturePosition {
    pub x_mm: f32,
    pub y_mm: f32,
    pub width_mm: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CopyFilter {
    Both,
    Service,
    Client,
}

/// Horizontal alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Left,
    Center,
    Right,
}

fn align_right() -> Align {
    Align::Right
}

/// Text in `Text`, `FieldRow::value`, `Signatures` and `Qr` may contain substitutions such as
/// `{заказ.номер}` (список — в модуле `fields` крейта `mw-docs`); an unknown one is printed as written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum BlockBody {
    Text {
        text: String,
        /// `None` — the template's `font_size_pt`.
        size_pt: Option<f32>,
        bold: bool,
        align: Align,
        /// One line that never wraps: line breaks become spaces and what does not fit is cut off with
        /// «…» at the right edge (stickers).
        #[serde(default)]
        one_line: bool,
        /// A frame (0.6 pt) around the text over the whole width of the column.
        #[serde(default)]
        frame: bool,
        /// After the substitutions every non-empty line becomes an item of a list «1.», «2.», …; a number
        /// typed at the start of a line is dropped. `one_line` wins: with it there is no numbering.
        #[serde(default)]
        numbered: bool,
    },
    /// A table «label — value».
    Fields {
        rows: Vec<FieldRow>,
        /// Full grid (0.4 pt), also in a blank form.
        #[serde(default)]
        grid: bool,
    },
    /// The order's UPC-A barcode; nothing when the document has no valid code. The module is 0.33 mm
    /// (with printer DPI, a whole number of dots) and shrinks when the code does not fit the width of
    /// the column: down to 2 dots, without DPI down to 0.25 mm.
    Barcode {
        /// Height of the regular bars; the guard bars are 5 modules longer.
        height_mm: f32,
        /// Print the digits under the bars.
        digits: bool,
        align: Align,
        /// In a single-copy document the bars grow to the height the other blocks leave free on the
        /// page, never lower than `height_mm` (one sticker for any label size). Counts only in
        /// [`Layout::OnePerPage`]; in the other layouts it is ignored.
        #[serde(default)]
        fill: bool,
        /// The module grows until the code fills the width of the column (with DPI by whole printer
        /// dots); never below the nominal 0.33 mm, except on a narrow label, where it shrinks as usual.
        #[serde(default)]
        stretch: bool,
    },
    /// The firm's logo (PNG from the settings) in a box `width_mm` × `height_mm`: the picture is
    /// scaled to fit it without distortion and sits at the top, `align` places the box (and the
    /// picture in it) on the line. Nothing, and no space, when the firm has no logo.
    Logo {
        width_mm: f32,
        height_mm: f32,
        align: Align,
    },
    /// QR-код для `link` после подстановок и обрезки пробелов. Размер `size_mm` ограничен шириной
    /// колонки, подпись `caption` выводится под кодом по центру. При пустой ссылке или подстановке
    /// блок не занимает места. Без `qr_icon` берётся значок ссылки, `none` отключает его в этом
    /// блоке. Для своего рисунка укажите имя встроенного значка или `png:` и PNG в base64.
    Qr {
        link: String,
        #[serde(
            default,
            deserialize_with = "read_qr_icon",
            skip_serializing_if = "empty_qr_icon"
        )]
        #[ts(optional)]
        qr_icon: Option<String>,
        size_mm: f32,
        caption: String,
        align: Align,
    },
    /// Numbered unlock pattern; empty when the order has no pattern.
    Pattern { size_mm: f32, align: Align },
    /// Two signature lines side by side, each after its caption.
    Signatures { left: String, right: String },
    /// A horizontal line across the column.
    Separator {},
    /// Vertical space.
    Spacer { mm: f32 },
    /// Columns of equal width, each a flow of blocks.
    Columns {
        #[schema(no_recursion)]
        columns: Vec<Vec<Block>>,
        gap_mm: f32,
    },
    /// «Экземпляр сервиса» or «Экземпляр клиента», by the copy.
    CopyLabel {
        #[serde(default = "align_right")]
        align: Align,
    },
    /// A test label for setting up a printer, as tall as the page area: a frame 0.3 mm inside its
    /// edges, a crosshair in the centre and a caption «W × H мм · N dpi · смещение X/Y» from the
    /// render options (page size, printer DPI when given, offset).
    CalibrationMarks {},
    /// The author's own Typst code: it prints whatever it likes in place of the block. Empty code is
    /// allowed and prints nothing.
    TypstCode { code: String },
}

/// Where in the author's Typst code a diagnostic points: the path of the block (`[i]`, or
/// `[i, column, j]` inside columns), the line and the column, both counted from 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct CodePlace {
    pub block: Vec<usize>,
    pub line: u32,
    pub column: u32,
}

/// One error of the author's Typst code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct CodeDiagnostic {
    #[schema(required = true)]
    pub place: Option<CodePlace>,
    pub message: String,
    pub hints: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FieldRow {
    /// Plain text, printed as written.
    pub label: String,
    /// Text with substitutions.
    pub value: String,
    /// Skip the row when every substitution in `value` is empty (a value without substitutions: when it
    /// is blank). A blank form keeps the row.
    pub hide_if_empty: bool,
    /// Print the row bold: both the label and the value.
    #[serde(default)]
    pub bold: bool,
}

fn empty_qr_icon(icon: &Option<String>) -> bool {
    icon.as_deref().is_none_or(str::is_empty)
}

fn read_qr_icon<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(Option::<String>::deserialize(d)?.filter(|s| !s.is_empty()))
}

pub const TEMPLATE_FILE_FORMAT: &str = "mwtemplate";
pub const TEMPLATE_FILE_VERSION: u32 = 9;
pub const QR_ICON_NONE: &str = "none";
pub const TEMPLATE_FILE_MAX_BYTES: usize = 1_048_576;

const MAX_BLOCKS: usize = 200;
const MAX_TEXT_CHARS: usize = 10_000;
const MAX_ROWS: usize = 50;
const MAX_LABEL_CHARS: usize = 200;
const MAX_VALUE_CHARS: usize = 2_000;
const MAX_CAPTION_CHARS: usize = 200;
/// Ссылка QR-блока, как она написана в шаблоне (с подстановками).
const MAX_QR_LINK_CHARS: usize = 500;
/// Все тексты шаблона вместе: подписи, значения, тексты блоков, подписи для подписей и подписи
/// QR-кодов (ссылки не печатаются текстом). Не даёт собрать шаблон, который печатается тысячами страниц.
const MAX_TEMPLATE_TEXT_CHARS: usize = 20_000;
/// Typst-код одного блока.
const MAX_CODE_CHARS: usize = 20_000;
/// Весь Typst-код шаблона, отдельно от бюджета текста.
const MAX_TEMPLATE_CODE_CHARS: usize = 50_000;
/// Минимальный размер места под содержимое, мм.
const MIN_CONTENT_MM: f32 = 10.0;

fn in_range(value: f32, min: f32, max: f32) -> bool {
    (min..=max).contains(&value)
}

fn check_range(errors: &mut Vec<FieldError>, field: String, value: f32, min: f32, max: f32) {
    if !in_range(value, min, max) {
        errors.push(FieldError::new(field, "out_of_range"));
    }
}

fn check_len(errors: &mut Vec<FieldError>, field: String, value: &str, max: usize) {
    if value.chars().count() > max {
        errors.push(FieldError::new(field, "too_long"));
    }
}

fn count_blocks(blocks: &[Block]) -> usize {
    blocks
        .iter()
        .map(|b| match &b.body {
            BlockBody::Columns { columns, .. } => {
                1 + columns.iter().map(|c| count_blocks(c)).sum::<usize>()
            }
            _ => 1,
        })
        .sum()
}

fn text_chars(blocks: &[Block]) -> usize {
    let n = |s: &str| s.chars().count();
    blocks
        .iter()
        .map(|b| match &b.body {
            BlockBody::Text { text, .. } => n(text),
            BlockBody::Fields { rows, .. } => rows.iter().map(|r| n(&r.label) + n(&r.value)).sum(),
            BlockBody::Signatures { left, right } => n(left) + n(right),
            BlockBody::Qr { caption, .. } => n(caption),
            BlockBody::Columns { columns, .. } => columns.iter().map(|c| text_chars(c)).sum(),
            _ => 0,
        })
        .sum()
}

fn code_chars(blocks: &[Block]) -> usize {
    blocks
        .iter()
        .map(|b| match &b.body {
            BlockBody::TypstCode { code } => code.chars().count(),
            BlockBody::Columns { columns, .. } => columns.iter().map(|c| code_chars(c)).sum(),
            _ => 0,
        })
        .sum()
}

fn has_qr_icon(blocks: &[Block]) -> bool {
    blocks.iter().any(|block| match &block.body {
        BlockBody::Qr { qr_icon, .. } => !empty_qr_icon(qr_icon),
        BlockBody::Columns { columns, .. } => columns.iter().any(|c| has_qr_icon(c)),
        _ => false,
    })
}

fn has_code_block(blocks: &[Block]) -> bool {
    blocks.iter().any(|b| match &b.body {
        BlockBody::TypstCode { .. } => true,
        BlockBody::Columns { columns, .. } => columns.iter().any(|c| has_code_block(c)),
        _ => false,
    })
}

/// Зазор между экземплярами. Посередине проходит линия разреза.
pub const CUT_GAP_MM: f32 = 8.0;
/// Отступ цифр от штрихкода.
pub const BARCODE_DIGITS_GAP_MM: f32 = 0.5;

/// Отступ подписи QR-кода. На небольшой стороне оставляем не менее 1 мм.
pub fn qr_caption_gap_mm(side_mm: f64) -> f64 {
    (side_mm * 0.1).max(1.0)
}

impl Template {
    /// Есть ли в шаблоне свой Typst-код (и в колонках): такой шаблон строится в процессе-рендерере.
    pub fn has_code(&self) -> bool {
        has_code_block(&self.blocks)
    }

    /// Проверяет границы шаблона. Поле ошибки — путь через точку: `blocks.{i}`, во вложенных
    /// `blocks.{i}.columns.{c}.{j}`, затем имя поля.
    pub fn validate(&self) -> Result<(), Vec<FieldError>> {
        // Встроенные PNG не входят в лимит печатного текста. До разбора
        // рисунков проверяем размер всего будущего файла вместе с обёрткой.
        if has_qr_icon(&self.blocks)
            && serde_json::to_vec(&TemplateFile::new(self.clone()))
                .is_ok_and(|file| file.len() > TEMPLATE_FILE_MAX_BYTES)
        {
            return Err(vec![FieldError::new("file", "too_large")]);
        }
        let mut errors = Vec::new();
        self.validate_page(&mut errors);
        match self.layout {
            Layout::TwoPerA4 => {
                if self.page.size != PageSize::A4 || self.page.landscape {
                    errors.push(FieldError::new("layout", "requires_a4"));
                }
                if self.kind.is_label() {
                    errors.push(FieldError::new("layout", "not_allowed"));
                }
            }
            Layout::SheetPerCopy => {
                if self.kind.is_label() {
                    errors.push(FieldError::new("layout", "not_allowed"));
                }
            }
            Layout::TwoAcross => {
                if self.page.size != PageSize::A4 || !self.page.landscape {
                    errors.push(FieldError::new("layout", "requires_a4_landscape"));
                }
                if self.kind.is_label() {
                    errors.push(FieldError::new("layout", "not_allowed"));
                }
            }
            Layout::OnePerPage => {}
        }
        check_range(
            &mut errors,
            "font_size_pt".into(),
            self.font_size_pt,
            5.0,
            36.0,
        );
        if count_blocks(&self.blocks) > MAX_BLOCKS {
            errors.push(FieldError::new("blocks", "too_many"));
        }
        if text_chars(&self.blocks) > MAX_TEMPLATE_TEXT_CHARS {
            errors.push(FieldError::new("blocks", "text_budget"));
        }
        if code_chars(&self.blocks) > MAX_TEMPLATE_CODE_CHARS {
            errors.push(FieldError::new("blocks", "code_budget"));
        }
        self.validate_blocks(
            &self.blocks,
            "blocks",
            PrintArea::for_copy(self),
            &mut errors,
        );
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }

    fn validate_page(&self, errors: &mut Vec<FieldError>) {
        let page = &self.page;
        if let PageSize::Custom {
            width_mm,
            height_mm,
        } = page.size
        {
            check_range(errors, "page.size.width_mm".into(), width_mm, 15.0, 420.0);
            check_range(errors, "page.size.height_mm".into(), height_mm, 15.0, 420.0);
        }
        let m = page.margins_mm;
        let mut margins_ok = true;
        for (name, v) in [
            ("top", m.top),
            ("right", m.right),
            ("bottom", m.bottom),
            ("left", m.left),
        ] {
            if !in_range(v, 0.0, 50.0) {
                margins_ok = false;
                errors.push(FieldError::new(
                    format!("page.margins_mm.{name}"),
                    "out_of_range",
                ));
            }
        }
        let (w, h) = page.size.size_mm();
        let (w, h) = if page.landscape { (h, w) } else { (w, h) };
        if margins_ok
            && in_range(w, 15.0, 420.0)
            && in_range(h, 15.0, 420.0)
            && !((w - m.left - m.right) >= MIN_CONTENT_MM
                && (h - m.top - m.bottom) >= MIN_CONTENT_MM)
        {
            errors.push(FieldError::new("page.margins_mm", "no_room"));
        }
    }

    fn validate_blocks(
        &self,
        blocks: &[Block],
        path: &str,
        area: PrintArea,
        errors: &mut Vec<FieldError>,
    ) {
        for (i, block) in blocks.iter().enumerate() {
            let at = format!("{path}.{i}");
            let in_column = area.in_column();
            let inner = area.for_block(self, block, &at, errors);
            match &block.body {
                BlockBody::Text { text, size_pt, .. } => {
                    check_len(errors, format!("{at}.text"), text, MAX_TEXT_CHARS);
                    if let Some(size) = size_pt {
                        check_range(errors, format!("{at}.size_pt"), *size, 5.0, 72.0);
                    }
                }
                BlockBody::Fields { rows, .. } => {
                    if rows.len() > MAX_ROWS {
                        errors.push(FieldError::new(format!("{at}.rows"), "too_many"));
                    }
                    for (k, row) in rows.iter().enumerate() {
                        check_len(
                            errors,
                            format!("{at}.rows.{k}.label"),
                            &row.label,
                            MAX_LABEL_CHARS,
                        );
                        check_len(
                            errors,
                            format!("{at}.rows.{k}.value"),
                            &row.value,
                            MAX_VALUE_CHARS,
                        );
                    }
                }
                BlockBody::Barcode {
                    height_mm, fill, ..
                } => {
                    check_range(errors, format!("{at}.height_mm"), *height_mm, 4.0, 60.0);
                    if *fill && in_column {
                        errors.push(FieldError::new(at.clone(), "fill_in_columns"));
                    }
                }
                BlockBody::Logo {
                    width_mm,
                    height_mm,
                    ..
                } => {
                    check_range(errors, format!("{at}.width_mm"), *width_mm, 5.0, 200.0);
                    check_range(errors, format!("{at}.height_mm"), *height_mm, 5.0, 100.0);
                }
                BlockBody::Pattern { size_mm, .. } => {
                    check_range(errors, format!("{at}.size_mm"), *size_mm, 10.0, 100.0);
                }
                BlockBody::Qr {
                    link,
                    size_mm,
                    caption,
                    qr_icon,
                    ..
                } => {
                    if let Some(icon) = qr_icon
                        .as_deref()
                        .filter(|s| !s.is_empty() && *s != QR_ICON_NONE)
                    {
                        if mw_qr::Icon::parse(icon).is_err() {
                            errors
                                .push(FieldError::new(format!("{at}.qr_icon"), "invalid_qr_icon"));
                        } else if link.len() > mw_qr::MAX_DATA_BYTES
                            && !link.split('{').skip(1).any(|s| s.contains('}'))
                            && link.trim().replace("\r\n", "\n").len() > mw_qr::MAX_DATA_BYTES
                        {
                            // Статическую ссылку можно проверить до сохранения.
                            // Для подстановок точное число байтов известно только при печати.
                            errors.push(FieldError::new(format!("{at}.qr_icon"), "unreadable"));
                        }
                    }
                    check_range(errors, format!("{at}.size_mm"), *size_mm, 10.0, 100.0);
                    check_len(errors, format!("{at}.link"), link, MAX_QR_LINK_CHARS);
                    check_len(errors, format!("{at}.caption"), caption, MAX_CAPTION_CHARS);
                }
                BlockBody::Signatures { left, right } => {
                    check_len(errors, format!("{at}.left"), left, MAX_CAPTION_CHARS);
                    check_len(errors, format!("{at}.right"), right, MAX_CAPTION_CHARS);
                }
                BlockBody::Spacer { mm } => {
                    check_range(errors, format!("{at}.mm"), *mm, 0.0, 200.0);
                }
                BlockBody::Columns { columns, gap_mm } => {
                    if in_column {
                        errors.push(FieldError::new(at.clone(), "nested_columns"));
                    } else {
                        if !(2..=4).contains(&columns.len()) {
                            errors.push(FieldError::new(format!("{at}.columns"), "out_of_range"));
                        }
                        check_range(errors, format!("{at}.gap_mm"), *gap_mm, 0.0, 30.0);
                        for (c, column) in columns.iter().enumerate() {
                            let column_area = inner.for_column(block, c, &at, errors);
                            self.validate_blocks(
                                column,
                                &format!("{at}.columns.{c}"),
                                column_area,
                                errors,
                            );
                        }
                    }
                }
                BlockBody::CalibrationMarks {} => {
                    if self.kind != DocumentKind::Calibration {
                        errors.push(FieldError::new(at.clone(), "not_allowed"));
                    }
                }
                BlockBody::TypstCode { code } => {
                    check_len(errors, format!("{at}.code"), code, MAX_CODE_CHARS);
                }
                BlockBody::Separator {} | BlockBody::CopyLabel { .. } => {}
            }
        }
    }
}

/// Файл `.mwtemplate`: шаблон с признаком формата и версией.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TemplateFile {
    pub format: String,
    pub format_version: u32,
    pub template: Template,
}

impl TemplateFile {
    pub fn new(template: Template) -> Self {
        Self {
            format: TEMPLATE_FILE_FORMAT.to_owned(),
            format_version: TEMPLATE_FILE_VERSION,
            template,
        }
    }

    /// Разбирает и проверяет файл; вид документа берётся у вызывающего, а не из файла.
    pub fn from_value(
        value: serde_json::Value,
        kind: DocumentKind,
    ) -> Result<Template, Vec<FieldError>> {
        let invalid = |field: &str| vec![FieldError::new(field, "invalid")];
        let serde_json::Value::Object(mut object) = value else {
            return Err(invalid("file"));
        };
        if object.get("format").and_then(|v| v.as_str()) != Some(TEMPLATE_FILE_FORMAT) {
            return Err(invalid("format"));
        }
        if object
            .keys()
            .any(|k| !matches!(k.as_str(), "format" | "format_version" | "template"))
        {
            return Err(invalid("file"));
        }
        // Нет версии или она не целое число — это не файл шаблона; «новее» — только целое вне границ.
        let Some(version) = object.get("format_version").and_then(|v| v.as_u64()) else {
            return Err(invalid("format"));
        };
        if !(1..=u64::from(TEMPLATE_FILE_VERSION)).contains(&version) {
            return Err(vec![FieldError::new("format_version", "unsupported")]);
        }
        let template = object.remove("template").ok_or_else(|| invalid("file"))?;
        let mut template: Template =
            serde_json::from_value(template).map_err(|_| invalid("file"))?;
        template.kind = kind;
        template.validate()?;
        Ok(template)
    }

    pub fn parse(json: &str, kind: DocumentKind) -> Result<Template, Vec<FieldError>> {
        if json.len() > TEMPLATE_FILE_MAX_BYTES {
            return Err(vec![FieldError::new("file", "too_large")]);
        }
        let value =
            serde_json::from_str(json).map_err(|_| vec![FieldError::new("file", "invalid")])?;
        Self::from_value(value, kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod print;

    fn m(v: f32) -> Margins {
        Margins {
            top: v,
            right: v,
            bottom: v,
            left: v,
        }
    }

    fn base(kind: DocumentKind) -> Template {
        Template {
            kind,
            page: PageSetup {
                size: PageSize::A4,
                landscape: false,
                margins_mm: m(10.0),
            },
            layout: Layout::OnePerPage,
            font_size_pt: 10.0,
            blocks: vec![],
        }
    }

    fn spacer() -> Block {
        Block {
            print: None,
            copies: CopyFilter::Both,
            body: BlockBody::Spacer { mm: 1.0 },
        }
    }

    fn text(s: String, size: Option<f32>) -> Block {
        Block {
            print: None,
            copies: CopyFilter::Both,
            body: BlockBody::Text {
                text: s,
                size_pt: size,
                bold: false,
                align: Align::Left,
                one_line: false,
                frame: false,
                numbered: false,
            },
        }
    }

    fn columns(cols: Vec<Vec<Block>>) -> Block {
        Block {
            print: None,
            copies: CopyFilter::Both,
            body: BlockBody::Columns {
                columns: cols,
                gap_mm: 2.0,
            },
        }
    }

    fn barcode(fill: bool) -> Block {
        Block {
            print: None,
            copies: CopyFilter::Both,
            body: BlockBody::Barcode {
                height_mm: 10.0,
                digits: true,
                align: Align::Left,
                fill,
                stretch: false,
            },
        }
    }

    fn errs(t: &Template) -> Vec<(String, String)> {
        t.validate()
            .unwrap_err()
            .into_iter()
            .map(|e| (e.field, e.code))
            .collect()
    }

    fn pair(f: &str, c: &str) -> (String, String) {
        (f.to_owned(), c.to_owned())
    }

    #[test]
    fn template_round_trips_through_json() {
        let mut t = base(DocumentKind::IntakeAct);
        t.blocks = vec![text("a".into(), Some(12.0)), barcode(true), spacer()];
        let json = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<Template>(&json).unwrap(), t);
        assert_eq!(t.validate(), Ok(()));
    }

    #[test]
    fn unknown_field_is_rejected() {
        let json =
            r#"{"type":"text","text":"a","size_pt":null,"bold":false,"align":"left","colour":1}"#;
        assert!(serde_json::from_str::<BlockBody>(json).is_err());
    }

    #[test]
    fn two_per_a4_requires_portrait_a4() {
        let mut t = base(DocumentKind::IntakeAct);
        t.layout = Layout::TwoPerA4;
        t.page.size = PageSize::A5;
        assert_eq!(errs(&t), [pair("layout", "requires_a4")]);
        t.page.size = PageSize::A4;
        t.page.landscape = true;
        assert_eq!(errs(&t), [pair("layout", "requires_a4")]);
    }

    #[test]
    fn sticker_allows_only_one_per_page() {
        let mut t = base(DocumentKind::Sticker);
        t.layout = Layout::TwoPerA4;
        assert_eq!(errs(&t), [pair("layout", "not_allowed")]);
    }

    #[test]
    fn cell_sticker_is_a_label() {
        for layout in [Layout::TwoPerA4, Layout::SheetPerCopy, Layout::TwoAcross] {
            let mut t = base(DocumentKind::CellSticker);
            t.layout = layout;
            t.page.size = PageSize::A4;
            t.page.landscape = layout == Layout::TwoAcross;
            assert_eq!(errs(&t), [pair("layout", "not_allowed")], "{layout:?}");
        }
    }

    #[test]
    fn calibration_marks_only_in_calibration() {
        let mut t = base(DocumentKind::IntakeAct);
        t.blocks = vec![Block {
            print: None,
            copies: CopyFilter::Both,
            body: BlockBody::CalibrationMarks {},
        }];
        assert_eq!(errs(&t), [pair("blocks.0", "not_allowed")]);
        t.kind = DocumentKind::Calibration;
        assert_eq!(t.validate(), Ok(()));
    }

    #[test]
    fn limits_report_their_paths() {
        let mut t = base(DocumentKind::IntakeAct);
        t.blocks = vec![spacer(), text("a".into(), Some(100.0))];
        assert_eq!(errs(&t), [pair("blocks.1.size_pt", "out_of_range")]);
        t.blocks = vec![columns(vec![vec![], vec![text("я".repeat(10_001), None)]])];
        assert_eq!(errs(&t), [pair("blocks.0.columns.1.0.text", "too_long")]);
        t.font_size_pt = f32::NAN;
        t.blocks = vec![];
        assert_eq!(errs(&t), [pair("font_size_pt", "out_of_range")]);
    }

    #[test]
    fn nested_columns_and_fill_in_columns_are_rejected() {
        let mut t = base(DocumentKind::IntakeAct);
        t.blocks = vec![columns(vec![
            vec![columns(vec![vec![], vec![]])],
            vec![spacer(), barcode(true)],
        ])];
        assert_eq!(
            errs(&t),
            [
                pair("blocks.0.columns.0.0", "nested_columns"),
                pair("blocks.0.columns.1.1", "fill_in_columns"),
            ]
        );
        t.blocks = vec![columns(vec![vec![]])];
        assert_eq!(errs(&t), [pair("blocks.0.columns", "out_of_range")]);
    }

    #[test]
    fn too_many_blocks() {
        let mut t = base(DocumentKind::IntakeAct);
        t.blocks = (0..201).map(|_| spacer()).collect();
        assert_eq!(errs(&t), [pair("blocks", "too_many")]);
        t.blocks.truncate(200);
        assert_eq!(t.validate(), Ok(()));
    }

    #[test]
    fn margins_must_leave_room() {
        let mut t = base(DocumentKind::Sticker);
        t.page.size = PageSize::Custom {
            width_mm: 20.0,
            height_mm: 20.0,
        };
        t.page.margins_mm = m(6.0);
        assert_eq!(errs(&t), [pair("page.margins_mm", "no_room")]);
        t.page.size = PageSize::Custom {
            width_mm: 10.0,
            height_mm: 20.0,
        };
        t.page.margins_mm = m(1.0);
        assert_eq!(errs(&t), [pair("page.size.width_mm", "out_of_range")]);
    }

    fn file(format: &str, version: u32, t: &Template) -> String {
        let mut f = TemplateFile::new(t.clone());
        f.format = format.to_owned();
        f.format_version = version;
        serde_json::to_string(&f).unwrap()
    }

    #[test]
    fn file_checks_format_version_and_kind() {
        let t = base(DocumentKind::IntakeAct);
        let kind = DocumentKind::IssueAct;
        let code = |json: &str| {
            let e = TemplateFile::parse(json, kind).unwrap_err();
            assert_eq!(e.len(), 1);
            (e[0].field.clone(), e[0].code.clone())
        };
        assert_eq!(code(&file("x", 1, &t)), pair("format", "invalid"));
        assert_eq!(
            code(&file("mwtemplate", 0, &t)),
            pair("format_version", "unsupported")
        );
        assert_eq!(
            code(&file("mwtemplate", TEMPLATE_FILE_VERSION + 1, &t)),
            pair("format_version", "unsupported")
        );
        assert_eq!(code("{"), pair("file", "invalid"));
        assert_eq!(code("[]"), pair("file", "invalid"));
        assert_eq!(
            code(&format!(
                r#"{{"format":"mwtemplate","format_version":1,"template":{{}},"x":"{}"}}"#,
                "a".repeat(TEMPLATE_FILE_MAX_BYTES)
            )),
            pair("file", "too_large")
        );
        let parsed = TemplateFile::parse(&file("mwtemplate", 1, &t), kind).unwrap();
        assert_eq!(parsed.kind, DocumentKind::IssueAct);
    }

    #[test]
    fn sheet_per_copy_is_not_for_stickers() {
        let mut t = base(DocumentKind::Sticker);
        t.layout = Layout::SheetPerCopy;
        assert_eq!(errs(&t), [pair("layout", "not_allowed")]);
        t.kind = DocumentKind::Calibration;
        assert_eq!(errs(&t), [pair("layout", "not_allowed")]);
        let mut t = base(DocumentKind::IntakeAct);
        t.layout = Layout::SheetPerCopy;
        t.page.size = PageSize::A5;
        assert_eq!(t.validate(), Ok(()));
    }

    #[test]
    fn old_json_without_new_fields_still_reads() {
        let row: FieldRow =
            serde_json::from_str(r#"{"label":"a","value":"b","hide_if_empty":true}"#).unwrap();
        assert!(!row.bold);
        let body: BlockBody = serde_json::from_str(
            r#"{"type":"barcode","height_mm":10.0,"digits":true,"align":"left"}"#,
        )
        .unwrap();
        assert!(matches!(
            body,
            BlockBody::Barcode {
                stretch: false,
                fill: false,
                ..
            }
        ));
        assert_eq!(
            serde_json::to_value(Layout::SheetPerCopy).unwrap(),
            "sheet_per_copy"
        );
    }

    #[test]
    fn file_rejects_unknown_top_level_keys() {
        let t = base(DocumentKind::IntakeAct);
        let mut value: serde_json::Value =
            serde_json::from_str(&file("mwtemplate", 1, &t)).unwrap();
        value["extra"] = 1.into();
        let e = TemplateFile::from_value(value, DocumentKind::IntakeAct).unwrap_err();
        assert_eq!(
            e.into_iter().map(|e| (e.field, e.code)).collect::<Vec<_>>(),
            [pair("file", "invalid")]
        );
    }

    #[test]
    fn custom_page_size_rejects_unknown_fields() {
        let ok: PageSize =
            serde_json::from_str(r#"{"custom":{"width_mm":50.0,"height_mm":30.0}}"#).unwrap();
        assert_eq!(
            ok,
            PageSize::Custom {
                width_mm: 50.0,
                height_mm: 30.0
            }
        );
        assert!(
            serde_json::from_str::<PageSize>(
                r#"{"custom":{"width_mm":50.0,"height_mm":30.0,"x":1}}"#
            )
            .is_err()
        );
    }

    #[test]
    fn text_limit_counts_chars_not_bytes() {
        let mut t = base(DocumentKind::IntakeAct);
        t.blocks = vec![text("ж".repeat(10_000), None)];
        assert_eq!(t.validate(), Ok(()));
    }

    #[test]
    fn unit_variants_reject_unknown_keys() {
        assert!(serde_json::from_str::<BlockBody>(r#"{"type":"separator"}"#).is_ok());
        assert!(serde_json::from_str::<BlockBody>(r#"{"type":"calibration_marks"}"#).is_ok());
        assert!(serde_json::from_str::<BlockBody>(r#"{"type":"separator","junk":1}"#).is_err());
        assert!(
            serde_json::from_str::<BlockBody>(r#"{"type":"calibration_marks","junk":1}"#).is_err()
        );
    }

    #[test]
    fn text_budget_is_20000_chars_over_all_texts() {
        let mut t = base(DocumentKind::IntakeAct);
        t.blocks = vec![
            text("ж".repeat(10_000), None),
            Block {
                print: None,
                copies: CopyFilter::Both,
                body: BlockBody::Fields {
                    rows: vec![
                        FieldRow {
                            label: "я".repeat(200),
                            value: "ю".repeat(1_800),
                            hide_if_empty: false,
                            bold: false,
                        };
                        4
                    ],
                    grid: false,
                },
            },
            Block {
                print: None,
                copies: CopyFilter::Both,
                body: BlockBody::Signatures {
                    left: "а".repeat(200),
                    right: "б".repeat(200),
                },
            },
        ];
        // 10 000 + 4 × (200 + 1 800) + 400 = 18 400.
        assert_eq!(t.validate(), Ok(()));
        t.blocks.push(text("ж".repeat(1_600), None));
        assert_eq!(t.validate(), Ok(()));
        t.blocks.push(text("ж".into(), None));
        assert_eq!(errs(&t), [pair("blocks", "text_budget")]);
    }

    #[test]
    fn text_budget_counts_columns_and_chars_not_bytes() {
        let mut t = base(DocumentKind::IntakeAct);
        t.blocks = vec![
            text("ж".repeat(10_000), None),
            columns(vec![vec![text("ж".repeat(10_000), None)], vec![spacer()]]),
        ];
        assert_eq!(t.validate(), Ok(()));
        t.blocks.push(text("a".into(), None));
        assert_eq!(errs(&t), [pair("blocks", "text_budget")]);
    }

    #[test]
    fn file_without_or_with_fractional_format_version_is_not_a_template() {
        let t = base(DocumentKind::IntakeAct);
        let kind = DocumentKind::IssueAct;
        let ok: serde_json::Value = serde_json::from_str(&file("mwtemplate", 1, &t)).unwrap();
        let code = |v: serde_json::Value| {
            let e = TemplateFile::from_value(v, kind).unwrap_err();
            (e[0].field.clone(), e[0].code.clone())
        };
        let mut v = ok.clone();
        v.as_object_mut().unwrap().remove("format_version");
        assert_eq!(code(v), pair("format", "invalid"));
        let mut v = ok.clone();
        v["format_version"] = 1.5.into();
        assert_eq!(code(v), pair("format", "invalid"));
        let mut v = ok.clone();
        v["format_version"] = "1".into();
        assert_eq!(code(v), pair("format", "invalid"));
        let mut v = ok;
        v["format_version"] = (TEMPLATE_FILE_VERSION + 1).into();
        assert_eq!(code(v), pair("format_version", "unsupported"));
    }

    fn logo(width_mm: f32, height_mm: f32) -> Block {
        Block {
            print: None,
            copies: CopyFilter::Both,
            body: BlockBody::Logo {
                width_mm,
                height_mm,
                align: Align::Left,
            },
        }
    }

    #[test]
    fn logo_block_limits() {
        let mut t = base(DocumentKind::IntakeAct);
        t.blocks = vec![logo(5.0, 5.0), logo(200.0, 100.0)];
        assert_eq!(t.validate(), Ok(()));
        for (w, h, field) in [
            (4.9, 10.0, "width_mm"),
            (200.1, 10.0, "width_mm"),
            (40.0, 4.9, "height_mm"),
            (40.0, 100.1, "height_mm"),
        ] {
            t.blocks = vec![logo(w, h)];
            assert_eq!(
                errs(&t),
                [pair(&format!("blocks.0.{field}"), "out_of_range")]
            );
        }
    }

    fn code_block(n: usize) -> Block {
        Block {
            print: None,
            copies: CopyFilter::Both,
            body: BlockBody::TypstCode {
                code: "ж".repeat(n),
            },
        }
    }

    #[test]
    fn typst_code_round_trips_as_json() {
        let json = serde_json::json!({"type":"typst_code","code":"#v(\"order.number\")"});
        let body: BlockBody = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(
            body,
            BlockBody::TypstCode {
                code: "#v(\"order.number\")".into()
            }
        );
        assert_eq!(serde_json::to_value(&body).unwrap(), json);
        let extra = serde_json::json!({"type":"typst_code","code":"","extra":1});
        assert!(serde_json::from_value::<BlockBody>(extra).is_err());
    }

    #[test]
    fn code_length_is_limited() {
        let mut t = base(DocumentKind::IntakeAct);
        t.blocks = vec![code_block(20_000)];
        assert_eq!(t.validate(), Ok(()));
        t.blocks = vec![code_block(20_001)];
        assert_eq!(errs(&t), [pair("blocks.0.code", "too_long")]);
        t.blocks = vec![columns(vec![vec![], vec![code_block(20_001)]])];
        assert_eq!(errs(&t), [pair("blocks.0.columns.1.0.code", "too_long")]);
    }

    #[test]
    fn template_code_budget_is_separate() {
        let mut t = base(DocumentKind::IntakeAct);
        t.blocks = vec![code_block(20_000), code_block(20_000), code_block(20_000)];
        assert_eq!(errs(&t), [pair("blocks", "code_budget")]);
        t.blocks = vec![
            text("ж".repeat(10_000), None),
            text("ж".repeat(10_000), None),
        ];
        t.blocks.push(code_block(20_000));
        assert_eq!(t.validate(), Ok(()));
    }

    #[test]
    fn has_code_looks_into_columns() {
        let mut t = base(DocumentKind::IntakeAct);
        t.blocks = vec![text("a".into(), None), columns(vec![vec![spacer()]])];
        assert!(!t.has_code());
        t.blocks = vec![columns(vec![vec![spacer()], vec![code_block(1)]])];
        assert!(t.has_code());
        t.blocks = vec![code_block(0)];
        assert!(t.has_code());
    }

    #[test]
    fn version_3_file_without_qr_still_reads() {
        let mut t = base(DocumentKind::IntakeAct);
        t.blocks = vec![text("a".into(), None), barcode(false), code_block(5)];
        let parsed =
            TemplateFile::parse(&file("mwtemplate", 3, &t), DocumentKind::IntakeAct).unwrap();
        assert_eq!(parsed.blocks, t.blocks);
    }

    #[test]
    fn version_1_file_still_reads() {
        let mut t = base(DocumentKind::IntakeAct);
        t.blocks = vec![text("a".into(), None)];
        let parsed =
            TemplateFile::parse(&file("mwtemplate", 1, &t), DocumentKind::IntakeAct).unwrap();
        assert_eq!(parsed.blocks, t.blocks);
    }

    #[test]
    fn pattern_round_trips_in_version_6_and_checks_size() {
        let mut t = base(DocumentKind::IntakeAct);
        let pattern = |size_mm| Block {
            print: None,
            copies: CopyFilter::Service,
            body: BlockBody::Pattern {
                size_mm,
                align: Align::Center,
            },
        };
        t.blocks = vec![pattern(25.0)];
        let encoded = file("mwtemplate", 6, &t);
        assert!(encoded.contains("\"pattern\""));
        assert_eq!(TemplateFile::parse(&encoded, t.kind).unwrap(), t);
        for size in [9.9, 100.1, f32::NAN] {
            t.blocks = vec![pattern(size)];
            assert_eq!(errs(&t), [pair("blocks.0.size_mm", "out_of_range")]);
        }
    }

    #[test]
    fn two_across_requires_a4_landscape() {
        let mut t = base(DocumentKind::IntakeAct);
        t.layout = Layout::TwoAcross;
        assert_eq!(errs(&t), [pair("layout", "requires_a4_landscape")]);
        t.page.landscape = true;
        t.page.size = PageSize::A5;
        assert_eq!(errs(&t), [pair("layout", "requires_a4_landscape")]);
        t.page.size = PageSize::A4;
        assert!(t.validate().is_ok());
        t.kind = DocumentKind::Sticker;
        assert_eq!(errs(&t), [pair("layout", "not_allowed")]);
    }

    #[test]
    fn version_4_files_read_with_new_fields_off() {
        let text: BlockBody = serde_json::from_value(serde_json::json!({
            "type":"text","text":"a","size_pt":null,"bold":false,"align":"left"
        }))
        .unwrap();
        assert!(matches!(
            text,
            BlockBody::Text {
                frame: false,
                numbered: false,
                ..
            }
        ));
        let fields: BlockBody =
            serde_json::from_value(serde_json::json!({"type":"fields","rows":[]})).unwrap();
        assert_eq!(
            fields,
            BlockBody::Fields {
                rows: vec![],
                grid: false
            }
        );
        let mut t = base(DocumentKind::IntakeAct);
        t.blocks = vec![text_block_for_v4()];
        let parsed =
            TemplateFile::parse(&file("mwtemplate", 4, &t), DocumentKind::IntakeAct).unwrap();
        assert_eq!(parsed.blocks, t.blocks);
    }

    fn text_block_for_v4() -> Block {
        text("a".into(), None)
    }

    #[test]
    fn logo_round_trips() {
        let block = logo(40.0, 15.0);
        let json = serde_json::to_value(&block.body).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"type":"logo","width_mm":40.0,"height_mm":15.0,"align":"left"})
        );
        assert_eq!(
            serde_json::from_value::<BlockBody>(json).unwrap(),
            block.body
        );
    }

    fn qr(size_mm: f32, link: String, caption: String) -> Block {
        Block {
            print: None,
            copies: CopyFilter::Both,
            body: BlockBody::Qr {
                qr_icon: None,
                link,
                size_mm,
                caption,
                align: Align::Center,
            },
        }
    }

    #[test]
    fn qr_round_trips_as_json() {
        let json =
            r#"{"type":"qr","link":"{фирма.телеграм}","size_mm":20,"caption":"","align":"center"}"#;
        let body: BlockBody = serde_json::from_str(json).unwrap();
        assert_eq!(
            body,
            BlockBody::Qr {
                qr_icon: None,
                link: "{фирма.телеграм}".into(),
                size_mm: 20.0,
                caption: String::new(),
                align: Align::Center,
            }
        );
        // The same JSON, the size written as a float.
        assert_eq!(
            serde_json::to_string(&body).unwrap(),
            json.replace("\"size_mm\":20", "\"size_mm\":20.0")
        );
        let extra = r#"{"type":"qr","link":"","size_mm":20,"caption":"","align":"center","x":1}"#;
        assert!(serde_json::from_str::<BlockBody>(extra).is_err());
    }

    #[test]
    fn qr_icon_round_trip_and_validation() {
        let mut t = base(DocumentKind::IntakeAct);
        t.blocks = vec![qr(20.0, "https://example.org".into(), String::new())];
        let mut value = serde_json::json!(TemplateFile::new(t.clone()));
        assert_eq!(value["format_version"], 9);
        for icon in [
            "",
            "none",
            "vk",
            "telegram",
            "max",
            "whatsapp",
            "yandex_maps",
            "2gis",
            "png:iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGN4rWEOAANMAUt//wpHAAAAAElFTkSuQmCC",
        ] {
            value["template"]["blocks"][0]["body"]["qr_icon"] = icon.into();
            let imported = TemplateFile::from_value(value.clone(), t.kind).unwrap();
            let exported = serde_json::json!(TemplateFile::new(imported));
            let body = &exported["template"]["blocks"][0]["body"];
            if icon.is_empty() {
                assert!(body.get("qr_icon").is_none());
            } else {
                assert_eq!(body["qr_icon"], icon);
            }
        }
        for bad in [
            "png:ZmFrZQ==",
            "png:not-base64",
            "../max.png",
            "https://example.org/",
            "<svg/>",
        ] {
            value["template"]["blocks"][0]["body"]["qr_icon"] = bad.into();
            assert_eq!(
                TemplateFile::from_value(value.clone(), t.kind).unwrap_err(),
                [FieldError::new("blocks.0.qr_icon", "invalid_qr_icon")]
            );
        }
    }

    #[test]
    fn qr_icon_static_link_must_fit_before_saving() {
        let mut t = base(DocumentKind::IntakeAct);
        // 424 трёхбайтовых знака и один байт. Пробелы по краям не кодируются.
        let limit = format!("{}a", "測".repeat(424));
        for (link, icon, fits) in [
            (format!(" {limit} "), true, true),
            (format!("{limit}a"), true, false),
            (format!("{limit}a"), false, true),
            (format!("{{заказ.номер}}{}", "測".repeat(421)), true, true),
        ] {
            let mut block = qr(20., link, String::new());
            if let BlockBody::Qr { qr_icon, .. } = &mut block.body {
                *qr_icon = icon.then(|| "vk".into());
            }
            t.blocks = vec![block];
            if fits {
                assert_eq!(t.validate(), Ok(()));
            } else {
                assert_eq!(errs(&t), [pair("blocks.0.qr_icon", "unreadable")]);
            }
        }
    }

    #[test]
    fn qr_icons_must_leave_the_exported_file_importable() {
        let mut t = base(DocumentKind::IntakeAct);
        let mut block = qr(20., "https://example.org".into(), String::new());
        // Даже до разбора PNG 16 полей по 64 КиБ и JSON уже превышают лимит файла.
        if let BlockBody::Qr { qr_icon, .. } = &mut block.body {
            *qr_icon = Some(format!("png:{}", "A".repeat(65536)));
        }
        t.blocks = vec![block; 16];
        assert_eq!(errs(&t), [pair("file", "too_large")]);
    }

    #[test]
    fn qr_block_limits() {
        let mut t = base(DocumentKind::IntakeAct);
        let link = || "{фирма.телеграм}".to_owned();
        t.blocks = vec![
            qr(10.0, link(), String::new()),
            qr(100.0, link(), String::new()),
        ];
        assert_eq!(t.validate(), Ok(()));
        for size in [9.9, 100.1, f32::NAN] {
            t.blocks = vec![qr(size, link(), String::new())];
            assert_eq!(errs(&t), [pair("blocks.0.size_mm", "out_of_range")]);
            t.blocks = vec![columns(vec![vec![], vec![qr(size, link(), String::new())]])];
            assert_eq!(
                errs(&t),
                [pair("blocks.0.columns.1.0.size_mm", "out_of_range")]
            );
        }
        t.blocks = vec![qr(20.0, "ж".repeat(500), "я".repeat(200))];
        assert_eq!(t.validate(), Ok(()));
        t.blocks = vec![qr(20.0, "ж".repeat(501), String::new())];
        assert_eq!(errs(&t), [pair("blocks.0.link", "too_long")]);
        t.blocks = vec![qr(20.0, link(), "я".repeat(201))];
        assert_eq!(errs(&t), [pair("blocks.0.caption", "too_long")]);
    }

    #[test]
    fn qr_caption_counts_in_the_text_budget() {
        let mut t = base(DocumentKind::IntakeAct);
        t.blocks = (0..100)
            .map(|_| qr(20.0, "{фирма.телеграм}".into(), "я".repeat(200)))
            .collect();
        // 100 × 200 = 20 000: the whole budget; the links are not in it.
        assert_eq!(t.validate(), Ok(()));
        t.blocks.push(text("ж".into(), None));
        assert_eq!(errs(&t), [pair("blocks", "text_budget")]);
    }

    #[test]
    fn content_area_is_checked_after_landscape_swap() {
        let mut t = base(DocumentKind::Sticker);
        t.page.size = PageSize::Custom {
            width_mm: 100.0,
            height_mm: 20.0,
        };
        t.page.margins_mm = Margins {
            top: 4.0,
            right: 40.0,
            bottom: 4.0,
            left: 40.0,
        };
        assert_eq!(t.validate(), Ok(()));
        t.page.landscape = true;
        assert_eq!(errs(&t), [pair("page.margins_mm", "no_room")]);
    }
}
