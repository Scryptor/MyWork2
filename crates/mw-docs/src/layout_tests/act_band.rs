//! Участки бланка с рисунками проверяем по готовым страницам, включая карту редактора.
use mw_domain::document_regions::{EditorPage, LayoutIssueCode, PageRole, RectMm};

use super::*;
use crate::model::{BlockPrint, PicturePosition};

fn picture(mut b: Block, x_mm: f32, y_mm: f32, width_mm: f32) -> Block {
    b.print = Some(BlockPrint {
        picture: Some(PicturePosition {
            x_mm,
            y_mm,
            width_mm,
        }),
        ..Default::default()
    });
    b
}

fn qr(caption: &str) -> Block {
    block(BlockBody::Qr {
        qr_icon: None,
        link: "{фирма.телеграм}".into(),
        caption: caption.into(),
        size_mm: 20.0,
        align: Align::Left,
    })
}

fn bars(height_mm: f32) -> Block {
    block(BlockBody::Barcode {
        height_mm,
        digits: true,
        stretch: true,
        fill: false,
        align: Align::Left,
    })
}

fn act(text: Vec<Block>, pictures: Vec<Block>) -> Template {
    let mut band = block(BlockBody::Columns {
        columns: vec![text, pictures],
        gap_mm: 2.0,
    });
    band.print = Some(BlockPrint {
        band: true,
        ..Default::default()
    });
    let page = PageSetup {
        margins_mm: Margins {
            top: 6.0,
            left: 6.0,
            right: 6.0,
            bottom: 0.0,
        },
        ..landscape_a4()
    };
    template_of(
        DocumentKind::IntakeAct,
        page,
        Layout::TwoAcross,
        vec![
            band,
            block(BlockBody::Fields {
                rows: vec![row("Поле", false)],
                grid: true,
            }),
        ],
    )
}

pub(super) fn marked(t: &Template, data: &DocumentData, opts: &RenderOptions) -> (Rendered, bool) {
    t.validate().expect("модель");
    let plain = render(t, data, opts).expect("обычная печать");
    let (editor, warning) =
        crate::render_marked(t, data, data.logo.as_deref(), opts, crate::fonts::shared())
            .expect("редактор");
    assert_eq!(editor.page_count(), plain.page_count());
    assert!(
        editor.png_pages(110).expect("PNG редактора") == plain.png_pages(110).expect("PNG печати"),
        "разметка изменила печать"
    );
    (editor, warning)
}

fn page(t: &Template, data: &DocumentData) -> EditorPage {
    let (doc, _) = marked(t, data, &RenderOptions::default());
    let pages = doc.editor_pages().expect("карта");
    assert_eq!(pages.len(), 1);
    assert!(pages[0].issues.is_empty(), "{:?}", pages[0].issues);
    pages[0].clone()
}

fn rect(page: &EditorPage, role: PageRole, path: &[usize]) -> RectMm {
    page.regions
        .iter()
        .find(|r| r.path == path && r.role == role)
        .unwrap_or_else(|| panic!("{path:?} {role:?} {:?}", page.regions))
        .rect_mm
}

#[test]
fn act_band_reserves_space() {
    let mut logo = picture(logo_block(15.0, 15.0, Align::Left), 4.0, 3.0, 15.0);
    logo.copies = CopyFilter::Service;
    let mut t = act(
        vec![plain_text("{фирма.сведения}")],
        vec![logo, picture(qr("Связь"), 112.0, 2.0, 20.0)],
    );
    let print = t.blocks[0].print.as_mut().expect("участок");
    print.before_mm = Some(3.0);
    print.left_mm = Some(4.0);
    print.right_mm = Some(5.0);
    let mut data = logo_data(Some(logo_png(30, 30)));
    data.values.insert("firm.details".into(), "Адрес".into());
    data.values
        .insert("link.telegram".into(), "https://example.org".into());
    let short = page(&t, &data);
    assert_eq!(
        short.regions.iter().filter(|r| r.path == [0, 1, 0]).count(),
        1
    );
    assert!(close(rect(&short, PageRole::Service, &[0, 1, 0]).x, 10.0));
    data.values
        .insert("firm.details".into(), "Адрес\n".repeat(12));
    let long = page(&t, &data);
    data.values.insert("firm.details".into(), "Адрес".into());
    data.values.remove("link.telegram");
    let off = page(&t, &data);
    assert_eq!(
        off.regions.iter().filter(|r| r.path == [0, 1, 1]).count(),
        0
    );
    data.logo = None;
    let empty = page(&t, &data);
    for (role, left) in [(PageRole::Service, 6.0), (PageRole::Client, 152.5)] {
        let table = |p| rect(p, role, &[1]).y;
        for p in [&short, &long, &off, &empty] {
            let bottom = p
                .regions
                .iter()
                .filter(|r| r.role == role && r.path[0] == 0)
                .map(|r| r.rect_mm.y + r.rect_mm.height)
                .fold(0.0, f64::max);
            assert!(table(p) >= bottom - 0.1, "{role:?} {p:?}");
        }
        let code = rect(&short, role, &[0, 1, 1]);
        assert!(
            close(code.x, left + 112.0) && close(code.y, 11.0),
            "{code:?}"
        );
        assert!(code.height > 23.0);
        let text = rect(&short, role, &[0, 0, 0]);
        let start = if role == PageRole::Service { 21.0 } else { 4.0 };
        assert!((text.x - left - start).abs() < 0.2, "{text:?}");
        assert!(table(&long) > table(&short));
        assert!(table(&off) < table(&short));
        assert!(table(&empty) <= table(&off));
        assert!((rect(&empty, role, &[0, 0, 0]).x - left - 4.0).abs() < 0.2);
    }
    assert!(rect(&off, PageRole::Service, &[1]).y > rect(&off, PageRole::Client, &[1]).y);
}

#[test]
fn picks_left_on_a_tie_and_moves_text_below_a_narrow_slot() {
    let data = logo_data(Some(logo_png(40, 40)));
    for (x, width, text, below) in [
        (59.25, 20.0, "Адрес", false),
        (9.0, 120.5, "Адрес", true),
        (17.0, 104.5, "Мастерская", true),
    ] {
        let t = act(
            vec![plain_text(text)],
            vec![picture(logo_block(width, 12.0, Align::Left), x, 0.0, width)],
        );
        let p = page(&t, &data);
        let label = rect(&p, PageRole::Service, &[0, 0, 0]);
        let image = rect(&p, PageRole::Service, &[0, 1, 0]);
        assert!(close(image.x, 6.0 + f64::from(x)), "{image:?}");
        assert!((label.x - 6.0).abs() < 0.2, "{label:?}");
        assert_eq!(label.y >= 18.0, below, "{label:?}");
    }
}

#[test]
fn growing_caption_moves_the_next_picture_and_marks_the_collision() {
    let mut logo = picture(logo_block(16.0, 8.0, Align::Left), 7.0, 25.0, 16.0);
    logo.copies = CopyFilter::Service;
    let t = act(
        vec![],
        vec![picture(qr("{фирма.сведения}"), 5.0, 0.0, 20.0), logo],
    );
    let mut data = logo_data(Some(logo_png(32, 16)));
    data.values
        .insert("link.telegram".into(), "https://example.org".into());
    data.values.insert("firm.details".into(), "Сайт".into());
    let before = page(&t, &data);
    assert!(close(rect(&before, PageRole::Service, &[0, 1, 1]).y, 31.0));
    data.values
        .insert("firm.details".into(), "Один\nДва\nТри\nЧетыре".into());
    let (doc, _) = marked(&t, &data, &RenderOptions::default());
    let p = &doc.editor_pages().expect("карта")[0];
    assert_eq!(p.issues.len(), 1, "{p:?}");
    assert_eq!(p.issues[0].code, LayoutIssueCode::Overlap);
    assert_eq!(p.issues[0].path, [0, 1, 1]);
    let code = rect(p, PageRole::Service, &[0, 1, 0]);
    let moved = rect(p, PageRole::Service, &[0, 1, 1]);
    assert!(
        moved.y > 31.0 && moved.y >= code.y + code.height - 0.1,
        "{p:?}"
    );
    assert!(rect(p, PageRole::Service, &[1]).y >= moved.y + moved.height - 0.1);
    assert!(rect(p, PageRole::Client, &[1]).y < rect(p, PageRole::Service, &[1]).y);
    data.values.remove("link.telegram");
    let after = page(&t, &data);
    assert!(close(rect(&after, PageRole::Service, &[0, 1, 1]).y, 31.0));
}

#[test]
fn barcode_uses_slot_width_for_crop_digits_and_legacy_fallback() {
    let mut t = act(vec![], vec![picture(bars(18.0), 102.0, 1.0, 33.0)]);
    t.blocks.push(bars(5.0));
    let mut data = DocumentData {
        barcode: Some(BARCODE.into()),
        ..Default::default()
    };
    let (doc, warning) = marked(&t, &data, &RenderOptions::default());
    assert!(!warning);
    let p = &doc.editor_pages().expect("карта")[0];
    assert!(p.issues.is_empty(), "{p:?}");
    let narrow = rect(p, PageRole::Service, &[0, 1, 0]);
    assert!(
        close(narrow.x, 108.0) && close(narrow.width, 33.0) && narrow.height > 21.0,
        "{narrow:?}"
    );
    assert!(rect(p, PageRole::Service, &[1]).y >= narrow.y + narrow.height - 0.1);
    assert_eq!(page_texts(&doc).concat().matches(BARCODE).count(), 4);
    let clipped = crops(&doc);
    assert_eq!(clipped.len(), 4);
    for crop in &clipped {
        assert_covered(crop, "разная ширина мест");
    }
    let long = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-.$/";
    data.barcode = Some(long.into());
    let (doc, warning) = marked(&t, &data, &RenderOptions::default());
    assert!(warning);
    let p = &doc.editor_pages().expect("карта")[0];
    let region = rect(p, PageRole::Service, &[0, 1, 0]);
    assert!(region.x + region.width < 141.1, "{region:?}");
    assert_eq!(crops(&doc).len(), 2);
    let text = page_texts(&doc).concat().replace('\u{200b}', "");
    assert_eq!(text.matches(long).count(), 4, "{text}");
}

#[test]
fn print_offsets_leading_spacing_and_cell_inset_apply_in_flow() {
    let mut t = act(vec![], vec![]);
    t.blocks[0] = plain_text("Адрес\nАдрес");
    t.blocks[0].print = Some(BlockPrint {
        before_mm: Some(5.0),
        left_mm: Some(7.0),
        right_mm: Some(8.0),
        leading_em: Some(0.1),
        gap_mm: Some(0.5),
        ..Default::default()
    });
    t.blocks[1].print = Some(BlockPrint {
        left_mm: Some(3.0),
        right_mm: Some(2.0),
        gap_mm: Some(0.5),
        cell_y_mm: Some(0.4),
        ..Default::default()
    });
    let p = page(&t, &DocumentData::default());
    let label = rect(&p, PageRole::Service, &[0]);
    assert!(
        (label.x - 13.0).abs() < 0.2 && (label.y - 11.0).abs() < 0.2,
        "{label:?}"
    );
    let cell = rect(&p, PageRole::Service, &[1]);
    // Две строки по 0,658 em и интервал в 0,1 em, затем зазор в 0,5 мм.
    assert!(close(cell.y, 11.5 + 1.416 * 10.0 * 25.4 / 72.0), "{cell:?}");
    assert!(
        close(cell.x, 9.0) && close(cell.height, 0.8 + 0.658 * 10.0 * 25.4 / 72.0),
        "{cell:?}"
    );
    let end = p
        .regions
        .iter()
        .find(|r| {
            r.role == PageRole::Service && r.part == mw_domain::document_regions::RegionPart::Value
        })
        .expect("значение")
        .rect_mm;
    assert!(close(end.x + end.width, 142.5), "{end:?}");
}

#[test]
fn large_text_continues_after_pictures_and_on_following_pages() {
    let t = act(
        vec![plain_text("{фирма.сведения}")],
        vec![picture(logo_block(15.0, 15.0, Align::Left), 0.0, 0.0, 15.0)],
    );
    let mut data = logo_data(Some(logo_png(15, 15)));
    data.values
        .insert("firm.details".into(), "Текст\n".repeat(75) + "Конец");
    let (doc, _) = marked(&t, &data, &RenderOptions::default());
    let pages = doc.editor_pages().expect("карта");
    assert!(pages.len() >= 4);
    for (role, left) in [(PageRole::Service, 6.0), (PageRole::Client, 152.5)] {
        let own: Vec<_> = pages
            .iter()
            .filter(|p| p.regions.iter().any(|r| r.role == role))
            .collect();
        assert!(own.len() >= 2);
        let first = rect(own[0], role, &[0, 0, 0]);
        let logo = rect(own[0], role, &[0, 1, 0]);
        assert!(
            close(logo.x, left) && first.y >= logo.y + logo.height - 0.1,
            "{first:?} {logo:?}"
        );
        let last = rect(own[own.len() - 1], role, &[0, 0, 0]);
        assert!((last.x - left).abs() < 0.2, "{last:?}");
        assert_eq!(
            own.iter()
                .flat_map(|p| p.regions.iter())
                .filter(|r| r.path == [0, 1, 0])
                .count(),
            1
        );
    }
    let text = page_texts(&doc).concat();
    assert_eq!(text.matches("Текст").count(), 150);
    assert_eq!(text.matches("Конец").count(), 2);
}

#[test]
fn growing_caption_that_crosses_the_bottom_is_flagged_and_printed() {
    let t = act(
        vec![],
        vec![picture(qr("{фирма.сведения}"), 0.0, 179.0, 20.0)],
    );
    let mut data = DocumentData::default();
    data.values
        .insert("link.telegram".into(), "https://example.org".into());
    data.values
        .insert("firm.details".into(), "Один\nДва\nТри\nЧетыре".into());
    let (doc, _) = marked(&t, &data, &RenderOptions::default());
    let pages = doc.editor_pages().expect("карта");
    for role in [PageRole::Service, PageRole::Client] {
        let p = pages
            .iter()
            .find(|p| {
                p.regions
                    .iter()
                    .any(|r| r.role == role && r.path == [0, 1, 0])
            })
            .expect("код");
        assert!(
            p.issues
                .iter()
                .any(|i| i.path == [0, 1, 0] && i.code == LayoutIssueCode::Outside),
            "{p:?}"
        );
    }
    assert_eq!(page_texts(&doc).concat().matches("Четыре").count(), 2);
}

#[test]
fn empty_graphics_band_disappears_even_with_padding() {
    let mut hidden = picture(qr("Связь"), 10.0, 0.0, 20.0);
    hidden.print.as_mut().expect("позиция").leading_em = Some(0.3);
    let mut t = act(vec![], vec![hidden]);
    let print = t.blocks[0].print.as_mut().expect("участок");
    print.gap_mm = Some(1.0);
    print.before_mm = Some(8.0);
    print.left_mm = Some(3.0);
    t.blocks.insert(0, plain_text("До"));
    let empty = page(&t, &DocumentData::default());
    t.blocks.remove(1);
    let no_band = page(&t, &DocumentData::default());
    assert!(
        close(
            rect(&empty, PageRole::Service, &[2]).y,
            rect(&no_band, PageRole::Service, &[1]).y
        ),
        "{empty:?}"
    );
}

#[test]
fn bottom_edge_of_uncaptioned_qr_is_on_the_sheet_even_without_address() {
    let mut t = act(
        vec![plain_text("{фирма.сведения}")],
        vec![picture(qr(""), 0.0, 184.0, 20.0)],
    );
    t.blocks.pop();
    let mut data = DocumentData::default();
    data.values
        .insert("link.telegram".into(), "https://example.org".into());
    for blank in [false, true] {
        data.blank = blank;
        let p = page(&t, &data);
        assert_eq!(p.regions.len(), 2, "{p:?}");
        for role in [PageRole::Service, PageRole::Client] {
            let code = rect(&p, role, &[0, 1, 0]);
            assert!(
                close(code.y, 190.0) && close(code.y + code.height, 210.0),
                "{code:?}"
            );
        }
    }
}

#[test]
fn oversized_caption_flows_onto_more_sheets_in_the_correct_copy() {
    let mut code = picture(qr("{фирма.сведения}"), 100.0, 0.0, 20.0);
    code.copies = CopyFilter::Client;
    let t = act(vec![], vec![code]);
    let mut data = DocumentData::default();
    data.values
        .insert("link.telegram".into(), "https://example.org".into());
    data.values
        .insert("firm.details".into(), "Текст\n".repeat(90) + "Конец");
    let (doc, _) = marked(&t, &data, &RenderOptions::default());
    let pages = doc.editor_pages().expect("карта");
    let fragments: Vec<_> = pages
        .iter()
        .flat_map(|p| &p.regions)
        .filter(|r| r.path == [0, 1, 0])
        .collect();
    assert!(fragments.len() >= 2, "{fragments:?}");
    assert!(
        fragments.iter().all(|r| r.role == PageRole::Client
            && (r.rect_mm.x + r.rect_mm.width / 2.0 - 262.5).abs() < 0.1),
        "{fragments:?}"
    );
    for p in pages
        .iter()
        .filter(|p| p.regions.iter().any(|r| r.path == [0, 1, 0]))
    {
        assert!(
            p.issues
                .iter()
                .any(|i| i.path == [0, 1, 0] && i.code == LayoutIssueCode::Outside),
            "{p:?}"
        );
    }
    let texts = page_texts(&doc);
    assert!(!texts[0].contains("Текст"));
    assert_eq!(texts.concat().matches("Текст").count(), 90);
    assert_eq!(texts.concat().matches("Конец").count(), 1);
}

#[test]
fn long_unbroken_words_stay_inside_the_picture_and_text_slots() {
    let t = act(
        vec![plain_text("Тут {фирма.сведения}")],
        vec![picture(qr("{фирма.сведения}"), 118.5, 0.0, 20.0)],
    );
    let mut data = DocumentData::default();
    data.values
        .insert("link.telegram".into(), "https://example.org".into());
    data.values
        .insert("firm.details".into(), "1234567890".repeat(10));
    let p = page(&t, &data);
    for role in [PageRole::Service, PageRole::Client] {
        let text = rect(&p, role, &[0, 0, 0]);
        let code = rect(&p, role, &[0, 1, 0]);
        assert!(
            code.width <= 20.1 && text.x + text.width < code.x,
            "{role:?} {code:?} {text:?}"
        );
    }
}

#[test]
fn text_keeps_its_own_margins_and_a_ten_mm_minimum_beside_graphics() {
    let data = logo_data(Some(logo_png(50, 50)));
    for (width, below) in [(106.5, false), (106.6, true)] {
        let mut line = plain_text("А 123456789012");
        line.print = Some(BlockPrint {
            left_mm: Some(20.0),
            ..Default::default()
        });
        let t = act(
            vec![line],
            vec![picture(
                logo_block(width, 10.0, Align::Left),
                138.5 - width,
                0.0,
                width,
            )],
        );
        let p = page(&t, &data);
        let text = rect(&p, PageRole::Service, &[0, 0, 0]);
        assert_eq!(text.y >= 16.0, below, "{text:?}");
        if !below {
            assert!(text.width < 10.1, "{text:?}");
        }
    }
}

#[test]
fn graphic_caption_spacing_is_measured_for_each_picture() {
    let mut data = DocumentData::default();
    data.values
        .insert("link.telegram".into(), "https://example.org".into());
    let height = |leading| {
        let mut code = picture(qr("Один\nДва\nТри"), 15.0, 0.0, 20.0);
        code.print.as_mut().expect("позиция").leading_em = Some(leading);
        let t = act(vec![], vec![code]);
        rect(&page(&t, &data), PageRole::Client, &[0, 1, 0]).height
    };
    assert!(height(0.9) > height(0.1) + 4.0);
}

#[test]
fn one_per_page_uses_only_visible_graphics_in_each_intake_mode() {
    let mut service = picture(bars(18.0), 0.0, 0.0, 33.0);
    service.copies = CopyFilter::Service;
    let mut client = picture(qr(""), 0.0, 0.0, 20.0);
    client.copies = CopyFilter::Client;
    let mut t = act(vec![plain_text("Адрес")], vec![service, client]);
    t.layout = Layout::OnePerPage;
    let mut data = DocumentData {
        barcode: Some("ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-.$/".into()),
        ..Default::default()
    };
    data.values
        .insert("link.telegram".into(), "https://example.org".into());
    let layout = |intake_copies| {
        let opts = RenderOptions {
            intake_copies,
            ..Default::default()
        };
        let (doc, warning) = marked(&t, &data, &opts);
        assert_eq!(warning, intake_copies == Some(crate::IntakeCopies::Both));
        let pages = doc.editor_pages().expect("карта");
        assert!(pages.iter().all(|p| p.issues.is_empty()));
        pages.to_vec()
    };
    let single = layout(None);
    assert_eq!(single.len(), 1);
    assert!(
        single[0]
            .regions
            .iter()
            .all(|r| r.role == PageRole::Single && !r.path.starts_with(&[0, 1]))
    );
    assert!((rect(&single[0], PageRole::Single, &[0, 0, 0]).x - 6.0).abs() < 0.2);
    let client = layout(Some(crate::IntakeCopies::Client));
    assert_eq!(client.len(), 1);
    let both = layout(Some(crate::IntakeCopies::Both));
    assert_eq!(both.len(), 2);
    assert_eq!(client[0], both[1]);
    assert!(rect(&both[0], PageRole::Service, &[0, 1, 0]).width <= 33.1);
    assert!(close(
        rect(&client[0], PageRole::Client, &[0, 1, 1]).width,
        20.0
    ));
}

#[test]
fn hidden_service_picture_does_not_stretch_the_client_barcode_svg() {
    let mut service = picture(bars(60.0), 0.0, 0.0, 30.0);
    service.copies = CopyFilter::Service;
    let mut client = picture(bars(5.0), 0.0, 0.0, 80.0);
    client.copies = CopyFilter::Client;
    let t = act(vec![], vec![service, client]);
    let opts = RenderOptions {
        intake_copies: Some(crate::IntakeCopies::Client),
        ..Default::default()
    };
    let data = DocumentData {
        barcode: Some(BARCODE.into()),
        ..Default::default()
    };
    let (doc, _) = marked(&t, &data, &opts);
    let codes = crops(&doc);
    assert_eq!(codes.len(), 1);
    let code = &codes[0];
    assert!(close(code.box_height, code.image_height), "{code:?}");
    assert_covered(code, "только клиент");
}

#[test]
fn text_only_barcode_keeps_the_picture_origin() {
    let t = act(vec![], vec![picture(bars(18.0), 102.0, 1.0, 33.0)]);
    let data = DocumentData {
        barcode: Some("a".repeat(40)),
        ..Default::default()
    };
    let (doc, warning) = marked(&t, &data, &RenderOptions::default());
    assert!(warning);
    let p = &doc.editor_pages().expect("карта")[0];
    let region = rect(p, PageRole::Service, &[0, 1, 0]);
    assert!((region.y - 7.0).abs() <= 0.1, "{region:?}");
}

#[test]
fn single_copy_hidden_label_does_not_push_visible_text_below_pictures() {
    let label = block(BlockBody::CopyLabel {
        align: Align::Right,
    });
    let mut t = act(
        vec![label, plain_text("А")],
        vec![
            picture(logo_block(100.0, 12.0, Align::Left), 0.0, 0.0, 136.0),
            picture(logo_block(100.0, 12.0, Align::Left), 151.0, 0.0, 134.0),
        ],
    );
    t.layout = Layout::OnePerPage;
    let data = logo_data(Some(logo_png(15, 15)));
    let p = page(&t, &data);
    let text = rect(&p, PageRole::Single, &[0, 0, 1]);
    assert!((text.x - 144.0).abs() < 0.2 && text.y < 7.0, "{text:?}");
}

#[test]
fn shifted_logo_clears_earlier_picture_and_later_qr_margin() {
    let t = act(
        vec![],
        vec![
            picture(logo_block(20.0, 30.0, Align::Left), 0.0, 11.0, 20.0),
            picture(qr(""), 25.0, 11.5, 20.0),
            picture(logo_block(50.0, 10.0, Align::Left), 0.0, 0.0, 50.0),
        ],
    );
    let mut data = logo_data(Some(logo_png(20, 30)));
    data.values
        .insert("link.telegram".into(), "https://example.org".into());
    let (doc, _) = marked(&t, &data, &RenderOptions::default());
    let p = &doc.editor_pages().expect("карта")[0];
    assert!(
        p.issues
            .iter()
            .any(|issue| issue.path == [0, 1, 2] && issue.code == LayoutIssueCode::Overlap)
    );
    for role in [PageRole::Service, PageRole::Client] {
        let first = rect(p, role, &[0, 1, 0]);
        let moved = rect(p, role, &[0, 1, 2]);
        assert!(
            close(moved.y, first.y + first.height) && close(moved.y, 47.0),
            "{first:?} {moved:?}"
        );
        assert!(rect(p, role, &[1]).y >= moved.y + moved.height - 0.1);
    }
}

#[test]
fn qr_margin_before_logo_limits_the_right_edge_of_left_text() {
    let mut code = qr("");
    if let BlockBody::Qr { size_mm, .. } = &mut code.body {
        *size_mm = 40.0;
    }
    let mut line = plain_text("Адрес");
    if let BlockBody::Text { align, .. } = &mut line.body {
        *align = Align::Right;
    }
    let mut t = act(
        vec![line],
        vec![
            picture(logo_block(20.0, 10.0, Align::Left), 70.0, 50.0, 68.5),
            picture(code, 70.5, 0.0, 40.0),
        ],
    );
    if let BlockBody::Columns { gap_mm, .. } = &mut t.blocks[0].body {
        *gap_mm = 0.0;
    }
    let mut data = logo_data(Some(logo_png(20, 10)));
    data.values
        .insert("link.telegram".into(), "https://example.org".into());
    let p = page(&t, &data);
    for role in [PageRole::Service, PageRole::Client] {
        let text = rect(&p, role, &[0, 0, 0]);
        let code = rect(&p, role, &[0, 1, 1]);
        let gap = code.x - text.x - text.width;
        assert!((3.9..4.3).contains(&gap), "{text:?} {code:?}");
    }
}

#[test]
fn hidden_table_in_the_text_flow_does_not_claim_the_whole_width() {
    let mut table = block(BlockBody::Fields {
        rows: vec![FieldRow {
            value: "{клиент.фио}".into(),
            hide_if_empty: true,
            ..row("Клиент", false)
        }],
        grid: true,
    });
    table.print = Some(BlockPrint {
        before_mm: Some(5.0),
        gap_mm: Some(1.0),
        leading_em: Some(0.3),
        ..Default::default()
    });
    let t = act(
        vec![table, plain_text("Адрес")],
        vec![picture(logo_block(20.0, 20.0, Align::Left), 0.0, 0.0, 20.0)],
    );
    let mut data = logo_data(Some(logo_png(20, 20)));
    let hidden = page(&t, &data);
    assert!(!hidden.regions.iter().any(|r| r.path == [0, 0, 0]));
    let text = rect(&hidden, PageRole::Service, &[0, 0, 1]);
    assert!((text.x - 28.0).abs() < 0.2 && text.y < 7.0, "{text:?}");
    data.values.insert("client.name".into(), "Заказчик".into());
    let visible = page(&t, &data);
    let cell = rect(&visible, PageRole::Service, &[0, 0, 0]);
    assert!(cell.y >= 26.0 && close(cell.x, 6.0), "{cell:?}");
}

fn blank_aligned_flow(text: &str, align: Align, available_mm: f32, one_line: bool) -> EditorPage {
    let mut line = plain_text(text);
    if let BlockBody::Text {
        one_line: single,
        align: alignment,
        ..
    } = &mut line.body
    {
        *single = one_line;
        *alignment = align;
    }
    let t = act(
        vec![line],
        vec![picture(
            logo_block(20.0, 20.0, Align::Left),
            0.0,
            0.0,
            138.5 - 2.0 - available_mm,
        )],
    );
    let data = DocumentData {
        blank: true,
        ..logo_data(Some(logo_png(10, 10)))
    };
    page(&t, &data)
}

#[test]
fn write_in_line_starts_below_graphics_when_it_does_not_fit() {
    for (one_line, align) in [
        (true, Align::Left),
        (false, Align::Center),
        (false, Align::Right),
    ] {
        let p = blank_aligned_flow("{заказ.номер}", align, 15.0, one_line);
        for role in [PageRole::Service, PageRole::Client] {
            let text = rect(&p, role, &[0, 0, 0]);
            assert!(
                text.y >= 26.0 && (text.width - 35.0).abs() < 0.1,
                "{one_line} {align:?} {text:?}"
            );
        }
    }
}

#[test]
fn narrow_qr_caption_limits_the_blank_line_to_the_slot() {
    let mut data = DocumentData {
        blank: true,
        ..Default::default()
    };
    data.values
        .insert("link.telegram".into(), "https://example.org".into());
    for caption in ["{заказ.номер}", "№ {заказ.номер}"] {
        let t = act(vec![], vec![picture(qr(caption), 118.5, 0.0, 20.0)]);
        let p = page(&t, &data);
        for (role, end) in [(PageRole::Service, 144.5), (PageRole::Client, 291.0)] {
            let code = rect(&p, role, &[0, 1, 0]);
            assert!(
                code.height > 22.0 && code.width <= 20.1 && code.x + code.width <= end + 0.1,
                "{caption:?} {code:?}"
            );
        }
    }
}

#[test]
fn author_keeps_barcode_file_when_unrelated_band_is_added() {
    let mut hidden = bars(10.0);
    hidden.copies = CopyFilter::Service;
    let code = block(BlockBody::TypstCode {
        code: r#"#image("barcode.svg")"#.into(),
    });
    let mut t = act(
        vec![],
        vec![picture(logo_block(20.0, 10.0, Align::Left), 0.0, 0.0, 20.0)],
    );
    t.layout = Layout::OnePerPage;
    t.blocks.extend([hidden, code]);
    let data = DocumentData {
        barcode: Some(BARCODE.into()),
        ..Default::default()
    };
    let p = page(&t, &data);
    assert!(!p.regions.iter().any(|r| r.path == [2]));
    assert!(rect(&p, PageRole::Single, &[3]).width > 35.0);
}

#[test]
fn missing_firm_value_leaves_room_for_the_next_line_in_a_blank_form() {
    let data = DocumentData {
        blank: true,
        ..logo_data(Some(logo_png(10, 10)))
    };
    for one_line in [true, false] {
        let mut line = plain_text("{фирма.сведения}");
        if let BlockBody::Text {
            one_line: single,
            align,
            ..
        } = &mut line.body
        {
            *single = one_line;
            *align = Align::Center;
        }
        let t = act(
            vec![line, plain_text("Адрес")],
            vec![picture(
                logo_block(20.0, 20.0, Align::Left),
                0.0,
                0.0,
                121.5,
            )],
        );
        let p = page(&t, &data);
        let text = rect(&p, PageRole::Service, &[0, 0, 1]);
        assert!(
            text.y < 26.0 && (text.x - 129.5).abs() < 0.2,
            "{one_line} {text:?}"
        );
    }
}

#[test]
fn first_word_includes_the_substitute_for_a_missing_field() {
    let data = logo_data(Some(logo_png(10, 10)));
    let t = act(
        vec![plain_text("Адрес:{клиент.адрес}")],
        vec![picture(
            logo_block(20.0, 20.0, Align::Left),
            0.0,
            0.0,
            124.5,
        )],
    );
    let p = page(&t, &data);
    let text = rect(&p, PageRole::Service, &[0, 0, 0]);
    assert!(text.y >= 26.0 && text.width > 12.0, "{text:?}");
}

fn check_two_write_in_lines(source: &str) {
    for align in [Align::Center, Align::Right] {
        let p = blank_aligned_flow(source, align, 40.0, false);
        for (role, end) in [(PageRole::Service, 144.5), (PageRole::Client, 291.0)] {
            let text = rect(&p, role, &[0, 0, 0]);
            assert!(
                text.y < 10.0
                    && text.x >= end - 40.1
                    && text.x + text.width <= end + 0.1
                    && text.width >= 34.9
                    && text.height > 5.0,
                "{source:?} {align:?} {role:?} {text:?}"
            );
            assert!(rect(&p, role, &[1]).y >= text.y + text.height - 0.1);
        }
    }
}

#[test]
fn write_in_lines_on_distinct_rows_fit_beside_logo() {
    check_two_write_in_lines("{заказ.номер}\n{клиент.фио}");
}

#[test]
fn write_in_lines_separated_by_spaces_wrap_beside_logo() {
    check_two_write_in_lines("{заказ.номер} {клиент.фио}");
}

#[test]
fn write_in_lines_mixed_with_words_wrap_beside_logo() {
    check_two_write_in_lines("Заказ {заказ.номер}\r\nИмя {клиент.фио}");
}

#[test]
fn write_in_lines_keep_fixed_width_with_short_labels_and_in_one_line() {
    for (source, available_mm, one_line, minimum) in [
        ("Шифр {заказ.номер}", 32.0, false, 35.0),
        ("{заказ.номер}\n{клиент.фио}", 40.0, true, 70.0),
        ("{заказ.номер} {клиент.фио}", 40.0, true, 70.0),
    ] {
        let p = blank_aligned_flow(source, Align::Right, available_mm, one_line);
        let text = rect(&p, PageRole::Service, &[0, 0, 0]);
        assert!(
            text.y >= 26.0 && text.width >= minimum - 0.1,
            "{source:?} {one_line} {text:?}"
        );
    }
}

#[test]
fn write_in_lines_precede_a_long_word_that_wraps_inside_the_slot() {
    check_two_write_in_lines("{заказ.номер}\nСверхдлинноенаименованиедлязаполнения\n{клиент.фио}");
}

#[test]
fn write_in_lines_with_tight_labels_stay_inside_the_column() {
    for s in [
        "№{заказ.номер}",
        "Заказ:{заказ.номер}",
        "{заказ.номер}{клиент.фио}",
    ] {
        let p = blank_aligned_flow(s, Align::Center, 35.0, false);
        let text = rect(&p, PageRole::Service, &[0, 0, 0]);
        assert!(
            text.y < 10.0 && text.x >= 109.4 && text.x + text.width <= 144.6 && text.width >= 34.9,
            "{s:?} {text:?}"
        );
    }
}
