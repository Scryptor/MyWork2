//! Tests that look at where things land on the laid-out page: the barcode crops and the calibration
//! offset.

use std::sync::Arc;

use mw_domain::documents::DocumentKind;
use typst::layout::{Frame, FrameItem, Point};
use typst::visualize::ImageKind;

use crate::barcode::Shape;
use crate::model::{
    Align, Block, BlockBody, CopyFilter, FieldRow, Layout, Margins, PageSetup, PageSize, Template,
};
use crate::{DocumentData, RenderOptions, Rendered, render, sample_data, standard_template};

const BARCODE: &str = "200000012342";
/// Modules of the whole symbol, the quiet zones included.
const SYMBOL_MODULES: f64 = 113.0;
const EPS_MM: f64 = 1e-3;

/// A printed barcode: the clipping box and the image in it, in mm.
#[derive(Debug)]
struct Crop {
    box_height: f64,
    /// The top of the image below the top of the box (negative: above it).
    image_y: f64,
    image_width: f64,
    image_height: f64,
    /// Heights of the regular and of the guard bars, and of the whole SVG, in the SVG's own mm.
    regular: f64,
    guard: f64,
    svg_height: f64,
}

impl Crop {
    /// The module of the printed bars.
    fn module(&self) -> f64 {
        self.image_width / SYMBOL_MODULES
    }

    fn scale(&self) -> f64 {
        self.image_height / self.svg_height
    }
}

fn crops(doc: &Rendered) -> Vec<Crop> {
    let mut out = Vec::new();
    for page in doc.document().pages() {
        find_crops(&page.frame, &mut out);
    }
    out
}

fn find_crops(frame: &Frame, out: &mut Vec<Crop>) {
    for (_, item) in frame.items() {
        if let FrameItem::Group(group) = item {
            let image = group
                .clip
                .as_ref()
                .and_then(|_| svg_in(&group.frame, Point::zero()));
            match image {
                Some((pos, width, height, svg)) => out.push(Crop {
                    box_height: group.frame.height().to_mm(),
                    image_y: pos.y.to_mm(),
                    image_width: width,
                    image_height: height,
                    regular: bar_heights(&svg).0,
                    guard: bar_heights(&svg).1,
                    svg_height: svg_height(&svg),
                }),
                None => find_crops(&group.frame, out),
            }
        }
    }
}

/// The first SVG image in `frame`: its position (with `offset`), width and height in mm, and source.
fn svg_in(frame: &Frame, offset: Point) -> Option<(Point, f64, f64, String)> {
    frame.items().find_map(|(pos, item)| match item {
        FrameItem::Image(image, size, _) => match image.kind() {
            ImageKind::Svg(svg) => Some((
                offset + *pos,
                size.x.to_mm(),
                size.y.to_mm(),
                String::from_utf8(svg.data().to_vec()).expect("utf-8"),
            )),
            _ => None,
        },
        FrameItem::Group(group) => {
            assert!(group.transform.is_identity());
            svg_in(&group.frame, offset + *pos)
        }
        _ => None,
    })
}

/// (lowest, tallest) bar of the SVG.
fn bar_heights(svg: &str) -> (f64, f64) {
    let heights: Vec<f64> = svg
        .split("<rect")
        .skip(1)
        .map(|tag| attribute(tag, "height"))
        .collect();
    let lowest = heights.iter().copied().fold(f64::INFINITY, f64::min);
    let tallest = heights.iter().copied().fold(0.0, f64::max);
    (lowest, tallest)
}

fn svg_height(svg: &str) -> f64 {
    let key = "viewBox=\"";
    let start = svg.find(key).expect("viewBox") + key.len();
    let view_box = &svg[start..start + svg[start..].find('"').expect("quote")];
    view_box
        .split(' ')
        .nth(3)
        .and_then(|h| h.parse().ok())
        .expect("height")
}

fn attribute(tag: &str, name: &str) -> f64 {
    let key = format!(" {name}=\"");
    let start = tag.find(&key).expect("attribute") + key.len();
    tag[start..start + tag[start..].find('"').expect("quote")]
        .parse()
        .expect("number")
}

/// Every crop shows bars from its top to its bottom, and the guard bars stick out 5 of its own
/// modules below the regular ones.
fn assert_covered(crop: &Crop, what: &str) {
    assert_covered_with(crop, 5.0, what);
}

/// The same for a symbol whose guard bars stick out `guard_modules` modules (Code 128 has none).
fn assert_covered_with(crop: &Crop, guard_modules: f64, what: &str) {
    assert!(
        crop.image_y <= EPS_MM,
        "{what}: bars start below the top: {crop:?}"
    );
    assert!(
        (crop.image_y + crop.image_height - crop.box_height).abs() < EPS_MM,
        "{what}: the image does not end at the bottom: {crop:?}"
    );
    assert!(
        (crop.guard - crop.svg_height).abs() < EPS_MM,
        "{what}: {crop:?}"
    );
    let guard_extension = (crop.guard - crop.regular) * crop.scale();
    assert!(
        (guard_extension - guard_modules * crop.module()).abs() < EPS_MM,
        "{what}: guard bars stick out {guard_extension} mm, not {guard_modules} modules: {crop:?}"
    );
}

fn sticker_options(label_mm: Option<(f32, f32)>, dpi: Option<u32>) -> RenderOptions {
    RenderOptions {
        intake_copies: None,
        label_mm,
        offset_mm: (0.0, 0.0),
        dpi,
    }
}

/// Актуальный стандарт и прежний книжный бланк. Для этикеток вариант один.
fn standards(kind: DocumentKind) -> impl Iterator<Item = Template> {
    std::iter::once(standard_template(kind)).chain(crate::presets::portrait_act(kind))
}

#[test]
fn every_standard_barcode_crop_is_covered_and_the_image_is_never_taller_than_the_page() {
    const DPIS: [Option<u32>; 4] = [None, Some(203), Some(300), Some(600)];
    const LABELS: [Option<(f32, f32)>; 7] = [
        None,
        Some((58.0, 40.0)),
        Some((40.0, 30.0)),
        Some((15.0, 15.0)),
        Some((200.0, 200.0)),
        Some((200.0, 15.0)),
        Some((15.0, 200.0)),
    ];
    for template in DocumentKind::ALL.into_iter().flat_map(standards) {
        let kind = template.kind;
        let data = sample_data(kind);
        let labels: &[Option<(f32, f32)>] = if kind.is_label() { &LABELS } else { &[None] };
        for &label_mm in labels {
            for dpi in DPIS {
                let opts = sticker_options(label_mm, dpi);
                let what = format!("{kind:?} {label_mm:?} {dpi:?}");
                let doc = render(&template, &data, &opts).unwrap_or_else(|e| panic!("{what}: {e}"));
                let crops = crops(&doc);
                let (page_width, page_height) = doc.page_size_mm();
                let margins = template.page.margins_mm;
                let area_width = page_width - f64::from(margins.left + margins.right);
                let code_fits = data.barcode.as_deref().is_some_and(|code| {
                    Shape::of(code).is_some_and(|shape| shape.fits(area_width, dpi))
                });
                let expected = match (data.barcode.is_some(), template.layout) {
                    (false, _) => 0,
                    (true, Layout::OnePerPage) if kind == DocumentKind::CellSticker => {
                        usize::from(code_fits)
                    }
                    (true, Layout::TwoPerA4 | Layout::SheetPerCopy | Layout::TwoAcross) => 2,
                    (true, Layout::OnePerPage) => 1,
                };
                assert_eq!(crops.len(), expected, "{what}: {crops:?}");
                let area_height = page_height - f64::from(margins.top + margins.bottom);
                for crop in &crops {
                    let guard = if kind == DocumentKind::CellSticker {
                        0.0
                    } else {
                        5.0
                    };
                    assert_covered_with(crop, guard, &what);
                    // One image serves every copy: its bars are no longer than the page area (twice
                    // the page took hundreds of megabytes of textures on a 600 dpi printer).
                    assert!(crop.regular <= area_height + EPS_MM, "{what}: {crop:?}");
                }
            }
        }
    }
}

fn block(body: BlockBody) -> Block {
    Block {
        print: None,
        copies: CopyFilter::Both,
        body,
    }
}

fn barcode(height_mm: f32) -> Block {
    block(BlockBody::Barcode {
        height_mm,
        digits: false,
        align: Align::Left,
        fill: false,
        stretch: false,
    })
}

/// A full-width barcode and, in an 18 mm column, a tall one: at 400 dpi their modules are 6 and
/// 2 dots.
fn wide_and_narrow(wide_first: bool) -> Template {
    let narrow = block(BlockBody::Columns {
        columns: vec![vec![barcode(200.0)], vec![]],
        gap_mm: 154.0,
    });
    let wide = barcode(10.0);
    Template {
        kind: DocumentKind::Sticker,
        page: PageSetup {
            size: PageSize::A4,
            landscape: false,
            margins_mm: Margins {
                top: 10.0,
                right: 10.0,
                bottom: 10.0,
                left: 10.0,
            },
        },
        layout: Layout::OnePerPage,
        font_size_pt: 9.0,
        blocks: if wide_first {
            vec![wide, narrow]
        } else {
            vec![narrow, wide]
        },
    }
}

#[test]
fn a_block_with_a_third_of_the_first_module_still_gets_bars_down_to_the_top() {
    let data = DocumentData {
        barcode: Some(BARCODE.to_owned()),
        ..DocumentData::default()
    };
    let dot = 25.4 / 400.0;
    for wide_first in [true, false] {
        let doc = render(
            &wide_and_narrow(wide_first),
            &data,
            &sticker_options(None, Some(400)),
        )
        .expect("renders");
        assert_eq!(doc.page_count(), 1);
        let mut crops = crops(&doc);
        assert_eq!(crops.len(), 2, "{crops:?}");
        if !wide_first {
            crops.reverse();
        }
        let (wide, narrow) = (&crops[0], &crops[1]);
        assert!((wide.module() - 6.0 * dot).abs() < EPS_MM, "{wide:?}");
        assert!((narrow.module() - 2.0 * dot).abs() < EPS_MM, "{narrow:?}");
        assert!(
            (narrow.box_height - (200.0 + 5.0 * narrow.module())).abs() < EPS_MM,
            "{narrow:?}"
        );
        for crop in [wide, narrow] {
            assert_covered(crop, &format!("wide first: {wide_first}"));
        }
    }
}

/// The position of the first shape and of the first text on the first page.
fn first_shape_and_text(doc: &Rendered) -> (Point, Point) {
    fn find(frame: &Frame, offset: Point, text: bool) -> Option<Point> {
        frame.items().find_map(|(pos, item)| match item {
            FrameItem::Shape(..) if !text => Some(offset + *pos),
            FrameItem::Text(..) if text => Some(offset + *pos),
            FrameItem::Group(group) => find(&group.frame, offset + *pos, text),
            _ => None,
        })
    }
    let frame = &doc.document().pages()[0].frame;
    (
        find(frame, Point::zero(), false).expect("a shape"),
        find(frame, Point::zero(), true).expect("a text"),
    )
}

#[test]
fn calibration_offset_moves_the_content_right_and_down() {
    let at = |offset_mm: (f32, f32)| {
        let opts = RenderOptions {
            intake_copies: None,
            label_mm: Some((58.0, 40.0)),
            offset_mm,
            dpi: Some(203),
        };
        let template = standard_template(DocumentKind::Calibration);
        first_shape_and_text(&render(&template, &DocumentData::default(), &opts).expect("renders"))
    };
    let (still, moved) = (at((0.0, 0.0)), at((2.0, 3.0)));
    for (still, moved) in [(still.0, moved.0), (still.1, moved.1)] {
        assert!(
            ((moved.x - still.x).to_mm() - 2.0).abs() < EPS_MM,
            "{still:?} → {moved:?}"
        );
        assert!(
            ((moved.y - still.y).to_mm() - 3.0).abs() < EPS_MM,
            "{still:?} → {moved:?}"
        );
    }
}

/// The text of every page, one string per page.
fn page_texts(doc: &Rendered) -> Vec<String> {
    fn collect(frame: &Frame, out: &mut String) {
        for (_, item) in frame.items() {
            match item {
                FrameItem::Text(text) => out.push_str(&text.text),
                FrameItem::Group(group) => collect(&group.frame, out),
                _ => {}
            }
        }
    }
    doc.document()
        .pages()
        .iter()
        .map(|page| {
            let mut out = String::new();
            collect(&page.frame, &mut out);
            out
        })
        .collect()
}

fn template_of(
    kind: DocumentKind,
    page: PageSetup,
    layout: Layout,
    blocks: Vec<Block>,
) -> Template {
    Template {
        kind,
        page,
        layout,
        font_size_pt: 10.0,
        blocks,
    }
}

fn page_of(size: PageSize, margin: f32) -> PageSetup {
    PageSetup {
        size,
        landscape: false,
        margins_mm: Margins {
            top: margin,
            right: margin,
            bottom: margin,
            left: margin,
        },
    }
}

fn plain_text(text: &str) -> Block {
    block(BlockBody::Text {
        text: text.to_owned(),
        size_pt: None,
        bold: false,
        align: Align::Left,
        one_line: false,
        frame: false,
        numbered: false,
    })
}

fn rows_template(rows: Vec<FieldRow>) -> Template {
    template_of(
        DocumentKind::IntakeAct,
        page_of(PageSize::A5, 10.0),
        Layout::OnePerPage,
        vec![block(BlockBody::Fields { rows, grid: false })],
    )
}

fn row(label: &str, bold: bool) -> FieldRow {
    FieldRow {
        label: label.to_owned(),
        value: "Значение".to_owned(),
        hide_if_empty: false,
        bold,
    }
}

#[test]
fn bold_row_is_bold() {
    let opts = sticker_options(None, None);
    // В преамбуле полужирными печатаются номера точек графического ключа.
    // Здесь проверяем только ячейки таблицы, отдельно подпись и значение.
    let cells = |bold| {
        let rows = vec![row("Первая", false), row("Вторая", bold)];
        let source = crate::to_typst(&rows_template(rows), &opts);
        let (_, table) = source.split_once("let cells = ()").expect("начало таблицы");
        let (cells, _) = table.split_once("if cells.len()").expect("конец таблицы");
        cells.to_owned()
    };
    assert_eq!(cells(false).matches("weight: \"bold\"").count(), 0);
    let source = cells(true);
    assert_eq!(source.matches("weight: \"bold\"").count(), 2);
    let first = source.find("\"Первая\"").expect("first row");
    let second = source.find("\"Вторая\"").expect("second row");
    let bold = source.find("weight: \"bold\"").expect("bold");
    assert!(first < second && second > bold && bold > first, "{source}");
    render(
        &rows_template(vec![row("Вторая", true)]),
        &DocumentData::default(),
        &opts,
    )
    .expect("renders");
}

fn stretched(stretch: bool) -> Template {
    template_of(
        DocumentKind::Sticker,
        page_of(
            PageSize::Custom {
                width_mm: 100.0,
                height_mm: 40.0,
            },
            2.0,
        ),
        Layout::OnePerPage,
        vec![block(BlockBody::Barcode {
            height_mm: 10.0,
            digits: false,
            align: Align::Left,
            fill: false,
            stretch,
        })],
    )
}

#[test]
fn stretched_barcode_fills_the_column() {
    let data = DocumentData {
        barcode: Some(BARCODE.to_owned()),
        ..DocumentData::default()
    };
    let dot = 25.4 / 203.0;
    let column = 96.0;
    let one = |stretch| {
        let doc = render(
            &stretched(stretch),
            &data,
            &sticker_options(None, Some(203)),
        )
        .expect("renders");
        let mut crops = crops(&doc);
        assert_eq!(crops.len(), 1);
        crops.remove(0)
    };
    let plain = one(false);
    assert!((plain.module() - 3.0 * dot).abs() < EPS_MM, "{plain:?}");
    let wide = one(true);
    let dots = wide.module() / dot;
    assert!((dots - dots.round()).abs() < 0.01, "{dots} dots: {wide:?}");
    // The widest whole-dot module that fits: one dot more would not.
    assert!(wide.image_width <= column + EPS_MM, "{wide:?}");
    assert!(wide.image_width + SYMBOL_MODULES * dot > column, "{wide:?}");
    assert!(wide.image_width > plain.image_width, "{wide:?}");
    assert_covered(&wide, "stretched");
    // Without DPI the module is continuous.
    let doc = render(&stretched(true), &data, &sticker_options(None, None)).expect("renders");
    let free = &crops(&doc)[0];
    assert!((free.image_width - column).abs() < EPS_MM, "{free:?}");
}

#[test]
fn intake_copies_keep_client_and_service_blocks_separate() {
    let mut service = plain_text("Служебное");
    service.copies = CopyFilter::Service;
    let mut client = plain_text("Клиенту");
    client.copies = CopyFilter::Client;
    let mut t = template_of(
        DocumentKind::IntakeAct,
        page_of(PageSize::A4, 10.0),
        Layout::OnePerPage,
        vec![plain_text("Общее"), service, client],
    );
    for layout in [
        Layout::OnePerPage,
        Layout::SheetPerCopy,
        Layout::TwoPerA4,
        Layout::TwoAcross,
    ] {
        t.layout = layout;
        t.page.landscape = layout == Layout::TwoAcross;
        let texts = |intake_copies| {
            let opts = RenderOptions {
                intake_copies,
                ..Default::default()
            };
            page_texts(&render(&t, &DocumentData::default(), &opts).expect("акт приёма"))
        };
        let original = texts(None);
        let single = texts(Some(crate::IntakeCopies::Client));
        assert_eq!(single, ["ОбщееКлиенту"], "{layout:?}");
        let pair = texts(Some(crate::IntakeCopies::Both));
        assert_eq!(pair.concat(), "ОбщееСлужебноеОбщееКлиенту", "{layout:?}");
        if layout == Layout::OnePerPage {
            assert_eq!(pair.len(), 2);
            assert_eq!(original, ["Общее"]);
        } else {
            assert_eq!(pair, original);
        }
    }
}

#[test]
fn sheet_per_copy_puts_each_copy_on_its_page() {
    let t = template_of(
        DocumentKind::IntakeAct,
        page_of(PageSize::A5, 10.0),
        Layout::SheetPerCopy,
        vec![
            block(BlockBody::CopyLabel {
                align: Align::Right,
            }),
            plain_text("Текст"),
        ],
    );
    let doc = render(&t, &DocumentData::default(), &sticker_options(None, None)).expect("renders");
    assert_eq!(doc.page_count(), 2);
    let (w, h) = doc.page_size_mm();
    assert!(
        (w - 148.0).abs() < 0.01 && (h - 210.0).abs() < 0.01,
        "{w}×{h}"
    );
    let pages = page_texts(&doc);
    assert!(
        pages[0].contains("Экземпляр сервиса") && !pages[0].contains("клиента"),
        "{pages:?}"
    );
    assert!(
        pages[1].contains("Экземпляр клиента") && !pages[1].contains("сервиса"),
        "{pages:?}"
    );
}

#[test]
fn one_line_ends_with_ellipsis() {
    let t = template_of(
        DocumentKind::Sticker,
        page_of(
            PageSize::Custom {
                width_mm: 40.0,
                height_mm: 30.0,
            },
            1.5,
        ),
        Layout::OnePerPage,
        vec![block(BlockBody::Text {
            text: "{заказ.устройство}".to_owned(),
            size_pt: None,
            bold: false,
            align: Align::Left,
            one_line: true,
            frame: false,
            numbered: false,
        })],
    );
    let device = format!("Начало {}КОНЕЦ", "я".repeat(193));
    let data = DocumentData {
        values: [("order.device".to_owned(), device.clone())].into(),
        ..DocumentData::default()
    };
    let doc = render(&t, &data, &sticker_options(None, Some(203))).expect("renders");
    let text = page_texts(&doc).concat();
    assert!(text.starts_with("Начало"), "{text:?}");
    assert!(text.ends_with('…'), "{text:?}");
    assert!(!text.contains("КОНЕЦ"), "{text:?}");
    // A text that fits is not touched.
    let short = DocumentData {
        values: [("order.device".to_owned(), "Ноутбук".to_owned())].into(),
        ..DocumentData::default()
    };
    let text = page_texts(&render(&t, &short, &sticker_options(None, Some(203))).expect("renders"))
        .concat();
    assert_eq!(text, "Ноутбук");
}

#[test]
fn issue_act_to_pay_is_bold() {
    for template in [DocumentKind::IssueAct, DocumentKind::WarrantyIssueAct]
        .into_iter()
        .flat_map(standards)
    {
        let kind = template.kind;
        // На новом бланке суммы лежат в двух колонках, на прежнем — в основной таблице.
        let mut rows: Vec<&FieldRow> = Vec::new();
        for block in &template.blocks {
            match &block.body {
                BlockBody::Fields { rows: fields, .. } => rows.extend(fields),
                BlockBody::Columns { columns, .. } => {
                    for inner in columns.iter().flatten() {
                        if let BlockBody::Fields { rows: fields, .. } = &inner.body {
                            rows.extend(fields);
                        }
                    }
                }
                _ => {}
            }
        }
        let to_pay: Vec<_> = rows.iter().filter(|r| r.label == "К оплате").collect();
        assert_eq!(to_pay.len(), 1, "{kind:?}");
        assert!(to_pay[0].bold, "{kind:?}");
        assert_eq!(rows.iter().filter(|r| r.bold).count(), 1, "{kind:?}");
    }
}

#[test]
fn two_per_a4_overflow_still_splits_with_user_template() {
    let long = "слово ".repeat(1000);
    let t = template_of(
        DocumentKind::IntakeAct,
        page_of(PageSize::A4, 10.0),
        Layout::TwoPerA4,
        vec![
            block(BlockBody::CopyLabel {
                align: Align::Right,
            }),
            plain_text(long.trim_end()),
        ],
    );
    let doc = render(&t, &DocumentData::default(), &sticker_options(None, None)).expect("renders");
    assert_eq!(doc.page_count(), 2);
    let pages = page_texts(&doc);
    assert!(
        pages[0].contains("Экземпляр сервиса") && !pages[0].contains("клиента"),
        "{pages:?}"
    );
    assert!(
        pages[1].contains("Экземпляр клиента") && !pages[1].contains("сервиса"),
        "{pages:?}"
    );
}

fn sticker_with(barcode: &str) -> (Template, DocumentData) {
    let template = standard_template(DocumentKind::Sticker);
    let data = DocumentData {
        barcode: Some(barcode.to_owned()),
        ..sample_data(DocumentKind::Sticker)
    };
    (template, data)
}

#[test]
fn sticker_prints_code128_for_legacy_value() {
    let (template, data) = sticker_with("A-1053");
    let label = (40.0, 30.0);
    let doc = render(&template, &data, &sticker_options(Some(label), Some(203))).expect("renders");
    let crops = crops(&doc);
    assert_eq!(crops.len(), 1, "{crops:?}");
    // Start, six characters, check and stop: 9 symbols of 11 modules, the stop one 2 wider, and two
    // quiet zones of 10.
    let modules = f64::from(11 * 9 + 2 + 20);
    let width = crops[0].image_width;
    let dots = width / modules / (25.4 / 203.0);
    assert!((dots - dots.round()).abs() < 0.01, "{dots} dots per module");
    let margins = template.page.margins_mm;
    assert!(
        width <= f64::from(label.0 - margins.left - margins.right) + EPS_MM,
        "{width} mm does not fit the sticker"
    );
    // The digits under the bars are the value itself.
    assert!(page_texts(&doc).concat().contains("A-1053"));
}

#[test]
fn unencodable_value_prints_without_barcode() {
    let (template, data) = sticker_with("Заказ 5");
    let doc = render(
        &template,
        &data,
        &sticker_options(Some((40.0, 30.0)), Some(203)),
    )
    .expect("renders");
    assert!(crops(&doc).is_empty());
    assert!(!page_texts(&doc).concat().contains("Заказ 5"));
}

#[test]
fn code128_too_long_for_the_label_prints_as_text_without_bars() {
    let label = Some((40.0, 30.0));
    let options = sticker_options(label, Some(203));
    // 8 characters are the longest that fit 37 mm at 2 dots a module.
    let (template, data) = sticker_with("ABCD1234");
    let doc = render(&template, &data, &options).expect("renders");
    assert_eq!(crops(&doc).len(), 1);

    let value = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-.$/";
    assert_eq!(value.len(), 40);
    let (template, data) = sticker_with(value);
    let doc = render(&template, &data, &options).expect("renders");
    assert!(crops(&doc).is_empty(), "no bars");
    assert_eq!(doc.page_count(), 1);
    let printed = page_texts(&doc).concat().replace('\u{200b}', "");
    assert!(printed.contains(value), "{printed:?}");
}

/// A grey PNG of `width` × `height` pixels.
fn logo_png(width: u32, height: u32) -> Arc<[u8]> {
    let image = image::RgbImage::from_pixel(width, height, image::Rgb([40, 90, 160]));
    let mut bytes = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut bytes, image::ImageFormat::Png)
        .expect("png");
    Arc::from(bytes.into_inner())
}

fn logo_block(width_mm: f32, height_mm: f32, align: Align) -> Block {
    block(BlockBody::Logo {
        width_mm,
        height_mm,
        align,
    })
}

fn logo_data(logo: Option<Arc<[u8]>>) -> DocumentData {
    DocumentData {
        logo,
        ..DocumentData::default()
    }
}

/// The raster pictures of the first page: left edge, top edge, width and height in mm.
fn pictures(doc: &Rendered) -> Vec<(f64, f64, f64, f64)> {
    fn walk(frame: &Frame, offset: Point, out: &mut Vec<(f64, f64, f64, f64)>) {
        for (pos, item) in frame.items() {
            match item {
                FrameItem::Image(image, size, _)
                    if matches!(image.kind(), ImageKind::Raster(_)) =>
                {
                    let at = offset + *pos;
                    out.push((at.x.to_mm(), at.y.to_mm(), size.x.to_mm(), size.y.to_mm()));
                }
                FrameItem::Group(group) => {
                    assert!(group.transform.is_identity());
                    walk(&group.frame, offset + *pos, out);
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&doc.document().pages()[0].frame, Point::zero(), &mut out);
    out
}

fn logo_template(blocks: Vec<Block>) -> Template {
    template_of(
        DocumentKind::IntakeAct,
        page_of(PageSize::A4, 10.0),
        Layout::OnePerPage,
        blocks,
    )
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn logo_fits_its_box() {
    let t = logo_template(vec![logo_block(40.0, 15.0, Align::Left)]);
    let doc = render(
        &t,
        &logo_data(Some(logo_png(400, 100))),
        &RenderOptions::default(),
    )
    .expect("renders");
    let [(x, y, w, h)] = pictures(&doc)[..] else {
        panic!("{:?}", pictures(&doc));
    };
    assert!(close(x, 10.0) && close(y, 10.0), "{x} {y}");
    assert!(close(w, 40.0) && close(h, 10.0), "{w} {h}");
}

#[test]
fn tall_logo_sits_at_its_align_edge() {
    for (align, left) in [(Align::Left, 10.0), (Align::Right, 200.0 - 3.75)] {
        let t = logo_template(vec![logo_block(40.0, 15.0, align)]);
        let doc = render(
            &t,
            &logo_data(Some(logo_png(100, 400))),
            &RenderOptions::default(),
        )
        .expect("renders");
        let [(x, y, w, h)] = pictures(&doc)[..] else {
            panic!("{:?}", pictures(&doc));
        };
        assert!(close(x, left), "{align:?}: {x}");
        assert!(close(y, 10.0), "{align:?}: {y}");
        assert!(close(w, 3.75) && close(h, 15.0), "{align:?}: {w} {h}");
    }
}

#[test]
fn missing_logo_takes_no_space() {
    let png = |blocks: Vec<Block>| {
        render(
            &logo_template(blocks),
            &logo_data(None),
            &RenderOptions::default(),
        )
        .expect("renders")
        .png_pages(110)
        .expect("png")
    };
    let text = || plain_text("Первая строка");
    let with = png(vec![text(), logo_block(40.0, 15.0, Align::Left), text()]);
    let without = png(vec![text(), text()]);
    assert!(with == without, "pages differ");
}

#[test]
fn standard_act_without_logo_is_unchanged() {
    let data = sample_data(DocumentKind::IntakeAct);
    assert!(data.logo.is_none());
    let png = |t: &Template| {
        render(t, &data, &RenderOptions::default())
            .expect("renders")
            .png_pages(110)
            .expect("png")
    };
    for full in standards(DocumentKind::IntakeAct) {
        let mut bare = full.clone();
        let BlockBody::Columns { columns, .. } = &mut bare.blocks[0].body else {
            panic!("header");
        };
        let images = usize::from(full.layout == Layout::TwoAcross);
        assert!(matches!(
            columns[images].remove(0).body,
            BlockBody::Logo { .. }
        ));
        assert!(png(&full) == png(&bare), "{:?}", full.layout);
    }
}

#[test]
fn standard_acts_start_with_logo() {
    for t in DocumentKind::ALL.into_iter().flat_map(standards) {
        let kind = t.kind;
        if kind.is_label() {
            assert!(!format!("{:?}", t.blocks).contains("Logo"), "{kind:?}");
            continue;
        }
        let BlockBody::Columns { columns, .. } = &t.blocks[0].body else {
            panic!("Шапка {kind:?}");
        };
        let (images, width_mm, height_mm) = match t.layout {
            Layout::TwoAcross => (1, 17.0, 17.0),
            Layout::TwoPerA4 => (0, 40.0, 15.0),
            _ => panic!("Раскладка {kind:?}"),
        };
        assert_eq!(
            columns[images][0].body,
            BlockBody::Logo {
                width_mm,
                height_mm,
                align: Align::Left,
            },
            "{kind:?}"
        );
    }
}

#[test]
fn cell_sticker_code_is_16pt() {
    let doc = render(
        &standard_template(DocumentKind::CellSticker),
        &sample_data(DocumentKind::CellSticker),
        &sticker_options(None, None),
    )
    .expect("renders");
    assert_eq!(sizes_of_text(&doc, "B-2-4"), [16.0]);
}

/// The font sizes (pt) of the texts of the first page that are exactly `value`.
fn sizes_of_text(doc: &Rendered, value: &str) -> Vec<f64> {
    fn walk(frame: &Frame, value: &str, out: &mut Vec<f64>) {
        for (_, item) in frame.items() {
            match item {
                FrameItem::Text(text) if text.text.as_str() == value => {
                    out.push(text.size.to_pt());
                }
                FrameItem::Group(group) => walk(&group.frame, value, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&doc.document().pages()[0].frame, value, &mut out);
    out
}

#[test]
fn stretched_barcode_digits_are_at_most_14_pt() {
    let template = template_of(
        DocumentKind::IntakeAct,
        page_of(PageSize::A4, 10.0),
        Layout::OnePerPage,
        vec![block(BlockBody::Barcode {
            height_mm: 20.0,
            digits: true,
            align: Align::Left,
            fill: false,
            stretch: true,
        })],
    );
    let data = DocumentData {
        barcode: Some(BARCODE.to_owned()),
        ..DocumentData::default()
    };
    let doc = render(&template, &data, &sticker_options(None, None)).expect("renders");
    let sizes = sizes_of_text(&doc, BARCODE);
    assert!(!sizes.is_empty(), "the digits are printed");
    assert!(sizes.iter().all(|s| *s <= 14.0 + 1e-6), "{sizes:?}");
}

fn landscape_a4() -> PageSetup {
    PageSetup {
        landscape: true,
        ..page_of(PageSize::A4, 10.0)
    }
}

/// Страница и отступ первого видимого знака фрагмента, содержащего `needle`, в миллиметрах.
fn text_x(doc: &Rendered, needle: &str) -> Vec<(usize, f64)> {
    fn find(frame: &Frame, offset: Point, needle: &str, out: &mut Vec<f64>) {
        for (pos, item) in frame.items() {
            match item {
                FrameItem::Text(text) if text.text.contains(needle) => {
                    let leading = text
                        .glyphs
                        .iter()
                        .take_while(|glyph| text.text[glyph.range()].trim().is_empty())
                        .map(|glyph| glyph.x_advance.at(text.size).to_mm())
                        .sum::<f64>();
                    out.push((offset + *pos).x.to_mm() + leading);
                }
                FrameItem::Group(group) => find(&group.frame, offset + *pos, needle, out),
                _ => {}
            }
        }
    }
    let mut found = Vec::new();
    for (i, page) in doc.document().pages().iter().enumerate() {
        let mut xs = Vec::new();
        find(&page.frame, Point::zero(), needle, &mut xs);
        found.extend(xs.into_iter().map(|x| (i, x)));
    }
    found
}

#[test]
fn two_across_puts_the_copies_side_by_side() {
    let t = template_of(
        DocumentKind::IntakeAct,
        landscape_a4(),
        Layout::TwoAcross,
        vec![
            block(BlockBody::CopyLabel { align: Align::Left }),
            plain_text("Короткий текст"),
        ],
    );
    let doc = render(&t, &DocumentData::default(), &sticker_options(None, None)).expect("renders");
    assert_eq!(doc.page_count(), 1);
    let size = doc.document().pages()[0].frame.size();
    assert!((size.x.to_mm() - 297.0).abs() < 0.01, "{size:?}");
    let service = text_x(&doc, "сервиса");
    let client = text_x(&doc, "клиента");
    assert_eq!(
        (service.len(), client.len()),
        (1, 1),
        "{service:?} {client:?}"
    );
    assert!(service[0].1 < 148.5, "{service:?}");
    assert!(client[0].1 > 148.5, "{client:?}");
}

#[test]
fn two_across_overflow_puts_each_copy_on_its_sheet() {
    let long = "слово ".repeat(1000);
    let t = template_of(
        DocumentKind::IntakeAct,
        landscape_a4(),
        Layout::TwoAcross,
        vec![
            block(BlockBody::CopyLabel {
                align: Align::Right,
            }),
            plain_text(long.trim_end()),
        ],
    );
    let doc = render(&t, &DocumentData::default(), &sticker_options(None, None)).expect("renders");
    // A copy that does not fit the height of the sheet takes more than one sheet at the width of a
    // half, so the copies are told apart by the label on their first sheet.
    let pages = page_texts(&doc);
    assert!(pages.len() >= 2, "{}", pages.len());
    assert!(
        pages[0].contains("Экземпляр сервиса") && !pages[0].contains("клиента"),
        "{pages:?}"
    );
    let first_client = pages
        .iter()
        .position(|p| p.contains("Экземпляр клиента"))
        .expect("a client sheet");
    assert!(first_client > 0, "{pages:?}");
    for (i, page) in pages.iter().enumerate() {
        assert!(
            !(page.contains("сервиса") && page.contains("клиента")),
            "sheet {i} has both copies"
        );
        assert_eq!(page.contains("Экземпляр сервиса"), i == 0, "sheet {i}");
    }
    // Nothing of the service copy after the first client sheet: the text of each copy is whole.
    let words = |range: &[String]| {
        range
            .iter()
            .map(|p| p.matches("слово").count())
            .sum::<usize>()
    };
    assert_eq!(words(&pages[..first_client]), 1000, "{pages:?}");
    assert_eq!(words(&pages[first_client..]), 1000, "{pages:?}");
    // У прежних моделей без print обе роли при переносе начинались слева.
    let xs = text_x(&doc, "слово");
    assert!(xs.iter().any(|&(i, _)| i >= first_client));
    assert!(xs.iter().all(|&(_, x)| x < 148.5));
}

fn count_shapes(doc: &Rendered) -> usize {
    fn count(frame: &Frame) -> usize {
        frame
            .items()
            .map(|(_, item)| match item {
                FrameItem::Shape(..) => 1,
                FrameItem::Group(group) => count(&group.frame),
                _ => 0,
            })
            .sum()
    }
    doc.document().pages().iter().map(|p| count(&p.frame)).sum()
}

fn text_with(text: &str, frame: bool, numbered: bool, one_line: bool) -> Template {
    template_of(
        DocumentKind::IntakeAct,
        page_of(PageSize::A5, 10.0),
        Layout::OnePerPage,
        vec![block(BlockBody::Text {
            text: text.to_owned(),
            size_pt: None,
            bold: false,
            align: Align::Left,
            one_line,
            frame,
            numbered,
        })],
    )
}

#[test]
fn framed_text_draws_a_frame() {
    let opts = sticker_options(None, None);
    let shapes = |frame| {
        let t = text_with("Текст в рамке", frame, false, false);
        count_shapes(&render(&t, &DocumentData::default(), &opts).expect("renders"))
    };
    assert_eq!(shapes(false), 0);
    assert!(shapes(true) >= 1);
}

/// The page text of the intake terms `terms` printed by a text block.
fn terms_page(terms: &str, numbered: bool, one_line: bool) -> String {
    let data = DocumentData {
        values: [("firm.intake_terms".to_owned(), terms.to_owned())].into(),
        ..DocumentData::default()
    };
    let t = text_with("{фирма.договор_приёма}", false, numbered, one_line);
    let doc = render(&t, &data, &sticker_options(None, None)).expect("renders");
    page_texts(&doc).remove(0)
}

#[test]
fn numbered_text_strips_typed_numbers_and_blank_lines() {
    let terms = "1. Первое\r\n\r\n2) Второе\n  \n12. Третье\n4.Четвёртое";
    assert_eq!(
        terms_page(terms, true, false),
        "1.Первое2.Второе3.Третье4.Четвёртое"
    );
    let plain = terms_page(terms, false, true);
    assert!(!plain.contains("1.1") && !plain.contains("3."), "{plain}");
    let one = terms_page(terms, true, true);
    assert_eq!(one, plain);
}

#[test]
fn numbered_text_keeps_lines_that_start_with_a_decimal_or_a_date() {
    let terms = "10.5 мм разъём\n1.1. Подпункт\n01.12.2026 — дата\n7)8 штук";
    assert_eq!(
        terms_page(terms, true, false),
        "1.10.5 мм разъём2.1.1. Подпункт3.01.12.2026 — дата4.7)8 штук"
    );
}

/// В пустом бланке с сеткой место для письма даёт сама ячейка: линии для письма поверх рамки не рисуются.
#[test]
fn a_blank_grid_has_no_lines_to_write_on() {
    let opts = sticker_options(None, None);
    let shapes = |grid, blank| {
        // Жирная строка и значение с текстом рядом с полем — тоже без линий.
        let rows = [
            ("{заказ.устройство}", false),
            ("{клиент.фио}", true),
            ("{заказ.оценка} руб.", false),
        ]
        .iter()
        .map(|(value, bold)| FieldRow {
            value: (*value).to_owned(),
            ..row("Поле", *bold)
        })
        .collect();
        let mut t = rows_template(rows);
        if let BlockBody::Fields { grid: g, .. } = &mut t.blocks[0].body {
            *g = grid;
        }
        let data = DocumentData {
            blank,
            ..DocumentData::default()
        };
        count_shapes(&render(&t, &data, &opts).expect("renders"))
    };
    // Без сетки у бланка нет рамок, только линии для письма — по одной на ячейку значения.
    assert_eq!(shapes(false, true), 3);
    // С сеткой — только рамки, как у той же таблицы с данными.
    assert_eq!(shapes(true, true), shapes(true, false));
}

#[test]
fn grid_fields_draw_every_border() {
    let opts = sticker_options(None, None);
    let shapes = |grid, blank| {
        let mut t = rows_template(vec![row("Первая", false), row("Вторая", false)]);
        if let BlockBody::Fields { grid: g, .. } = &mut t.blocks[0].body {
            *g = grid;
        }
        let data = DocumentData {
            blank,
            ..DocumentData::default()
        };
        count_shapes(&render(&t, &data, &opts).expect("renders"))
    };
    assert!(shapes(true, false) > shapes(false, false));
    assert!(shapes(true, true) > shapes(false, true));
}

/// Координаты первого знака трёх условий в обоих экземплярах каждого акта.
#[test]
fn service_terms_start_at_the_same_indent_in_both_copies() {
    for (kind, key) in [
        (DocumentKind::IntakeAct, "firm.intake_terms"),
        (DocumentKind::IssueAct, "firm.issue_terms"),
        (DocumentKind::WarrantyIntakeAct, "firm.intake_terms"),
        (DocumentKind::WarrantyIssueAct, "firm.issue_terms"),
    ] {
        let mut data = sample_data(kind);
        data.values.insert(
            key.to_owned(),
            "1. Первая\n  2. Вторая\n\u{a0}3. Третья".into(),
        );
        data.intake_terms_formatted = true;
        data.issue_terms_formatted = true;
        for template in std::iter::once(standard_template(kind))
            .chain(crate::presets(kind).into_iter().map(|p| p.template))
        {
            let doc = render(&template, &data, &RenderOptions::default()).expect("акт");
            let first = text_x(&doc, "Первая");
            assert_eq!(first.len(), 2, "{kind:?}");
            for word in ["Вторая", "Третья"] {
                let xs = text_x(&doc, word);
                assert_eq!(xs.len(), 2, "{kind:?}");
                for (a, b) in first.iter().zip(xs) {
                    assert!(
                        a.0 == b.0 && (a.1 - b.1).abs() < EPS_MM,
                        "{kind:?} {:?}, {word}: {a:?}, {b:?}",
                        template.layout
                    );
                }
            }
        }
    }
}

#[test]
fn checklist_summary_keeps_every_result_and_both_signatures_on_one_a4()
-> Result<(), crate::DocsError> {
    use crate::checklist::{ChecklistRow, ChecklistSheet, Outcome};

    let mut sheet = ChecklistSheet {
        number: 512,
        outgoing: false,
        template: "Смартфон".into(),
        firm: "Мастерская".into(),
        contact: "8 800 555-00-00".into(),
        client: "Иван Петров".into(),
        phone: "8 800 555-00-11".into(),
        device: "Телефон Тест".into(),
        serial: "A120".into(),
        saved: "15.12.2026 10:28".into(),
        employee: "Пётр".into(),
        note: "#pagebreak() Не включается".into(),
        rows: vec![
            ChecklistRow {
                group: "Звук".into(),
                label: "Динамик".into(),
                status: Outcome::Defect,
                note: "Нет звука".into(),
            },
            ChecklistRow {
                group: "Связь".into(),
                label: "Bluetooth".into(),
                status: Outcome::Skipped,
                note: "Нет наушников".into(),
            },
            ChecklistRow {
                group: "Связь".into(),
                label: "Wi-Fi".into(),
                status: Outcome::Ok,
                note: String::new(),
            },
            ChecklistRow {
                group: "Связь".into(),
                label: "Антенна".into(),
                status: Outcome::Absent,
                note: String::new(),
            },
            ChecklistRow {
                group: "Связь".into(),
                label: "SIM".into(),
                status: Outcome::Pending,
                note: String::new(),
            },
        ],
        photos: Vec::new(),
    };
    let doc = sheet.render()?;
    assert_eq!(doc.page_count(), 1);
    let (w, h) = doc.page_size_mm();
    assert!((w - 210.).abs() < 0.01 && (h - 297.).abs() < 0.01);
    let text = doc.text().replace('\n', " ");
    for expected in [
        "512",
        "Мастерская",
        "Иван Петров",
        "Нет звука",
        "Антенна",
        "Не проверено",
        "Дефект",
        "#pagebreak()",
        "Сотрудник",
        "Клиент",
    ] {
        assert!(text.contains(expected), "Нет {expected} в {text}");
    }

    sheet.outgoing = true;
    sheet.client = "Длинное имя\n".repeat(100);
    sheet.serial = "0".repeat(250);
    sheet.firm = "Очень длинное название фирмы ".repeat(100);
    sheet.contact = "Адрес ".repeat(200);
    sheet.note = "Ю".repeat(300);
    sheet.employee = "Я".repeat(100);
    for i in 6..=48 {
        sheet.rows.push(ChecklistRow {
            group: "Ш".repeat(32),
            label: format!("Пункт-{i} {}", "Щ".repeat(31)),
            status: Outcome::Defect,
            note: "Ы".repeat(100),
        });
    }
    let doc = sheet.render()?;
    assert_eq!(doc.page_count(), 1);
    let text = doc.text().replace('\n', " ");
    for i in 6..=48 {
        assert!(text.contains(&format!("Пункт-{i} ")), "{i}: {text}");
    }
    assert!(text.contains("Сотрудник") && text.contains("Клиент"));
    assert!(text.contains("Пропущено"), "{text}");
    assert!(text.contains("Длинное имя"), "{text}");
    assert!(
        !text.contains(&"Ю".repeat(160)),
        "Слитный текст не должен выходить за поле"
    );
    assert!(doc.pdf()?.starts_with(b"%PDF-"));
    // У одинаковых разъёмов важны край корпуса и номер, даже если на листе 48 строк.
    let locations = [
        "слева 1",
        "слева 2",
        "справа 1",
        "сверху",
        "снизу",
        "спереди 12",
        "сзади",
    ];
    let (positioned, custom) = sheet.rows.split_at_mut(locations.len());
    for (row, side) in positioned.iter_mut().zip(locations) {
        row.label = format!("USB-C {} · {side}", "Ш".repeat(20));
    }
    // В своём названии из 40 символов длинная серия цифр не должна вытеснять «USB-C».
    custom[0].label = format!("USB-C · слева {}", "1".repeat(26));
    let invalid_numbers = ["0", "01", "100", "1２"];
    for (row, number) in custom[1..].iter_mut().zip(invalid_numbers) {
        row.label = format!("{} · справа {number}", "Ш".repeat(26));
    }
    let ports = sheet.render()?;
    assert_eq!(ports.page_count(), 1);
    assert_eq!(ports.page_size_mm(), doc.page_size_mm());
    let text = ports.text().replace('\n', " ");
    assert_eq!(text.matches("USB-C Ш").count(), locations.len());
    for side in locations {
        assert!(
            text.contains(&format!("… · {side}")),
            "Не видно расположение {side}"
        );
    }
    assert!(text.contains("USB-C · слева 111"));
    assert!(!text.contains(&"1".repeat(26)));
    for number in invalid_numbers {
        assert!(!text.contains(&format!("… · справа {number}")));
    }
    assert!(ports.pdf()?.starts_with(b"%PDF-"));
    Ok(())
}

#[test]
fn intake_client_copy_keeps_barcode_fill() {
    let data = DocumentData {
        barcode: Some(BARCODE.to_owned()),
        ..DocumentData::default()
    };
    let measure = |layout, copies| {
        let template = template_of(
            DocumentKind::IntakeAct,
            page_of(PageSize::A4, 10.0),
            layout,
            vec![block(BlockBody::Barcode {
                height_mm: 10.,
                digits: false,
                align: Align::Left,
                fill: true,
                stretch: false,
            })],
        );
        let options = RenderOptions {
            intake_copies: copies,
            ..Default::default()
        };
        let doc = render(&template, &data, &options).expect("renders");
        crops(&doc)
    };
    let single = measure(Layout::OnePerPage, None);
    let client = measure(Layout::OnePerPage, Some(crate::IntakeCopies::Client));
    assert_eq!((single.len(), client.len()), (1, 1));
    assert!(single[0].box_height > 200.);
    assert!(
        (single[0].box_height - client[0].box_height).abs() < EPS_MM,
        "{client:?}"
    );
    assert_covered(&client[0], "один экземпляр");
    let pair = measure(Layout::OnePerPage, Some(crate::IntakeCopies::Both));
    assert_eq!(pair.len(), 2);
    let from_double = measure(Layout::TwoPerA4, Some(crate::IntakeCopies::Client));
    assert_eq!(from_double.len(), 1);
    for crop in pair.iter().chain(&from_double) {
        assert!((crop.regular - 10.).abs() < EPS_MM, "{crop:?}");
        assert_covered(crop, "фиксированная высота");
    }
}

mod act_band;
mod editor_regions;

/// На стыке страниц важна видимая часть буквы, включая нижние выносные элементы.
fn assert_act_text_within_page(doc: &Rendered, first_client: Option<usize>) {
    fn check(frame: &Frame, origin: Point, left: Option<f64>) {
        for (pt, item) in frame.items() {
            let at = origin + *pt;
            match item {
                FrameItem::Group(group) => {
                    assert!(group.transform.is_identity());
                    check(&group.frame, at, left);
                }
                FrameItem::Text(t) if !t.text.trim().is_empty() => {
                    let bbox = t.bbox();
                    let start = at + bbox.min.min(bbox.max);
                    let end = at + bbox.min.max(bbox.max);
                    if let Some(left) = left {
                        assert!(
                            start.x.to_mm() >= left - 0.01 && end.x.to_mm() <= left + 138.51,
                            "{} X {}–{}, начало половины {left}",
                            t.text,
                            start.x.to_mm(),
                            end.x.to_mm()
                        );
                    }
                    let top = start.y.to_mm();
                    let bottom = end.y.to_mm();
                    assert!(top >= 5.99 && bottom <= 210.01, "{} {top}–{bottom}", t.text);
                }
                _ => {}
            }
        }
    }
    for (index, page) in doc.document().pages().iter().enumerate() {
        let left = first_client.map(|i| if index < i { 6.0 } else { 152.5 });
        check(&page.frame, Point::zero(), left);
    }
}

#[test]
fn act_pair_page_break_keeps_the_ink_inside_the_sheet() {
    use mw_domain::act_terms::TERMS_V1;
    let kind = DocumentKind::WarrantyIssueAct;
    let mut template = crate::landscape_act(kind).expect("акт");
    let mut data = sample_data(kind);
    data.issue_terms_formatted = true;
    data.values
        .insert("firm.issue_terms".into(), TERMS_V1.into());
    for (with_header, range) in [(true, 5..=8), (false, 11..=16)] {
        if !with_header {
            template.blocks.remove(0);
        }
        for lines in range {
            data.values.insert(
                "order.malfunction".into(),
                format!("{}КонецТекста", "осмотр\n".repeat(lines)),
            );
            let doc = render(&template, &data, &RenderOptions::default()).expect("печать");
            assert_act_text_within_page(&doc, None);
            assert_eq!(doc.text().matches("Подпись заказчика").count(), 2);
        }
    }
}

#[test]
fn act_pair_overflow_preserves_each_copy_and_signature_group() {
    use mw_domain::act_terms::{TERMS_CONSENT, TERMS_V1};
    let kind = DocumentKind::WarrantyIssueAct;
    let template = crate::landscape_act(kind).expect("акт");
    for (field, long) in [
        ("order.malfunction", "неисправность ".repeat(1000)),
        ("order.work_done", "калибровка ".repeat(1000)),
        (
            "firm.issue_terms",
            format!("{TERMS_V1} {}", "условие ".repeat(2000)),
        ),
        ("order.malfunction", "осмотр\n".repeat(10)),
    ] {
        let mut data = sample_data(kind);
        data.issue_terms_formatted = true;
        data.values
            .insert("firm.issue_terms".into(), TERMS_V1.into());
        data.values
            .insert(field.into(), format!("{long}КонецТекста"));
        let doc = render(&template, &data, &RenderOptions::default()).expect("печать");
        let pages = page_texts(&doc);
        let boundary = pages
            .iter()
            .position(|p| p.contains("Экземпляр клиента"))
            .expect("лист клиента");
        assert!(boundary > 0, "{field}");
        assert_act_text_within_page(&doc, Some(boundary));
        assert!(pages[0].contains("Экземпляр сервиса"));
        for copy in [&pages[..boundary], &pages[boundary..]] {
            let text = copy.concat();
            let word = long.split_whitespace().last().unwrap();
            assert_eq!(
                text.matches(word).count(),
                long.matches(word).count(),
                "{field}"
            );
            assert_eq!(text.matches("КонецТекста").count(), 1);
            let last = copy.last().unwrap();
            assert!(last.contains(TERMS_CONSENT), "{field}, {}", last);
            assert!(last.contains("Подпись заказчика"));
            assert!(last.contains("Подпись исполнителя"));
            if field != "firm.issue_terms" {
                assert!(last.contains("Диагностика бесплатная"), "{field}, {}", last);
            }
        }
    }
}

#[test]
fn act_pair_overflow_keeps_the_editor_and_print_on_the_same_side() {
    use mw_domain::act_terms::TERMS_V1;
    use mw_domain::document_regions::{PageRole, RegionPart};
    let kind = DocumentKind::IntakeAct;
    let mut template = crate::landscape_act(kind).expect("акт");
    let mut data = sample_data(kind);
    data.values
        .insert("firm.intake_terms".into(), TERMS_V1.into());
    data.intake_terms_formatted = true;
    data.values
        .insert("order.malfunction".into(), "осмотр ".repeat(1000));
    for with_header in [true, false] {
        if !with_header {
            template.blocks.remove(0);
        }
        let (doc, _) = act_band::marked(&template, &data, &RenderOptions::default());
        let pages = doc.editor_pages().expect("карта");
        // С одинаковым составом обеих копий их число страниц совпадает.
        let boundary = pages.len() / 2;
        assert!(boundary >= 2 && pages.len() == 2 * boundary);
        for (i, page) in pages.iter().enumerate() {
            let (role, left) = if i < boundary {
                (PageRole::Service, 6.0)
            } else {
                (PageRole::Client, 152.5)
            };
            assert!(!page.regions.is_empty() && page.issues.is_empty());
            for region in &page.regions {
                let r = region.rect_mm;
                assert_eq!(region.role, role);
                assert!(
                    r.x >= left - 0.01 && r.x + r.width <= left + 138.51,
                    "лист {i} {region:?}"
                );
            }
            for part in [RegionPart::SignatureLeft, RegionPart::SignatureRight] {
                assert_eq!(
                    page.regions.iter().any(|r| r.part == part),
                    (i + 1) % boundary == 0
                );
            }
        }
        let opts = RenderOptions {
            intake_copies: Some(crate::IntakeCopies::Client),
            ..Default::default()
        };
        let single = render(&template, &data, &opts).expect("клиент");
        assert_act_text_within_page(&single, Some(0));
        assert!(
            single.png_pages(72).expect("отдельная печать")
                == doc.png_pages(72).expect("пара")[boundary..]
        );
    }
}

#[test]
fn act_pair_client_keeps_the_right_half_even_when_the_copy_spans_pages() {
    use mw_domain::act_terms::TERMS_V1;
    use mw_domain::document_regions::PageRole;
    let kind = DocumentKind::IntakeAct;
    let mut template = crate::landscape_act(kind).expect("акт");
    let mut service = plain_text("Служебное");
    service.copies = CopyFilter::Service;
    template.blocks.push(service);
    let mut data = sample_data(kind);
    data.values
        .insert("firm.intake_terms".into(), TERMS_V1.into());
    data.intake_terms_formatted = true;
    let opts = RenderOptions {
        intake_copies: Some(crate::IntakeCopies::Client),
        ..Default::default()
    };
    for (with_header, words) in [(true, 1), (true, 1000), (false, 1)] {
        if !with_header {
            template.blocks.remove(0);
        }
        data.values.insert(
            "order.malfunction".into(),
            format!("{}Хвост", "осмотр ".repeat(words)),
        );
        let (doc, _) = crate::render_marked(&template, &data, None, &opts, crate::fonts::shared())
            .expect("клиент");
        assert_eq!(doc.page_count() > 1, words > 1);
        assert_act_text_within_page(&doc, Some(0));
        let text = doc.text();
        assert!(!text.contains("Служебное") && !text.contains("Экземпляр сервиса"));
        assert_eq!(
            text.matches("Экземпляр клиента").count(),
            usize::from(with_header)
        );
        for phrase in ["Хвост", "Подпись заказчика", "Подпись исполнителя"]
        {
            assert_eq!(text.matches(phrase).count(), 1);
        }
        assert_eq!(text.matches("осмотр").count(), words);
        for page in doc.editor_pages().expect("карта") {
            assert!(!page.regions.is_empty() && page.issues.is_empty());
            for region in &page.regions {
                assert_eq!(region.role, PageRole::Client);
                let r = region.rect_mm;
                assert!(r.x >= 152.49 && r.x + r.width <= 291.01, "{region:?}");
            }
        }
    }

    // В прежнем TwoAcross без графики один экземпляр по-прежнему на всю ширину.
    template.blocks = vec![block(BlockBody::Separator {})];
    let (old, _) = crate::render_marked(&template, &data, None, &opts, crate::fonts::shared())
        .expect("старый вариант");
    let line = &old.editor_pages().expect("карта")[0].regions[0];
    assert_eq!(line.role, PageRole::Client);
    assert!((line.rect_mm.width - 285.0).abs() < 0.2, "{line:?}");
}
