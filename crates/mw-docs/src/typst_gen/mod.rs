//! Template → Typst source.
//!
//! User data never becomes markup. [`to_typst`] sees only the template and the options; the values are read
//! inside the document from `data.json`, and template text goes in as escaped Typst string literals.

mod band;
mod blocks;
mod code;
pub(crate) mod markers;
mod page;
mod qr;
mod text;

use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::barcode::{Shape, barcode_svg};
use crate::fields::fields;
use crate::fonts::{FontSet, shared};
use crate::model::{Block, BlockBody, Layout, Template};
use crate::render::{DocsError, Rendered, compile_document};

use blocks::Generator;
use code::CodeBlocks;
use page::{body, mm, pt};
use qr::qr_files;
use text::typst_str;

pub(crate) use code::CodeSources;
pub use code::block_code;

/// Данные документа. В JSON логотип передаётся отдельно, один на всё задание.
/// Для отладки достаточно количества заполненных полей и размеров вложений.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentData {
    /// By field key (`order.number`, see [`crate::fields`]); a missing key is an empty value.
    pub values: BTreeMap<String, String>,
    /// The order's barcode: UPC-A digits or, for old orders, up to 40 printable ASCII characters
    /// (printed as Code 128). `None` or a value that cannot be encoded prints no barcode.
    pub barcode: Option<String>,
    /// The firm's logo, a PNG. `None` prints nothing in the Logo blocks.
    #[serde(skip)]
    pub logo: Option<Arc<[u8]>>,
    /// A form to fill in by hand: empty values become lines to write on.
    pub blank: bool,
    /// Общие условия мастерской. Старые задания выводят их без дополнительной нумерации.
    #[serde(default)]
    pub intake_terms_formatted: bool,
    #[serde(default)]
    pub issue_terms_formatted: bool,
}

impl std::fmt::Debug for DocumentData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DocumentData")
            .field("field_count", &self.values.len())
            .field("has_barcode", &self.barcode.is_some())
            .field("logo_bytes", &self.logo.as_deref().map(<[u8]>::len))
            .field("blank", &self.blank)
            .finish()
    }
}

/// Экземпляры акта приёма для одного задания, независимо от числа копий у принтера.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IntakeCopies {
    Client,
    Both,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderOptions {
    /// Без выбора печатается исходная раскладка шаблона.
    #[serde(default)]
    pub intake_copies: Option<IntakeCopies>,
    /// Label (width, height) in mm; replaces the template's page size (stickers, calibration).
    pub label_mm: Option<(f32, f32)>,
    /// Shift of the page content in mm: x to the right, y down.
    pub offset_mm: (f32, f32),
    /// Printer resolution: the barcode module becomes a whole number of printer dots. `None` — 0.33 mm.
    pub dpi: Option<u32>,
}

impl RenderOptions {
    /// Сохраняем размер и ориентацию бумаги. У одиночного шаблона второй экземпляр
    /// располагается на следующем листе, у двойного сохраняется выбранная раскладка.
    pub fn layout(&self, template: &Template) -> Layout {
        match (self.intake_copies, template.layout) {
            (Some(IntakeCopies::Client), _) => Layout::OnePerPage,
            (Some(IntakeCopies::Both), Layout::OnePerPage) => Layout::SheetPerCopy,
            (_, layout) => layout,
        }
    }
}

/// Размер листа с тем же округлением до тысячных долей мм, что у `page::mm` в Typst.
pub(crate) fn page_size(template: &Template, opts: &RenderOptions) -> typst::layout::Size {
    let page = page::Page::new(template, opts);
    let mm = |v: f64| typst::layout::Abs::mm((v * 1000.0).round_ties_even() / 1000.0);
    typst::layout::Size::new(mm(page.width), mm(page.height))
}

/// Compiles `template` with `data` on the shared set of fonts.
pub fn render(
    template: &Template,
    data: &DocumentData,
    opts: &RenderOptions,
) -> Result<Rendered, DocsError> {
    render_with_fonts(template, data, opts, shared())
}

/// Compiles `template` with `data` on the given set of fonts.
pub fn render_with_fonts(
    template: &Template,
    data: &DocumentData,
    opts: &RenderOptions,
    fonts: &FontSet,
) -> Result<Rendered, DocsError> {
    render_document(
        template,
        data,
        data.logo.as_deref(),
        opts,
        fonts,
        false,
        &BTreeMap::new(),
    )
    .map(|(doc, _)| doc)
}

/// Построение одного документа с общими значками мастерской, как в задании на печать.
pub fn render_with_link_icons(
    template: &Template,
    data: &DocumentData,
    opts: &RenderOptions,
    link_icons: &BTreeMap<String, String>,
) -> Result<Rendered, DocsError> {
    render_document(
        template,
        data,
        data.logo.as_deref(),
        opts,
        shared(),
        false,
        link_icons,
    )
    .map(|(doc, _)| doc)
}

#[cfg(feature = "testing")]
/// Предпросмотр с областями для редактора. Пользовательский код требует отдельного процесса.
pub fn render_marked(
    template: &Template,
    data: &DocumentData,
    logo: Option<&[u8]>,
    opts: &RenderOptions,
    fonts: &FontSet,
) -> Result<(Rendered, bool), DocsError> {
    render_document(template, data, logo, opts, fonts, true, &BTreeMap::new())
}

pub(crate) fn render_document(
    template: &Template,
    data: &DocumentData,
    logo: Option<&[u8]>,
    opts: &RenderOptions,
    fonts: &FontSet,
    editor: bool,
    link_icons: &BTreeMap<String, String>,
) -> Result<(Rendered, bool), DocsError> {
    // `barcode` in `data.json` is set exactly when `barcode.svg` exists. Its width in modules depends on
    // the value, so it goes to the generator as a number; the value itself never enters the markup.
    let coded = data
        .barcode
        .as_deref()
        .and_then(|code| Shape::of(code).map(|shape| (code, shape)));
    let shape = coded.map_or(Shape::UPC_A, |(_, shape)| shape);
    let mut generator = Generator::new(template, opts, shape);
    generator.marks = editor.then(Default::default);
    let barcode = coded
        .zip(generator.svg)
        .and_then(|((code, _), (module, bars))| {
            barcode_svg(code, module, bars).map(|svg| (code, svg))
        });
    // Likewise `logo` in `data.json` is set exactly when `logo.png` exists. The author's code may
    // show it too.
    let logo = logo.filter(|_| has_logo_block(&template.blocks) || template.has_code());
    // And a name is in `qr` exactly when `qr-<name>.svg` exists; the link is only in the file.
    let qr = qr_files(template, &data.values, opts, link_icons)?;
    let qr_names: Vec<&str> = qr.iter().map(|(name, _)| name.as_str()).collect();
    let mut files = vec![(
        "data.json".to_owned(),
        data_json(
            data,
            barcode.as_ref().map(|(code, _)| *code),
            logo.is_some(),
            &qr_names,
        ),
    )];
    if let Some(png) = logo {
        files.push(("logo.png".to_owned(), png.to_vec()));
    }
    if let Some((_, svg)) = barcode {
        files.push(("barcode.svg".to_owned(), svg.into_bytes()));
    }
    for (name, svg) in qr {
        files.push((format!("qr-{name}.svg"), svg.into_bytes()));
    }
    let (main, code) = typst_source(template, &generator);
    let marks = generator.marks.take().map(std::cell::RefCell::into_inner);
    if marks.is_some() && code.is_some() {
        // Только для read в авторском коде. Второй исходник не компилируем.
        let (plain, _) = typst_source(template, &generator);
        files.push((crate::world::MAIN_PATH.to_owned(), plain.into_bytes()));
    }
    let doc = compile_document(main, code, files, fonts, marks)?;
    Ok((doc, generator.barcode_text_only.get()))
}

fn data_json(data: &DocumentData, barcode: Option<&str>, logo: bool, qr: &[&str]) -> Vec<u8> {
    let values: Map<String, Value> = data
        .values
        .iter()
        .map(|(key, value)| {
            let value = value.replace("\r\n", "\n").replace('\r', "\n");
            (key.clone(), Value::String(value))
        })
        .collect();
    let mut root = Map::new();
    // Only a valid unlock pattern becomes coordinates. Its text is still available as a field.
    let (side, sequence) = values
        .get("order.pattern")
        .filter(|_| !data.blank)
        .and_then(Value::as_str)
        .and_then(mw_domain::pattern::pattern_from_text)
        .unwrap_or((3, Vec::new()));
    let points = sequence
        .into_iter()
        .map(|point| Value::from(point - 1))
        .collect();
    root.insert("pattern_side".to_owned(), Value::from(side));
    root.insert("pattern".to_owned(), Value::Array(points));
    root.insert("values".to_owned(), Value::Object(values));
    root.insert(
        "barcode".to_owned(),
        barcode.map_or(Value::Null, |code| Value::String(code.to_owned())),
    );
    root.insert("logo".to_owned(), Value::Bool(logo));
    root.insert(
        "qr".to_owned(),
        Value::Array(
            qr.iter()
                .map(|name| Value::String((*name).to_owned()))
                .collect(),
        ),
    );
    root.insert("blank".to_owned(), Value::Bool(data.blank));
    root.insert(
        "intake_terms_formatted".to_owned(),
        Value::Bool(data.intake_terms_formatted),
    );
    root.insert(
        "issue_terms_formatted".to_owned(),
        Value::Bool(data.issue_terms_formatted),
    );
    Value::Object(root).to_string().into_bytes()
}

/// Whether `blocks`, columns included, hold a Logo block.
fn has_logo_block(blocks: &[Block]) -> bool {
    blocks.iter().any(|block| match &block.body {
        BlockBody::Logo { .. } => true,
        BlockBody::Columns { columns, .. } => columns.iter().any(|c| has_logo_block(c)),
        _ => false,
    })
}

/// Helpers every document starts with (after `empties`, which `v` captures); the author's code gets
/// them from `/mw.typ`.
/// `v(key)`: a non-empty value with its line breaks; empty — in a blank form a line to write on for
/// the order and the client fields (the firm's own fields stay empty), otherwise the field's empty
/// text. The line runs to the end of the text line; `line: short-line` — a short one, for centred
/// text. `v1(key)`: the same in one line, with a short line. `one-line(where, body)`: `body` without
/// wrapping; a string that is too long is cut to the longest start (by grapheme clusters, found by
/// bisection) that fits together with «…» (U+2026); other content is cut off at the right edge (the
/// outset keeps accents and descenders inside the clip). `qr-image(name, width)`: the QR code named
/// `name` (see [`qr::qr_name`]; the old `firm.telegram`, `firm.google_maps`, `firm.yandex_maps` are
/// `link.telegram`, …) `width` wide; nothing when the document has none.
const PRELUDE: &str = r#"#set par(leading: 0.5em, spacing: 0.8em)
#set block(spacing: 0.8em)
#let vspace = v
#let data = json("data.json")
#let fill-line = box(width: 1fr, height: 0.7em, stroke: (bottom: 0.5pt))
#let short-line = box(width: 3.5cm, height: 0.7em, stroke: (bottom: 0.5pt))
#let raw-value(key) = data.values.at(key, default: "")
#let filled(key) = raw-value(key).trim() != ""
#let write-in(key) = data.blank and (key.starts-with("order.") or key.starts-with("client."))
#let v(key, line: fill-line) = {
  let s = raw-value(key)
  if s.trim() != "" {
    let lines = s.split("\n")
    if key in ("firm.intake_terms", "firm.issue_terms") {
      lines = lines.map(l => if l.contains(regex("^\\s+\\d{1,3}[.)](\\D|$)")) { l.trim(at: start) } else { l })
    }
    lines.join(linebreak())
  } else if write-in(key) { line } else if not data.blank { empties.at(key, default: "") }
}
#let v1(key) = {
  let s = raw-value(key)
  if s.trim() != "" { s.split("\n").join(" ") } else if write-in(key) { short-line } else if not data.blank { empties.at(key, default: "") }
}
#let one-line(where, body) = layout(size => {
  let width = measure(body).width
  let line(content) = block(width: 100%, clip: true, outset: (top: 0.3em, bottom: 0.3em), content)
  if width <= size.width { line(align(where, body)) } else if type(body) == str {
    let clusters = body.clusters()
    let (fit, over) = (0, clusters.len())
    while fit < over {
      let mid = calc.div-euclid(fit + over + 1, 2)
      if measure(clusters.slice(0, mid).join(default: "") + "…").width <= size.width { fit = mid } else { over = mid - 1 }
    }
    line(align(where, clusters.slice(0, fit).join(default: "").trim(at: end) + "…"))
  } else { line(box(width: width + 1pt, body)) }
})
#let unlock-pattern(side, where) = {
  let points = data.pattern
  if points.len() > 0 and side > 0pt {
    let n = data.pattern_side
    let step = side / n
    let pos(p) = ((calc.rem(p, n) + 0.5) * step, (calc.div-euclid(p, n) + 0.5) * step)
    block(width: 100%, align(where, block(width: side, height: side, {
      for (a, b) in points.windows(2) {
        place(top + left, line(start: pos(a), end: pos(b), stroke: step * 0.07))
      }
      for p in range(n * n) {
        let (x, y) = pos(p)
        if p not in points {
          let r = step * 0.09
          place(top + left, dx: x - r, dy: y - r, circle(radius: r, fill: luma(130)))
        }
      }
      for (i, p) in points.enumerate() {
        let (x, y) = pos(p)
        let r = step * 0.31
        place(top + left, dx: x - r, dy: y - r, circle(radius: r, inset: 0pt, fill: black,
          align(center + horizon, text(fill: white, size: step * (if i >= 9 { 0.34 } else { 0.43 }), weight: "bold", str(i + 1)))))
      }
    })))
  }
}
#let qr-aliases = ("firm.telegram": "link.telegram", "firm.google_maps": "link.google_maps", "firm.yandex_maps": "link.yandex_maps")
#let qr-image(name, width) = {
  let name = qr-aliases.at(name, default: name)
  if name in data.qr { image("qr-" + name + ".svg", width: width) }
}
"#;

/// Typst source of `template`. It never contains document data, so it is the same for every order of
/// one barcode width; this one takes a UPC-A barcode. The author's code blocks are included from
/// sources of their own, which this does not return.
pub fn to_typst(template: &Template, opts: &RenderOptions) -> String {
    typst_source(template, &Generator::new(template, opts, Shape::UPC_A)).0
}

/// The main source of `template` and, when it has code blocks, the sources they need.
fn typst_source(template: &Template, generator: &Generator) -> (String, Option<CodeSources>) {
    let page = &generator.page;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "#set page(width: {}, height: {}, margin: (top: {}, right: {}, bottom: {}, left: {}))",
        mm(page.width),
        mm(page.height),
        mm(page.top),
        mm(page.right),
        mm(page.bottom),
        mm(page.left)
    );
    let _ = writeln!(
        out,
        "#set text(font: \"Libertinus Serif\", size: {}, lang: \"ru\")",
        pt(f64::from(template.font_size_pt))
    );
    let helpers = helpers();
    out.push_str(&helpers);
    if !generator.bands.is_empty() {
        out.push_str(band::HELPERS);
    }
    let mut code = CodeBlocks::Files(Vec::new());
    body(generator, template, &mut out, &mut code);
    let code = template
        .has_code()
        .then(|| CodeSources::new(helpers, code.into_files()));
    (out, code)
}

/// `empties` and [`PRELUDE`]: the start of every document and the text of `/mw.typ`.
fn helpers() -> String {
    let empties: Vec<String> = fields()
        .iter()
        .filter(|f| !f.empty.is_empty())
        .map(|f| format!("{}: {}", typst_str(f.key), typst_str(f.empty)))
        .collect();
    let mut out = if empties.is_empty() {
        "#let empties = (:)\n".to_owned()
    } else {
        format!("#let empties = ({},)\n", empties.join(", "))
    };
    out.push_str(PRELUDE);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_output_masks_the_device_password_and_pattern() {
        let data = DocumentData {
            values: BTreeMap::from([
                ("order.number".to_owned(), "41".to_owned()),
                ("order.password".to_owned(), "Zx-0000-pw".to_owned()),
                ("order.pattern".to_owned(), "1 · 2 · 3 · 6".to_owned()),
            ]),
            barcode: Some("000000000417".to_owned()),
            ..Default::default()
        };
        for text in [format!("{data:?}"), format!("{data:#?}")] {
            assert!(!text.contains("Zx-0000-pw"), "{text}");
            assert!(!text.contains("1 · 2 · 3 · 6"), "{text}");
            assert!(!text.contains("\"41\""), "{text}");
            assert!(!text.contains("000000000417"), "{text}");
        }
    }
}
