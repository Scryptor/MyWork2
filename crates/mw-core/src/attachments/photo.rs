//! Обработка фото: поворот по EXIF, удаление метаданных, уменьшение, миниатюра.

use std::io::Cursor;

use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageError, ImageFormat, ImageReader, Limits};

use super::store::{THUMB_QUALITY, THUMB_SIDE};

/// Длинная сторона фото после обработки, пикселей.
const MAX_SIDE: u32 = 2560;
/// Качество JPEG фото.
const PHOTO_QUALITY: u8 = 85;
/// Больше этого по любой стороне картинку не читаем.
const MAX_DECODE_SIDE: u32 = 12_288;
/// Предел памяти для полного кадра.
pub(super) const MAX_DECODE_ALLOC: u64 = 384 * 1024 * 1024;
// HEIC уменьшается по плиткам в процессе чтения.
const MAX_HEIC_SIDE: u32 = 12_000;
const MAX_HEIC_ALLOC: u64 = 512 * 1024 * 1024;

/// Готовое фото: основной файл и миниатюра.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessedPhoto {
    pub jpeg: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub thumb: Vec<u8>,
}

/// Декодеры крейта image. HEIC читается отдельно.
const PHOTO_FORMATS: [ImageFormat; 5] = [
    ImageFormat::Jpeg,
    ImageFormat::Png,
    ImageFormat::WebP,
    ImageFormat::Gif,
    ImageFormat::Bmp,
];

/// Почему фото не обработано.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhotoError {
    /// Формат узнан, но фото из него не делается (`format` — его имя),
    /// или это не картинка (`format` пуст).
    Unsupported { format: Option<String> },
    /// Картинка узнана, но не читается.
    Broken,
    /// Картинка слишком большая.
    TooLarge,
}

/// Сигнатуры HEIC: основной бренд `ftyp` (байты 8..12) из семейства HEIC. Общие бренды HEIF
/// `mif1`/`msf1` не в счёт сами по себе — их ставит и AVIF; но с совместимым брендом
/// `heic`/`heix` (так пишут некоторые камеры) это HEIC.
fn is_heic(bytes: &[u8]) -> bool {
    const MAJOR: [&[u8]; 5] = [b"heic", b"heix", b"hevc", b"heim", b"heis"];
    const COMPATIBLE: [&[u8]; 2] = [b"heic", b"heix"];
    if bytes.get(4..8) != Some(b"ftyp") {
        return false;
    }
    let Some(major) = bytes.get(8..12) else {
        return false;
    };
    if MAJOR.contains(&major) {
        return true;
    }
    if major != b"mif1" && major != b"msf1" {
        return false;
    }
    // Совместимые бренды: с байта 16 до конца блока `ftyp` (но не дальше начала данных).
    let size = bytes
        .get(0..4)
        .and_then(|b| <[u8; 4]>::try_from(b).ok())
        .map_or(0, |b| u32::from_be_bytes(b) as usize);
    let end = size.clamp(16, 256).min(bytes.len());
    bytes
        .get(16..end)
        .is_some_and(|brands| brands.chunks_exact(4).any(|b| COMPATIBLE.contains(&b)))
}

fn encode_jpeg(img: &DynamicImage, quality: u8) -> Result<Vec<u8>, PhotoError> {
    let rgb = img.to_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
        .encode_image(&rgb)
        .map_err(|_| PhotoError::Broken)?;
    Ok(out)
}

/// Накладывает прозрачность на белый фон.
fn flatten(img: DynamicImage) -> DynamicImage {
    if !img.color().has_alpha() {
        return img;
    }
    let mut rgba = img.into_rgba8();
    for p in rgba.pixels_mut() {
        let a = u32::from(p.0[3]);
        for c in &mut p.0[..3] {
            let v = (u32::from(*c) * a + 255 * (255 - a)) / 255;
            *c = u8::try_from(v).unwrap_or(255);
        }
        p.0[3] = 255;
    }
    DynamicImage::ImageRgba8(rgba)
}

fn map_error(e: &ImageError) -> PhotoError {
    match e {
        ImageError::Limits(_) => PhotoError::TooLarge,
        _ => PhotoError::Broken,
    }
}

/// Декодируем основное фото, не встроенную миниатюру. Heifer применяет поворот
/// и отражение контейнера, переводит цвета в sRGB. Повторный поворот по EXIF не нужен.
fn decode_heic(bytes: &[u8]) -> Result<DynamicImage, PhotoError> {
    let info = heifer::read_info(bytes).map_err(|_| PhotoError::Broken)?;
    if info.width.max(info.height) > MAX_HEIC_SIDE {
        return Err(PhotoError::TooLarge);
    }
    // Фото iPhone состоят из плиток. Уменьшаем их при чтении, чтобы даже для
    // 48 Мп хранить только результат и буферы одной плитки.
    let decode = heifer::Options::new()
        .with_max_threads(1)
        .with_max_memory_bytes(MAX_HEIC_ALLOC)
        .with_fallback_to_coded_color(true);
    let options = heifer::PreviewOptions::new(MAX_SIDE, MAX_SIDE)
        .with_max_canvas_pixels(u64::from(MAX_HEIC_SIDE).pow(2))
        .with_decode_options(decode);
    let image = heifer::decode_preview_rgba8(bytes, &options).map_err(|_| PhotoError::Broken)?;
    let pixels = image::RgbaImage::from_raw(image.width, image.height, image.data)
        .ok_or(PhotoError::Broken)?;
    Ok(flatten(DynamicImage::ImageRgba8(pixels)))
}

/// Читаем кадр на белом фоне. Поворот можно применить после уменьшения.
fn decode_unrotated(bytes: &[u8]) -> Result<(DynamicImage, Orientation), PhotoError> {
    if is_heic(bytes) {
        return Ok((decode_heic(bytes)?, Orientation::NoTransforms));
    }
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| PhotoError::Broken)?;
    match reader.format() {
        None => return Err(PhotoError::Unsupported { format: None }),
        Some(f) if !PHOTO_FORMATS.contains(&f) => {
            return Err(PhotoError::Unsupported {
                format: Some(format!("{f:?}").to_lowercase()),
            });
        }
        Some(_) => {}
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DECODE_SIDE);
    limits.max_image_height = Some(MAX_DECODE_SIDE);
    limits.max_alloc = Some(MAX_DECODE_ALLOC);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|e| map_error(&e))?;
    // В отличие от ImageReader::decode, into_decoder не резервирует память кадра.
    if decoder.total_bytes() > MAX_DECODE_ALLOC {
        return Err(PhotoError::TooLarge);
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let img = DynamicImage::from_decoder(decoder).map_err(|e| map_error(&e))?;
    Ok((flatten(img), orientation))
}

fn decode_photo(bytes: &[u8]) -> Result<DynamicImage, PhotoError> {
    let (mut img, orientation) = decode_unrotated(bytes)?;
    img.apply_orientation(orientation);
    Ok(img)
}

/// Приводит картинку к JPEG: длинная сторона не больше 2560 px,
/// метаданных в выходе нет; плюс миниатюра 320 px.
pub fn process_photo(bytes: &[u8]) -> Result<ProcessedPhoto, PhotoError> {
    let (mut img, orientation) = decode_unrotated(bytes)?;
    let side = img.width().max(img.height());
    if side > 2 * MAX_SIDE {
        img = img.thumbnail(MAX_SIDE, MAX_SIDE);
    } else if side > MAX_SIDE {
        img = img.resize(MAX_SIDE, MAX_SIDE, FilterType::Triangle);
    }
    img.apply_orientation(orientation);
    let jpeg = encode_jpeg(&img, PHOTO_QUALITY)?;
    let thumb_img = if img.width().max(img.height()) > THUMB_SIDE {
        img.resize(THUMB_SIDE, THUMB_SIDE, FilterType::Triangle)
    } else {
        img.clone()
    };
    Ok(ProcessedPhoto {
        jpeg,
        width: img.width(),
        height: img.height(),
        thumb: encode_jpeg(&thumb_img, THUMB_QUALITY)?,
    })
}

/// Размер вложения не больше, байт.
pub const MAX_ATTACHMENT_BYTES: usize = 25 * 1024 * 1024;

const IMAGE_EXTENSIONS: [&str; 8] = ["jpg", "jpeg", "png", "webp", "gif", "bmp", "heic", "heif"];

/// Вложение, готовое к записи на диск.
pub(crate) struct Prepared {
    pub photo: bool,
    pub name: String,
    pub ext: String,
    pub content_type: String,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub main: Vec<u8>,
    pub thumb: Option<Vec<u8>>,
}

fn upload_error(code: &'static str, text: &'static str) -> crate::CoreError {
    crate::CoreError::Validation(vec![mw_domain::validation::FieldError::with_message(
        "file", code, text,
    )])
}

fn base_name(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or("").trim()
}

fn clean_name(name: &str) -> String {
    let base = base_name(name);
    if base.is_empty() {
        "файл".to_owned()
    } else {
        base.chars().take(200).collect()
    }
}

/// Расширение из имени: строчные, 1–8 латинских букв и цифр; иначе пусто.
fn extension_of(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e.to_lowercase())
        .filter(|e| (1..=8).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or_default()
}

/// Имя обработанного фото: то же, но с расширением `.jpg` (файл теперь JPEG).
fn jpeg_name(name: &str) -> String {
    let stem = match name.rsplit_once('.') {
        Some((stem, _)) if !extension_of(name).is_empty() && !stem.is_empty() => stem,
        _ => name,
    };
    let stem: String = stem.chars().take(196).collect();
    format!("{stem}.jpg")
}

/// Файл клиента может быть прошивкой или схемой, даже когда его сигнатура похожа на фото.
/// Сохраняем исходные байты, скачивание — всегда как файл.
pub(super) fn prepare_original(name: &str, bytes: Vec<u8>) -> Result<Prepared, crate::CoreError> {
    check_size(&bytes)?;
    let name = base_name(name);
    if matches!(name, "" | "." | "..")
        || name.chars().count() > 255
        || name.chars().any(char::is_control)
    {
        return Err(upload_error("invalid", "Недопустимое имя файла"));
    }
    Ok(Prepared {
        photo: false,
        ext: extension_of(name),
        name: name.to_owned(),
        content_type: "application/octet-stream".into(),
        width: None,
        height: None,
        main: bytes,
        thumb: None,
    })
}

fn check_size(bytes: &[u8]) -> Result<(), crate::CoreError> {
    if bytes.len() > MAX_ATTACHMENT_BYTES {
        return Err(upload_error("too_large", "Файл больше 25 МБ"));
    }
    Ok(())
}

/// Поддерживаемые картинки становятся фото. Повреждённый HEIC отклоняем даже
/// без расширения, как и нечитаемые байты под именем картинки.
pub(crate) fn prepare_upload(name: &str, bytes: Vec<u8>) -> Result<Prepared, crate::CoreError> {
    check_size(&bytes)?;
    let name = clean_name(name);
    let ext = extension_of(&name);
    match process_photo(&bytes) {
        Ok(p) => Ok(Prepared {
            photo: true,
            name: jpeg_name(&name),
            ext: "jpg".into(),
            content_type: "image/jpeg".into(),
            width: i32::try_from(p.width).ok(),
            height: i32::try_from(p.height).ok(),
            main: p.jpeg,
            thumb: Some(p.thumb),
        }),
        Err(e) if IMAGE_EXTENSIONS.contains(&ext.as_str()) || is_heic(&bytes) => Err(match e {
            PhotoError::TooLarge => upload_error("too_large", "Картинка слишком большая"),
            _ => upload_error("broken", "Не удалось прочитать картинку"),
        }),
        // Не картинка, картинка другого формата (TIFF, AVIF…) или байты, лишь похожие на картинку
        // («BM…» в тексте): файл как есть.
        Err(_) => {
            let content_type = mime_guess::from_path(&name)
                .first()
                .map_or_else(|| "application/octet-stream".to_owned(), |m| m.to_string());
            Ok(Prepared {
                photo: false,
                name,
                ext,
                content_type,
                width: None,
                height: None,
                main: bytes,
                thumb: None,
            })
        }
    }
}

/// Координаты относятся к фото после поворота по EXIF. В PDF уходят только
/// выбранные пиксели, восстановить остальное из файла документа нельзя.
pub(crate) fn checklist_crop(
    path: &std::path::Path,
    crop: &crate::ChecklistPhoto,
) -> Result<String, crate::CoreError> {
    use percent_encoding::{NON_ALPHANUMERIC, percent_encode};
    use std::io::Read;
    let failure = || {
        upload_error(
            "invalid",
            "Не удалось прочитать фото чек-листа. Проверьте вложения заказа",
        )
    };
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| {
            f.take(MAX_ATTACHMENT_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|_| failure())?;
    check_size(&bytes)?;
    let image = decode_photo(&bytes).map_err(|_| failure())?;
    let axis = |pixels: u32, from: f64, size: f64| {
        let start = ((from * f64::from(pixels)).round() as u32).min(pixels - 1);
        let end = (((from + size) * f64::from(pixels)).round() as u32).clamp(start + 1, pixels);
        (start, end - start)
    };
    let (x, width) = axis(image.width(), crop.x, crop.width);
    let (y, height) = axis(image.height(), crop.y, crop.height);
    let mut detail = image.crop_imm(x, y, width, height);
    // На листе шириной 186 мм — около 165 dpi.
    if width.max(height) > 1200 {
        detail = detail.thumbnail(1200, 1200);
    }
    // Передаём в data.json одну строку вместо массива чисел, который движок
    // раскладывал бы по отдельному значению на каждый байт всех фотографий.
    // В SVG попадают только размеры и закодированные байты повторно сжатого JPEG.
    let jpeg = encode_jpeg(&detail, PHOTO_QUALITY).map_err(|_| failure())?;
    let (w, h) = (detail.width(), detail.height());
    let data = percent_encode(&jpeg, NON_ALPHANUMERIC);
    Ok(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{w}" height="{h}"><image width="{w}" height="{h}" xlink:href="data:image/jpeg,{data}"/></svg>"#
    ))
}
