use super::*;

#[test]
fn act_format_v9_round_trip() {
    assert_eq!(TEMPLATE_FILE_VERSION, 9);
    let mut t = base(DocumentKind::IntakeAct);
    t.blocks = vec![
        code_block(5),
        qr(20.0, "{фирма.телеграм}".into(), String::new()),
    ];
    for version in 1..=8 {
        let encoded = file("mwtemplate", version, &t);
        assert!(!encoded.contains("\"print\""));
        let old = TemplateFile::parse(&encoded, t.kind).unwrap();
        assert_eq!(old.blocks[0].print, None);
        assert_eq!(old, t);
    }
    let mut template = act_band(vec![positioned(logo(18.0, 12.0), 120.5, 2.5, 18.0)]);
    let mut body = text("{фирма.договор_приёма}".into(), Some(7.0));
    body.print = Some(BlockPrint {
        before_mm: Some(0.5),
        left_mm: Some(2.0),
        right_mm: Some(1.0),
        gap_mm: Some(0.3),
        leading_em: Some(0.15),
        terms: Some(TermsPart {
            group: TermsGroup::Intake,
            part: TermsPartKind::Body,
        }),
        keep_next: true,
        ..Default::default()
    });
    template.blocks.push(body);
    let value = serde_json::to_value(TemplateFile::new(template.clone())).unwrap();
    assert_eq!(value["format_version"], 9);
    let print = &value["template"]["blocks"][1]["print"];
    assert_eq!(
        print["terms"],
        serde_json::json!({"group":"intake", "part":"body"})
    );
    assert!(print.get("picture").is_none());
    let restored = TemplateFile::parse(&value.to_string(), template.kind).unwrap();
    assert_eq!(restored, template);
    let mut future = value.clone();
    future["format_version"] = 10.into();
    let err = TemplateFile::from_value(future, template.kind).unwrap_err();
    assert_eq!(err, [FieldError::new("format_version", "unsupported")]);
    for node in [
        "/template/blocks/1",
        "/template/blocks/1/print",
        "/template/blocks/1/print/terms",
        "/template/blocks/0/body/columns/1/0/print/picture",
    ] {
        let mut invalid = value.clone();
        invalid.pointer_mut(node).unwrap()["unknown"] = true.into();
        let err = TemplateFile::from_value(invalid, template.kind).unwrap_err();
        assert_eq!(err, [FieldError::new("file", "invalid")], "{node}");
    }
}

fn act_band(pictures: Vec<Block>) -> Template {
    let mut t = base(DocumentKind::IntakeAct);
    t.page.landscape = true;
    t.page.margins_mm = Margins {
        bottom: 0.0,
        ..m(6.0)
    };
    t.layout = Layout::TwoAcross;
    let mut band = columns(vec![vec![], pictures]);
    band.print = Some(BlockPrint {
        band: true,
        ..Default::default()
    });
    t.blocks.push(band);
    t
}

fn positioned(mut block: Block, x_mm: f32, y_mm: f32, width_mm: f32) -> Block {
    block.print = Some(BlockPrint {
        picture: Some(PicturePosition {
            x_mm,
            y_mm,
            width_mm,
        }),
        ..Default::default()
    });
    block
}

#[test]
fn act_print_leaves_room_inside_copy_and_ordinary_columns() {
    let mut t = act_band(vec![]);
    let mut item = text("Строка".into(), None);
    let mut print = BlockPrint {
        left_mm: Some(100.0),
        right_mm: Some(28.5),
        ..Default::default()
    };
    item.print = Some(print);
    t.blocks = vec![item.clone()];
    assert_eq!(t.validate(), Ok(()));
    print.right_mm = Some(28.6);
    t.blocks[0].print = Some(print);
    assert!(t.validate().is_err());
    // 138,5 мм, зазор 2 мм, каждая колонка по 68,25 мм.
    print.left_mm = Some(58.25);
    print.right_mm = None;
    item.print = Some(print);
    t.blocks = vec![columns(vec![vec![item.clone()], vec![spacer()]])];
    assert_eq!(t.validate(), Ok(()));
    print.left_mm = Some(58.35);
    item.print = Some(print);
    t.blocks = vec![columns(vec![vec![item], vec![spacer()]])];
    assert!(t.validate().is_err());
}

#[test]
fn act_print_rejects_invalid_lengths_and_wrong_blocks() {
    let mut t = act_band(vec![]);
    for v in [-0.1, f32::NAN, f32::INFINITY, 1000.0] {
        for print in [
            BlockPrint {
                before_mm: Some(v),
                ..Default::default()
            },
            BlockPrint {
                left_mm: Some(v),
                ..Default::default()
            },
            BlockPrint {
                right_mm: Some(v),
                ..Default::default()
            },
            BlockPrint {
                gap_mm: Some(v),
                ..Default::default()
            },
            BlockPrint {
                leading_em: Some(v),
                ..Default::default()
            },
            BlockPrint {
                cell_y_mm: Some(v),
                ..Default::default()
            },
        ] {
            let mut block = text("Строка".into(), None);
            if print.cell_y_mm.is_some() {
                block.body = BlockBody::Fields {
                    rows: vec![],
                    grid: true,
                };
            }
            block.print = Some(print);
            t.blocks = vec![block];
            assert!(t.validate().is_err(), "{print:?}");
        }
    }
    t.blocks = vec![spacer()];
    t.blocks[0].print = Some(BlockPrint {
        terms: Some(TermsPart {
            group: TermsGroup::Issue,
            part: TermsPartKind::Heading,
        }),
        ..Default::default()
    });
    assert!(t.validate().is_err());
    t.blocks[0].print = Some(BlockPrint {
        band: true,
        ..Default::default()
    });
    assert!(t.validate().is_err());
}

#[test]
fn act_band_requires_two_top_level_columns_with_positioned_graphics() {
    let image = positioned(logo(20.0, 10.0), 1.0, 1.0, 20.0);
    let mut t = act_band(vec![image.clone()]);
    assert_eq!(t.validate(), Ok(()));
    t.layout = Layout::OnePerPage;
    t.kind = DocumentKind::Sticker;
    assert!(t.validate().is_err());
    t.kind = DocumentKind::IntakeAct;
    t.blocks[0].body = columns(vec![vec![], vec![], vec![]]).body;
    assert!(t.validate().is_err());
    t.blocks = vec![image.clone()];
    assert!(t.validate().is_err());
    t.blocks = vec![columns(vec![vec![image], vec![]])];
    assert!(t.validate().is_err());
    for block in [logo(20.0, 10.0), positioned(spacer(), 1.0, 1.0, 20.0)] {
        assert!(act_band(vec![block]).validate().is_err());
    }
}

#[test]
fn act_picture_fits_the_copy_including_its_full_height() {
    let picture = |x, y, w| act_band(vec![positioned(logo(20.0, 10.0), x, y, w)]);
    assert_eq!(picture(118.5, 194.0, 20.0).validate(), Ok(()));
    for (x, y, w) in [
        (118.6, 0.0, 20.0),
        (0.0, 194.1, 20.0),
        (-0.1, 0.0, 20.0),
        (0.0, -0.1, 20.0),
        (0.0, 0.0, 0.0),
        (0.0, 0.0, 19.9),
        (f32::NAN, 1.0, 20.0),
        (1.0, f32::INFINITY, 20.0),
        (0.0, 0.0, f32::NAN),
    ] {
        assert!(picture(x, y, w).validate().is_err(), "{x}, {y}, {w}");
    }
    assert!(
        act_band(vec![positioned(barcode(false), 0.0, 0.0, 20.0)])
            .validate()
            .is_err()
    );
    let code = qr(20.0, "https://example.org".into(), String::new());
    assert!(
        act_band(vec![positioned(code.clone(), 0.0, 0.0, 9.0)])
            .validate()
            .is_err()
    );
    assert!(
        act_band(vec![positioned(code, 0.0, 184.1, 20.0)])
            .validate()
            .is_err()
    );
}

#[test]
fn act_band_accepts_free_positions_when_text_can_flow_underneath() {
    let image = positioned(logo(138.5, 15.0), 0.0, 0.0, 138.5);
    let mut t = act_band(vec![image.clone()]);
    t.blocks[0].body = columns(vec![vec![text("Адрес".into(), None)], vec![image]]).body;
    assert_eq!(t.validate(), Ok(()));
    // Тот же рисунок в первой колонке не может задавать координаты поверх потока.
    let mut first = positioned(logo(10.0, 10.0), 1.0, 1.0, 10.0);
    t.blocks[0].body = columns(vec![vec![first.clone()], vec![]]).body;
    assert!(t.validate().is_err());
    first.print = None;
    t.blocks[0].body = columns(vec![vec![], vec![first]]).body;
    assert!(t.validate().is_err());
}

#[test]
fn act_print_respects_parent_offsets_and_preserves_old_narrow_columns() {
    let mut t = act_band(vec![positioned(logo(10.0, 10.0), 0.0, 194.0, 10.0)]);
    t.blocks[0].print.as_mut().unwrap().before_mm = Some(0.5);
    assert!(t.validate().is_err());
    t.blocks = vec![columns(vec![vec![], vec![]])];
    t.blocks[0].print = Some(BlockPrint {
        left_mm: Some(117.0),
        ..Default::default()
    });
    assert!(t.validate().is_err());
    t.blocks[0].print = None;
    t.layout = Layout::OnePerPage;
    t.page.landscape = false;
    t.page.size = PageSize::Custom {
        width_mm: 25.0,
        height_mm: 50.0,
    };
    assert_eq!(t.validate(), Ok(()));
}

#[test]
fn act_picture_edges_at_tenths_of_a_millimetre_may_touch() {
    let images = vec![
        positioned(logo(8.1, 10.0), 0.1, 0.0, 8.1),
        positioned(logo(10.0, 10.0), 8.2, 0.0, 10.0),
        positioned(logo(74.8, 10.0), 63.7, 0.0, 74.8),
    ];
    assert_eq!(act_band(images).validate(), Ok(()));
}

#[test]
fn act_picture_reserves_fixed_spacing_before_digits_or_caption() {
    let code = positioned(barcode(false), 0.0, 194.0, 40.0);
    assert!(act_band(vec![code]).validate().is_err());
    let qr = qr(20.0, "https://example.org".into(), "Сайт".into());
    let code = positioned(qr, 0.0, 0.0, 20.0);
    let image = positioned(logo(20.0, 10.0), 0.0, 21.0, 20.0);
    assert!(act_band(vec![image, code]).validate().is_err());
}

fn upc(digits: bool, stretch: bool) -> Block {
    Block {
        body: BlockBody::Barcode {
            height_mm: 10.0,
            digits,
            stretch,
            align: Align::Left,
            fill: false,
        },
        ..barcode(false)
    }
}

fn captioned_qr() -> Block {
    qr(20.0, "https://example.org".into(), "Сайт".into())
}

#[test]
fn act_picture_reserves_one_caption_line_and_guard_bars_at_the_edge() {
    let fits = |block, width, y| {
        act_band(vec![positioned(block, 0.0, y, width)])
            .validate()
            .is_ok()
    };
    assert!(fits(
        qr(20.0, "https://example.org".into(), String::new()),
        20.0,
        184.0
    ));
    // 20 мм + 2 мм зазора + одна строка 8,5 пт высотой около 1,973 мм.
    assert!(fits(captioned_qr(), 20.0, 180.0));
    assert!(!fits(captioned_qr(), 20.0, 180.1));
    assert!(!fits(captioned_qr(), 20.0, 182.0));
    // 10 мм + 5 модулей по 0,33 мм + 0,5 мм зазора + строка цифр 7,92 пт.
    assert!(fits(upc(true, false), 40.0, 190.0));
    assert!(!fits(upc(true, false), 40.0, 190.1));
    assert!(!fits(upc(true, false), 40.0, 193.5));
}

#[test]
fn act_picture_guard_bars_follow_the_fitted_or_stretched_module() {
    for (width, stretch, last_y) in [
        (28.25, false, 192.75), // 113 × 0,25 мм
        (33.0, false, 192.54),  // 5 × 33 / 113 мм в Typst округляется до 1,460 мм
        (33.9, false, 192.5),   // 113 × 0,30 мм
        (56.5, false, 192.35),  // 113 × 0,33 мм и свободное место
        (56.5, true, 191.5),    // 113 × 0,50 мм
    ] {
        let t = |y| act_band(vec![positioned(upc(false, stretch), 0.0, y, width)]);
        assert_eq!(t(last_y).validate(), Ok(()));
        assert_eq!(
            errs(&t(last_y + 0.1)),
            [pair("blocks.0.columns.1.0.print.picture", "outside")]
        );
        assert!(t(194.0).validate().is_err());
    }
}

#[test]
fn act_picture_caption_digits_and_guards_must_not_cover_a_logo() {
    for (block, width, y) in [
        (captioned_qr(), 20.0, 22.0),
        (upc(false, false), 40.0, 11.6),
        (upc(true, false), 40.0, 13.9),
        (upc(true, true), 56.5, 15.7),
    ] {
        let top = positioned(block, 0.0, 0.0, width);
        let bottom = positioned(logo(10.0, 10.0), 0.0, y, 10.0);
        for pictures in [vec![top.clone(), bottom.clone()], vec![bottom, top]] {
            let t = act_band(pictures);
            assert_eq!(
                errs(&t),
                [pair("blocks.0.columns.1.1.print.picture", "overlap")]
            );
        }
    }
}

#[test]
fn act_flow_offsets_leave_room_for_fixed_graphics() {
    let fits = |mut block: Block, left, before| {
        block.print = Some(BlockPrint {
            left_mm: Some(left),
            before_mm: Some(before),
            ..Default::default()
        });
        let mut t = act_band(vec![]);
        t.blocks = vec![block];
        t.validate().is_ok()
    };
    assert!(fits(logo(100.0, 15.0), 38.5, 189.0));
    assert!(!fits(logo(100.0, 15.0), 70.0, 0.0));
    assert!(!fits(logo(100.0, 15.0), 0.0, 200.0));
    assert!(!fits(upc(false, false), 110.3, 0.0));
    assert!(fits(upc(false, false), 110.25, 192.75));
    assert!(!fits(upc(true, false), 0.0, 190.1));
    // QR сужается до оставшихся 15 мм. Нужны ещё 1,5 мм и одна строка.
    assert!(fits(captioned_qr(), 123.5, 185.5));
    assert!(!fits(captioned_qr(), 123.5, 185.6));
}

#[test]
fn act_flow_before_preserves_the_height_of_spacers_and_unlock_patterns() {
    for (body, height) in [
        (BlockBody::Spacer { mm: 10.0 }, 10.0),
        (
            BlockBody::Pattern {
                size_mm: 20.0,
                align: Align::Left,
            },
            15.0,
        ),
    ] {
        let mut t = act_band(vec![]);
        t.blocks = vec![Block { body, ..spacer() }];
        let print = BlockPrint {
            left_mm: Some(123.5),
            before_mm: Some(204.0 - height),
            ..Default::default()
        };
        t.blocks[0].print = Some(print);
        assert_eq!(t.validate(), Ok(()));
        t.blocks[0].print = Some(BlockPrint {
            before_mm: Some(204.1 - height),
            ..print
        });
        assert!(t.validate().is_err());
    }
}

#[test]
fn act_flow_graphics_respect_parent_offsets_but_preserve_legacy_columns() {
    let mut t = act_band(vec![]);
    let column = |width| columns(vec![vec![logo(width, 15.0)], vec![]]);
    t.blocks = vec![logo(150.0, 15.0), column(100.0)];
    assert_eq!(t.validate(), Ok(()));
    t.blocks = vec![column(65.0)];
    assert_eq!(t.validate(), Ok(()));
    for (right_mm, before_mm) in [(Some(8.0), None), (None, Some(190.0))] {
        t.blocks[0].print = Some(BlockPrint {
            right_mm,
            before_mm,
            ..Default::default()
        });
        assert!(t.validate().is_err());
    }
}

#[test]
fn act_band_margins_bound_absolute_x_in_the_copy() {
    let with_margins = |x| {
        let mut t = act_band(vec![positioned(logo(20.0, 10.0), x, 0.0, 20.0)]);
        let print = t.blocks[0].print.as_mut().unwrap();
        print.left_mm = Some(6.0);
        print.right_mm = Some(3.0);
        t
    };
    assert_eq!(with_margins(115.5).validate(), Ok(()));
    assert_eq!(with_margins(6.0).validate(), Ok(()));
    assert!(with_margins(115.6).validate().is_err());
    assert!(with_margins(5.9).validate().is_err());
}

#[test]
fn act_picture_position_is_not_combined_with_flow_offsets() {
    let mut logo = positioned(logo(20.0, 10.0), 118.5, 194.0, 20.0);
    let print = logo.print.unwrap();
    for shifted in [
        BlockPrint {
            before_mm: Some(0.1),
            ..print
        },
        BlockPrint {
            left_mm: Some(0.1),
            ..print
        },
        BlockPrint {
            right_mm: Some(0.1),
            ..print
        },
    ] {
        logo.print = Some(shifted);
        assert!(act_band(vec![logo.clone()]).validate().is_err());
    }
}

#[test]
fn act_print_vertical_space_is_shared_by_the_offsets_and_line_spacing() {
    let mut t = act_band(vec![]);
    let mut block = text("Две\nстроки".into(), None);
    block.print = Some(BlockPrint {
        before_mm: Some(198.0),
        leading_em: Some(2.0),
        ..Default::default()
    });
    t.blocks = vec![block.clone()];
    assert!(t.validate().is_err());
    block.body = BlockBody::Fields {
        rows: vec![],
        grid: true,
    };
    block.print = Some(BlockPrint {
        before_mm: Some(198.0),
        cell_y_mm: Some(4.0),
        ..Default::default()
    });
    t.blocks = vec![block];
    assert!(t.validate().is_err());
}

#[test]
fn act_picture_overlaps_only_in_shared_copies() {
    let image = |x, y, copies| {
        let mut b = positioned(logo(20.0, 10.0), x, y, 20.0);
        b.copies = copies;
        b
    };
    use CopyFilter::{Both, Client, Service};
    let pair = |a, b| act_band(vec![image(0.0, 0.0, a), image(19.9, 9.9, b)]);
    for (a, b) in [
        (Both, Both),
        (Service, Both),
        (Both, Client),
        (Client, Client),
    ] {
        assert!(pair(a, b).validate().is_err());
    }
    assert_eq!(pair(Service, Client).validate(), Ok(()));
    let mut filtered = pair(Both, Client);
    filtered.blocks[0].copies = Service;
    assert_eq!(filtered.validate(), Ok(()));
    let touching = act_band(vec![
        image(0.0, 0.0, Both),
        image(20.0, 0.0, Both),
        image(0.0, 10.0, Both),
    ]);
    assert_eq!(touching.validate(), Ok(()));
}

#[test]
fn act_band_checks_only_copies_that_can_be_printed() {
    for filter in [CopyFilter::Client, CopyFilter::Service] {
        let mut picture = positioned(logo(20.0, 10.0), 0.0, 0.0, 20.0);
        picture.copies = filter;
        let mut t = act_band(vec![picture.clone(), picture]);
        t.layout = Layout::OnePerPage;
        t.kind = DocumentKind::IssueAct;
        assert_eq!(t.validate(), Ok(()), "{filter:?}");
        t.kind = DocumentKind::IntakeAct;
        // Выбор двух экземпляров при приёме превращает OnePerPage в SheetPerCopy.
        let errors = t.validate().expect_err("рисунки могут встретиться");
        assert_eq!(errors[0].code, "overlap");
        t.kind = DocumentKind::IssueAct;
        if let BlockBody::Columns { columns, .. } = &mut t.blocks[0].body {
            for b in &mut columns[1] {
                b.copies = CopyFilter::Both;
            }
        }
        assert!(t.validate().is_err());
        t.blocks[0].copies = filter;
        assert_eq!(t.validate(), Ok(()));
    }
}
