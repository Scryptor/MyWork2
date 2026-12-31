//! Два экземпляра акта на альбомном листе. Все элементы остаются блоками редактора.

use mw_domain::act_terms::{TERMS_CONSENT, TERMS_HEADING};
use mw_domain::documents::DocumentKind;

use crate::model::{
    Align, Block, BlockBody, BlockPrint, FieldRow, Layout, Margins, PageSetup, PageSize,
    PicturePosition, Template, TermsGroup, TermsPart, TermsPartKind,
};
use crate::standard::{both, intake_rows, issue_rows, payment_rows, row, text};

/// Общая шапка и подписи пяти актов. Наклейки и калибровка сюда не входят.
pub fn landscape_act(kind: DocumentKind) -> Option<Template> {
    use DocumentKind::*;
    let (title, group) = match kind {
        IntakeAct | BlankIntakeAct => ("Акт приёма", TermsGroup::Intake),
        WarrantyIntakeAct => ("Акт приёма по гарантии", TermsGroup::Intake),
        IssueAct => ("Акт выдачи", TermsGroup::Issue),
        WarrantyIssueAct => ("Акт выдачи после гарантийного ремонта", TermsGroup::Issue),
        Sticker | CellSticker | Calibration => return None,
    };
    let mut title = spaced(
        both(BlockBody::Text {
            text: format!("{title} № {{заказ.номер}} от {{документ.дата}}"),
            size_pt: Some(11.0),
            bold: true,
            align: Align::Center,
            frame: true,
            one_line: false,
            numbered: false,
        }),
        1.0,
    );
    // Обводка Typst центрируется на границе блока. Половина 0,6 пт — 0,106 мм.
    title.print.get_or_insert_default().left_mm = Some(0.11);
    title.print.get_or_insert_default().right_mm = Some(0.11);
    let mut blocks = vec![header(kind), title];
    let (fault, terms) = match group {
        TermsGroup::Intake => {
            let mut rows = vec![row(
                "Дата и время приёма",
                "{заказ.дата_приёма} {заказ.время_приёма}",
            )];
            rows.extend(intake_rows(kind == WarrantyIntakeAct, None));
            let inset = if kind == BlankIntakeAct { 1.8 } else { 1.3 };
            blocks.push(table(rows, inset));
            (
                "Неисправность со слов клиента: {заказ.неисправность}",
                "{фирма.договор_приёма}",
            )
        }
        TermsGroup::Issue => {
            let mut rows = vec![
                row("Дата выдачи", "{заказ.дата_выдачи}"),
                row(
                    "Акт приёма",
                    "№ {заказ.номер} от {заказ.дата_приёма} {заказ.время_приёма}",
                ),
            ];
            rows.extend(issue_rows(None));
            blocks.push(table(rows, 0.75));
            let [price, urgency, discount, waiver, prepay, due] = payment_rows("Списано");
            blocks.push(spaced(
                both(BlockBody::Columns {
                    columns: vec![
                        vec![table(vec![price, urgency, discount], 0.75)],
                        vec![table(vec![waiver, prepay, due], 0.75)],
                    ],
                    gap_mm: 2.0,
                }),
                0.9,
            ));
            (
                "Неисправность: {заказ.неисправность}",
                "{фирма.договор_выдачи}",
            )
        }
    };
    let mut signature = spaced(
        both(BlockBody::Signatures {
            left: "Подпись заказчика".into(),
            right: "Подпись исполнителя".into(),
        }),
        0.0,
    );
    signature.print.get_or_insert_default().before_mm = Some(6.5);
    blocks.extend([
        spaced(text(fault, None, false, Align::Left), 1.1),
        terms_part(group, TermsPartKind::Heading, TERMS_HEADING, 8.5),
        terms_part(group, TermsPartKind::Body, terms, 7.0),
        terms_part(group, TermsPartKind::Consent, TERMS_CONSENT, 8.0),
        signature,
    ]);
    Some(Template {
        kind,
        page: PageSetup {
            size: PageSize::A4,
            landscape: true,
            margins_mm: Margins {
                top: 6.0,
                left: 6.0,
                right: 6.0,
                bottom: 0.0,
            },
        },
        layout: Layout::TwoAcross,
        font_size_pt: 8.0,
        blocks,
    })
}

fn spaced(mut block: Block, gap_mm: f32) -> Block {
    block.print = Some(BlockPrint {
        gap_mm: Some(gap_mm),
        leading_em: Some(0.44),
        ..Default::default()
    });
    block
}

fn table(rows: Vec<FieldRow>, inset: f32) -> Block {
    let mut block = spaced(both(BlockBody::Fields { rows, grid: true }), 0.8);
    let print = block.print.get_or_insert_default();
    print.cell_y_mm = Some(inset);
    print.left_mm = Some(0.08);
    print.right_mm = Some(0.08);
    block
}

fn terms_part(group: TermsGroup, part: TermsPartKind, value: &str, size: f32) -> Block {
    let heading = part == TermsPartKind::Heading;
    let body = part == TermsPartKind::Body;
    let mut block = spaced(
        both(BlockBody::Text {
            text: value.into(),
            size_pt: Some(size),
            bold: heading,
            align: Align::Left,
            one_line: false,
            frame: false,
            numbered: body,
        }),
        if body { 0.6 } else { 1.0 },
    );
    let print = block.print.get_or_insert_default();
    print.terms = Some(TermsPart { group, part });
    print.leading_em = Some(0.18);
    print.keep_next = true;
    block
}

fn picture(body: BlockBody, x_mm: f32, width_mm: f32) -> Block {
    let mut block = both(body);
    block.print = Some(BlockPrint {
        picture: Some(PicturePosition {
            x_mm,
            y_mm: 0.0,
            width_mm,
        }),
        ..Default::default()
    });
    block
}

fn header(kind: DocumentKind) -> Block {
    let mut name = spaced(text("{фирма.название}", Some(11.0), true, Align::Left), 1.0);
    name.print.get_or_insert_default().before_mm = Some(0.7);
    let firm = vec![
        name,
        spaced(text("{точка.телефон}", Some(8.5), true, Align::Left), 0.9),
        spaced(text("{точка.адрес}", None, false, Align::Left), 0.9),
        spaced(text("{точка.часы}", None, false, Align::Left), 0.9),
        spaced(
            text("{фирма.реквизиты}", Some(7.0), false, Align::Left),
            0.9,
        ),
        spaced(both(BlockBody::CopyLabel { align: Align::Left }), 0.9),
    ];
    let mut images = vec![picture(
        BlockBody::Logo {
            width_mm: 17.0,
            height_mm: 17.0,
            align: Align::Left,
        },
        0.0,
        17.0,
    )];
    // У пустого бланка нет заказа. Даже невидимый блок занимал бы место
    // при проверке нового положения QR-кода.
    if kind != DocumentKind::BlankIntakeAct {
        images.push(picture(
            BlockBody::Barcode {
                height_mm: 12.0,
                digits: true,
                align: Align::Center,
                fill: false,
                stretch: false,
            },
            78.5,
            40.0,
        ));
    }
    images.push(picture(
        BlockBody::Qr {
            qr_icon: None,
            link: "{ссылка.yandex_maps}".into(),
            size_mm: 17.0,
            caption: String::new(),
            align: Align::Right,
        },
        121.5,
        17.0,
    ));
    let mut block = spaced(
        both(BlockBody::Columns {
            columns: vec![firm, images],
            gap_mm: 2.0,
        }),
        0.8,
    );
    block.print.get_or_insert_default().band = true;
    block
}
