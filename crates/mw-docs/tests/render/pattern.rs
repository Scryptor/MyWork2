//! Рисунок ключа появляется только в выбранном экземпляре пользовательского шаблона.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use mw_docs::model::{Align, Block, BlockBody, CopyFilter, Layout};
use mw_docs::{RenderOptions, block_code, render, sample_data, standard_template, to_typst};
use mw_domain::documents::DocumentKind;

#[test]
fn unlock_pattern_code_made_in_one_copy_layout_stays_off_the_client_copy() {
    let kind = DocumentKind::IntakeAct;
    let both = |body| Block {
        print: None,
        copies: CopyFilter::Both,
        body,
    };
    let pattern = both(BlockBody::Pattern {
        size_mm: 25.0,
        align: Align::Center,
    });
    let note = both(BlockBody::Text {
        text: "Сервис".into(),
        size_pt: None,
        bold: false,
        align: Align::Left,
        one_line: false,
        frame: false,
        numbered: false,
    });
    let columns = both(BlockBody::Columns {
        columns: vec![vec![pattern.clone()], vec![note]],
        gap_mm: 3.0,
    });
    for (block, texts) in [(pattern, 0), (columns, 2)] {
        let mut template = standard_template(kind);
        template.layout = Layout::OnePerPage;
        template.blocks = vec![block];
        let code = block_code(&template, &[0]).expect("блок можно преобразовать");
        template.blocks[0].body = BlockBody::TypstCode { code };
        let mut data = sample_data(kind);
        data.values
            .insert("order.pattern".into(), "1 · 2 · 3 · 6".into());
        let options = RenderOptions::default();
        let single = render(&template, &data, &options).unwrap();
        assert!(
            single
                .text()
                .replace(char::is_whitespace, "")
                .contains("1234")
        );
        template.layout = Layout::SheetPerCopy;
        let pair = render(&template, &data, &options).unwrap();
        let text = pair.text().replace(char::is_whitespace, "");
        assert_eq!(text.matches("1234").count(), 1);
        assert_eq!(text.matches("Сервис").count(), texts);
        let first = pair.png_pages(72).unwrap();
        data.values.insert("order.pattern".into(), String::new());
        let empty = render(&template, &data, &options)
            .unwrap()
            .png_pages(72)
            .unwrap();
        assert_eq!(first.len(), 2);
        assert!(first[0] != empty[0]);
        assert!(first[1] == empty[1]);
    }
}

#[test]
fn pattern_is_numbered_only_in_the_selected_copy_and_only_when_valid() {
    let kind = DocumentKind::IntakeAct;
    let mut template = standard_template(kind);
    let opts = RenderOptions::default();
    assert!(!to_typst(&template, &opts).contains("unlock-pattern(25.000mm"));
    template.layout = Layout::SheetPerCopy;
    template.blocks = vec![Block {
        print: None,
        copies: CopyFilter::Service,
        body: BlockBody::Pattern {
            size_mm: 25.0,
            align: Align::Center,
        },
    }];
    let pages = |pattern: &str| {
        let mut data = sample_data(kind);
        data.values.insert("order.pattern".into(), pattern.into());
        let doc = render(&template, &data, &opts).expect("renders");
        let text = doc.text().replace(char::is_whitespace, "");
        let pages = doc.png_pages(96).unwrap();
        assert_eq!(pages.len(), 2);
        (text, pages)
    };
    let (text, first) = pages("1 · 2 · 3 · 6");
    assert_eq!(text, "1234");
    let (_, second) = pages("1 · 2 · 3 · 9");
    assert!(first[0] != second[0]);
    assert!(first[1] == second[1]);
    let (four_text, four) = pages("4×4 · 1 · 6 · 11 · 16");
    let (five_text, five) = pages("5×5 · 1 · 7 · 13 · 19 · 25");
    assert_eq!(four_text, "1234");
    assert_eq!(five_text, "12345");
    assert!(four[0] != first[0] && four[0] != five[0]);
    assert!(four[1] == first[1] && five[1] == first[1]);
    let all = (1..=25).map(|p| p.to_string()).collect::<Vec<_>>();
    let (text, full) = pages(&format!("5×5 · {}", all.join(" · ")));
    assert_eq!(text, all.join(""));
    assert!(full[1] == first[1]);
    for value in [
        "",
        "1 · 1 · 1 · 2",
        "1 · 2 · 3 · 4 #panic()",
        "4×4 · 1 · 6 · 11 · 17",
        "5×5 · 11 · 12 · 13",
    ] {
        let (text, blank) = pages(value);
        assert!(text.is_empty());
        assert!(blank[0] == blank[1] && blank[0] == first[1]);
    }
}
