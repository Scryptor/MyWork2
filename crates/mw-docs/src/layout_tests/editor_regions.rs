//! Карта редактирования и сравнение с обычной печатью на тех же данных.
use mw_domain::document_regions::{LayoutIssueCode, PageRole, RectMm, RegionPart};
use typst::layout::{Rect, Size};
use typst::visualize::Geometry;

use super::*;

#[test]
fn editor_regions_match_print() -> Result<(), crate::DocsError> {
    let mut template = rows_template(vec![
        row("Поле", false),
        FieldRow {
            value: "{клиент.фио}".into(),
            hide_if_empty: true,
            ..row("Скрыто", false)
        },
        row("Поле", false),
    ]);
    template.page = landscape_a4();
    template.layout = Layout::TwoAcross;
    let data = DocumentData::default();
    let opts = RenderOptions::default();
    let plain = render(&template, &data, &opts)?;
    let (marked, _) = crate::render_marked(&template, &data, None, &opts, crate::fonts::shared())?;
    assert_eq!(marked.png_pages(110)?, plain.png_pages(110)?);
    assert_eq!(marked.page_count(), plain.page_count());
    assert!(plain.editor_pages().is_none());
    let pages = marked.editor_pages().expect("области редактора");
    assert_eq!(pages.len(), 1);
    let page = &pages[0];
    assert!(close(page.width_mm, 297.0) && close(page.height_mm, 210.0));
    assert!(page.issues.is_empty(), "{:?}", page.issues);
    assert!(page.regions.iter().all(|region| region.row != Some(1)));
    let labels = |role| {
        let mut labels: Vec<_> = page
            .regions
            .iter()
            .filter(|region| region.role == role && region.part == RegionPart::Label)
            .collect();
        labels.sort_by(|a, b| a.rect_mm.y.total_cmp(&b.rect_mm.y));
        assert_eq!(labels.len(), 2);
        assert_eq!(labels[0].row, Some(0));
        labels
    };
    let left_label = labels(PageRole::Service)[1];
    let right_label = labels(PageRole::Client)[1];
    assert_eq!(left_label.path, [0]);
    assert_eq!(right_label.row, Some(2));
    assert_eq!(right_label.path, left_label.path);
    assert_eq!(right_label.role, PageRole::Client);
    assert!(right_label.rect_mm.x > 148.5);
    assert!(close(right_label.rect_mm.y, left_label.rect_mm.y));
    assert!(crate::merge(vec![marked]).editor_pages().is_none());
    Ok(())
}

fn editor_preview(t: &Template, data: &DocumentData) -> Rendered {
    editor_and_print(t, data).0
}

fn editor_and_print(t: &Template, data: &DocumentData) -> (Rendered, Rendered) {
    let opts = RenderOptions::default();
    let plain = render(t, data, &opts).expect("обычная печать");
    let (marked, _) =
        crate::render_marked(t, data, data.logo.as_deref(), &opts, crate::fonts::shared())
            .expect("печать с областями");
    assert_eq!(marked.page_count(), plain.page_count());
    let pages = marked.editor_pages().expect("карта");
    assert_eq!(pages.len(), plain.page_count());
    for (i, page) in pages.iter().enumerate() {
        assert_eq!(
            (page.width_mm, page.height_mm),
            plain.page_size_mm_of(i + 1)
        );
        assert!(page.issues.is_empty(), "{:?}", page.issues);
    }
    assert!(
        marked.png_pages(110).expect("PNG листа") == plain.png_pages(110).expect("PNG печати"),
        "разметка изменила печать"
    );
    (marked, plain)
}

fn assert_region(rect: RectMm, expected: (f64, f64, f64, f64)) {
    let sides = |x, y, w, h| [x, y, w, h, x + w, y + h];
    let actual = sides(rect.x, rect.y, rect.width, rect.height);
    let expected = sides(expected.0, expected.1, expected.2, expected.3);
    for (a, b) in actual.into_iter().zip(expected) {
        assert!((a - b).abs() <= 0.1, "{actual:?} и {expected:?}");
    }
}

/// Независимые измерения обычной печати без служебных тегов редактора.
/// В этих образцах сетка нарисована прямыми, поле для письма — нижней гранью box.
#[derive(Default)]
struct Printed {
    vertical: Vec<f64>,
    horizontal: Vec<f64>,
    lines: Vec<(Point, Size)>,
    text: Vec<(String, Point, Rect)>,
}

impl Printed {
    fn page(doc: &Rendered, index: usize) -> Self {
        let mut page = Self::default();
        page.measure(&doc.document().pages()[index].frame, Point::zero());
        page.vertical.sort_by(f64::total_cmp);
        page.horizontal.sort_by(f64::total_cmp);
        page
    }

    fn measure(&mut self, frame: &Frame, origin: Point) {
        for (pt, item) in frame.items() {
            let at = origin + *pt;
            match item {
                FrameItem::Group(g) => {
                    assert!(g.transform.is_identity());
                    self.measure(&g.frame, at);
                }
                FrameItem::Shape(s, _) => match &s.geometry {
                    Geometry::Line(end) if end.x.to_mm() == 0.0 => self.vertical.push(at.x.to_mm()),
                    Geometry::Line(end) if end.y.to_mm() == 0.0 => {
                        self.horizontal.push(at.y.to_mm())
                    }
                    Geometry::Curve(_) => self.lines.push((origin, frame.size())),
                    _ => panic!("неожиданный рисунок"),
                },
                FrameItem::Text(t) => self.text.push((t.text.to_string(), at, t.bbox())),
                _ => {}
            }
        }
    }

    fn cell(&self, col: usize, row: usize) -> (f64, f64, f64, f64) {
        let x = self.vertical[col];
        let y = self.horizontal[row];
        (
            x,
            y,
            self.vertical[col + 1] - x,
            self.horizontal[row + 1] - y,
        )
    }

    fn words(&self, word: &str) -> (f64, f64, f64, f64) {
        let (min, max) = self
            .text
            .iter()
            .filter(|(text, ..)| text.contains(word))
            .map(|(_, at, r)| (*at + r.min.min(r.max), *at + r.min.max(r.max)))
            .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
            .expect("напечатанный текст");
        (
            min.x.to_mm(),
            min.y.to_mm(),
            (max.x - min.x).to_mm(),
            (max.y - min.y).to_mm(),
        )
    }
}

#[test]
fn editor_regions_blank_grid_and_signature_lines() {
    let t = logo_template(vec![
        block(BlockBody::Fields {
            rows: vec![FieldRow {
                value: "{клиент.фио}".into(),
                ..row("Поле", false)
            }],
            grid: true,
        }),
        block(BlockBody::Signatures {
            left: "Подпись".into(),
            right: "Подпись".into(),
        }),
    ]);
    let data = DocumentData {
        blank: true,
        ..Default::default()
    };
    let (marked, plain) = editor_and_print(&t, &data);
    let regions = &marked.editor_pages().expect("карта")[0].regions;
    let get = |part| {
        regions
            .iter()
            .find(|r| r.part == part && r.role == PageRole::Single)
            .expect("область")
            .rect_mm
    };
    let printed = Printed::page(&plain, 0);
    assert_eq!(
        (
            printed.vertical.len(),
            printed.horizontal.len(),
            printed.lines.len()
        ),
        (3, 2, 2)
    );
    assert_region(get(RegionPart::Label), printed.cell(0, 0));
    assert_region(get(RegionPart::Value), printed.cell(1, 0));
    let starts: Vec<_> = printed
        .text
        .iter()
        .filter(|(text, ..)| text.trim() == "Подпись")
        .map(|(_, at, _)| at.x)
        .collect();
    assert_eq!(starts.len(), 2);
    for (col, part) in [RegionPart::SignatureLeft, RegionPart::SignatureRight]
        .into_iter()
        .enumerate()
    {
        let (at, size) = printed.lines[col];
        let width = at.x + size.x - starts[col];
        assert_region(
            get(part),
            (
                starts[col].to_mm(),
                at.y.to_mm(),
                width.to_mm(),
                size.y.to_mm(),
            ),
        );
    }
}

#[test]
fn editor_regions_columns_clipped_barcode_qr_and_missing_logo() {
    let qr = |link: &str| {
        block(BlockBody::Qr {
            qr_icon: None,
            link: link.into(),
            size_mm: 15.0,
            caption: String::new(),
            align: Align::Right,
        })
    };
    let t = logo_template(vec![
        block(BlockBody::Columns {
            columns: vec![
                vec![
                    logo_block(20.0, 10.0, Align::Left),
                    block(BlockBody::Barcode {
                        height_mm: 8.0,
                        digits: true,
                        align: Align::Left,
                        fill: false,
                        stretch: false,
                    }),
                ],
                vec![qr("https://example.org"), qr("{ссылка.none}")],
            ],
            gap_mm: 4.0,
        }),
        barcode(27.0),
    ]);
    let mut data = DocumentData {
        barcode: Some(BARCODE.into()),
        ..Default::default()
    };
    for visible in [false, true] {
        data.logo = visible.then(|| logo_png(10, 10));
        let doc = editor_preview(&t, &data);
        let regions = &doc.editor_pages().expect("карта")[0].regions;
        let graphic = |path: &[usize]| {
            regions
                .iter()
                .find(|r| r.part == RegionPart::Graphic && r.path == path)
        };
        let logos = pictures(&doc);
        assert_eq!(logos.len(), usize::from(visible));
        if visible {
            assert_region(graphic(&[0, 0, 0]).expect("логотип").rect_mm, logos[0]);
        } else {
            assert!(graphic(&[0, 0, 0]).is_none());
        }
        assert!(graphic(&[0, 1, 1]).is_none());
        fn qr_image(frame: &Frame, offset: Point) -> Option<(f64, f64, f64, f64)> {
            frame.items().find_map(|(pt, item)| match item {
                FrameItem::Group(g) => qr_image(&g.frame, offset + *pt),
                FrameItem::Image(image, size, _)
                    if matches!(image.kind(), ImageKind::Svg(svg)
                    if String::from_utf8_lossy(svg.data().as_slice()).contains("mw-qr")) =>
                {
                    let at = offset + *pt;
                    Some((at.x.to_mm(), at.y.to_mm(), size.x.to_mm(), size.y.to_mm()))
                }
                _ => None,
            })
        }
        let printed_qr = qr_image(&doc.document().pages()[0].frame, Point::zero()).expect("QR");
        assert_region(graphic(&[0, 1, 0]).expect("область QR").rect_mm, printed_qr);
        let bars = graphic(&[0, 0, 1]).expect("штрихкод").rect_mm;
        let crop = &crops(&doc)[0];
        assert!(crop.image_y < -10.0);
        fn frame_with_digits(frame: &Frame, offset: Point) -> Option<(f64, f64)> {
            frame.items().find_map(|(pt, item)| match item {
                FrameItem::Text(t) if t.text == BARCODE => {
                    Some((offset.y.to_mm(), (offset.y + pt.y).to_mm()))
                }
                FrameItem::Group(g) => frame_with_digits(&g.frame, offset + *pt),
                _ => None,
            })
        }
        let (top, baseline) =
            frame_with_digits(&doc.document().pages()[0].frame, Point::zero()).expect("цифры");
        assert_region(bars, (10.0, top, crop.image_width, baseline - top));
        assert!(bars.height > crop.box_height);
    }
}

#[test]
fn editor_regions_wrap_across_pages_and_copies() {
    let page = page_of(
        PageSize::Custom {
            width_mm: 80.0,
            height_mm: 48.0,
        },
        5.0,
    );
    let t = template_of(
        DocumentKind::IntakeAct,
        page,
        Layout::SheetPerCopy,
        vec![
            plain_text(&"Начало ".repeat(130)),
            block(BlockBody::Fields {
                rows: vec![FieldRow {
                    value: "Результат ".repeat(80),
                    ..row("Поле", true)
                }],
                grid: true,
            }),
        ],
    );
    let (doc, plain) = editor_and_print(&t, &DocumentData::default());
    let pages = doc.editor_pages().expect("карта");
    assert!(pages.len() > 4);
    for (i, text) in page_texts(&plain).iter().enumerate() {
        let printed = Printed::page(&plain, i);
        let role = if i < pages.len() / 2 {
            PageRole::Service
        } else {
            PageRole::Client
        };
        for (piece, path, part) in [
            ("Начало", [0], RegionPart::Text),
            ("Результат", [1], RegionPart::Value),
        ] {
            if text.contains(piece) {
                let r = pages[i]
                    .regions
                    .iter()
                    .find(|r| r.path == path && r.part == part)
                    .expect("продолжение на странице");
                assert_eq!(r.role, role);
                if part == RegionPart::Value {
                    assert_eq!(r.row, Some(0));
                    assert_region(r.rect_mm, printed.cell(1, 0));
                } else {
                    assert_region(r.rect_mm, printed.words(piece));
                }
            }
        }
    }
}

#[test]
fn editor_regions_ignore_foreign_markers() {
    let code = r#"#metadata(1)
#block[Чужой текст]<mw-region-0>
#context {/*mw-region-0*/[Текст]}
#table(table.cell(/*mw-region-0*/[Ячейка]))
#grid(grid.cell(/*mw-region-2*/[Подпись]))
#metadata(-1)"#;
    let t = logo_template(vec![
        plain_text("Свой текст"),
        block(BlockBody::TypstCode { code: code.into() }),
        plain_text("Последняя строка"),
    ]);
    let doc = editor_preview(&t, &DocumentData::default());
    let regions = &doc.editor_pages().expect("карта")[0].regions;
    assert_eq!(
        regions
            .iter()
            .filter(|r| r.part == RegionPart::Text)
            .count(),
        2
    );
    assert!(
        regions
            .iter()
            .all(|r| r.path != [1] || r.part == RegionPart::Block)
    );
    assert!(regions.iter().any(|r| r.path == [1]));
    let first = regions.iter().find(|r| r.path == [0]).expect("текст");
    assert!(first.rect_mm.height < 5.0);
}

#[test]
fn editor_regions_standard_acts_keep_every_visible_row() {
    for kind in DocumentKind::ALL
        .into_iter()
        .filter(|kind| !kind.is_label())
    {
        let mut t = standard_template(kind);
        let data = sample_data(kind);
        let doc = editor_preview(&t, &data);
        assert_no_overlaps(kind, &doc);
        if t.layout != Layout::TwoAcross {
            t.layout = Layout::TwoAcross;
            t.page = act_sheet();
            assert_no_overlaps(kind, &editor_preview(&t, &data));
        }
        for role in [PageRole::Service, PageRole::Client] {
            let regions: Vec<_> = doc
                .editor_pages()
                .expect("карта")
                .iter()
                .flat_map(|page| &page.regions)
                .filter(|r| r.role == role)
                .collect();
            for part in [
                RegionPart::Text,
                RegionPart::SignatureLeft,
                RegionPart::SignatureRight,
            ] {
                assert!(
                    regions.iter().any(|r| r.part == part),
                    "{kind:?} {role:?} {part:?}"
                );
            }
            let labels: Vec<_> = regions
                .iter()
                .filter(|r| r.part == RegionPart::Label)
                .collect();
            assert!(labels.len() > 5);
            for label in labels {
                let value = regions
                    .iter()
                    .find(|r| {
                        r.path == label.path && r.row == label.row && r.part == RegionPart::Value
                    })
                    .expect("значение");
                let (l, v) = (label.rect_mm, value.rect_mm);
                assert!(
                    close(l.x + l.width, v.x) && close(l.y, v.y) && close(l.height, v.height),
                    "{kind:?} {label:?} {value:?}"
                );
                assert!(l.height < 25.0, "{kind:?} {l:?}");
            }
        }
    }
}

fn assert_no_overlaps(kind: DocumentKind, doc: &Rendered) {
    let pages = doc.editor_pages().expect("карта");
    for role in [PageRole::Service, PageRole::Client] {
        assert!(
            pages
                .iter()
                .flat_map(|p| &p.regions)
                .any(|r| r.role == role && r.part == RegionPart::Value),
            "{kind:?} {role:?}"
        );
    }
    for page in pages {
        for (i, first) in page.regions.iter().enumerate() {
            for second in &page.regions[i + 1..] {
                let (a, b) = (first.rect_mm, second.rect_mm);
                let width = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
                let height = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
                assert!(
                    width <= 0.1 || height <= 0.1,
                    "{kind:?} {first:?} {second:?}"
                );
            }
        }
    }
}

#[test]
fn editor_regions_follow_two_independent_columns() {
    let t = template_of(
        DocumentKind::IntakeAct,
        page_of(
            PageSize::Custom {
                width_mm: 95.0,
                height_mm: 54.0,
            },
            5.0,
        ),
        Layout::OnePerPage,
        vec![block(BlockBody::Columns {
            columns: vec![
                vec![plain_text(&"Первый ".repeat(110))],
                vec![plain_text(&"Второй ".repeat(85))],
            ],
            gap_mm: 3.0,
        })],
    );
    let (doc, plain) = editor_and_print(&t, &DocumentData::default());
    assert!(doc.page_count() > 2);
    for (i, text) in page_texts(&plain).iter().enumerate() {
        let printed = Printed::page(&plain, i);
        let page = &doc.editor_pages().expect("карта")[i];
        for (c, word) in ["Первый", "Второй"].into_iter().enumerate() {
            let target = page
                .regions
                .iter()
                .find(|r| r.part == RegionPart::Text && r.path == [0, c, 0]);
            assert_eq!(
                text.contains(word),
                target.is_some(),
                "лист {i} {word} {:?}",
                page.regions
            );
            if let Some(region) = target {
                assert_region(region.rect_mm, printed.words(word));
            }
        }
    }
}

#[test]
fn editor_regions_measure_rotated_and_scaled_code_block() {
    let code = "#scale(x: 150%, y: 200%, origin: top + left, \
                rotate(90deg, reflow: true, rect(width: 8mm, height: 6mm, fill: black, stroke: none)))";
    let t = logo_template(vec![block(BlockBody::TypstCode { code: code.into() })]);
    let doc = editor_preview(&t, &DocumentData::default());
    let regions = &doc.editor_pages().expect("карта")[0].regions;
    assert_eq!(regions.len(), 1);
    assert_eq!(regions[0].part, RegionPart::Block);
    assert_region(regions[0].rect_mm, (10.0, 10.0, 9.0, 16.0));
}

#[test]
fn act_static_height_matches_the_printed_baseline_under_codes() {
    use crate::model::BlockPrint;

    let data = DocumentData {
        barcode: Some(BARCODE.to_owned()),
        ..Default::default()
    };
    let qr = block(BlockBody::Qr {
        qr_icon: None,
        link: "https://example.org".into(),
        size_mm: 20.0,
        caption: "Сайт".into(),
        align: Align::Left,
    });
    let digits = |stretch| {
        block(BlockBody::Barcode {
            height_mm: 10.0,
            digits: true,
            align: Align::Left,
            fill: false,
            stretch,
        })
    };
    for (picture, width_mm, font_size_pt) in [
        (qr.clone(), 20.0, 10.0),
        (qr, 15.0, 8.0),
        (digits(false), 28.25, 10.0),
        (digits(false), 33.0, 10.0),
        (digits(false), 40.0, 10.0),
        (digits(true), 56.5, 10.0),
        (digits(true), 90.0, 10.0),
    ] {
        let mut t = logo_template(vec![picture]);
        t.page = page_of(
            PageSize::Custom {
                width_mm,
                height_mm: 204.0,
            },
            0.0,
        );
        t.font_size_pt = font_size_pt;
        let doc = render(&t, &data, &RenderOptions::default()).expect("печать кода с подписью");
        let page = Printed::page(&doc, 0);
        // Нижняя граница строки в Typst проходит по базовой линии.
        let baseline = page
            .text
            .first()
            .expect("одна строка под кодом")
            .1
            .y
            .to_mm() as f32;
        for offset in [-0.001, 0.0, 0.001] {
            t.blocks[0].print = Some(BlockPrint {
                before_mm: Some(204.0 - baseline + offset),
                ..Default::default()
            });
            assert_eq!(
                t.validate().is_ok(),
                offset <= 0.0,
                "{width_mm} мм, высота {baseline} мм, сдвиг {offset} мм"
            );
        }
    }
}

fn act_sheet() -> PageSetup {
    PageSetup {
        margins_mm: Margins {
            top: 6.0,
            left: 6.0,
            right: 6.0,
            bottom: 0.0,
        },
        ..landscape_a4()
    }
}

#[test]
fn editor_regions_last_cell_stops_before_signatures_in_each_half() {
    let page = act_sheet();
    for grid in [false, true] {
        let mut rows = vec![FieldRow {
            value: String::new(),
            ..row("Поле", false)
        }];
        let data = DocumentData {
            blank: true,
            ..Default::default()
        };
        if grid {
            rows.insert(
                0,
                FieldRow {
                    value: "Длинное поле ".repeat(24),
                    ..row("Поле", false)
                },
            );
        }
        let mut t = template_of(
            DocumentKind::BlankIntakeAct,
            page,
            Layout::TwoAcross,
            vec![block(BlockBody::Fields {
                rows: rows.clone(),
                grid,
            })],
        );
        let table_only = render(&t, &data, &RenderOptions::default()).expect("таблица");
        let height = table_only.document().pages()[0]
            .frame
            .items()
            .find_map(|(_, item)| match item {
                FrameItem::Group(g) if close(g.frame.width().to_mm(), 138.5) => {
                    Some(g.frame.height().to_mm())
                }
                _ => None,
            })
            .expect("высота половины до подписей");
        t.blocks.push(block(BlockBody::Signatures {
            left: "Подпись".into(),
            right: "Подпись".into(),
        }));
        let doc = editor_preview(&t, &data);
        let regions = &doc.editor_pages().expect("карта")[0].regions;
        for (role, right) in [(PageRole::Service, 144.5), (PageRole::Client, 291.0)] {
            let cell = regions
                .iter()
                .find(|r| {
                    r.role == role && r.part == RegionPart::Value && r.row == Some(rows.len() - 1)
                })
                .expect("крайняя ячейка")
                .rect_mm;
            let sign = regions
                .iter()
                .find(|r| r.role == role && r.part == RegionPart::SignatureRight)
                .expect("подпись")
                .rect_mm;
            assert!(
                close(cell.x + cell.width, right) && close(cell.y + cell.height, 6.0 + height),
                "{grid} {role:?} {cell:?} {height}"
            );
            assert!(cell.y + cell.height < sign.y);
        }
    }
}

#[test]
fn editor_regions_single_client_does_not_show_service_fields() {
    let mut t = logo_template(vec![
        block(BlockBody::CopyLabel {
            align: Align::Right,
        }),
        plain_text("Сервис"),
        plain_text("Клиент"),
        block(BlockBody::Text {
            text: "{фирма.договор_приёма}".into(),
            size_pt: None,
            bold: false,
            align: Align::Left,
            one_line: false,
            frame: false,
            numbered: true,
        }),
    ]);
    t.blocks[1].copies = CopyFilter::Service;
    t.blocks[2].copies = CopyFilter::Client;
    let data = DocumentData::default();
    let opts = RenderOptions {
        intake_copies: Some(crate::IntakeCopies::Client),
        ..Default::default()
    };
    let (doc, _) =
        crate::render_marked(&t, &data, None, &opts, crate::fonts::shared()).expect("клиент");
    let plain = render(&t, &data, &opts).expect("обычная печать");
    assert!(doc.png_pages(110).expect("PNG листа") == plain.png_pages(110).expect("PNG печати"));
    let regions = &doc.editor_pages().expect("карта")[0].regions;
    assert!(
        regions
            .iter()
            .all(|r| r.role == PageRole::Client && r.path != [1] && r.path != [3])
    );
    assert!(
        regions
            .iter()
            .any(|r| r.path == [2] && r.part == RegionPart::Text)
    );
}

#[test]
fn editor_regions_no_new_labels_for_author_query() {
    let code = r#"#context {
    let hits = query(<mw-region-0>)
    if hits.len() > 0 { hits.first() }
}"#;
    let t = logo_template(vec![
        plain_text("Штатная строка"),
        block(BlockBody::TypstCode { code: code.into() }),
        plain_text("Последняя строка"),
    ]);
    let doc = editor_preview(&t, &DocumentData::default());
    let regions = &doc.editor_pages().expect("карта")[0].regions;
    assert_eq!(regions.len(), 2);
    assert_eq!(doc.text().matches("Штатная строка").count(), 1);
}

#[test]
fn editor_regions_blank_text_takes_the_whole_write_in_box() {
    let t = logo_template(vec![
        block(BlockBody::CopyLabel {
            align: Align::Right,
        }),
        plain_text(""),
        plain_text("{клиент.фио}"),
    ]);
    let data = DocumentData {
        blank: true,
        ..Default::default()
    };
    let (doc, plain) = editor_and_print(&t, &data);
    let regions = &doc.editor_pages().expect("карта")[0].regions;
    assert_eq!(regions.len(), 1);
    let printed = Printed::page(&plain, 0);
    assert_eq!(printed.lines.len(), 1);
    let (at, size) = printed.lines[0];
    assert_region(
        regions[0].rect_mm,
        (at.x.to_mm(), at.y.to_mm(), size.x.to_mm(), size.y.to_mm()),
    );
}

#[test]
fn editor_regions_group_author_code_by_block_even_with_dynamic_content() {
    let t = logo_template(vec![
        block(BlockBody::TypstCode {
            code: r#"#text(raw-value("order.number"))"#.into(),
        }),
        block(BlockBody::TypstCode {
            code: r#"#qr-image("link.telegram", 15mm)"#.into(),
        }),
        plain_text("После кода"),
    ]);
    let doc = editor_preview(&t, &sample_data(DocumentKind::IntakeAct));
    let regions = &doc.editor_pages().expect("карта")[0].regions;
    assert_eq!(regions.len(), 3);
    assert_eq!(regions[0].part, RegionPart::Block);
    assert_eq!(regions[0].path, [0]);
    assert_eq!(regions[1].path, [1]);
    assert!(regions[0].rect_mm.y + regions[0].rect_mm.height < regions[1].rect_mm.y);
}

#[test]
fn editor_regions_reject_a_partial_map_over_the_page_limit() {
    // Отдельно проверяем защиту сборщика. Увеличенный лист не растеризуем.
    let t = logo_template(vec![
        block(BlockBody::Fields {
            rows: vec![
                FieldRow {
                    value: String::new(),
                    ..row("", false)
                };
                50
            ],
            grid: true,
        });
        41
    ]);
    let opts = RenderOptions {
        label_mm: Some((210.0, 14000.0)),
        ..Default::default()
    };
    let (doc, _) = crate::render_marked(
        &t,
        &DocumentData::default(),
        None,
        &opts,
        crate::fonts::shared(),
    )
    .expect("4100 ячеек");
    let pages = doc.editor_pages().expect("карта");
    assert_eq!(pages.len(), 1);
    assert!(pages[0].regions.is_empty());
    assert_eq!(pages[0].issues.len(), 1);
    assert_eq!(pages[0].issues[0].code, LayoutIssueCode::RegionLimit);
}

#[test]
fn editor_regions_author_reads_the_same_main_source() {
    let t = logo_template(vec![
        plain_text("Штатная строка"),
        block(BlockBody::TypstCode {
            code: r#"#str(read("/main.typ").len())"#.into(),
        }),
    ]);
    let doc = editor_preview(&t, &DocumentData::default());
    let source = crate::to_typst(&t, &RenderOptions::default());
    assert!(doc.text().contains(&source.len().to_string()));
}

#[test]
fn editor_regions_no_false_hit_outside_rotated_or_rounded_clip() {
    let custom = |code: &str| block(BlockBody::TypstCode { code: code.into() });
    let t = logo_template(vec![
        custom(
            "#rotate(45deg, reflow: true, block(width: 20mm, height: 20mm, clip: true,
                place(top + left, dx: -4mm, dy: 9mm,
                    rect(width: 1mm, height: 1mm, stroke: none, fill: black))))",
        ),
        custom(
            "#block(width: 20mm, height: 20mm, radius: 10mm, clip: true,
                place(top + left, rect(width: 1mm, height: 1mm, stroke: none, fill: black)))",
        ),
        plain_text("Обычный текст"),
    ]);
    let data = DocumentData::default();
    let opts = RenderOptions::default();
    let plain = render(&t, &data, &opts).expect("печать");
    let (doc, _) =
        crate::render_marked(&t, &data, None, &opts, crate::fonts::shared()).expect("предпросмотр");
    assert!(doc.png_pages(110).expect("PNG листа") == plain.png_pages(110).expect("PNG печати"));
    let page = &doc.editor_pages().expect("карта")[0];
    assert_eq!(page.regions.len(), 1, "{page:?}");
    assert_eq!(page.regions[0].path, [2]);
    assert_eq!(page.issues.len(), 2);
    for (i, issue) in page.issues.iter().enumerate() {
        assert_eq!(issue.path, [i]);
        assert_eq!(issue.code, LayoutIssueCode::Ambiguous);
    }
}

#[test]
fn editor_regions_measure_each_fragment_after_a_hidden_row_in_both_copies() {
    let t = template_of(
        DocumentKind::IntakeAct,
        page_of(
            PageSize::Custom {
                width_mm: 80.0,
                height_mm: 48.0,
            },
            5.0,
        ),
        Layout::SheetPerCopy,
        vec![block(BlockBody::Fields {
            rows: vec![
                row("Поле", false),
                FieldRow {
                    value: "{клиент.фио}".into(),
                    hide_if_empty: true,
                    ..row("Скрыто", false)
                },
                FieldRow {
                    value: "Результат ".repeat(65),
                    ..row("Поле", false)
                },
            ],
            grid: true,
        })],
    );
    let (doc, plain) = editor_and_print(&t, &DocumentData::default());
    let pages = doc.editor_pages().expect("карта");
    let per_copy = pages.len() / 2;
    assert!(per_copy >= 3 && pages.len() == 2 * per_copy);
    for (i, page) in pages.iter().enumerate() {
        let printed = Printed::page(&plain, i);
        let role = if i < per_copy {
            PageRole::Service
        } else {
            PageRole::Client
        };
        let first = i % per_copy == 0;
        assert_eq!(printed.vertical.len(), 3);
        assert_eq!(printed.horizontal.len(), if first { 3 } else { 2 });
        assert!(
            page.regions
                .iter()
                .all(|r| r.role == role && r.path == [0] && r.row != Some(1))
        );
        let get = |row, part| {
            let mut found = page
                .regions
                .iter()
                .filter(|r| r.part == part && r.row == Some(row));
            let region = found.next().expect("фрагмент строки");
            assert!(found.next().is_none());
            region.rect_mm
        };
        if first {
            assert_region(get(0, RegionPart::Label), printed.cell(0, 0));
            assert_region(get(0, RegionPart::Value), printed.cell(1, 0));
            assert_region(get(2, RegionPart::Label), printed.cell(0, 1));
        }
        assert_region(
            get(2, RegionPart::Value),
            printed.cell(1, usize::from(first)),
        );
    }
}
