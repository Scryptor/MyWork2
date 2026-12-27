//! Page geometry, the layouts of the copies on the page, the content offset and the cut line.

use std::fmt::Write;

use crate::model::{Block, BlockBody, CopyFilter, Layout, Template};

use super::RenderOptions;
use super::blocks::Generator;
use super::code::CodeBlocks;

/// Space between the two copies of [`Layout::TwoPerA4`]; the cut line runs in its middle.
const CUT_GAP_MM: f64 = crate::model::CUT_GAP_MM as f64;

/// В модели нет номера формата файла. Параметры печати отличают новые
/// бланки от старых и после того, как пользователь убрал всю шапку.
fn has_print_settings(blocks: &[Block]) -> bool {
    blocks.iter().any(|block| {
        block.print.is_some()
            || match &block.body {
                BlockBody::Columns { columns, .. } => {
                    columns.iter().any(|column| has_print_settings(column))
                }
                _ => false,
            }
    })
}

/// Page size and margins in mm, the content offset already applied to the margins.
#[derive(Clone, Copy)]
pub(super) struct Page {
    pub(super) width: f64,
    pub(super) height: f64,
    pub(super) top: f64,
    pub(super) right: f64,
    pub(super) bottom: f64,
    pub(super) left: f64,
}

impl Page {
    pub(super) fn new(template: &Template, opts: &RenderOptions) -> Self {
        let (width, height) = match opts.label_mm {
            Some(size) => size,
            None => {
                let (w, h) = template.page.size.size_mm();
                if template.page.landscape {
                    (h, w)
                } else {
                    (w, h)
                }
            }
        };
        let m = template.page.margins_mm;
        // Клиентская копия остаётся в своей половине на всех листах,
        // в том числе когда задание содержит только эту копию.
        let mut left = f64::from(m.left);
        if opts.intake_copies == Some(super::IntakeCopies::Client)
            && template.layout == Layout::TwoAcross
            && has_print_settings(&template.blocks)
        {
            left += (f64::from(width) - left - f64::from(m.right) + CUT_GAP_MM) / 2.0;
        }
        let (dx, dy) = (f64::from(opts.offset_mm.0), f64::from(opts.offset_mm.1));
        Self {
            width: f64::from(width),
            height: f64::from(height),
            top: f64::from(m.top) + dy,
            right: f64::from(m.right) - dx,
            bottom: f64::from(m.bottom) - dy,
            left: left + dx,
        }
    }
}

/// Which copy is being generated.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CopyRole {
    /// [`Layout::OnePerPage`]: the only copy, without copy-specific blocks.
    Single,
    Service,
    Client,
}

impl From<CopyRole> for mw_domain::document_regions::PageRole {
    fn from(copy: CopyRole) -> Self {
        match copy {
            CopyRole::Single => Self::Single,
            CopyRole::Service => Self::Service,
            CopyRole::Client => Self::Client,
        }
    }
}

impl CopyRole {
    pub(super) fn single(opts: &RenderOptions) -> Self {
        if opts.intake_copies == Some(super::IntakeCopies::Client) {
            Self::Client
        } else {
            Self::Single
        }
    }

    pub(super) fn shows(self, filter: CopyFilter) -> bool {
        match filter {
            CopyFilter::Both => true,
            CopyFilter::Service => self == Self::Service,
            CopyFilter::Client => self == Self::Client,
        }
    }

    /// The value of `copy` in the author's code.
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Service => "service",
            Self::Client => "client",
        }
    }
}

/// The blocks of `template` on the page: one copy, or two with the cut line between them. The code
/// blocks go to `code`.
pub(super) fn body(
    generator: &Generator,
    template: &Template,
    out: &mut String,
    code: &mut CodeBlocks,
) {
    let page = &generator.page;
    let width = generator.area_mm.0;
    match generator.opts.layout(template) {
        Layout::OnePerPage => {
            // Сохраняем роль клиента и для блоков с фильтром, и для переменной copy в Typst.
            let role = CopyRole::single(&generator.opts);
            out.push('#');
            out.push_str(&generator.flow(&template.blocks, &[], role, width, code));
            out.push('\n');
        }
        Layout::SheetPerCopy => {
            copies(generator, template, out, code, width, false);
            out.push_str("#copy-service\n#pagebreak()\n#copy-client\n");
        }
        Layout::TwoAcross => {
            let half = generator.copy_mm.0;
            copies(generator, template, out, code, half, true);
            let client = mm(half + CUT_GAP_MM);
            // Отступ переносимого блока повторяется на каждой странице,
            // сохраняя выравнивание внутри экземпляра.
            let overflow_client = if has_print_settings(&template.blocks) {
                format!("block(width: 100%, inset: (left: {client}), copy-client)")
            } else {
                "copy-client".to_owned()
            };
            let _ = writeln!(
                out,
                "#context {{
  let fits(c) = measure(c).height <= {height}
  if fits(copy-service) and fits(copy-client) {{
    place(top + left, copy-service)
    place(top + left, dx: {cut}, dy: {top}, line(angle: 90deg, length: {page_height}, stroke: (thickness: 0.4pt, dash: \"dashed\")))
    place(top + left, dx: {client}, copy-client)
  }} else {{
    copy-service
    pagebreak()
    {overflow_client}
  }}
}}",
                height = mm(generator.area_mm.1),
                cut = mm(half + CUT_GAP_MM / 2.0),
                top = mm(-page.top),
                page_height = mm(page.height),
            );
        }
        Layout::TwoPerA4 => {
            let half = generator.copy_mm.1;
            copies(generator, template, out, code, width, false);
            let _ = writeln!(
                out,
                "#context {{
  let fits(c) = measure(c, width: {width}).height <= {half}
  if fits(copy-service) and fits(copy-client) {{
    place(top + left, copy-service)
    place(top + left, dx: {dx}, dy: {cut}, line(length: {page_width}, stroke: (thickness: 0.4pt, dash: \"dashed\")))
    place(top + left, dy: {client}, copy-client)
  }} else {{
    copy-service
    pagebreak()
    copy-client
  }}
}}",
                width = mm(width),
                half = mm(half),
                dx = mm(-page.left),
                cut = mm(half + CUT_GAP_MM / 2.0),
                page_width = mm(page.width),
                client = mm(half + CUT_GAP_MM),
            );
        }
    }
}

/// Defines `copy-service` and `copy-client`: the blocks of the template for each copy, laid out for a
/// column `width` mm wide (`boxed`: in a box of exactly that width, so that it can be placed).
fn copies(
    generator: &Generator,
    template: &Template,
    out: &mut String,
    code: &mut CodeBlocks,
    width: f64,
    boxed: bool,
) {
    for (name, role) in [
        ("copy-service", CopyRole::Service),
        ("copy-client", CopyRole::Client),
    ] {
        let flow = generator.flow(&template.blocks, &[], role, width, code);
        if boxed {
            let _ = writeln!(out, "#let {name} = block(width: {}, {flow})", mm(width));
        } else {
            let _ = writeln!(out, "#let {name} = {flow}");
        }
    }
}

/// A number for Typst; a non-finite one (a broken template) becomes 0, so the source stays valid.
pub(super) fn number(x: f64) -> String {
    format!("{:.3}", if x.is_finite() { x } else { 0.0 })
}

pub(super) fn mm(x: f64) -> String {
    format!("{}mm", number(x))
}

pub(super) fn pt(x: f64) -> String {
    format!("{}pt", number(x))
}

/// A number for people: at most two decimals, a decimal comma and a real minus (`-1.5` → «−1,5»).
pub(super) fn decimal(x: f64) -> String {
    let x = if x.is_finite() { x } else { 0.0 };
    let s = format!("{:.2}", x.abs());
    let s = s
        .trim_end_matches('0')
        .trim_end_matches('.')
        .replace('.', ",");
    if x < 0.0 && s != "0" {
        format!("−{s}")
    } else {
        s
    }
}
