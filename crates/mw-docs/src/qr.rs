//! Векторная сетка QR и необязательный значок. Свободные поля оставляет документ.

use std::fmt::Write;

use qrcode::bits::Bits;
use qrcode::{Color, EcLevel, QrCode, Version};
use typst::layout::{Frame, FrameItem, Transform};
use typst::visualize::ImageKind;

/// The most bytes a symbol holds as one byte-mode segment at level M: the capacity of version 40.
/// A longer text fits no version, and is not tried on all 40.
const MAX_BYTES: usize = 2331;

/// Отличает наши коды в готовой вёрстке от штрихкодов и произвольных SVG в своём Typst-коде.
const QR_SVG_PREFIX: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" id="mw-qr" "#;

/// Порог предупреждения. На мелкой сетке дробные границы модулей особенно чувствительны
/// к округлению принтером. Сам размер кода и данные оставляем как выбрал автор.
const DOTS_PER_MODULE: f64 = 3.0;

/// SVG of `text` as a QR code of error correction level M: one unit per module (`viewBox="0 0 n n"`,
/// `n` the side of the symbol in modules), no quiet zone, one `<path>` of the runs of dark modules
/// row by row. `None` when the text does not fit a QR code.
///
/// The UTF-8 bytes of the text are one byte-mode segment, without an ECI designator, in the smallest
/// version that holds them. Not the automatic choice of modes: it takes byte pairs that look like
/// Shift-JIS for Kanji, and a Cyrillic letter followed by another often does (the second byte of
/// А–П and с–я is 0x81–0x9F, the next letter starts with 0xD0 or 0xD1); phones read such a segment
/// as Japanese characters.
pub(crate) fn qr_svg(text: &str) -> Option<String> {
    if text.len() > MAX_BYTES {
        return None;
    }
    let code = (1..=40).find_map(|version| byte_mode(text.as_bytes(), version))?;
    Some(svg(&code, ""))
}

pub(crate) fn icon_svg(text: &str, icon: &mw_qr::Icon) -> Result<String, crate::DocsError> {
    let code = mw_qr::icon_code(text).map_err(|_| crate::DocsError::QrIcon)?;
    let overlay = icon
        .svg(&code, text)
        .map_err(|_| crate::DocsError::QrIcon)?;
    Ok(svg(&code, &overlay))
}

fn svg(code: &QrCode, overlay: &str) -> String {
    let n = code.width();
    let mut path = String::new();
    for (y, row) in code.to_colors().chunks(n).enumerate() {
        let mut x = 0;
        while x < n {
            let run = row[x..].iter().take_while(|c| **c == Color::Dark).count();
            if run > 0 {
                let _ = write!(path, "M{x} {y}h{run}v1h-{run}z");
            }
            x += run.max(1);
        }
    }
    format!(
        "{QR_SVG_PREFIX}viewBox=\"0 0 {n} {n}\" \
         shape-rendering=\"crispEdges\"><path d=\"{path}\"/>{overlay}</svg>"
    )
}

/// Самая большая из рекомендаций для слишком мелких кодов. Один файл может стоять в
/// нескольких колонках с разной шириной или быть уменьшен в своём Typst-коде.
pub(crate) fn recommended_size_mm(frame: &Frame, dpi: u32) -> Option<u16> {
    fn visit(frame: &Frame, transform: Transform, dpi: u32) -> Option<u16> {
        frame
            .items()
            .filter_map(|(_, item)| match item {
                FrameItem::Group(group) => {
                    visit(&group.frame, transform.pre_concat(group.transform), dpi)
                }
                FrameItem::Image(image, size, _) => {
                    let ImageKind::Svg(svg) = image.kind() else {
                        return None;
                    };
                    if !svg.data().as_slice().starts_with(QR_SVG_PREFIX.as_bytes()) {
                        return None;
                    }
                    // В исходном SVG одна единица на модуль, без полей. Длины обеих осей
                    // вёрстки учитывают масштаб, в том числе у повёрнутого рисунка.
                    let width = size.x.to_mm() * transform.sx.get().hypot(transform.ky.get());
                    let height = size.y.to_mm() * transform.kx.get().hypot(transform.sy.get());
                    let needed = svg.width() * DOTS_PER_MODULE * 25.4 / f64::from(dpi);
                    (width.min(height) < needed).then(|| needed.ceil() as u16)
                }
                _ => None,
            })
            .max()
    }
    visit(frame, Transform::identity(), dpi)
}

/// `data` as one byte-mode segment in a symbol of `version`; `None` when it does not fit.
fn byte_mode(data: &[u8], version: i16) -> Option<QrCode> {
    let mut bits = Bits::new(Version::Normal(version));
    bits.push_byte_data(data).ok()?;
    bits.push_terminator(EcLevel::M).ok()?;
    QrCode::with_bits(bits, EcLevel::M).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TELEGRAM: &str = "https://t.me/example_service";

    /// The side of `svg` in modules and its dark modules, row by row, read back from its path.
    fn modules(svg: &str) -> (usize, Vec<bool>) {
        let view = svg.split("viewBox=\"0 0 ").nth(1).expect("viewBox");
        let (n, _) = view.split_once(' ').expect("side");
        let n: usize = n.parse().expect("number");
        let d = svg.split(" d=\"").nth(1).expect("path");
        let (d, _) = d.split_once('"').expect("end of path");
        let mut dark = vec![false; n * n];
        for run in d.split_terminator('z') {
            // `M{x} {y}h{len}v1h-{len}`: one row high.
            let run = run.strip_prefix('M').expect("move");
            let (x, run) = run.split_once(' ').expect("x");
            let (y, run) = run.split_once('h').expect("y");
            let (len, run) = run.split_once("v1h-").expect("len");
            assert_eq!(run, len);
            let (x, y, len): (usize, usize, usize) = (
                x.parse().expect("x"),
                y.parse().expect("y"),
                len.parse().expect("len"),
            );
            for cell in &mut dark[y * n + x..y * n + x + len] {
                assert!(!*cell, "runs overlap");
                *cell = true;
            }
        }
        (n, dark)
    }

    /// Every code found in the modules of `svg`, drawn 4 pixels per module with a quiet zone of 4
    /// modules.
    fn decode(svg: &str) -> Vec<String> {
        const SCALE: usize = 4;
        const QUIET: usize = 4;
        let (n, dark) = modules(svg);
        let side = (n + 2 * QUIET) * SCALE;
        let mut image = rqrr::PreparedImage::prepare_from_greyscale(side, side, |x, y| {
            let (x, y) = (x / SCALE, y / SCALE);
            let inside = (QUIET..QUIET + n).contains(&x) && (QUIET..QUIET + n).contains(&y);
            if inside && dark[(y - QUIET) * n + x - QUIET] {
                0
            } else {
                255
            }
        });
        image
            .detect_grids()
            .iter()
            .map(|grid| grid.decode().expect("decodes").1)
            .collect()
    }

    /// Cyrillic whose UTF-8 bytes look like Shift-JIS pairs (capitals А–П, small с–я).
    const KANJI_LOOKALIKES: [&str; 3] = [
        "https://example.com/o/ИВАНОВ",
        "https://example.com/?q=стыдсчёттуфхцчшщъыьэюя",
        "https://example.com/?q=ДЕВАЙС ПОДМЕНА",
    ];

    /// `text` as one byte-mode segment in a symbol of `version` (level M), built here on its own;
    /// `None` when it does not fit.
    fn byte_symbol(text: &str, version: i16) -> Option<QrCode> {
        let mut bits = Bits::new(Version::Normal(version));
        bits.push_byte_data(text.as_bytes()).ok()?;
        bits.push_terminator(EcLevel::M).ok()?;
        QrCode::with_bits(bits, EcLevel::M).ok()
    }

    fn dark(code: &QrCode) -> Vec<bool> {
        code.to_colors().iter().map(|c| *c == Color::Dark).collect()
    }

    #[test]
    fn svg_draws_the_modules_of_the_symbol() {
        let svg = qr_svg(TELEGRAM).expect("fits");
        let (n, modules_drawn) = modules(&svg);
        assert_eq!((n - 21) % 4, 0, "{n}");
        assert!(svg.contains(&format!("viewBox=\"0 0 {n} {n}\"")), "{svg}");
        assert!(svg.contains("shape-rendering=\"crispEdges\""));
        assert_eq!(svg.matches("<path").count(), 1);
        let version = i16::try_from((n - 17) / 4).expect("version");
        let code = byte_symbol(TELEGRAM, version).expect("fits");
        assert_eq!(code.width(), n);
        assert_eq!(modules_drawn, dark(&code));
    }

    /// Every text is one byte-mode segment in the smallest symbol that holds it: no Kanji segment,
    /// which phones would read as Shift-JIS, and no other mode either.
    #[test]
    fn every_text_is_one_byte_segment() {
        let digits = "https://example.com/o/12345678901234567890";
        let other: Vec<&str> = [TELEGRAM, digits]
            .into_iter()
            .chain(KANJI_LOOKALIKES)
            .filter(|text| {
                let (n, modules_drawn) = modules(&qr_svg(text).expect("fits"));
                let version = i16::try_from((n - 17) / 4).expect("version");
                let smallest = version == 1 || byte_symbol(text, version - 1).is_none();
                byte_symbol(text, version).map(|code| dark(&code)) != Some(modules_drawn)
                    || !smallest
            })
            .collect();
        assert!(other.is_empty(), "not one byte segment: {other:?}");
    }

    #[test]
    fn svg_reads_back_as_the_text() {
        for text in [
            "",
            TELEGRAM,
            "https://t.me/сервис_пример",
            "https://yandex.ru/maps/?text=Энск",
        ]
        .into_iter()
        .chain(KANJI_LOOKALIKES)
        {
            assert_eq!(decode(&qr_svg(text).expect("fits")), [text]);
        }
    }

    /// [`MAX_BYTES`] is what the largest symbol holds: a byte more fits no version.
    #[test]
    fn largest_symbol_holds_max_bytes() {
        let fits = "a".repeat(MAX_BYTES);
        assert!(byte_symbol(&fits, 40).is_some());
        assert!(byte_symbol(&format!("{fits}a"), 40).is_none());
        let (n, _) = modules(&qr_svg(&fits).expect("fits"));
        assert_eq!(n, 177);
        assert!(qr_svg(&format!("{fits}a")).is_none());
        assert!(qr_svg(&"a".repeat(3000)).is_none());
        // Bytes, not characters: a Cyrillic letter is two.
        assert!(qr_svg(&"я".repeat(MAX_BYTES / 2)).is_some());
        assert!(qr_svg(&"я".repeat(MAX_BYTES / 2 + 1)).is_none());
    }
}
