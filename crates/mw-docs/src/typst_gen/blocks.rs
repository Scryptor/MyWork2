//! The Typst code of every [`BlockBody`].

use std::cell::RefCell;
use std::fmt::Write;

use crate::barcode::{Shape, fit_module_mm, stretch_module_mm};
use crate::model::{
    Align, Block, BlockBody, BlockPrint, FieldRow, Layout, Template, TermsPartKind,
    qr_caption_gap_mm,
};

use super::RenderOptions;
use super::code::CodeBlocks;
use super::markers::MarkerIndex;
use super::page::{CopyRole, Page, decimal, mm, number, pt};
use super::qr::qr_name;
use super::text::{
    Piece, TextMode, literal_expr, numbered_expr, pieces, text_expr, typst_str, wrap_long,
};

/// Size of the barcode digits per millimetre of module width (0.33 mm → 7.9 pt), within
/// [`DIGITS_MIN_PT`] and [`DIGITS_MAX_PT`].
const DIGITS_PT_PER_MODULE_MM: f64 = 24.0;
const DIGITS_MIN_PT: f64 = 7.0;
/// Upper limit of the digits, so a stretched barcode does not grow huge ones.
const DIGITS_MAX_PT: f64 = 14.0;

/// The size of the digits under a barcode with this module.
fn digits_pt(module_mm: f64) -> f64 {
    (module_mm * DIGITS_PT_PER_MODULE_MM).clamp(DIGITS_MIN_PT, DIGITS_MAX_PT)
}
/// Space between the bars and the digits under them.
const DIGITS_GAP_MM: f64 = crate::model::BARCODE_DIGITS_GAP_MM as f64;
const SERVICE_COPY: &str = "Экземпляр сервиса";
const CLIENT_COPY: &str = "Экземпляр клиента";

pub(super) struct Generator {
    /// Только при предпросмотре редактора. Обычная печать не создаёт индекс.
    pub(super) marks: Option<RefCell<MarkerIndex>>,
    pub(super) page: Page,
    /// Width and height of the page area inside the margins.
    pub(super) area_mm: (f64, f64),
    pub(super) opts: RenderOptions,
    /// Размер одного экземпляра с учётом выбранного режима печати.
    pub(super) copy_mm: (f64, f64),
    /// Только верхние блоки могут содержать участок со свободной графикой.
    pub(super) bands: Vec<usize>,
    /// Компактная вёрстка определяется договором и подписями. Удаление
    /// шапки или рисунков не должно менять метрики остального текста.
    compact_act: bool,
    /// The barcode printed: its width in modules and guard bars.
    shape: Shape,
    /// Высоту листа заполняет только одиночная печать из одиночного шаблона.
    fill_barcode: bool,
    /// Хотя бы один видимый блок штрихкода перешёл на текст из-за нехватки места.
    pub(super) barcode_text_only: std::cell::Cell<bool>,
    /// Module and bar height of `barcode.svg` (see [`Self::barcode_svg`]).
    pub(super) svg: Option<(f64, f64)>,
}

impl Generator {
    pub(super) fn new(template: &Template, opts: &RenderOptions, shape: Shape) -> Self {
        let page = Page::new(template, opts);
        let area_mm = (
            page.width - page.left - page.right,
            page.height - page.top - page.bottom,
        );
        let mut copy_mm = area_mm;
        match opts.layout(template) {
            Layout::TwoAcross => {
                copy_mm.0 = (area_mm.0 - f64::from(crate::model::CUT_GAP_MM)) / 2.0
            }
            Layout::TwoPerA4 => copy_mm.1 = (area_mm.1 - f64::from(crate::model::CUT_GAP_MM)) / 2.0,
            Layout::OnePerPage | Layout::SheetPerCopy => {}
        }
        let mut generator = Self {
            marks: None,
            page,
            area_mm,
            copy_mm,
            compact_act: template.blocks.iter().any(|b| {
                b.print.is_some_and(|p| {
                    p.terms.is_some() || matches!(b.body, BlockBody::Signatures { .. })
                })
            }),
            bands: template
                .blocks
                .iter()
                .enumerate()
                .filter_map(|(i, b)| b.print.is_some_and(|p| p.band).then_some(i))
                .collect(),
            opts: *opts,
            shape,
            fill_barcode: template.layout == Layout::OnePerPage
                && opts.layout(template) == Layout::OnePerPage,
            svg: None,
            barcode_text_only: std::cell::Cell::new(false),
        };
        generator.svg = generator.barcode_svg(template);
        generator
    }

    /// Module and bar height of `barcode.svg`; `None` without Barcode blocks. Every Barcode block
    /// shows the lower part of this one image, scaled to its own module, so that the guard bars always
    /// stick out 5 of its modules. The SVG has the module of the first block and bars just long enough
    /// for every block: a block with module `m` showing bars `H` high needs `H / m` modules of them.
    fn barcode_svg(&self, template: &Template) -> Option<(f64, f64)> {
        let mut found = Vec::new();
        let author = template.has_code();
        if !author || !self.bands.is_empty() {
            let copies: &[_] = match self.opts.layout(template) {
                Layout::OnePerPage => &[CopyRole::single(&self.opts)],
                _ => &[CopyRole::Service, CopyRole::Client],
            };
            for &copy in copies {
                self.barcodes(&template.blocks, self.copy_mm.0, Some(copy), &mut found);
            }
        }
        // Авторский код мог читать barcode.svg при скрытом штрихкоде.
        // В старых моделях с кодом сохраняем исходный выбор размера файла.
        if author && found.is_empty() {
            self.barcodes(&template.blocks, self.copy_mm.0, None, &mut found);
        }
        let (svg_module, _) = *found.first()?;
        let modules = found
            .iter()
            .map(|&(module, bars)| bars / module)
            .fold(0.0, f64::max);
        Some((svg_module, svg_module * modules))
    }

    /// Appends (module, the longest bars it shows) of every Barcode block in `blocks`, which are
    /// `width_mm` wide. A block that fills the page shows at most the page area.
    fn barcodes(
        &self,
        blocks: &[Block],
        width_mm: f64,
        copy: Option<CopyRole>,
        found: &mut Vec<(f64, f64)>,
    ) {
        for block in blocks {
            if copy.is_some_and(|role| !role.shows(block.copies)) {
                continue;
            }
            let width_mm = content_width(block, width_mm);
            match &block.body {
                BlockBody::Barcode {
                    height_mm,
                    fill,
                    stretch,
                    ..
                } => {
                    let height = f64::from(*height_mm);
                    let bars = if *fill && self.fill_barcode {
                        height.max(self.area_mm.1)
                    } else {
                        height
                    };
                    found.push((self.module_mm(width_mm, *stretch), bars));
                }
                BlockBody::Columns { columns, gap_mm } => {
                    let width = column_width(block, width_mm, columns.len(), *gap_mm);
                    for column in columns {
                        self.barcodes(column, width, copy, found);
                    }
                }
                _ => {}
            }
        }
    }

    /// The barcode module in a column `width_mm` wide.
    fn module_mm(&self, width_mm: f64, stretch: bool) -> f64 {
        if stretch {
            stretch_module_mm(width_mm, self.shape.modules, self.opts.dpi)
        } else {
            fit_module_mm(width_mm, self.shape.modules, self.opts.dpi)
        }
    }

    /// A full-width block with `blocks` one under another: one Typst code expression. `path` is
    /// where `blocks` are in the template (`[]`, or `[i, column]` for a column), `width_mm` the width
    /// of the column they are in. `code` takes the code blocks.
    pub(super) fn flow(
        &self,
        blocks: &[Block],
        path: &[usize],
        copy: CopyRole,
        width_mm: f64,
        code: &mut CodeBlocks,
    ) -> String {
        let mut out = String::from("block(width: 100%, {\n");
        for (i, block) in blocks.iter().enumerate() {
            if !copy.shows(block.copies) {
                continue;
            }
            let path = [path, &[i]].concat();
            self.flow_item(&mut out, block, &path, copy, width_mm, code);
        }
        out.push_str("})");
        out
    }

    /// Один и тот же блок с отступами и меткой в обычном потоке и на участке.
    pub(super) fn flow_item(
        &self,
        out: &mut String,
        block: &Block,
        path: &[usize],
        copy: CopyRole,
        width_mm: f64,
        code: &mut CodeBlocks,
    ) {
        let marker = self
            .marks
            .as_ref()
            .and_then(|index| index.borrow_mut().block(path, copy, &block.body));
        let (open, close) = wrappers(block.print.unwrap_or_default(), marker.as_deref());
        out.push_str(&open);
        self.block(out, block, path, copy, content_width(block, width_mm), code);
        out.push_str(&close);
    }

    /// Appends one code expression and a line break (Typst joins the lines of a code block). `path` is
    /// the path of the block in the template.
    pub(super) fn block(
        &self,
        out: &mut String,
        block: &Block,
        path: &[usize],
        copy: CopyRole,
        width_mm: f64,
        code: &mut CodeBlocks,
    ) {
        let print = block.print.unwrap_or_default();
        match &block.body {
            BlockBody::Text {
                text,
                size_pt,
                bold,
                align,
                one_line,
                frame,
                numbered,
            } => {
                let mut style = String::new();
                // На стыке страниц измеряем свободные строки с выносными
                // элементами букв. У шапки и рамки есть свои отступы.
                let compact = self.compact_act && block.print.is_some() && !one_line;
                if compact && !frame && path.len() == 1 {
                    style.push_str(r#"top-edge: "bounds", bottom-edge: "bounds", "#);
                }
                if let Some(size) = size_pt {
                    let _ = write!(style, "size: {}, ", pt(f64::from(*size)));
                }
                if *bold {
                    style.push_str("weight: \"bold\", ");
                }
                let mut body = String::new();
                let terms = print.terms.filter(|t| t.part == TermsPartKind::Body);
                if let Some(t) = print.terms {
                    let group = t.group.as_str();
                    let _ = write!(out, "if filled(\"firm.{group}_terms\")");
                    if terms.is_none() {
                        let _ = write!(out, " and data.{group}_terms_formatted");
                    }
                    out.push_str(" { ");
                }
                if *one_line {
                    // The text style is set around the block, so that the em of its spacing and of the
                    // clip outset is this text's. One-line blocks stack like the lines of a paragraph.
                    let _ = write!(
                        body,
                        "{{ set text({style}); set block(spacing: 0.5em); one-line({}, {}) }}",
                        align_name(*align),
                        text_expr(text, TextMode::OneLine)
                    );
                } else if *numbered {
                    let keep_last = terms.is_some() && print.keep_next;
                    let list = numbered_expr(text, keep_last);
                    if keep_last {
                        // Между последним пунктом и следующим блоком не должно
                        // быть обёртки, создающей отдельный поток.
                        let _ = write!(body, "text({style}{list})");
                    } else {
                        let _ =
                            write!(body, "block(width: 100%, align(left, text({style}{list})))");
                    }
                    if let Some(t) = terms {
                        let group = t.group.as_str();
                        let value = wrap_long(&text_expr(text, TextMode::Wrap));
                        let plain = format!(
                            "block(width: 100%, align({}, text({style}{value})))",
                            align_name(*align)
                        );
                        body = format!(
                            "if data.{group}_terms_formatted {{ {body} }} else {{ {plain} }}"
                        );
                    }
                } else {
                    // A line to write on runs to the end of left-aligned text; elsewhere it would push
                    // the text to the edges.
                    let mode = if *align == Align::Left {
                        TextMode::Wrap
                    } else {
                        TextMode::ShortLine
                    };
                    let value = text_expr(text, mode);
                    let _ = write!(
                        body,
                        "block(width: 100%, align({}, text({style}{value})))",
                        align_name(*align),
                    );
                }
                if !one_line && matches!(path, [i, 0, _] if self.bands.contains(i)) {
                    // После отступов и рамки известна ширина самой строки.
                    body = format!("layout(size => mw-wrap(size.width, {body}))");
                } else if compact && !numbered {
                    body = wrap_long(&body);
                }
                if *frame {
                    let _ = write!(
                        out,
                        "block(width: 100%, stroke: 0.6pt, inset: (x: 2mm, y: 1.5mm), {body})"
                    );
                } else {
                    out.push_str(&body);
                }
                if print.terms.is_some() {
                    out.push_str(" }");
                }
            }
            BlockBody::Fields { rows, grid } => {
                out.push_str("{\nlet cells = ()\n");
                for (index, row) in rows.iter().enumerate() {
                    field_row(out, row, *grid, print.cell_y_mm.is_some(), |cells| {
                        self.cells(path, copy, Some(index), cells)
                    });
                }
                // A blank form gets room to write and only its lines to write on; in a grid the cells
                // are the room, so they get no lines (see `field_row`).
                let stroke = if *grid {
                    "0.4pt".to_owned()
                } else {
                    "if data.blank { none } else { (x: none, y: 0.3pt + luma(170)) }".to_owned()
                };
                let inset_y = print.cell_y_mm.map_or_else(
                    || "if data.blank { 2mm } else { 1.2mm }".to_owned(),
                    |value| mm(value.into()),
                );
                let _ = write!(
                    out,
                    "if cells.len() > 0 {{ table(columns: (auto, 1fr), \
                     stroke: {stroke}, \
                     inset: (x: 1mm, y: {inset_y}), ..cells) }}\n}}",
                );
            }
            BlockBody::Barcode {
                height_mm,
                digits,
                align,
                fill,
                stretch,
            } => {
                let module = self.module_mm(width_mm, *stretch);
                let (w, h) = self.shape.size_mm(module, f64::from(*height_mm));
                // The whole image at this block's module: its natural size, scaled.
                let image_h = self.svg.map_or(h, |(svg_module, bars)| {
                    self.shape.size_mm(svg_module, bars).1 * module / svg_module
                });
                // A Code 128 value too long for the block prints as text in place of the bars (UPC-A
                // keeps its bars at the minimum module in old templates). A positioned symbol must
                // fit its slot even on a low-DPI printer. Zero-width spaces let a long value wrap.
                if (self.shape != Shape::UPC_A || print.picture.is_some())
                    && !self.shape.fits(width_mm, self.opts.dpi)
                {
                    self.barcode_text_only.set(true);
                    // При замене штрихов на строчные буквы видимый верх
                    // должен по-прежнему совпадать с Y места для рисунка.
                    let edge = if print.picture.is_some() {
                        "top-edge: \"bounds\", "
                    } else {
                        ""
                    };
                    let _ = write!(
                        out,
                        "if data.barcode != none {{ align({}, text({edge}size: {}, data.barcode.clusters().join(sym.zws))) }}",
                        align_name(*align),
                        pt(digits_pt(module))
                    );
                    out.push('\n');
                    return;
                }
                let under_bars = if *digits { ", digits" } else { "" };
                let digits = if *digits {
                    format!(
                        "align(center, text(size: {}, data.barcode))",
                        pt(digits_pt(module))
                    )
                } else {
                    "none".to_owned()
                };
                // The lower `height` of the image (see `barcode_svg`), at this block's module.
                let symbol = |height: &str| {
                    format!(
                        "align({}, block(width: {w}, stack(spacing: {gap}, box(width: {w}, \
                         height: {height}, clip: true, place(bottom + left, image(\"barcode.svg\", \
                         width: {w}, height: {image_h}, fit: \"stretch\"))){under_bars})))",
                        align_name(*align),
                        w = mm(w),
                        image_h = mm(image_h),
                        gap = mm(DIGITS_GAP_MM),
                    )
                };
                if *fill && self.fill_barcode {
                    // The block takes the height the other blocks leave; the bars get it less the digits.
                    let _ = write!(
                        out,
                        "if data.barcode != none {{ block(width: 100%, height: 1fr, layout(size => {{
  let digits = {digits}
  let free = size.height - if digits == none {{ 0pt }} else {{ measure(digits).height + {gap} }}
  let height = calc.max(free, {h})
  {symbol}
}})) }}",
                        gap = mm(DIGITS_GAP_MM),
                        h = mm(h),
                        symbol = symbol("height"),
                    );
                } else {
                    let _ = write!(
                        out,
                        "if data.barcode != none {{ let digits = {digits}; {} }}",
                        symbol(&mm(h))
                    );
                }
            }
            BlockBody::Logo {
                width_mm,
                height_mm,
                align,
            } => {
                // The box is exactly `width` × `height`, placed by `align`. The picture is scaled to fit
                // it without padding and sits at the top, at the same side as the box.
                let (width, height) = (mm(f64::from(*width_mm)), mm(f64::from(*height_mm)));
                let _ = write!(
                    out,
                    "if data.logo {{ block(width: 100%, align({align}, block(width: {width}, height: {height}, \
                     context {{ let natural = measure(image(\"logo.png\")); \
                     let k = calc.min({width} / natural.width, {height} / natural.height); \
                     align({align} + top, image(\"logo.png\", width: natural.width * k)) }}))) }}",
                    align = align_name(*align),
                );
            }
            BlockBody::Pattern { size_mm, align } => {
                let side = mm(f64::from(*size_mm).min(width_mm).max(0.0));
                let _ = write!(out, "unlock-pattern({side}, {})", align_name(*align));
            }
            BlockBody::Qr {
                qr_icon,
                link,
                size_mm,
                caption,
                align,
            } => {
                // The side is counted here, in mm: a column narrower than it shrinks the code.
                let side_mm = f64::from(*size_mm).min(width_mm).max(0.0);
                let side = mm(side_mm);
                let name = qr_name(link, path, qr_icon.as_deref());
                let image = format!(
                    "image({}, width: {side})",
                    typst_str(&format!("qr-{name}.svg"))
                );
                // The caption may be wider than the code, up to the column, and is centred under it;
                // the block is as wide as the wider of them and keeps its alignment in the column. A
                // tenth of the side between them, at least 1 mm, is about 2 modules of a typical code:
                // a quiet zone (the SVG has none).
                let content = if caption.trim().is_empty() {
                    format!("block(width: {side}, {image})")
                } else {
                    // У узкого места QR стандартная линия бланка бывает
                    // шире подписи. Ограничиваем её фактической шириной места.
                    let fit = if print.picture.is_some() {
                        "let short-line = if measure(short-line).width > size.width { box(width: size.width, fill-line) } else { short-line }; "
                    } else {
                        ""
                    };
                    format!(
                        "layout(size => {{ {fit}let caption = text(size: 0.85em, {caption}); \
                         block(width: calc.min(size.width, calc.max({side}, measure(caption).width)), \
                         stack(spacing: {gap}, align(center, {image}), align(center, caption))) }})",
                        gap = mm(qr_caption_gap_mm(side_mm)),
                        caption = text_expr(caption, TextMode::ShortLine),
                    )
                };
                let _ = write!(
                    out,
                    "if {} in data.qr {{ block(width: 100%, align({}, {content})) }}",
                    typst_str(&name),
                    align_name(*align),
                );
            }
            BlockBody::Signatures { left, right } => {
                let cells = [left, right].map(|text| {
                    let label = text_expr(text, TextMode::Wrap);
                    let cell = format!("({label}, \" \", fill-line).join()");
                    if block.print.is_some() {
                        format!(r#"text(bottom-edge: "bounds", {cell})"#)
                    } else {
                        cell
                    }
                });
                let [left, right] = self.cells(path, copy, None, cells);
                // Высота А4 в растре округляется до пикселя. У нулевого поля
                // оставляем под буквами полпикселя при 110 dpi, не сдвигая текст.
                let reserve = block.print.is_some() && self.page.bottom == 0.0;
                if reserve {
                    out.push_str("block(width: 100%, inset: (bottom: 0.12mm), ");
                }
                let _ = write!(
                    out,
                    "grid(columns: (1fr, 1fr), column-gutter: 10mm, {left}, {right})"
                );
                if reserve {
                    out.push(')');
                }
            }
            BlockBody::Separator {} => out.push_str("line(length: 100%, stroke: 0.5pt)"),
            BlockBody::Spacer { mm: space } => {
                let _ = write!(out, "vspace({})", mm(f64::from(*space)));
            }
            BlockBody::Columns { .. } if print.band => {
                out.push_str(&self.band(block, path, copy, width_mm, code));
            }
            BlockBody::Columns { columns, gap_mm } => {
                if !columns.is_empty() {
                    let _ = write!(
                        out,
                        "grid(columns: ({}), column-gutter: {}",
                        "1fr, ".repeat(columns.len()),
                        mm(f64::from(*gap_mm))
                    );
                    let width = column_width(block, width_mm, columns.len(), *gap_mm);
                    for (c, column) in columns.iter().enumerate() {
                        out.push_str(",\n");
                        out.push_str(&self.flow(column, &[path, &[c]].concat(), copy, width, code));
                    }
                    out.push(')');
                }
            }
            BlockBody::CopyLabel { align } => {
                let label = match copy {
                    CopyRole::Single => None,
                    CopyRole::Service => Some(SERVICE_COPY),
                    CopyRole::Client => Some(CLIENT_COPY),
                };
                if let Some(label) = label {
                    let _ = write!(
                        out,
                        "block(width: 100%, align({}, text(style: \"italic\", {})))",
                        align_name(*align),
                        typst_str(label)
                    );
                }
            }
            BlockBody::CalibrationMarks {} => self.calibration_marks(out),
            // The code is a source of its own: its errors stay in it and point at its lines. Like every
            // block it is a row of its own: the paragraph break ends inline content (next to a block it
            // adds no space).
            BlockBody::TypstCode { code: source } => {
                let _ = write!(out, "{}; parbreak()", code.expr(path, copy, source));
            }
        }
        out.push('\n');
    }

    fn cells(
        &self,
        path: &[usize],
        copy: CopyRole,
        row: Option<usize>,
        cells: [String; 2],
    ) -> [String; 2] {
        match &self.marks {
            Some(marks) => marks.borrow_mut().cells(path, copy, row, cells),
            None => cells,
        }
    }

    /// The block at `path` (`[i]`, or `[i, column, j]` inside columns) and the width of the column
    /// it is in.
    pub(super) fn find<'a>(&self, blocks: &'a [Block], path: &[usize]) -> Option<(&'a Block, f64)> {
        fn find<'a>(blocks: &'a [Block], path: &[usize], width: f64) -> Option<(&'a Block, f64)> {
            match path {
                [i] => {
                    let block = blocks.get(*i)?;
                    Some((block, content_width(block, width)))
                }
                [i, c, rest @ ..] if !rest.is_empty() => match &blocks.get(*i)?.body {
                    BlockBody::Columns { columns, gap_mm } => find(
                        columns.get(*c)?,
                        rest,
                        column_width(
                            &blocks[*i],
                            content_width(&blocks[*i], width),
                            columns.len(),
                            *gap_mm,
                        ),
                    ),
                    _ => None,
                },
                _ => None,
            }
        }
        find(blocks, path, self.copy_mm.0)
    }

    /// The expression [`Self::flow`] puts in place of the block at `path` in `copy`, `width_mm` the
    /// width of its column; code blocks in it are written in place.
    pub(super) fn expr(
        &self,
        block: &Block,
        path: &[usize],
        copy: CopyRole,
        width_mm: f64,
    ) -> String {
        let mut out = String::new();
        self.block(
            &mut out,
            block,
            path,
            copy,
            width_mm,
            &mut CodeBlocks::Inline,
        );
        // Without the line break every block ends with.
        out.pop();
        out
    }

    /// See [`BlockBody::CalibrationMarks`]. The marks are as thick as two dots of a 203 dpi printer.
    fn calibration_marks(&self, out: &mut String) {
        const EDGE_MM: f64 = 0.3;
        const STROKE_MM: f64 = 0.25;
        let (width, height) = self.area_mm;
        // The outer edge of the frame line is `EDGE_MM` inside the area.
        let inset = EDGE_MM + STROKE_MM / 2.0;
        let mut size = format!(
            "{} × {} мм",
            decimal(self.page.width),
            decimal(self.page.height)
        );
        if let Some(dpi) = self.opts.dpi {
            let _ = write!(size, " · {dpi} dpi");
        }
        let (dx, dy) = self.opts.offset_mm;
        let offset = format!(
            "смещение {}/{}",
            decimal(f64::from(dx)),
            decimal(f64::from(dy))
        );
        let _ = write!(
            out,
            "block(width: 100%, height: {height}, {{
place(top + left, dx: {inset}, dy: {inset}, rect(width: 100% - {inset2}, height: 100% - {inset2}, stroke: {stroke}))
place(center + horizon, line(length: {cross}, stroke: {stroke}))
place(center + horizon, line(length: {cross}, angle: 90deg, stroke: {stroke}))
place(center + bottom, dy: -1.5mm, align(center, text(size: 7pt, ({size}, linebreak(), {offset}).join())))
}})",
            height = mm(height),
            inset = mm(inset),
            inset2 = mm(2.0 * inset),
            stroke = mm(STROKE_MM),
            cross = mm(width.min(height) * 0.3),
            size = typst_str(&size),
            offset = typst_str(&offset),
        );
    }
}

/// Ширину видимого рисунка знает и расчёт SVG до генерации, и сам генератор.
fn content_width(block: &Block, width: f64) -> f64 {
    let print = block.print.unwrap_or_default();
    if let Some(position) = print.picture {
        return position.width_mm.into();
    }
    width
        - f64::from(print.left_mm.unwrap_or_default())
        - f64::from(print.right_mm.unwrap_or_default())
}

/// Рисунки участка получают собственную ширину. Первая колонка при необходимости
/// занимается по всей ширине, ниже рисунков.
fn column_width(block: &Block, width_mm: f64, count: usize, gap_mm: f32) -> f64 {
    if block.print.is_some_and(|p| p.band) {
        return width_mm;
    }
    let count = count.max(1) as f64;
    (width_mm - f64::from(gap_mm) * (count - 1.0)) / count
}

/// Настройки действуют только внутри одного блока. Скрытый рисунок, таблица
/// без строк или подпись отсутствующего экземпляра не оставляют отступ.
pub(super) fn wrappers(print: BlockPrint, marker: Option<&str>) -> (String, String) {
    let left = print.left_mm.unwrap_or_default();
    let right = print.right_mm.unwrap_or_default();
    let before = print.before_mm.unwrap_or_default();
    let pad = left != 0.0 || right != 0.0 || before != 0.0;
    let mut style = String::new();
    if let Some(gap) = print.gap_mm {
        let gap = mm(gap.into());
        let _ = write!(
            style,
            "set block(spacing: {gap}); set par(spacing: {gap}); set enum(spacing: {gap}); "
        );
    }
    if let Some(em) = print.leading_em {
        let _ = write!(style, "set par(leading: {}em); ", number(em.into()));
    }
    let sticky = print.keep_next && print.terms.is_none_or(|t| t.part != TermsPartKind::Body);
    if !pad && !sticky && marker.is_none() && style.is_empty() {
        return (style, String::new());
    }
    // У штатного context нет label или metadata, видимых в запросах своего кода.
    let mut item = marker.map_or_else(
        || "item".to_owned(),
        |id| format!("context {{/*{id}*/ item}}"),
    );
    if pad || sticky {
        item = format!(
            "block(width: 100%, sticky: {sticky}, inset: (left: {}, right: {}, top: {}), {item})",
            mm(left.into()),
            mm(right.into()),
            mm(before.into())
        );
    }
    // В Typst даже пустой результат под set превращается в content.
    // Сначала проверяем исходный результат, затем применяем оформление.
    (
        "{ let item = {".into(),
        format!("}}; if item != none {{ {style}{item} }} }}\n"),
    )
}

/// Appends a row to the `cells` of a fields table, under the row's `hide_if_empty` condition. In a
/// `grid` an empty value of a blank form is an empty cell, without a line to write on over its border.
fn field_row(
    out: &mut String,
    row: &FieldRow,
    grid: bool,
    wrap: bool,
    mark: impl FnOnce([String; 2]) -> [String; 2],
) {
    let value = pieces(&row.value, true);
    let mode = if grid {
        TextMode::NoLine
    } else {
        TextMode::Wrap
    };
    let mut cells = [literal_expr(&row.label), text_expr(&row.value, mode)];
    if row.bold {
        cells = cells.map(|body| format!("text(weight: \"bold\", {body})"));
    }
    if wrap {
        cells[1] = wrap_long(&cells[1]);
    }
    let [label, value_expr] = mark(cells);
    let cells = format!("cells += ({label}, {value_expr})");
    let keys: Vec<String> = value
        .iter()
        .filter_map(|p| p.key().map(|key| format!("filled({})", typst_str(key))))
        .collect();
    let has_text = value
        .iter()
        .any(|p| matches!(p, Piece::Text(t) if !t.trim().is_empty()));
    if !row.hide_if_empty {
        let _ = writeln!(out, "{cells}");
    } else if !keys.is_empty() {
        let _ = writeln!(out, "if data.blank or {} {{ {cells} }}", keys.join(" or "));
    } else if has_text {
        let _ = writeln!(out, "{cells}");
    }
}

fn align_name(align: Align) -> &'static str {
    match align {
        Align::Left => "left",
        Align::Center => "center",
        Align::Right => "right",
    }
}
