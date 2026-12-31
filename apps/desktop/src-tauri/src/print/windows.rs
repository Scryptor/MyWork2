//! Печать в Windows через GDI: страницы PNG от сервера (растр в разрешении принтера) — в физический размер листа.
//!
//! Для наклейки запрашивается её формат. При отказе драйвера и для актов берётся лист принтера. Альбомная страница (акты «два
//! рядом» на A4) на книжном листе, как и книжная на альбомном, поворачивается на 90° против часовой стрелки: иначе
//! правая половина ушла бы за край. Поворот — только когда страница не ложится на лист как есть: наклейка на рулоне
//! печатается без него.
//!
//! Чистые расчёты (поворот и место страницы на листе, границы, строки DIB) — здесь и под тестами на всех системах;
//! вызовы winspool и GDI — в модуле `gdi`, только в Windows. Каждый блок `unsafe` там — с обоснованием `SAFETY:`,
//! каждый дескриптор (контекст принтера, задание) освобождает страж при `drop`, и при ошибке тоже.

use super::{MAX_DOCUMENT_BYTES, decode_base64};
use std::ops::RangeInclusive;

#[cfg(windows)]
pub(super) use gdi::{check_label_media, print_labels, print_pages, printer_dpi, printers};

/// Разрешение страниц — те же границы, что у растра документа на сервере (`mw-core`).
const DPI: RangeInclusive<u32> = 72..=600;
/// Сторона листа, мм: от маленькой наклейки до A3 с запасом.
const SHEET_MM: RangeInclusive<f32> = 15.0..=500.0;
/// Запас на округление размера страницы при растре, точек.
const SLACK_PX: u32 = 2;
/// Запас на округление физического размера листа у драйвера, мм: страница ложится на лист как есть.
const FIT_SLACK_MM: f64 = 1.0;
const MM_PER_INCH: f64 = 25.4;

/// Растр квадратный: для разных разрешений по осям берём меньшее, чтобы не терять
/// узкие штрихи при сжатии. Если разрешение неизвестно, остаётся прежняя сетка акта.
fn raster_dpi(x: i32, y: i32) -> u32 {
    match u32::try_from(x.min(y)) {
        Ok(dpi) if dpi >= *DPI.start() => dpi.min(*DPI.end()),
        _ => 300,
    }
}

/// В DEVMODE размеры идут в десятых долях миллиметра. Повторять можно лишь
/// открытие контекста до начала печати: одно задание не должно уйти в очередь дважды.
fn open_for_sheet<T>(
    label: bool,
    width: f32,
    height: f32,
    mut open: impl FnMut(Option<(i16, i16)>) -> Result<T, String>,
) -> Result<T, String> {
    if label {
        super::check_media(Some((width, height)))?;
        let tenths = |mm: f32| (mm * 10.0).round() as i16;
        if let Ok(dc) = open(Some((tenths(width), tenths(height)))) {
            return Ok(dc);
        }
        tracing::warn!("Драйвер отклонил размер наклейки, используются настройки принтера");
    }
    open(None)
}

/// Если драйвер принимает размер только из своих настроек, можно открыть
/// ту же очередь без переопределения. До StartDoc проверяем фактический лист.
fn open_roll<T>(
    printer: &str,
    (width, height): (f32, f32),
    mut open: impl FnMut(&str, Option<(i16, i16)>) -> Result<(T, Sheet), String>,
) -> Result<(T, Sheet), String> {
    let tenths = |mm: f32| (mm * 10.0).round() as i16;
    let size = (tenths(width), tenths(height));
    let matching = |(dc, sheet): (T, Sheet)| {
        let (w, h) = if needs_rotation(width, height, &sheet) {
            (height, width)
        } else {
            (width, height)
        };
        let fits = |size: f32, dots: i32, dpi: i32| {
            dpi > 0
                && (f64::from(size) - f64::from(dots) * MM_PER_INCH / f64::from(dpi)).abs()
                    <= FIT_SLACK_MM
        };
        if fits(w, sheet.width, sheet.dpi_x) && fits(h, sheet.height, sheet.dpi_y) {
            Ok((dc, sheet))
        } else {
            Err(format!(
                "Выберите в драйвере принтера «{printer}» рулон {width} × {height} мм"
            ))
        }
    };
    open(printer, Some(size))
        .and_then(matching)
        .or_else(|_| open(printer, None).and_then(matching))
}

/// Лист в контексте принтера по `GetDeviceCaps`, в точках: разрешение (`LOGPIXELSX/Y`), поля области печати
/// (`PHYSICALOFFSETX/Y`) и физический размер (`PHYSICALWIDTH/HEIGHT`).
#[derive(Debug, Clone, Copy)]
pub(super) struct Sheet {
    pub(super) dpi_x: i32,
    pub(super) dpi_y: i32,
    pub(super) offset_x: i32,
    pub(super) offset_y: i32,
    pub(super) width: i32,
    pub(super) height: i32,
}

/// Поворачивать ли страницу `width_mm` × `height_mm` на листе `sheet`: да, если она не ложится на него как есть
/// (с запасом [`FIT_SLACK_MM`]), а ориентации у них разные — альбомная на книжном или книжная на альбомном. Лист
/// сравнивается в мм: разрешение по осям бывает разным. Принтер не сообщил лист или разрешение — без поворота.
pub(super) fn needs_rotation(width_mm: f32, height_mm: f32, sheet: &Sheet) -> bool {
    if sheet.dpi_x <= 0 || sheet.dpi_y <= 0 || sheet.width <= 0 || sheet.height <= 0 {
        return false;
    }
    let mm = |dots: i32, dpi: i32| f64::from(dots) * MM_PER_INCH / f64::from(dpi);
    let (sheet_w, sheet_h) = (mm(sheet.width, sheet.dpi_x), mm(sheet.height, sheet.dpi_y));
    let (w, h) = (f64::from(width_mm), f64::from(height_mm));
    let fits = w <= sheet_w + FIT_SLACK_MM && h <= sheet_h + FIT_SLACK_MM;
    !fits && ((w > h && sheet_w < sheet_h) || (w < h && sheet_w > sheet_h))
}

/// Как страница ложится на лист: повёрнута ли она ([`needs_rotation`]) и куда рисуется ([`target_rect`]); у
/// повёрнутой ширина и высота меняются местами.
pub(super) fn placement(
    width_mm: f32,
    height_mm: f32,
    sheet: &Sheet,
) -> (bool, (i32, i32, i32, i32)) {
    let turned = needs_rotation(width_mm, height_mm, sheet);
    let (across, down) = if turned {
        (height_mm, width_mm)
    } else {
        (width_mm, height_mm)
    };
    let rect = target_rect(
        across,
        down,
        sheet.dpi_x,
        sheet.dpi_y,
        sheet.offset_x,
        sheet.offset_y,
    );
    (turned, rect)
}

/// Где на листе рисуется страница, в точках принтера: `(x, y, ширина, высота)`. Начало координат контекста
/// принтера — угол области печати, а она отстоит от края листа на `PHYSICALOFFSETX/Y` (`offset_x/y`): страница
/// сдвигается на них назад, чтобы её угол пришёлся на угол листа. Размер — физический: мм → дюймы → точки
/// принтера по `LOGPIXELSX/Y` (`dpi_x/y`). Что за краем области печати, GDI обрезает.
pub(super) fn target_rect(
    width_mm: f32,
    height_mm: f32,
    dpi_x: i32,
    dpi_y: i32,
    offset_x: i32,
    offset_y: i32,
) -> (i32, i32, i32, i32) {
    let dots = |mm: f32, dpi: i32| (f64::from(mm) * f64::from(dpi) / MM_PER_INCH).round() as i32;
    (
        -offset_x,
        -offset_y,
        dots(width_mm, dpi_x),
        dots(height_mm, dpi_y),
    )
}

/// Лист и разрешение в границах; наибольший размер картинки страницы в точках — лист в `dpi` с запасом на
/// округление. Больше — не страница этого листа; заодно это предел памяти: картинку больше (по заголовку PNG)
/// декодер не раскрывает.
pub(super) fn page_limits(width_mm: f32, height_mm: f32, dpi: u32) -> Result<(u32, u32), String> {
    if !(SHEET_MM.contains(&width_mm) && SHEET_MM.contains(&height_mm)) {
        return Err(format!(
            "Размер листа должен быть от {} до {} мм",
            SHEET_MM.start(),
            SHEET_MM.end()
        ));
    }
    if !DPI.contains(&dpi) {
        return Err(format!(
            "Разрешение должно быть от {} до {} точек на дюйм",
            DPI.start(),
            DPI.end()
        ));
    }
    let pixels = |mm: f32| (f64::from(mm) * f64::from(dpi) / MM_PER_INCH).ceil() as u32 + SLACK_PX;
    Ok((pixels(width_mm), pixels(height_mm)))
}

/// Страницы PNG из base64: все вместе не больше [`MAX_DOCUMENT_BYTES`].
pub(super) fn decode_pages(pages: &[String]) -> Result<Vec<Vec<u8>>, String> {
    if pages.is_empty() {
        return Err("Нет страниц для печати".to_string());
    }
    let mut left = MAX_DOCUMENT_BYTES;
    pages
        .iter()
        .map(|page| {
            let bytes = decode_base64(page, left)?;
            left -= bytes.len();
            Ok(bytes)
        })
        .collect()
}

/// Текст ошибки шага с текстом Windows, если она его дала. GDI ставит код ошибки не всегда: без него (код 0) —
/// только `what`, неизменный текст, который называет шаг.
pub(super) fn with_windows_text(what: &str, windows: Option<&str>) -> String {
    match windows.map(str::trim) {
        Some(text) if !text.is_empty() => format!("{what}: {text}"),
        _ => what.to_string(),
    }
}

/// Строки 24-битного DIB из RGBA (`width` точек в строке): синий, зелёный, красный; строка дополнена нулями до
/// кратной 4 байтам длины; порядок строк — как в картинке (DIB сверху вниз). Прозрачное ложится на белый лист.
pub(super) fn dib_rows(rgba: &[u8], width: usize) -> Vec<u8> {
    if width == 0 {
        return Vec::new();
    }
    let stride = (width * 3).next_multiple_of(4);
    let rows = rgba.len() / (width * 4);
    let mut out = Vec::with_capacity(stride * rows);
    for row in rgba.chunks_exact(width * 4) {
        for pixel in row.chunks_exact(4) {
            out.extend(bgr_on_white(pixel));
        }
        out.resize(out.len() + stride - width * 3, 0);
    }
    out
}

/// Строки DIB той же картинки, повёрнутой на 90° против часовой стрелки (верх страницы — у левого края листа):
/// строк столько, сколько точек в строке картинки, а в строке — столько точек, сколько у неё строк. Первая строка —
/// правый столбец картинки сверху вниз, последняя — левый.
pub(super) fn dib_rows_turned(rgba: &[u8], width: usize) -> Vec<u8> {
    if width == 0 {
        return Vec::new();
    }
    let height = rgba.len() / (width * 4);
    let stride = (height * 3).next_multiple_of(4);
    let mut out = Vec::with_capacity(stride * width);
    for column in (0..width).rev() {
        for row in 0..height {
            let at = (row * width + column) * 4;
            out.extend(bgr_on_white(&rgba[at..at + 4]));
        }
        out.resize(out.len() + stride - height * 3, 0);
    }
    out
}

/// Раскрываем только текущую этикетку. Сначала учитываем оси физического листа,
/// затем раскладываем точки по строкам DIB, не захватывая дополнение до байта.
fn label_dib(page: &super::thermal::system::Page, turned: bool) -> (Vec<u8>, usize, usize) {
    let (width, height) = if turned {
        (page.height, page.width)
    } else {
        (page.width, page.height)
    };
    let stride = (width * 3).next_multiple_of(4);
    let mut bits = vec![0; height * stride];
    for (y, row) in page.bits.chunks_exact(page.width.div_ceil(8)).enumerate() {
        for x in 0..page.width {
            if row[x / 8] & (0x80 >> (x % 8)) == 0 {
                let offset = if turned {
                    (page.width - x - 1) * stride + y * 3
                } else {
                    y * stride + x * 3
                };
                bits[offset..offset + 3].fill(255);
            }
        }
    }
    (bits, width, height)
}

/// Точка RGBA как синий, зелёный, красный на белом листе.
fn bgr_on_white(pixel: &[u8]) -> [u8; 3] {
    let alpha = u32::from(pixel[3]);
    let on_white =
        |channel: u8| ((u32::from(channel) * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
    [on_white(pixel[2]), on_white(pixel[1]), on_white(pixel[0])]
}

#[cfg(windows)]
#[allow(
    unsafe_code,
    reason = "вызовы winspool и GDI; у каждого блока — обоснование SAFETY"
)]
#[deny(clippy::undocumented_unsafe_blocks)]
mod gdi {
    use super::super::{
        PrintColor, PrinterInfo, check_copies, known_printer, thermal::system::Batch,
    };
    use super::{
        Sheet, decode_pages, dib_rows, dib_rows_turned, label_dib, open_for_sheet, open_roll,
        page_limits, placement, raster_dpi, with_windows_text,
    };
    use ::windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, SetLastError, WIN32_ERROR};
    use ::windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, COLORONCOLOR, CreateDCW, DEVMODE_FIELD_FLAGS,
        DEVMODEW, DIB_RGB_COLORS, DM_COLOR, DM_COPIES, DM_FORMNAME, DM_IN_BUFFER, DM_OUT_BUFFER,
        DM_PAPERLENGTH, DM_PAPERSIZE, DM_PAPERWIDTH, DM_SCALE, DMCOLOR_COLOR, DMCOLOR_MONOCHROME,
        DeleteDC, GDI_ERROR, GET_DEVICE_CAPS_INDEX, GetDeviceCaps, HDC, LOGPIXELSX, LOGPIXELSY,
        PHYSICALHEIGHT, PHYSICALOFFSETX, PHYSICALOFFSETY, PHYSICALWIDTH, SRCCOPY,
        SetStretchBltMode, StretchDIBits,
    };
    use ::windows::Win32::Graphics::Printing::{
        ClosePrinter, DocumentPropertiesW, EnumPrintersW, GetDefaultPrinterW, OpenPrinterW,
        PRINTER_ENUM_CONNECTIONS, PRINTER_ENUM_LOCAL, PRINTER_HANDLE, PRINTER_INFO_4W,
    };
    use ::windows::Win32::Storage::Xps::{
        AbortDoc, DOCINFOW, EndDoc, EndPage, StartDocW, StartPage,
    };
    use ::windows::core::{Error, PCWSTR, PWSTR, w};
    use std::io::Cursor;
    use std::mem::{size_of, size_of_val};

    /// Название задания в очереди печати.
    const JOB_TITLE: &str = "MyWork";
    /// Сколько раз перечисление принтеров пробует буфер: между вызовами принтеры могут добавиться.
    const ENUM_TRIES: usize = 4;

    /// Принтеры этого компьютера: свои и подключённые сетевые.
    pub(crate) fn printers() -> Result<Vec<PrinterInfo>, String> {
        let names = printer_names()?;
        let default = default_printer();
        Ok(names
            .into_iter()
            .map(|name| PrinterInfo {
                is_default: default.as_deref() == Some(name.as_str()),
                name,
            })
            .collect())
    }

    /// Открываем только выбранный принтер, без запуска задания и опроса остальных драйверов.
    pub(crate) fn printer_dpi(printer: &str) -> Result<u32, String> {
        known_printer(printer, &printers()?)?;
        let dc = PrinterDc::open(printer, None)?;
        Ok(raster_dpi(dc.caps(LOGPIXELSX), dc.caps(LOGPIXELSY)))
    }

    /// Печатает страницы PNG: сначала проверки (копии, лист, страницы, принтер), затем задание GDI. Копии идут
    /// подряд за каждой страницей (как `lp -n` без `collate`): в памяти — одна раскрытая страница.
    pub(crate) fn print_pages(
        printer: &str,
        pages_base64: &[String],
        dpi: u32,
        (width_mm, height_mm): (f32, f32),
        copies: u32,
        label: bool,
        color: Option<PrintColor>,
    ) -> Result<(), String> {
        check_copies(copies)?;
        let max = page_limits(width_mm, height_mm, dpi)?;
        let pages = decode_pages(pages_base64)?;
        // Заголовки всех страниц — до начала задания: испорченная страница не оставит половину документа.
        for page in &pages {
            png_reader(page, max)
                .into_dimensions()
                .map_err(page_error)?;
        }
        known_printer(printer, &printers()?)?;

        let dc = open_for_sheet(label, width_mm, height_mm, |size| {
            PrinterDc::open(
                printer,
                size.map(JobMode::Sticker)
                    .or_else(|| color.map(JobMode::Document)),
            )
        })?;
        let sheet = dc.sheet()?;
        let (turned, rect) = placement(width_mm, height_mm, &sheet);
        dc.sharp_stretching();
        // Задание — после контекста: при выходе (и при ошибке) сначала `AbortDoc`, потом `DeleteDC`.
        let job = PrintJob::start(&dc)?;
        for page in &pages {
            let dib = Dib::decode(page, max, turned)?;
            for _ in 0..copies {
                job.page(&dib, rect)?;
            }
        }
        job.finish()
    }

    fn roll_context(printer: &str, media: (f32, f32)) -> Result<(PrinterDc, Sheet), String> {
        open_roll(printer, media, |name, size| {
            let dc = PrinterDc::open(name, Some(JobMode::Roll(size)))?;
            let sheet = dc.sheet()?;
            Ok((dc, sheet))
        })
    }

    /// Проверяем настройки до разрешения сервера. Задание в Windows не создаём.
    pub(crate) fn check_label_media(printer: &str, media: (f32, f32)) -> Result<(), String> {
        roll_context(printer, media).map(drop)
    }

    /// Одно задание на серию. Настройки могли измениться после разрешения
    /// сервера, поэтому проверяем и контекст, который получит StartDoc.
    pub(crate) fn print_labels(printer: &str, batch: &Batch<'_>) -> Result<(), String> {
        let (width, height) = batch.media;
        let (dc, sheet) = roll_context(printer, batch.media)?;
        let (turned, rect) = placement(width, height, &sheet);
        dc.sharp_stretching();
        let job = PrintJob::start(&dc)?;
        for page in batch.pages() {
            let (bits, w, h) = label_dib(&page, turned);
            let dib = Dib::from_rows(bits, w as i32, h as i32);
            for _ in 0..batch.copies {
                job.page(&dib, rect)?;
            }
        }
        job.finish()
    }

    /// Имена принтеров (`EnumPrintersW`, уровень 4 — только имена, без опроса принтеров).
    fn printer_names() -> Result<Vec<String>, String> {
        let flags = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
        // Слова u64: буфер выровнен для `PRINTER_INFO_4W` (в ней указатели) и строк UTF-16 за ней.
        let mut words: Vec<u64> = Vec::new();
        for _ in 0..ENUM_TRIES {
            let (mut needed, mut returned) = (0u32, 0u32);
            let bytes = as_bytes_mut(&mut words);
            let buffer = if bytes.is_empty() { None } else { Some(bytes) };
            clear_last_error();
            // SAFETY: `buffer` — живой срез (или его нет), его длину функция получает вместе с ним; `needed` и
            // `returned` — указатели на живые локальные переменные; имя сервера — пустое (этот компьютер).
            let listed = unsafe {
                EnumPrintersW(flags, PCWSTR::null(), 4, buffer, &mut needed, &mut returned)
            };
            match listed {
                Ok(()) => return Ok(read_names(&words, returned)),
                Err(e)
                    if e.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult()
                        && needed as usize > size_of_val(words.as_slice()) =>
                {
                    words = vec![0; (needed as usize).div_ceil(size_of::<u64>())];
                }
                Err(e) => {
                    return Err(with_windows_text(
                        "Не удалось получить список принтеров",
                        windows_text(&e).as_deref(),
                    ));
                }
            }
        }
        Err("Не удалось получить список принтеров: список менялся во время чтения".to_string())
    }

    /// Те же слова как байты — буфер для `EnumPrintersW`.
    fn as_bytes_mut(words: &mut [u64]) -> &mut [u8] {
        let len = size_of_val(words);
        // SAFETY: у u8 нет недопустимых значений и выравнивание 1; срез покрывает ровно память тех же слов и
        // заимствует их исключительно на то же время, что и `words`.
        unsafe { std::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), len) }
    }

    /// Имена из буфера `EnumPrintersW`: в начале — `count` структур `PRINTER_INFO_4W`, их строки — дальше в нём же.
    fn read_names(words: &[u64], count: u32) -> Vec<String> {
        let fits = size_of_val(words) / size_of::<PRINTER_INFO_4W>();
        let infos = words.as_ptr().cast::<PRINTER_INFO_4W>();
        (0..(count as usize).min(fits))
            .filter_map(|i| {
                // SAFETY: `i` < `fits`: структура целиком внутри буфера; буфер выровнен на 8 (слова u64) — как и
                // `PRINTER_INFO_4W`; её записала `EnumPrintersW`.
                let info = unsafe { infos.add(i).read() };
                if info.pPrinterName.is_null() {
                    return None;
                }
                // SAFETY: `pPrinterName` указывает на строку с нулём на конце в том же буфере, а он жив (`words`).
                unsafe { info.pPrinterName.to_string() }.ok()
            })
            .collect()
    }

    /// Принтер по умолчанию; нет его — `None`.
    fn default_printer() -> Option<String> {
        let mut len = 0u32;
        // SAFETY: без буфера функция только пишет нужную длину (в символах, с нулём) в живую переменную `len`.
        let _ = unsafe { GetDefaultPrinterW(None, &mut len) };
        if len == 0 {
            return None;
        }
        let mut name = vec![0u16; len as usize];
        // SAFETY: буфер `name` на `len` символов жив до конца вызова; функция пишет не больше `len` символов с нулём.
        let found = unsafe { GetDefaultPrinterW(Some(PWSTR(name.as_mut_ptr())), &mut len) };
        if !found.as_bool() {
            return None;
        }
        let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        String::from_utf16(&name[..end]).ok()
    }

    /// Сбрасывает код последней ошибки потока перед проверяемым вызовом: GDI ставит его не всегда, и без сброса
    /// в тексте ошибки оказался бы код прошлого вызова.
    fn clear_last_error() {
        // SAFETY: функция только записывает код последней ошибки текущего потока.
        unsafe { SetLastError(WIN32_ERROR(0)) };
    }

    /// Текст ошибки Windows; для кода 0 (ошибки нет) — `None`.
    fn windows_text(error: &Error) -> Option<String> {
        (!error.code().is_ok()).then(|| error.message())
    }

    /// Ошибка шага печати с текстом последней ошибки Windows (если она есть); вызывать сразу после шага, перед
    /// которым был [`clear_last_error`].
    fn print_error(step: &str) -> String {
        with_windows_text(
            &format!("Ошибка печати: {step}"),
            windows_text(&Error::from_thread()).as_deref(),
        )
    }

    fn page_error(error: image::ImageError) -> String {
        match error {
            image::ImageError::Limits(_) => "Страница для печати больше листа".to_string(),
            _ => "Страница для печати повреждена".to_string(),
        }
    }

    /// Чтение PNG не больше `max` точек по сторонам.
    fn png_reader(png: &[u8], max: (u32, u32)) -> image::ImageReader<Cursor<&[u8]>> {
        let mut reader = image::ImageReader::with_format(Cursor::new(png), image::ImageFormat::Png);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(max.0);
        limits.max_image_height = Some(max.1);
        reader.limits(limits);
        reader
    }

    /// Дескриптор спулера нужен лишь на время согласования формата с драйвером.
    struct Printer(PRINTER_HANDLE);

    impl Drop for Printer {
        fn drop(&mut self) {
            // SAFETY: дескриптор получен успешным OpenPrinterW, закрывается здесь ровно один раз.
            let _ = unsafe { ClosePrinter(self.0) };
        }
    }

    enum JobMode {
        Document(PrintColor),
        Sticker((i16, i16)),
        Roll(Option<(i16, i16)>),
    }

    /// Копии раскладывает сама программа. Масштаб уже учтён при построении DIB.
    fn set_roll_options(mode: &mut DEVMODEW) -> DEVMODE_FIELD_FLAGS {
        let required = mode.dmFields & (DM_COPIES | DM_SCALE);
        if required.contains(DM_COPIES) {
            mode.Anonymous1.Anonymous1.dmCopies = 1;
        }
        if required.contains(DM_SCALE) {
            mode.Anonymous1.Anonymous1.dmScale = 100;
        }
        required
    }

    fn roll_options_match(mode: &DEVMODEW, required: DEVMODE_FIELD_FLAGS) -> bool {
        // SAFETY: У DEVMODEW, возвращённого принтером, активны поля печати.
        let paper = unsafe { &mode.Anonymous1.Anonymous1 };
        mode.dmFields.contains(required)
            && (!mode.dmFields.contains(DM_COPIES) || paper.dmCopies == 1)
            && (!mode.dmFields.contains(DM_SCALE) || paper.dmScale == 100)
    }

    /// Настройки текущего задания, включая закрытые данные драйвера за открытой частью DEVMODEW.
    /// DM_IN_BUFFER | DM_OUT_BUFFER только согласует изменения, настройки принтера не сохраняются.
    fn job_mode(name: PCWSTR, job: JobMode) -> Result<Vec<DEVMODEW>, String> {
        const ID_OK: i32 = 1;
        let (size, color, roll) = match job {
            JobMode::Document(color) => (None, Some(color), false),
            JobMode::Sticker(size) => (Some(size), None, false),
            JobMode::Roll(size) => (size, None, true),
        };
        let refused = || {
            if color.is_some() {
                "Драйвер не принял режим цвета. Проверьте поддержку цветности или выберите настройки драйвера".to_owned()
            } else {
                "Драйвер не принял размер наклейки. Проверьте формат бумаги в настройках принтера"
                    .to_owned()
            }
        };
        let mut handle = PRINTER_HANDLE::default();
        // SAFETY: имя принтера с нулём живо до возврата в PrinterDc::open, handle доступен для записи.
        unsafe { OpenPrinterW(name, &mut handle, None) }.map_err(|_| refused())?;
        let printer = Printer(handle);
        // SAFETY: открытый принтер, имя живо, запрос размера без указателей на буферы.
        let required = unsafe { DocumentPropertiesW(None, printer.0, name, None, None, 0) };
        let bytes = usize::try_from(required).map_err(|_| refused())?;
        // Оба размера (открытая и закрытая части) описаны u16 в заголовке.
        if !(size_of::<DEVMODEW>()..=2 * usize::from(u16::MAX)).contains(&bytes) {
            return Err(refused());
        }
        let mut buffer = vec![DEVMODEW::default(); bytes.div_ceil(size_of::<DEVMODEW>())];
        let fits = |mode: &DEVMODEW| {
            let public = usize::from(mode.dmSize);
            public >= size_of::<DEVMODEW>() && public + usize::from(mode.dmDriverExtra) <= bytes
        };
        // SAFETY: выровненный буфер не короче required, входных параметров нет, принтер открыт.
        let read = unsafe {
            DocumentPropertiesW(
                None,
                printer.0,
                name,
                Some(buffer.as_mut_ptr()),
                None,
                DM_OUT_BUFFER.0,
            )
        };
        let mode = &mut buffer[0];
        if read != ID_OK || !fits(mode) {
            return Err(refused());
        }
        if let Some((width, height)) = size {
            mode.dmFields &= !(DM_PAPERSIZE | DM_FORMNAME);
            mode.dmFields |= DM_PAPERWIDTH | DM_PAPERLENGTH;
            mode.dmFormName.fill(0);
            // SAFETY: DEVMODEW получен для принтера, поэтому активны поля принтера в объединении.
            let paper = unsafe { &mut mode.Anonymous1.Anonymous1 };
            paper.dmPaperSize = 0;
            paper.dmPaperWidth = width;
            paper.dmPaperLength = height;
        }
        let requested = color.map(|color| match color {
            PrintColor::Color => DMCOLOR_COLOR,
            PrintColor::Monochrome => DMCOLOR_MONOCHROME,
        });
        if let Some(value) = requested {
            mode.dmFields |= DM_COLOR;
            mode.dmColor = value;
        }
        let roll_fields = roll.then(|| set_roll_options(mode));
        let ptr = buffer.as_mut_ptr();
        // SAFETY: тот же живой буфер с полными настройками драйвера и проверенной длиной
        // передаётся на вход и выход DocumentPropertiesW без Rust-ссылок на его содержимое.
        let merged = unsafe {
            DocumentPropertiesW(
                None,
                printer.0,
                name,
                Some(ptr),
                Some(ptr),
                (DM_IN_BUFFER | DM_OUT_BUFFER).0,
            )
        };
        if merged != ID_OK
            || !fits(&buffer[0])
            || roll_fields.is_some_and(|fields| !roll_options_match(&buffer[0], fields))
            || requested.is_some_and(|value| {
                !buffer[0].dmFields.contains(DM_COLOR) || buffer[0].dmColor != value
            })
        {
            return Err(refused());
        }
        Ok(buffer)
    }

    /// Контекст принтера; `DeleteDC` — при `drop`, на любом пути.
    struct PrinterDc(HDC);

    impl PrinterDc {
        fn open(printer: &str, job: Option<JobMode>) -> Result<Self, String> {
            let wide_name = wide(printer);
            let name = PCWSTR(wide_name.as_ptr());
            let mode = job.map(|job| job_mode(name, job)).transpose()?;
            clear_last_error();
            // SAFETY: строки завершаются нулём, согласованный с драйвером буфер либо отсутствует,
            // либо жив вместе с именем принтера до конца вызова. Порт не передаётся.
            let dc = unsafe {
                CreateDCW(
                    w!("WINSPOOL"),
                    name,
                    PCWSTR::null(),
                    mode.as_ref().map(|m| m.as_ptr()),
                )
            };
            if dc.is_invalid() {
                Err(print_error("принтер не открылся"))
            } else {
                Ok(Self(dc))
            }
        }

        fn sheet(&self) -> Result<Sheet, String> {
            let (dpi_x, dpi_y) = (self.caps(LOGPIXELSX), self.caps(LOGPIXELSY));
            if dpi_x <= 0 || dpi_y <= 0 {
                return Err("Ошибка печати: принтер не сообщил своё разрешение".to_string());
            }
            Ok(Sheet {
                dpi_x,
                dpi_y,
                offset_x: self.caps(PHYSICALOFFSETX),
                offset_y: self.caps(PHYSICALOFFSETY),
                width: self.caps(PHYSICALWIDTH),
                height: self.caps(PHYSICALHEIGHT),
            })
        }

        fn caps(&self, index: GET_DEVICE_CAPS_INDEX) -> i32 {
            // SAFETY: контекст открыт и принадлежит `self` до `drop`.
            unsafe { GetDeviceCaps(Some(self.0), index) }
        }

        /// Растяжение без сглаживания: штрихкод остаётся чётким.
        fn sharp_stretching(&self) {
            // SAFETY: контекст открыт и принадлежит `self` до `drop`.
            let _ = unsafe { SetStretchBltMode(self.0, COLORONCOLOR) };
        }
    }

    impl Drop for PrinterDc {
        fn drop(&mut self) {
            // SAFETY: контекст создан `CreateDCW`, удаляется один раз — здесь; задание на нём к этому времени
            // закончено или отменено (`PrintJob` заимствует контекст и выходит раньше).
            let _ = unsafe { DeleteDC(self.0) };
        }
    }

    /// Задание печати; без успешного `finish` — `AbortDoc` при `drop`: спулер выбрасывает начатое.
    struct PrintJob<'dc> {
        dc: &'dc PrinterDc,
        open: bool,
    }

    impl<'dc> PrintJob<'dc> {
        fn start(dc: &'dc PrinterDc) -> Result<Self, String> {
            let title = wide(JOB_TITLE);
            let info = DOCINFOW {
                cbSize: size_of::<DOCINFOW>() as i32,
                lpszDocName: PCWSTR(title.as_ptr()),
                ..Default::default()
            };
            clear_last_error();
            // SAFETY: `info` и строка названия живы до конца вызова; контекст открыт.
            if unsafe { StartDocW(dc.0, &info) } <= 0 {
                return Err(print_error("задание не началось"));
            }
            Ok(Self { dc, open: true })
        }

        /// Одна страница листа: `dib` растягивается в `rect` (см. [`placement`]).
        fn page(
            &self,
            dib: &Dib,
            (x, y, width, height): (i32, i32, i32, i32),
        ) -> Result<(), String> {
            clear_last_error();
            // SAFETY: контекст открыт, задание начато (`open`).
            if unsafe { StartPage(self.dc.0) } <= 0 {
                return Err(print_error("страница не началась"));
            }
            clear_last_error();
            // SAFETY: `dib.bits` — строки картинки `dib.width` × `dib.height`, как описывает `dib.info` (24 бита,
            // строка кратна 4 байтам); оба живы до конца вызова, функция их только читает. Начатую страницу при
            // ошибке выбрасывает `AbortDoc` (`drop` задания).
            let lines = unsafe {
                StretchDIBits(
                    self.dc.0,
                    x,
                    y,
                    width,
                    height,
                    0,
                    0,
                    dib.width,
                    dib.height,
                    Some(dib.bits.as_ptr().cast()),
                    &dib.info,
                    DIB_RGB_COLORS,
                    SRCCOPY,
                )
            };
            if lines == 0 || lines == GDI_ERROR {
                return Err(print_error("страница не нарисовалась"));
            }
            clear_last_error();
            // SAFETY: страница начата выше.
            if unsafe { EndPage(self.dc.0) } <= 0 {
                return Err(print_error("страница не закончилась"));
            }
            Ok(())
        }

        fn finish(mut self) -> Result<(), String> {
            clear_last_error();
            // SAFETY: задание начато и ещё не закончено (`open`).
            if unsafe { EndDoc(self.dc.0) } <= 0 {
                // `drop` отменит задание.
                return Err(print_error("задание не закончилось"));
            }
            self.open = false;
            Ok(())
        }
    }

    impl Drop for PrintJob<'_> {
        fn drop(&mut self) {
            if self.open {
                // SAFETY: задание на открытом контексте начато и не закончено; отменяется один раз — здесь.
                let _ = unsafe { AbortDoc(self.dc.0) };
            }
        }
    }

    /// Раскрытая страница: 24-битный DIB сверху вниз (повёрнутая — уже повёрнутой, см. [`dib_rows_turned`]).
    struct Dib {
        info: BITMAPINFO,
        bits: Vec<u8>,
        width: i32,
        height: i32,
    }

    impl Dib {
        fn decode(png: &[u8], max: (u32, u32), turned: bool) -> Result<Self, String> {
            let image = png_reader(png, max)
                .decode()
                .map_err(page_error)?
                .into_rgba8();
            let (width, height) = image.dimensions();
            let (bits, width, height) = if turned {
                (
                    dib_rows_turned(image.as_raw(), width as usize),
                    height,
                    width,
                )
            } else {
                (dib_rows(image.as_raw(), width as usize), width, height)
            };
            // Размеры не больше `max` (`page_limits`: тысячи точек) — в i32 помещаются.
            Ok(Self::from_rows(bits, width as i32, height as i32))
        }

        fn from_rows(bits: Vec<u8>, width: i32, height: i32) -> Self {
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: width,
                    // Отрицательная высота — строки сверху вниз, как в PNG.
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 24,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            Self {
                info,
                bits,
                width,
                height,
            }
        }
    }

    #[cfg(test)]
    #[test]
    fn roll_job_overrides_driver_copies_and_scale_and_rejects_changed_values() {
        use ::windows::Win32::Graphics::Gdi::{DM_COPIES, DM_SCALE};
        let mut mode = DEVMODEW {
            dmFields: DM_COPIES | DM_SCALE,
            ..Default::default()
        };
        mode.Anonymous1.Anonymous1.dmCopies = 3;
        mode.Anonymous1.Anonymous1.dmScale = 85;
        let required = set_roll_options(&mut mode);
        // SAFETY: Записали поля принтера в объединении DEVMODEW выше.
        let paper = unsafe { mode.Anonymous1.Anonymous1 };
        assert_eq!((paper.dmCopies, paper.dmScale), (1, 100));
        assert!(roll_options_match(&mode, required));
        mode.Anonymous1.Anonymous1.dmScale = 110;
        assert!(!roll_options_match(&mode, required));
        mode.Anonymous1.Anonymous1.dmScale = 100;
        mode.Anonymous1.Anonymous1.dmCopies = 2;
        assert!(!roll_options_match(&mode, required));
        mode.dmFields &= !DM_COPIES;
        assert!(!roll_options_match(&mode, required));
        let required = set_roll_options(&mut mode);
        assert!(roll_options_match(&mode, required));
        assert!(!mode.dmFields.contains(DM_COPIES));
    }

    /// Строка UTF-16 с нулём на конце.
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;

    #[test]
    fn roll_format_refusal_can_only_use_matching_media_on_the_same_queue() {
        let mut calls = vec![];
        let (name, sheet_info) = open_roll("B1", (5., 28.), |printer, custom| {
            calls.push((printer.to_owned(), custom));
            if custom.is_some() {
                return Err("Размер задаётся только вручную".into());
            }
            Ok((printer.to_owned(), sheet(28., 5., 203)))
        })
        .unwrap();
        assert_eq!(calls, [("B1".into(), Some((50, 280))), ("B1".into(), None)]);
        assert_eq!(name, "B1");
        assert!(needs_rotation(5., 28., &sheet_info));
        let mut attempts = 0;
        let rejected = open_roll("B1", (5., 28.), |printer, _| {
            attempts += 1;
            assert_eq!(printer, "B1");
            Ok(((), sheet(210., 297., 300)))
        });
        assert!(rejected.is_err());
        assert_eq!(attempts, 2);
        let ok = open_roll("B1", (5., 28.), |_, size| {
            assert_eq!(size, Some((50, 280)));
            Ok(((), sheet(5., 28., 600)))
        });
        assert!(ok.is_ok());
    }

    #[test]
    fn labels_use_black_dots_on_white_without_padding_pixels_even_when_turned() {
        let page = crate::print::thermal::system::Page {
            width: 3,
            height: 2,
            bits: vec![0x80, 0x60],
        };
        let (bits, width, height) = label_dib(&page, false);
        assert_eq!((width, height), (3, 2));
        assert_eq!(
            bits,
            [
                0, 0, 0, 255, 255, 255, 255, 255, 255, 0, 0, 0, 255, 255, 255, 0, 0, 0, 0, 0, 0, 0,
                0, 0,
            ]
        );
        let (bits, width, height) = label_dib(&page, true);
        assert_eq!((width, height), (2, 3));
        assert_eq!(
            bits,
            [
                255, 255, 255, 0, 0, 0, 0, 0, 255, 255, 255, 0, 0, 0, 0, 0, 0, 0, 0, 255, 255, 255,
                0, 0,
            ]
        );
    }

    #[test]
    fn acts_use_the_printer_resolution_within_the_raster_limits() {
        assert_eq!(raster_dpi(203, 203), 203);
        assert_eq!(raster_dpi(600, 600), 600);
        assert_eq!(raster_dpi(600, 300), 300);
        assert_eq!(raster_dpi(1200, 1200), 600);
        assert_eq!(raster_dpi(0, 600), 300);
        assert_eq!(raster_dpi(600, -1), 300);
    }

    #[test]
    fn only_a_label_requests_custom_media_and_a_refusal_falls_back_once() {
        let mut attempts = Vec::new();
        let dc = open_for_sheet(false, 148.0, 210.0, |size| {
            attempts.push(size);
            Ok(1)
        });
        assert_eq!(dc, Ok(1));
        assert_eq!(attempts, [None]);

        attempts.clear();
        let dc = open_for_sheet(true, 57.5, 30.25, |size| {
            attempts.push(size);
            Ok(2)
        });
        assert_eq!(dc, Ok(2));
        assert_eq!(attempts, [Some((575, 303))]);

        attempts.clear();
        let dc = open_for_sheet(true, 58., 40., |size| {
            attempts.push(size);
            match size {
                Some(_) => Err("Драйвер отклонил размер".to_owned()),
                None => Ok(3),
            }
        });
        assert_eq!(dc, Ok(3));
        assert_eq!(attempts, [Some((580, 400)), None]);
        let invalid = open_for_sheet(true, 201., 40., |_| -> Result<(), String> {
            panic!("размер вне границ не должен дойти до драйвера")
        });
        assert!(invalid.is_err());
    }

    /// Наклейка 58×40 на термопринтере 203 dpi и A4 на лазерном 600 dpi: размер — физический (мм → дюймы →
    /// точки принтера, с округлением), начало — на краю листа, то есть на поля области печати назад.
    #[test]
    fn a_page_fills_the_physical_sheet_from_its_edge() {
        // 58 мм × 203 / 25,4 = 463,5 → 464; 40 мм → 319,7 → 320.
        assert_eq!(target_rect(58.0, 40.0, 203, 203, 0, 0), (0, 0, 464, 320));
        assert_eq!(
            target_rect(58.0, 40.0, 203, 203, 12, 8),
            (-12, -8, 464, 320)
        );
        // 210 мм × 600 / 25,4 = 4960,6 → 4961; 297 мм → 7015,7 → 7016; поля 4,23 мм = 100 точек.
        assert_eq!(
            target_rect(210.0, 297.0, 600, 600, 100, 100),
            (-100, -100, 4961, 7016)
        );
        // Разное разрешение по осям: 600 × 300 dpi.
        assert_eq!(
            target_rect(210.0, 297.0, 600, 300, 100, 50),
            (-100, -50, 4961, 3508)
        );
    }

    #[test]
    fn a_page_is_at_most_its_sheet_in_pixels() {
        // Сервер растрирует с округлением: запас — две точки.
        assert_eq!(page_limits(58.0, 40.0, 203), Ok((466, 322)));
        assert_eq!(page_limits(210.0, 297.0, 600), Ok((4963, 7018)));
        assert_eq!(page_limits(15.0, 500.0, 72), Ok((45, 1420)));
        for (w, h) in [(14.9, 40.0), (58.0, 500.1), (f32::NAN, 40.0), (58.0, -1.0)] {
            assert_eq!(
                page_limits(w, h, 203),
                Err("Размер листа должен быть от 15 до 500 мм".to_string()),
                "{w}×{h}"
            );
        }
        for dpi in [0, 71, 601] {
            assert_eq!(
                page_limits(58.0, 40.0, dpi),
                Err("Разрешение должно быть от 72 до 600 точек на дюйм".to_string()),
                "{dpi}"
            );
        }
    }

    #[test]
    fn pages_share_the_document_limit() {
        let pages = vec![STANDARD.encode(b"page 1"), STANDARD.encode(b"page 2")];
        assert_eq!(
            decode_pages(&pages),
            Ok(vec![b"page 1".to_vec(), b"page 2".to_vec()])
        );
        assert_eq!(decode_pages(&[]), Err("Нет страниц для печати".to_string()));
        assert_eq!(
            decode_pages(&[STANDARD.encode(b"page"), "%%%".to_string()]),
            Err("Документ для печати повреждён".to_string())
        );
        // Каждая страница меньше предела, вместе — больше.
        let half = STANDARD.encode(vec![0u8; super::super::MAX_DOCUMENT_BYTES / 2 + 1]);
        assert_eq!(
            decode_pages(&[half.clone(), half]),
            Err("Документ для печати больше 64 МБ".to_string())
        );
    }

    /// GDI ставит код ошибки не всегда: без текста Windows (или с пустым) — только шаг, как он есть.
    #[test]
    fn a_failed_step_names_itself_and_adds_the_windows_text_when_there_is_one() {
        let step = "Ошибка печати: страница не началась";
        assert_eq!(with_windows_text(step, None), step);
        assert_eq!(with_windows_text(step, Some(" \r\n")), step);
        assert_eq!(
            with_windows_text(step, Some("Отказано в доступе.\r\n")),
            "Ошибка печати: страница не началась: Отказано в доступе."
        );
    }

    /// DIB: синий, зелёный, красный; строка выровнена на 4 байта; прозрачное — на белом (лист белый).
    #[test]
    fn rgba_becomes_dib_rows_on_white() {
        let rgba = [
            255, 0, 0, 255, // красный
            0, 0, 255, 0, // прозрачный синий — белый
            0, 0, 0, 128, // полупрозрачный чёрный — серый
            10, 20, 30, 255, //
        ];
        // Две строки по две точки: 6 байт + 2 выравнивания.
        assert_eq!(
            dib_rows(&rgba, 2),
            [
                0, 0, 255, 255, 255, 255, 0, 0, //
                127, 127, 127, 30, 20, 10, 0, 0,
            ]
        );
        // Одна точка в строке: 3 байта + 1.
        assert_eq!(dib_rows(&[1, 2, 3, 255], 1), [3, 2, 1, 0]);
        // Четыре точки — 12 байт, выравнивание не нужно.
        assert_eq!(dib_rows(&[0; 16], 4).len(), 12);
        assert!(dib_rows(&[], 0).is_empty());
    }

    /// Лист в `dpi` точек на дюйм по обеим осям: `width_mm` × `height_mm`, поля области печати — 100 точек.
    fn sheet(width_mm: f64, height_mm: f64, dpi: i32) -> Sheet {
        let dots = |mm: f64| (mm * f64::from(dpi) / MM_PER_INCH).round() as i32;
        Sheet {
            dpi_x: dpi,
            dpi_y: dpi,
            offset_x: 100,
            offset_y: 100,
            width: dots(width_mm),
            height: dots(height_mm),
        }
    }

    /// Альбомная страница на книжном листе (и книжная на альбомном) поворачивается; страница, что ложится на лист
    /// как есть, — нет: наклейка 58×40 на рулоне шириной 58 мм печатается без поворота.
    #[test]
    fn a_page_turns_only_when_it_does_not_fit_the_sheet_as_it_is() {
        let a4_portrait = sheet(210.0, 297.0, 600);
        let a4_landscape = sheet(297.0, 210.0, 600);
        assert!(needs_rotation(297.0, 210.0, &a4_portrait));
        assert!(needs_rotation(210.0, 297.0, &a4_landscape));
        assert!(!needs_rotation(210.0, 297.0, &a4_portrait));
        assert!(!needs_rotation(297.0, 210.0, &a4_landscape));
        // A5 альбомная на A4 книжном ложится как есть.
        assert!(!needs_rotation(210.0, 148.0, &a4_portrait));
        // Наклейка: на рулоне — как есть, на этикетке 40×58 — повёрнутой.
        assert!(!needs_rotation(58.0, 40.0, &sheet(58.0, 3276.0, 203)));
        assert!(!needs_rotation(58.0, 40.0, &sheet(58.0, 40.0, 203)));
        assert!(needs_rotation(58.0, 40.0, &sheet(40.0, 58.0, 203)));
        // Квадрат поворот не спасает.
        assert!(!needs_rotation(100.0, 100.0, &sheet(80.0, 120.0, 203)));
        // Разное разрешение по осям: A4 книжный в 600 × 300 dpi — 4961 × 3508 точек, но книжный.
        let anisotropic = Sheet {
            dpi_y: 300,
            height: 3508,
            ..a4_portrait
        };
        assert!(needs_rotation(297.0, 210.0, &anisotropic));
        assert!(!needs_rotation(210.0, 297.0, &anisotropic));
        // Принтер не сообщил размер листа или разрешение — как есть.
        for unknown in [
            Sheet {
                width: 0,
                ..a4_portrait
            },
            Sheet {
                dpi_y: 0,
                ..a4_portrait
            },
        ] {
            assert!(!needs_rotation(297.0, 210.0, &unknown));
        }
    }

    /// Повёрнутая страница рисуется в прямоугольник листа с переставленными сторонами: альбомный A4 на книжном
    /// листе в 600 dpi — 4961 × 7016 точек, от края листа.
    #[test]
    fn a_turned_page_fills_the_sheet_with_its_sides_swapped() {
        assert_eq!(
            placement(297.0, 210.0, &sheet(210.0, 297.0, 600)),
            (true, (-100, -100, 4961, 7016))
        );
        assert_eq!(
            placement(297.0, 210.0, &sheet(297.0, 210.0, 600)),
            (false, (-100, -100, 7016, 4961))
        );
        assert_eq!(
            placement(210.0, 297.0, &sheet(210.0, 297.0, 600)),
            (false, (-100, -100, 4961, 7016))
        );
    }

    /// Поворот на 90° против часовой стрелки: верх страницы — у левого края листа. Картинка 2 × 3 становится 3 × 2;
    /// каждая точка — на своём месте.
    #[test]
    fn rgba_turns_into_dib_rows_counterclockwise() {
        let px = |n: u8| [n, n + 1, n + 2, 255];
        // Строки картинки сверху вниз: (a b) (c d) (e f).
        let (a, b, c, d, e, f) = (px(10), px(20), px(30), px(40), px(50), px(60));
        let rgba: Vec<u8> = [a, b, c, d, e, f].concat();
        let bgr = |p: [u8; 4]| [p[2], p[1], p[0]];
        // Повёрнутая: (b d f) (a c e); строка — 9 байт + 3 выравнивания.
        let want: Vec<u8> = [
            bgr(b).as_slice(),
            &bgr(d),
            &bgr(f),
            &[0, 0, 0],
            &bgr(a),
            &bgr(c),
            &bgr(e),
            &[0, 0, 0],
        ]
        .concat();
        assert_eq!(dib_rows_turned(&rgba, 2), want);
        // Прозрачное — на белом, как и без поворота.
        assert_eq!(dib_rows_turned(&[0, 0, 255, 0], 1), [255, 255, 255, 0]);
        assert!(dib_rows_turned(&[], 0).is_empty());
    }
}
