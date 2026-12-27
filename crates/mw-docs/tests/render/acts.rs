#![allow(clippy::unwrap_used, clippy::expect_used)]

use mw_docs::{
    DocumentData, FontSet, RenderOptions, Rendered, landscape_act, portrait_act, render,
    render_marked, sample_data,
};
use mw_domain::act_terms::{TERMS_CONSENT, TERMS_HEADING, TERMS_V1};
use mw_domain::document_regions::{EditorPage, PageRole, RegionPart};
use mw_domain::documents::DocumentKind::{self, *};
use typst::layout::{Frame, FrameItem, Point};
use typst::visualize::Geometry;

#[test]
fn act_pair_fits_dense_warranty_issue() {
    let kind = WarrantyIssueAct;
    let mut data = full_sample(kind);
    data.values.insert(
        "order.warranty".into(),
        "На выполненные работы — 30 дней\nЗапчасть «Дисплей» предоставил клиент. \
         На эту запчасть гарантия сервисного центра не распространяется."
            .into(),
    );
    data.values.insert(
        "order.work_done".into(),
        "Проверка цепи питания и шлейфа, замена разъёма питания, чистка контактов, \
         проверка после сборки"
            .into(),
    );
    check_pair(kind, &data);
}

#[test]
fn act_pair_all_kinds() {
    for kind in DocumentKind::ALL {
        if kind.is_label() {
            assert!(portrait_act(kind).is_none());
            assert!(landscape_act(kind).is_none());
            continue;
        }
        let portrait = portrait_act(kind).unwrap();
        assert_eq!(portrait.layout, mw_docs::model::Layout::TwoPerA4);
        assert!(!portrait.page.landscape);
        check_pair(kind, &full_sample(kind));
    }
}

fn flat(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Проверяем положение по напечатанным глифам, независимо от меток редактора.
fn halves(doc: &Rendered) -> [String; 2] {
    struct Run {
        x: f64,
        end: f64,
        y: f64,
        text: String,
    }

    fn collect(frame: &Frame, origin: Point, result: &mut [Vec<Run>; 2], cuts: &mut usize) {
        for (pt, item) in frame.items() {
            let at = origin + *pt;
            match item {
                FrameItem::Group(group) => {
                    assert!(group.transform.is_identity());
                    collect(&group.frame, at, result, cuts);
                }
                FrameItem::Shape(shape, _)
                    if shape.stroke.as_ref().is_some_and(|s| s.dash.is_some()) =>
                {
                    let Geometry::Line(end) = shape.geometry else {
                        panic!("линия реза")
                    };
                    assert!((at.x.to_mm() - 148.5).abs() < 0.01 && at.y.to_mm().abs() < 0.01);
                    assert!(end.x.to_mm().abs() < 0.01 && (end.y.to_mm() - 210.0).abs() < 0.01);
                    *cuts += 1;
                }
                FrameItem::Text(t) if !t.text.trim().is_empty() => {
                    let bbox = t.bbox();
                    let first = at + bbox.min.min(bbox.max);
                    let last = at + bbox.max.max(bbox.min);
                    let side = usize::from(at.x.to_mm() > 148.5);
                    let left = [6.0, 152.5][side];
                    assert!(
                        first.x.to_mm() >= left - 0.01 && last.x.to_mm() <= left + 138.51,
                        "по горизонтали {:?} {}–{}",
                        t.text,
                        first.x.to_mm(),
                        last.x.to_mm()
                    );
                    assert!(
                        first.y.to_mm() >= 5.99 && last.y.to_mm() <= 205.01,
                        "по вертикали {:?} {}–{}",
                        t.text,
                        first.y.to_mm(),
                        last.y.to_mm()
                    );
                    result[side].push(Run {
                        x: at.x.to_mm(),
                        end: (at.x + t.width()).to_mm(),
                        y: (at.y.to_mm() * 100.0).round(),
                        text: t.text.to_string(),
                    });
                }
                _ => {}
            }
        }
    }

    let mut runs = [Vec::new(), Vec::new()];
    let mut cuts = 0;
    collect(
        &doc.document().pages()[0].frame,
        Point::zero(),
        &mut runs,
        &mut cuts,
    );
    assert_eq!(cuts, 1);
    runs.map(|mut runs| {
        runs.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
        let mut text = String::new();
        let mut previous = None;
        for run in runs {
            if let Some((y, end)) = previous
                && (run.y != y || run.x > end + 0.2)
            {
                text.push(' ');
            }
            text.push_str(&run.text);
            previous = Some((run.y, run.end));
        }
        flat(&text)
    })
}

fn check_pair(kind: DocumentKind, data: &DocumentData) {
    let template = landscape_act(kind).unwrap();
    template.validate().unwrap();
    let opts = RenderOptions::default();
    let doc = render(&template, data, &opts).unwrap();
    assert_eq!(doc.page_count(), 1, "{kind:?}");
    assert!((doc.page_size_mm().0 - 297.0).abs() < 0.01);
    assert!((doc.page_size_mm().1 - 210.0).abs() < 0.01);
    let (editor, warning) = render_marked(
        &template,
        data,
        data.logo.as_deref(),
        &opts,
        &FontSet::new(&Default::default()),
    )
    .unwrap();
    assert!(!warning);
    let pages = editor.editor_pages().unwrap();
    assert_eq!(pages.len(), 1);
    assert!(pages[0].issues.is_empty(), "{:?}", pages[0].issues);
    assert!(
        editor.png_pages(110).unwrap() == doc.png_pages(110).unwrap(),
        "{kind:?}"
    );
    for (index, printed) in halves(&doc).into_iter().enumerate() {
        let role = [PageRole::Service, PageRole::Client][index];
        let labels = ["Экземпляр сервиса", "Экземпляр клиента"];
        assert!(printed.contains(labels[index]));
        assert!(!printed.contains(labels[1 - index]));
        let (header, terms) = printed.split_once(TERMS_HEADING).unwrap();
        assert_eq!(
            terms.trim(),
            format!(
                "{} {TERMS_CONSENT} Подпись заказчика Подпись исполнителя",
                flat(TERMS_V1)
            ),
            "{kind:?} {role:?}"
        );
        check_fields(kind, data, header);
        check_regions(kind, &pages[0], role, index);
    }
}

fn check_fields(kind: DocumentKind, data: &DocumentData, header: &str) {
    let issue = matches!(kind, IssueAct | WarrantyIssueAct);
    let title = match kind {
        IntakeAct | BlankIntakeAct => "Акт приёма",
        WarrantyIntakeAct => "Акт приёма по гарантии",
        IssueAct => "Акт выдачи",
        WarrantyIssueAct => "Акт выдачи после гарантийного ремонта",
        _ => panic!("нужен акт"),
    };
    let number = if kind == BlankIntakeAct { "" } else { "1234 " };
    assert!(
        header.contains(&format!("{title} № {number}от 27 ноября 2026")),
        "{header}"
    );
    let mut expected = vec![
        "firm.name",
        "point.phone",
        "point.address",
        "point.hours",
        "firm.legal",
        "doc.date",
    ];
    if kind != BlankIntakeAct {
        expected.extend([
            "order.number",
            "order.barcode",
            "order.received",
            "order.received_time",
            "client.name",
            "client.phone",
            "order.device",
            "order.serial",
            "order.malfunction",
            "order.prepayment",
        ]);
        if issue {
            expected.extend([
                "order.issued",
                "order.work_done",
                "order.master",
                "order.warranty",
                "order.price",
                "order.urgency_fee",
                "order.discount",
                "order.waiver",
                "order.due",
            ]);
        } else {
            expected.extend([
                "client.address",
                "order.color",
                "order.completeness",
                "order.condition",
                "order.estimate",
            ]);
        }
        if matches!(kind, WarrantyIntakeAct | WarrantyIssueAct) {
            expected.extend(["order.warranty_source", "order.warranty"]);
        }
        if kind == WarrantyIssueAct {
            expected.push("order.warranty_decision");
        }
    } else {
        for forbidden in ["Петров", "Samsung", "200000012342", "1234", "14:35"] {
            assert!(!header.contains(forbidden));
        }
    }
    for key in expected {
        let value = flat(&data.values[key]);
        assert!(
            !value.is_empty() && header.contains(&value),
            "{kind:?}, {key}: {header}"
        );
    }
    assert!(!header.contains(&data.values["firm.phone"]));
    assert!(!header.contains("запретный"));
}

fn check_regions(kind: DocumentKind, page: &EditorPage, role: PageRole, index: usize) {
    let regions: Vec<_> = page.regions.iter().filter(|r| r.role == role).collect();
    let count = |part| regions.iter().filter(|r| r.part == part).count();
    assert_eq!(
        count(RegionPart::Graphic),
        if kind == BlankIntakeAct { 2 } else { 3 }
    );
    assert_eq!(count(RegionPart::SignatureLeft), 1);
    assert_eq!(count(RegionPart::SignatureRight), 1);
    let rows = match kind {
        IntakeAct | BlankIntakeAct => 11,
        WarrantyIntakeAct => 13,
        IssueAct => 15,
        WarrantyIssueAct => 17,
        _ => panic!("нужен акт"),
    };
    assert_eq!(count(RegionPart::Label), rows);
    assert_eq!(count(RegionPart::Value), rows);
    // Пять строк шапки и по отдельной области для заголовка акта,
    // неисправности и каждой из трёх частей договора.
    assert_eq!(count(RegionPart::Text), 10);
    let last_text = regions
        .iter()
        .filter(|r| r.part == RegionPart::Text)
        .map(|r| r.rect_mm.y + r.rect_mm.height)
        .fold(0.0, f64::max);
    for (i, region) in regions.iter().enumerate() {
        let a = region.rect_mm;
        if region.part == RegionPart::Graphic {
            assert!((a.y - 6.0).abs() < 0.01, "верх шапки {region:?}");
        }
        if matches!(
            region.part,
            RegionPart::SignatureLeft | RegionPart::SignatureRight
        ) {
            assert!(a.y - last_text >= 6.0, "место для подписи {region:?}");
        }
        if kind == BlankIntakeAct && region.part == RegionPart::Value {
            assert!(a.height >= 5.0, "место для записи {region:?}");
        }
        let left = [6.0, 152.5][index];
        assert!(
            a.x >= left - 0.01
                && a.x + a.width <= left + 138.51
                && a.y >= 5.99
                && a.y + a.height <= 205.01,
            "{kind:?} {region:?}"
        );
        for other in &regions[..i] {
            let b = other.rect_mm;
            assert!(
                a.x + a.width <= b.x + 0.01
                    || b.x + b.width <= a.x + 0.01
                    || a.y + a.height <= b.y + 0.01
                    || b.y + b.height <= a.y + 0.01,
                "{kind:?} {region:?} {other:?}"
            );
        }
    }
}

fn full_sample(kind: DocumentKind) -> DocumentData {
    let mut data = sample_data(kind);
    let logo = image::RgbImage::from_pixel(100, 80, image::Rgb([30, 95, 160]));
    let mut png = std::io::Cursor::new(Vec::new());
    logo.write_to(&mut png, image::ImageFormat::Png).unwrap();
    data.logo = Some(png.into_inner().into());
    data.values
        .insert("doc.date".into(), "27 ноября 2026".into());
    data.values.insert("point.phone".into(), "41-42-43".into());
    let terms = match kind {
        IssueAct | WarrantyIssueAct => "firm.issue_terms",
        _ => "firm.intake_terms",
    };
    data.values.insert(terms.into(), TERMS_V1.into());
    data.issue_terms_formatted = terms == "firm.issue_terms";
    data.intake_terms_formatted = terms == "firm.intake_terms";
    if kind != BlankIntakeAct {
        data.values
            .insert("order.password".into(), "запретный код".into());
        data.values
            .insert("order.pattern".into(), "запретный ключ".into());
    }
    data
}

#[test]
fn act_pair_unformatted_and_empty_terms_leave_signatures() {
    for kind in [IssueAct, IntakeAct, BlankIntakeAct] {
        let issue = kind == IssueAct;
        let key = if issue {
            "firm.issue_terms"
        } else {
            "firm.intake_terms"
        };
        let mut data = full_sample(kind);
        for (value, formatted) in [
            ("7) Свои условия #text[буквально].", false),
            ("", false),
            ("", true),
            ("   ", true),
        ] {
            data.issue_terms_formatted = if issue { formatted } else { !formatted };
            data.intake_terms_formatted = !data.issue_terms_formatted;
            data.values.insert(key.into(), value.into());
            let mut template = landscape_act(kind).unwrap();
            let opts = RenderOptions::default();
            let doc = render(&template, &data, &opts).unwrap();
            if value.trim().is_empty() {
                template
                    .blocks
                    .retain(|b| b.print.is_none_or(|p| p.terms.is_none()));
                let without = render(&template, &data, &opts).unwrap();
                assert!(doc.png_pages(110).unwrap() == without.png_pages(110).unwrap());
            }
            let text = doc.text();
            if !value.trim().is_empty() {
                assert_eq!(text.matches(value).count(), 2);
            }
            assert!(!text.contains(TERMS_HEADING));
            assert!(!text.contains(TERMS_CONSENT));
            assert_eq!(text.matches("Подпись заказчика").count(), 2);
            assert_eq!(text.matches("Подпись исполнителя").count(), 2);
        }
    }
}

#[test]
fn act_pair_old_data_defaults_to_plain_text() {
    let old = r#"{"values":{},"barcode":null,"blank":false}"#;
    let mut data: DocumentData = serde_json::from_str(old).unwrap();
    assert!(!data.intake_terms_formatted && !data.issue_terms_formatted);
    data.issue_terms_formatted = true;
    let json = serde_json::to_string(&data).unwrap();
    assert_eq!(serde_json::from_str::<DocumentData>(&json).unwrap(), data);
}

#[test]
fn act_pair_without_pictures_and_optional_values() {
    for kind in [WarrantyIntakeAct, WarrantyIssueAct, BlankIntakeAct] {
        let template = landscape_act(kind).unwrap();
        let mut data = full_sample(kind);
        data.logo = None;
        data.values.remove("link.yandex_maps");
        data.values
            .insert("point.phone".into(), data.values["firm.phone"].clone());
        data.values.insert(
            "point.address".into(),
            "г. Энск, проспект Мастеров, дом 1, вход со стороны сквера, второй этаж".into(),
        );
        for key in [
            "order.warranty_source",
            "order.warranty_decision",
            "order.master",
            "order.discount",
            "order.urgency_fee",
            "order.waiver",
            "order.prepayment",
            "order.color",
            "client.phone",
        ] {
            data.values.remove(key);
        }
        let (doc, _) = render_marked(
            &template,
            &data,
            None,
            &RenderOptions::default(),
            &FontSet::new(&Default::default()),
        )
        .unwrap();
        assert_eq!(doc.page_count(), 1);
        let page = &doc.editor_pages().unwrap()[0];
        assert!(page.issues.is_empty());
        assert_eq!(
            page.regions
                .iter()
                .filter(|r| r.part == RegionPart::Graphic)
                .count(),
            if kind == BlankIntakeAct { 0 } else { 2 }
        );
        for content in halves(&doc) {
            assert!(
                content.contains(&data.values["firm.phone"])
                    && content.contains(&data.values["point.address"])
            );
            if kind == BlankIntakeAct {
                for label in [
                    "Телефон",
                    "Цвет",
                    "Предоплата",
                    "Неисправность со слов клиента",
                ] {
                    assert!(content.contains(label), "{label}");
                }
            } else {
                for label in [
                    "Телефон",
                    "Цвет",
                    "Исходный заказ",
                    "Решение по гарантии",
                    "За срочность",
                    "Скидка",
                    "Списано",
                    "Предоплата",
                ] {
                    assert!(!content.contains(label), "{label}");
                }
            }
        }
    }
}

#[test]
fn act_pair_long_unbroken_values_never_cross_the_cut() {
    let kind = IssueAct;
    let template = landscape_act(kind).unwrap();
    let mut data = sample_data(kind);
    let code = "Л".repeat(160);
    for field in ["order.malfunction", "order.work_done", "firm.issue_terms"] {
        data.values
            .insert(field.into(), format!("{code} КонецСтроки"));
    }
    data.issue_terms_formatted = true;
    let doc = render(&template, &data, &RenderOptions::default()).unwrap();
    assert_eq!(doc.page_count(), 1);
    for content in halves(&doc) {
        assert_eq!(content.matches("КонецСтроки").count(), 3);
        assert_eq!(content.matches('Л').count(), 3 * 160);
        assert!(!content.contains('…'));
    }
}

#[test]
fn act_pair_terms_keep_their_spacing_when_the_header_is_removed() {
    let kind = IntakeAct;
    let data = full_sample(kind);
    let mut template = landscape_act(kind).unwrap();
    let height = |template: &mw_docs::model::Template| {
        let (doc, _) = render_marked(
            template,
            &data,
            data.logo.as_deref(),
            &RenderOptions::default(),
            &FontSet::new(&Default::default()),
        )
        .unwrap();
        let index = template
            .blocks
            .iter()
            .position(|b| {
                b.print
                    .and_then(|p| p.terms)
                    .is_some_and(|t| t.part == mw_docs::model::TermsPartKind::Body)
            })
            .unwrap();
        doc.editor_pages().unwrap()[0]
            .regions
            .iter()
            .find(|r| r.role == PageRole::Service && r.path == [index])
            .unwrap()
            .rect_mm
            .height
    };
    let with_header = height(&template);
    template.blocks.remove(0);
    assert!((with_header - height(&template)).abs() < 0.01);
}

#[test]
fn act_pair_converted_blocks_print_the_same() {
    let kind = IssueAct;
    let data = full_sample(kind);
    let mut template = landscape_act(kind).unwrap();
    let pages = |t: &mw_docs::model::Template| {
        render(t, &data, &RenderOptions::default())
            .unwrap()
            .png_pages(110)
            .unwrap()
    };
    let original = pages(&template);
    let mut converted = 0;
    for index in 0..template.blocks.len() {
        if let Some(code) = mw_docs::block_code(&template, &[index]) {
            template.blocks[index].body = mw_docs::model::BlockBody::TypstCode { code };
            converted += 1;
        }
    }
    // Заголовок, колонки с суммами, неисправность и подписи.
    assert_eq!(converted, 4);
    template.validate().unwrap();
    assert!(original == pages(&template));
}

#[test]
fn act_pair_write_off_is_separate_from_discount() {
    for kind in [IssueAct, WarrantyIssueAct] {
        let template = landscape_act(kind).unwrap();
        let mut data = full_sample(kind);
        // В обычном образце суммы за срочность и списания одинаковы.
        // Здесь у каждой из шести строк по обе стороны таблицы своё значение.
        data.values
            .insert("order.urgency_fee".into(), "314 руб.".into());
        // Для нулевой суммы Core передаёт пустое значение.
        for (discount, waiver) in [
            ("211 руб.", "127 руб."),
            ("211 руб.", ""),
            ("", "127 руб."),
            ("", ""),
        ] {
            data.values.insert("order.discount".into(), discount.into());
            data.values.insert("order.waiver".into(), waiver.into());
            let doc = render(&template, &data, &RenderOptions::default()).unwrap();
            assert_eq!(doc.page_count(), 1);
            for printed in halves(&doc) {
                let (header, _) = printed.split_once(TERMS_HEADING).unwrap();
                assert!(!header.contains("Уступка"), "{header}");
                for (label, amount) in [
                    ("Стоимость", "2 100 руб."),
                    ("За срочность", "314 руб."),
                    ("Скидка", discount),
                    ("Списано", waiver),
                    ("Предоплата", "500 руб."),
                    ("К оплате", "1 400 руб."),
                ] {
                    if amount.is_empty() {
                        assert!(!header.contains(label), "{header}");
                    } else {
                        assert_eq!(
                            header.matches(&format!("{label} {amount}")).count(),
                            1,
                            "{header}"
                        );
                    }
                }
            }
        }
        let data = sample_data(kind);
        for old in [
            portrait_act(kind).unwrap(),
            mw_docs::presets(kind)
                .into_iter()
                .find(|p| p.id == "mywork2")
                .unwrap()
                .template,
        ] {
            let text = render(&old, &data, &RenderOptions::default())
                .unwrap()
                .text();
            assert_eq!(text.matches("Уступка").count(), 2);
            assert!(!text.contains("Списано"));
        }
    }
}

#[test]
fn act_pair_blank_qr_can_move_into_space_left_by_the_order_barcode() {
    use mw_docs::model::BlockBody;

    let mut template = landscape_act(BlankIntakeAct).unwrap();
    let BlockBody::Columns { columns, .. } = &mut template.blocks[0].body else {
        panic!("шапка");
    };
    let (index, qr) = columns[1]
        .iter_mut()
        .enumerate()
        .find(|(_, block)| matches!(block.body, BlockBody::Qr { .. }))
        .unwrap();
    qr.print.as_mut().unwrap().picture.as_mut().unwrap().x_mm -= 4.0;
    template.validate().unwrap();
    let data = full_sample(BlankIntakeAct);
    let (editor, _) = render_marked(
        &template,
        &data,
        data.logo.as_deref(),
        &RenderOptions::default(),
        &FontSet::new(&Default::default()),
    )
    .unwrap();
    let pages = editor.editor_pages().unwrap();
    for page in pages {
        assert!(page.issues.is_empty(), "{:?}", page.issues);
    }
    assert_eq!(pages.len(), 1);
    for (role, start) in [(PageRole::Service, 6.0), (PageRole::Client, 152.5)] {
        let position = pages[0]
            .regions
            .iter()
            .find(|r| r.role == role && r.path == [0, 1, index])
            .unwrap()
            .rect_mm;
        assert!((position.x - (start + 117.5)).abs() < 0.01);
        assert!((position.y - 6.0).abs() < 0.01);
    }
}

#[test]
fn act_pair_keeps_qr_margin_after_one_arrow_step() {
    use mw_docs::model::BlockBody;
    use mw_domain::document_regions::LayoutIssueCode;

    let fonts = FontSet::new(&Default::default());
    let data = full_sample(IntakeAct);
    for step in [0.5, 1.0, 1.5] {
        let mut template = landscape_act(IntakeAct).unwrap();
        let BlockBody::Columns { columns, .. } = &mut template.blocks[0].body else {
            panic!("шапка");
        };
        columns[1][2]
            .print
            .as_mut()
            .unwrap()
            .picture
            .as_mut()
            .unwrap()
            .x_mm -= step;
        template.validate().unwrap();
        let (editor, _) = render_marked(
            &template,
            &data,
            data.logo.as_deref(),
            &RenderOptions::default(),
            &fonts,
        )
        .unwrap();
        let pages = editor.editor_pages().unwrap();
        if step > 1.0 {
            // Такой черновик сохранять нельзя. QR попадает в защитное поле
            // штрихкода и уходит под него. Под подписями остаётся лишь 0,049 мм
            // вместо 0,12 мм для растра, поэтому у каждой копии есть продолжение.
            assert_eq!(pages.len(), 4);
            for (pair, role) in pages
                .chunks_exact(2)
                .zip([PageRole::Service, PageRole::Client])
            {
                let (first, next) = (&pair[0], &pair[1]);
                assert_eq!(first.issues.len(), 1);
                assert_eq!(first.issues[0].code, LayoutIssueCode::Overlap);
                assert_eq!(first.issues[0].path, [0, 1, 2]);
                assert!(next.issues.is_empty());
                assert!(pair.iter().flat_map(|p| &p.regions).all(|r| r.role == role));
                for part in [RegionPart::SignatureLeft, RegionPart::SignatureRight] {
                    assert!(!first.regions.iter().any(|r| r.part == part));
                    assert_eq!(next.regions.iter().filter(|r| r.part == part).count(), 1);
                }
            }
            continue;
        }
        assert_eq!(pages.len(), 1, "шаг {step} мм");
        let page = &pages[0];
        assert!(page.issues.is_empty(), "шаг {step} мм: {:?}", page.issues);
        for (role, start) in [(PageRole::Service, 6.0), (PageRole::Client, 152.5)] {
            let at = |i| {
                page.regions
                    .iter()
                    .find(|r| r.role == role && r.path == [0, 1, i])
                    .unwrap()
                    .rect_mm
            };
            let qr = at(2);
            assert!((qr.x - (start + 121.5 - f64::from(step))).abs() < 0.01);
            assert!((qr.y - at(1).y).abs() < 0.01);
        }
    }
}
