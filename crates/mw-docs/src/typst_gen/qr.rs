//! The QR blocks of a document: the name of each code's file and the files themselves. The link
//! and its values go only into the files; the markup knows a code by its name.

use std::collections::{BTreeMap, BTreeSet};

use super::{RenderOptions, page::CopyRole};
use crate::DocsError;
use crate::fields::{LEGACY_LINKS, LINK_KEY_PREFIX};
use crate::model::{Block, BlockBody, Layout, QR_ICON_NONE, Template};
use crate::qr::{icon_svg, qr_svg};

use super::text::{Piece, pieces};

/// SVG не содержит белых полей. Для размещения соседей освобождаем тот же
/// зазор, который ставим перед подписью. Под уже выведенной подписью он не нужен.
pub(super) fn quiet_zone(body: &BlockBody, width_mm: f64) -> (f64, f64) {
    let BlockBody::Qr {
        size_mm, caption, ..
    } = body
    else {
        return (0.0, 0.0);
    };
    let border = crate::model::qr_caption_gap_mm(f64::from(*size_mm).min(width_mm));
    (
        border,
        if caption.trim().is_empty() {
            border
        } else {
            0.0
        },
    )
}

/// Простая подстановка ссылки фирмы без своего оформления использует общий файл, например
/// `qr-link.telegram.svg`. Для местного выбора и составной ссылки берём путь к блоку
/// в шаблоне, включая колонки, например `qr-block-2-0-1.svg`.
pub(super) fn qr_name(link: &str, path: &[usize], icon: Option<&str>) -> String {
    let mut links = Vec::new();
    let mut other = icon.is_some_and(|s| !s.is_empty());
    for piece in pieces(link, true) {
        match piece {
            Piece::Link(key) => links.push(key),
            Piece::Field(_) => other = true,
            Piece::Text(t) => other |= !t.trim().is_empty(),
            Piece::Break => {}
        }
    }
    match links.as_slice() {
        [key] if !other => key.clone(),
        _ => {
            let at: Vec<String> = path.iter().map(usize::to_string).collect();
            format!("block-{}", at.join("-"))
        }
    }
}

/// `link` with the `values` substituted and the spaces at its ends trimmed. `None` when a substitution
/// in it is empty (half a link is worse than none) or nothing is left.
pub(super) fn link_value(link: &str, values: &BTreeMap<String, String>) -> Option<String> {
    let mut out = String::new();
    for piece in pieces(link, true) {
        match &piece {
            Piece::Text(text) => out.push_str(text),
            Piece::Field(_) | Piece::Link(_) => {
                let value = values
                    .get(piece.key().unwrap_or_default())
                    .map_or("", String::as_str);
                if value.trim().is_empty() {
                    return None;
                }
                out.push_str(value);
            }
            Piece::Break => out.push('\n'),
        }
    }
    let out = out.trim();
    (!out.is_empty()).then(|| out.to_owned())
}

/// Виртуальные файлы по порядку блоков. Для Typst добавляем и ссылки фирмы.
/// Пустую ссылку или слишком длинный обычный QR пропускаем как раньше.
/// Если не получилось добавить значок, сообщаем об этом при построении.
pub(super) fn qr_files(
    template: &Template,
    values: &BTreeMap<String, String>,
    opts: &RenderOptions,
    link_icons: &BTreeMap<String, String>,
) -> Result<Vec<(String, String)>, DocsError> {
    let mut links = Vec::new();
    let copies: &[_] = match opts.layout(template) {
        Layout::OnePerPage => &[CopyRole::single(opts)],
        _ => &[CopyRole::Service, CopyRole::Client],
    };
    qr_links(&template.blocks, &[], copies, link_icons, &mut links);
    let mut names = BTreeSet::new();
    let mut files = Vec::new();
    for QrLink { name, link, icon } in links {
        if !names.insert(name.clone()) {
            continue;
        }
        let Some(value) = link_value(link, values) else {
            continue;
        };
        if let Some(svg) = svg_for(&value, icon)? {
            files.push((name, svg));
        }
    }
    // The author's code reads the firm's links by their keys, whatever blocks there are. Code made
    // before the list of links asks `data.qr` for the old names `firm.*` too: the three old links
    // get their file under both names.
    if template.has_code() {
        for (key, value) in values {
            let value = value.trim();
            if !key.starts_with(LINK_KEY_PREFIX) || value.is_empty() || names.contains(key) {
                continue;
            }
            if let Some(svg) = svg_for(value, link_icons.get(key).map(String::as_str))? {
                files.push((key.clone(), svg));
            }
        }
        for legacy in LEGACY_LINKS {
            let link_key = format!("{LINK_KEY_PREFIX}{}", legacy.id);
            let svg = files
                .iter()
                .find(|(name, _)| *name == link_key)
                .map(|(_, svg)| svg.clone());
            if let Some(svg) = svg.filter(|_| !names.contains(legacy.key)) {
                files.push((legacy.key.to_owned(), svg));
            }
        }
    }
    Ok(files)
}

fn svg_for(value: &str, icon: Option<&str>) -> Result<Option<String>, DocsError> {
    let icon = icon.filter(|s| *s != QR_ICON_NONE).unwrap_or_default();
    match mw_qr::Icon::parse(icon).map_err(|_| DocsError::QrIcon)? {
        Some(icon) => icon_svg(value, &icon).map(Some),
        None => Ok(qr_svg(value)),
    }
}

struct QrLink<'a> {
    name: String,
    link: &'a str,
    icon: Option<&'a str>,
}

fn qr_links<'a>(
    blocks: &'a [Block],
    path: &[usize],
    copies: &[CopyRole],
    link_icons: &'a BTreeMap<String, String>,
    out: &mut Vec<QrLink<'a>>,
) {
    for (i, block) in blocks.iter().enumerate() {
        let at = [path, &[i]].concat();
        match &block.body {
            BlockBody::Qr { link, qr_icon, .. } => {
                let local = qr_icon.as_deref().filter(|s| !s.is_empty());
                let name = qr_name(link, &at, local);
                let icon = local.or_else(|| link_icons.get(&name).map(String::as_str));
                // Обычные файлы доступны авторскому Typst. Пропускаем значок,
                // которого нет ни в одном печатаемом экземпляре.
                if icon.is_some() && !copies.iter().any(|role| role.shows(block.copies)) {
                    continue;
                }
                out.push(QrLink { name, link, icon });
            }
            BlockBody::Columns { columns, .. } => {
                let visible: Vec<_> = copies
                    .iter()
                    .copied()
                    .filter(|role| role.shows(block.copies))
                    .collect();
                for (c, column) in columns.iter().enumerate() {
                    qr_links(
                        column,
                        &[at.as_slice(), &[c]].concat(),
                        &visible,
                        link_icons,
                        out,
                    );
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Align, CopyFilter};
    use crate::standard::standard_template;
    use mw_domain::documents::DocumentKind;

    fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn qr(link: &str) -> Block {
        Block {
            print: None,
            copies: CopyFilter::Both,
            body: BlockBody::Qr {
                qr_icon: None,
                link: link.to_owned(),
                size_mm: 20.0,
                caption: String::new(),
                align: Align::Center,
            },
        }
    }

    #[test]
    fn a_firm_link_alone_is_named_by_its_key() {
        let qr_name = |link: &str, path: &[usize]| super::qr_name(link, path, None);
        assert_eq!(qr_name("{фирма.телеграм}", &[3]), "link.telegram");
        assert_eq!(qr_name("{ссылка.telegram}", &[3]), "link.telegram");
        assert_eq!(qr_name("  {Фирма.Гугл_Карты}\n", &[3]), "link.google_maps");
        assert_eq!(
            qr_name("{фирма.яндекс_карты}", &[2, 0, 1]),
            "link.yandex_maps"
        );
        assert_eq!(qr_name("{ссылка.link_gone}", &[0]), "link.link_gone");
        // Anything else is named by the block.
        assert_eq!(qr_name("{фирма.телеграм}?x=1", &[3]), "block-3");
        assert_eq!(qr_name("{фирма.телеграм}{фирма.телеграм}", &[3]), "block-3");
        assert_eq!(qr_name("{фирма.телефон}", &[2, 0, 1]), "block-2-0-1");
        assert_eq!(qr_name("https://example.com", &[0]), "block-0");
        assert_eq!(qr_name("", &[0]), "block-0");
    }

    #[test]
    fn link_value_substitutes_and_trims() {
        let v = values(&[
            ("order.number", "1234"),
            ("link.telegram", " https://t.me/x "),
            ("order.color", "  "),
        ]);
        let value = |link| link_value(link, &v);
        assert_eq!(
            value(" https://example.com/o/{заказ.номер} ").as_deref(),
            Some("https://example.com/o/1234")
        );
        assert_eq!(value("{фирма.телеграм}").as_deref(), Some("https://t.me/x"));
        assert_eq!(value("a\nb").as_deref(), Some("a\nb"));
        assert_eq!(value("{нет}").as_deref(), Some("{нет}"));
        // An empty substitution, or nothing at all, is no link.
        assert_eq!(value("https://example.com/{заказ.цвет}"), None);
        assert_eq!(value("https://example.com/{клиент.фио}"), None);
        assert_eq!(value(" \n "), None);
        assert_eq!(value(""), None);
    }

    #[test]
    fn overrides_do_not_replace_a_shared_qr_or_its_legacy_name() {
        let link = "{ссылка.telegram}";
        let local = |icon: &str| {
            let mut block = qr(link);
            if let BlockBody::Qr { qr_icon, .. } = &mut block.body {
                *qr_icon = Some(icon.into());
            }
            block
        };
        let mut t = standard_template(DocumentKind::IntakeAct);
        t.blocks = vec![
            local("max"),
            local(QR_ICON_NONE),
            qr(link),
            qr("{фирма.телеграм}"),
            Block {
                print: None,
                copies: CopyFilter::Both,
                body: BlockBody::TypstCode {
                    code: String::new(),
                },
            },
        ];
        let url = "https://t.me/x";
        let links = values(&[("link.telegram", url)]);
        let icons = values(&[("link.telegram", "telegram")]);
        let files: BTreeMap<_, _> = qr_files(&t, &links, &RenderOptions::default(), &icons)
            .expect("четыре файла")
            .into_iter()
            .collect();
        assert_eq!(files.len(), 4);
        assert_eq!(files["link.telegram"], files["firm.telegram"]);
        let svg = |id| icon_svg(url, &mw_qr::Icon::parse(id).unwrap().unwrap()).unwrap();
        assert_eq!(files["link.telegram"], svg("telegram"));
        assert_eq!(files["block-0"], svg("max"));
        assert_eq!(files["block-1"], qr_svg(url).unwrap());
        t.blocks = vec![Block {
            print: None,
            copies: CopyFilter::Service,
            body: BlockBody::Columns {
                columns: vec![vec![qr(link)], vec![local("max")]],
                gap_mm: 2.0,
            },
        }];
        let opts = RenderOptions {
            intake_copies: Some(crate::IntakeCopies::Client),
            ..Default::default()
        };
        assert!(qr_files(&t, &links, &opts, &icons).unwrap().is_empty());
    }

    #[test]
    fn one_file_per_name_and_none_without_a_link() {
        let mut t = standard_template(DocumentKind::IntakeAct);
        t.blocks = vec![
            qr("{фирма.телеграм}"),
            qr("https://example.com/{заказ.номер}"),
            qr("{фирма.яндекс_карты}"),
            Block {
                print: None,
                copies: CopyFilter::Both,
                body: BlockBody::Columns {
                    columns: vec![vec![qr(" {фирма.телеграм} ")], vec![qr("свой")]],
                    gap_mm: 2.0,
                },
            },
        ];
        let v = values(&[("link.telegram", "https://t.me/x"), ("order.number", "")]);
        let files = qr_files(&t, &v, &RenderOptions::default(), &BTreeMap::new()).expect("files");
        let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["link.telegram", "block-3-1-0"]);
        assert_eq!(files[0].1, qr_svg("https://t.me/x").expect("fits"));
        assert_eq!(files[1].1, qr_svg("свой").expect("fits"));
        // A link that does not fit a QR code gets no file.
        t.blocks = vec![qr("{фирма.сведения}")];
        let long = "a".repeat(3000);
        assert!(
            qr_files(
                &t,
                &values(&[("firm.details", &long)]),
                &RenderOptions::default(),
                &BTreeMap::new(),
            )
            .expect("files")
            .is_empty()
        );
    }
}
