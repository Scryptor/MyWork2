//! QR со значком в середине. Для документа проверяем сетку с цветным
//! рисунком, для термопечати — уже округлённый одноцветный растр.

use base64::{Engine, engine::general_purpose::STANDARD};
use image::{GrayImage, ImageFormat, Luma, Rgb, RgbImage, imageops};
use qrcode::{Color, EcLevel, QrCode, Version, bits::Bits};
use std::{io::Cursor, sync::Arc};

#[cfg(test)]
mod tests;

const MAX_BYTES: usize = 48 * 1024;
pub const MAX_DATA_BYTES: usize = 1273;
pub const INVALID: &str = "Выберите значок или загрузите видимый PNG до 96 × 96 точек и 48 КиБ";
pub const TOO_SMALL: &str = "Слишком мелкий QR-код. Увеличьте область или уберите значок";
pub const UNREADABLE: &str =
    "Не удалось проверить QR-код со значком. Уберите значок или сократите данные";

/// Один сегмент байтов UTF-8. Автовыбор режима может принять пары байтов
/// кириллицы за японские иероглифы. Версия 40 в режиме H вмещает 1273 байта.
pub fn icon_code(text: &str) -> Result<QrCode, &'static str> {
    if text.len() > MAX_DATA_BYTES {
        return Err(UNREADABLE);
    }
    // В версии 1 подложка задела бы угловые маркеры и синхродорожки.
    (2..=40)
        .find_map(|v| {
            let mut bits = Bits::new(Version::Normal(v));
            bits.push_byte_data(text.as_bytes()).ok()?;
            bits.push_terminator(EcLevel::H).ok()?;
            QrCode::with_bits(bits, EcLevel::H).ok()
        })
        .ok_or(UNREADABLE)
}

/// Непрозрачный квадрат на белом фоне без исходных метаданных.
/// В серии один рисунок на все этикетки.
#[derive(Clone, Debug)]
pub struct Icon(Arc<RgbImage>);

impl Icon {
    pub fn parse(value: &str) -> Result<Option<Self>, &'static str> {
        let custom;
        let bytes: &[u8] = match value {
            "" => return Ok(None),
            "vk" => include_bytes!("icons/vk.png"),
            "telegram" => include_bytes!("icons/telegram.png"),
            "max" => include_bytes!("icons/max.png"),
            "whatsapp" => include_bytes!("icons/whatsapp.png"),
            "yandex_maps" => include_bytes!("icons/yandex_maps.png"),
            "2gis" => include_bytes!("icons/2gis.png"),
            _ => {
                let data = value.strip_prefix("png:").ok_or(INVALID)?;
                if data.len() > MAX_BYTES.div_ceil(3) * 4 {
                    return Err(INVALID);
                }
                custom = STANDARD.decode(data).map_err(|_| INVALID)?;
                &custom
            }
        };
        let image = decode_png(bytes).ok_or(INVALID)?;
        Ok(Some(Self(Arc::new(image))))
    }

    /// SVG содержит только созданный заново PNG. Ссылка и исходная строка
    /// со значком ни в разметку, ни в имена файлов не попадают.
    pub fn svg(&self, code: &QrCode, text: &str) -> Result<String, &'static str> {
        let width = code.width();
        let (start, side) = backing(width);
        let at = start + 1;
        let icon = side - 2;
        let sample = imageops::resize(
            &imageops::grayscale(self.0.as_ref()),
            icon as u32,
            icon as u32,
            imageops::FilterType::Triangle,
        );
        let inside = start..start + side;
        let picture = at..at + icon;
        verify(text, width, |x, y| {
            if picture.contains(&x) && picture.contains(&y) {
                sample[((x - at) as u32, (y - at) as u32)][0] < 128
            } else if inside.contains(&x) && inside.contains(&y) {
                false
            } else {
                code[(x, y)] == Color::Dark
            }
        })?;
        let mut png = Cursor::new(Vec::new());
        self.0
            .write_to(&mut png, ImageFormat::Png)
            .map_err(|_| UNREADABLE)?;
        let data = STANDARD.encode(png.into_inner());
        Ok(format!(
            r#"<rect x="{start}" y="{start}" width="{side}" height="{side}" fill="white"/><image xmlns:xlink="http://www.w3.org/1999/xlink" x="{at}" y="{at}" width="{icon}" height="{icon}" xlink:href="data:image/png;base64,{data}"/>"#
        ))
    }

    /// `image` включает по четыре свободных модуля с каждой стороны.
    pub fn draw_thermal(
        &self,
        image: &mut GrayImage,
        text: &str,
        module: u32,
    ) -> Result<(), &'static str> {
        if module < 3 {
            return Err(TOO_SMALL);
        }
        let width = (image.width() / module).checked_sub(8).ok_or(UNREADABLE)?;
        if !(25..=177).contains(&width) || image.height() != image.width() {
            return Err(UNREADABLE);
        }
        let (start, side) = backing(width as usize);
        let at = (4 + start as u32) * module;
        let area = side as u32 * module;
        let size = area - 2 * module;
        let mut mono = imageops::resize(
            &imageops::grayscale(self.0.as_ref()),
            size,
            size,
            imageops::FilterType::Triangle,
        );
        for pixel in mono.iter_mut() {
            *pixel = if *pixel < 170 { 0 } else { 255 };
        }
        if !mono.contains(&0) {
            return Err(
                "Значок слишком светлый для термопечати. Выберите более тёмный или уберите значок",
            );
        }
        for y in at..at + area {
            for x in at..at + area {
                image[(x, y)] = Luma([255]);
            }
        }
        let offset = i64::from(at + module);
        imageops::replace(image, &mono, offset, offset);
        let center = |i: usize| (4 + i as u32) * module + module / 2;
        verify(text, width as usize, |x, y| {
            image[(center(x), center(y))][0] == 0
        })
    }
}

/// Пять модулей под рисунок и белое поле в один модуль с каждой стороны.
/// При большем рисунке сканер может принять его за маркер в углу кода.
fn backing(width: usize) -> (usize, usize) {
    const SIDE: usize = 7;
    ((width - SIDE) / 2, SIDE)
}

/// Сетка уже известна. Декодируем её после наложения значка, не разыскивая
/// повторно угловые маркеры на каждой странице большой серии.
fn verify(
    text: &str,
    width: usize,
    dark: impl Fn(usize, usize) -> bool,
) -> Result<(), &'static str> {
    let grid = rqrr::Grid::new(rqrr::SimpleGrid::from_func(width, dark));
    let (meta, decoded) = grid.decode().map_err(|_| UNREADABLE)?;
    if meta.ecc_level == 2 && decoded == text {
        Ok(())
    } else {
        Err(UNREADABLE)
    }
}

fn decode_png(bytes: &[u8]) -> Option<RgbImage> {
    if bytes.len() > MAX_BYTES {
        return None;
    }
    let mut source = Cursor::new(bytes);
    let mut decoder = png::Decoder::new_with_limits(&mut source, png::Limits { bytes: 512 * 1024 });
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_ignore_text_chunk(true);
    decoder.ignore_checksums(false);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let info = decoder.read_header_info().ok()?;
    let (w, h) = (info.width, info.height);
    let side = w.max(h);
    if side > 96 {
        return None;
    }
    let mut reader = decoder.read_info().ok()?;
    if reader.info().animation_control.is_some() {
        return None;
    }
    let mut raw = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut raw).ok()?;
    reader.finish().ok()?;
    // finish() останавливается на IEND. После последнего блока файла данных быть не должно.
    if source.position() != bytes.len() as u64 {
        return None;
    }
    let mut square = RgbImage::from_pixel(side, side, Rgb([255; 3]));
    for (i, pixel) in raw.chunks_exact(frame.color_type.samples()).enumerate() {
        let (rgb, alpha) = match *pixel {
            [g] => ([g; 3], 255),
            [g, a] => ([g; 3], a),
            [r, g, b] => ([r, g, b], 255),
            [r, g, b, a] => ([r, g, b], a),
            _ => return None,
        };
        let on_white =
            rgb.map(|c| 255 - ((u16::from(255 - c) * u16::from(alpha) + 127) / 255) as u8);
        square[((side - w) / 2 + i as u32 % w, (side - h) / 2 + i as u32 / w)] = Rgb(on_white);
    }
    square.iter().any(|&c| c != 255).then_some(square)
}
