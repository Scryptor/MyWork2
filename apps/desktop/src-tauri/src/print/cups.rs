//! Печать через CUPS (macOS, Linux): принтеры — `lpstat`, печать — `lp` с PDF во временном файле.
//!
//! Имя принтера и путь к файлу — отдельные аргументы (`Command::args`, без оболочки). Вывод `lpstat` разбирается
//! в локали C; ошибку `lp` человек читает как есть, на языке своей системы.

use super::{
    MAX_DOCUMENT_BYTES, PrintColor, PrinterInfo, check_copies, check_media, decode_base64,
    known_printer, thermal::system::Batch,
};
use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::path::Path;
use std::process::{Output, Stdio};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;

/// Программа печати CUPS.
const LP: &str = "lp";
/// Программа состояния CUPS.
const LPSTAT: &str = "lpstat";
/// Ожидание каждого запроса к службе CUPS и передачи файла в очередь.
const QUERY_TIMEOUT: Duration = Duration::from_secs(5);
const PRINT_TIMEOUT: Duration = Duration::from_secs(30);

/// Принтеры CUPS; без CUPS (нет `lpstat`) — пустой список.
pub(super) fn printers() -> Result<Vec<PrinterInfo>, String> {
    printers_from(OsStr::new(LPSTAT), QUERY_TIMEOUT)
}

/// Печатает PDF на `printer`: сначала проверки (копии, наклейка, документ, принтер), затем `lp`.
pub(super) fn print_pdf(
    printer: &str,
    pdf_base64: &str,
    copies: u32,
    media_mm: Option<(f32, f32)>,
    color: Option<PrintColor>,
) -> Result<(), String> {
    check_copies(copies)?;
    let media = check_media(media_mm)?;
    let pdf = decode_base64(pdf_base64, MAX_DOCUMENT_BYTES)?;
    if !pdf.starts_with(b"%PDF-") {
        return Err("Документ для печати — не PDF".to_string());
    }
    known_printer(printer, &printers()?)?;
    send(
        OsStr::new(LP),
        printer,
        &pdf,
        copies,
        media.map(Media::Sticker),
        color,
        PRINT_TIMEOUT,
    )
}

/// Страница PDF задаёт точный физический размер. Изображение хранится один раз
/// на кадр, повторные экземпляры ссылаются на тот же объект в порядке серии.
fn labels_pdf(batch: &Batch<'_>) -> Result<Vec<u8>, String> {
    use pdf_writer::{Content, Finish, Name, Pdf, Rect, Ref};
    let mut pdf = Pdf::new();
    let mut ids = Ref::new(1);
    let root = ids.bump();
    let pages = ids.bump();
    let stream = ids.bump();
    let image_name = Name(b"Label");
    let pt = |mm: f32| mm * 72.0 / 25.4;
    let (w, h) = (pt(batch.media.0), pt(batch.media.1));
    pdf.catalog(root).pages(pages);
    let mut content = Content::new();
    content
        .transform([w, 0., 0., h, 0., 0.])
        .x_object(image_name);
    pdf.stream(stream, &content.finish());
    let mut children = Vec::new();
    // check_batch ограничивает суммарный растр 32 МиБ и количество листов 999.
    for frame in batch.pages() {
        let image = ids.bump();
        let mut object = pdf.image_xobject(image, &frame.bits);
        object.width(frame.width as i32).height(frame.height as i32);
        object.color_space().device_gray();
        object.bits_per_component(1).decode([1., 0.]);
        object.finish();
        for _ in 0..batch.copies {
            let id = ids.bump();
            children.push(id);
            let mut page = pdf.page(id);
            page.parent(pages).contents(stream);
            page.resources().x_objects().pair(image_name, image);
        }
    }
    pdf.pages(pages)
        .media_box(Rect::new(0., 0., w, h))
        .count(children.len() as i32)
        .kids(children);
    let bytes = pdf.finish();
    if bytes.len() > MAX_DOCUMENT_BYTES {
        return Err("Слишком большой документ. Сократите серию этикеток".into());
    }
    Ok(bytes)
}

pub(super) fn print_labels(printer: &str, batch: &Batch<'_>) -> Result<(), String> {
    let pdf = labels_pdf(batch)?;
    send(
        OsStr::new(LP),
        printer,
        &pdf,
        1,
        Some(Media::roll(batch)),
        None,
        PRINT_TIMEOUT,
    )
}

/// Обе трубы читаются параллельно с ожиданием процесса. При тайм-ауте не ждём
/// закрытия унаследованной трубы и не оставляем живым саму программу CUPS.
/// Вызывается из отдельного потока печати (`spawn_blocking`).
fn output(command: &mut Command, limit: Duration) -> io::Result<Output> {
    async fn read(pipe: impl AsyncRead + Unpin) -> io::Result<Vec<u8>> {
        const MAX_OUTPUT: u64 = 1024 * 1024;
        let mut bytes = Vec::new();
        if pipe.take(MAX_OUTPUT + 1).read_to_end(&mut bytes).await? as u64 > MAX_OUTPUT {
            return Err(io::Error::other("слишком длинный ответ CUPS"));
        }
        Ok(bytes)
    }

    tauri::async_runtime::block_on(async {
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let stdout = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let stderr = child.stderr.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let result = tokio::time::timeout(limit, async {
            let (status, stdout, stderr) =
                tokio::try_join!(child.wait(), read(stdout), read(stderr))?;
            Ok(Output {
                status,
                stdout,
                stderr,
            })
        })
        .await
        .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()));
        if result.is_err() {
            let _ = child.kill().await;
        }
        result
    })
}

/// Принтеры по выводу программы `lpstat`: имена — `-e`, принтер по умолчанию — `-d` (его ошибка не мешает
/// списку).
fn printers_from(lpstat: &OsStr, limit: Duration) -> Result<Vec<PrinterInfo>, String> {
    let names = match lpstat_output(lpstat, "-e", limit) {
        Ok(out) if out.status.success() => parse_lpstat_e(&String::from_utf8_lossy(&out.stdout)),
        Ok(out) => {
            return Err(format!(
                "Не удалось получить список принтеров: {}",
                output_text(&out)
            ));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            tracing::info!("lpstat не найден: CUPS не установлен, принтеров нет");
            return Ok(Vec::new());
        }
        Err(e) if e.kind() == io::ErrorKind::TimedOut => {
            return Err("Истекло время ожидания lpstat. Проверьте службу печати.".to_owned());
        }
        Err(e) => return Err(format!("Не удалось получить список принтеров: {e}")),
    };
    let default = match lpstat_output(lpstat, "-d", limit) {
        Ok(out) if out.status.success() => parse_lpstat_d(&String::from_utf8_lossy(&out.stdout)),
        _ => None,
    };
    Ok(names
        .into_iter()
        .map(|name| PrinterInfo {
            is_default: default.as_deref() == Some(name.as_str()),
            name,
        })
        .collect())
}

/// Запуск `lpstat <arg>` в локали C. CUPS в macOS берёт язык из настроек системы и слушает `LANG`, только если
/// задана `SOFTWARE` (`cupsLangGet` в `cups/language.c`): без неё `lpstat -d` отвечает на языке системы.
fn lpstat_output(lpstat: &OsStr, arg: &str, limit: Duration) -> io::Result<Output> {
    output(
        Command::new(lpstat)
            .arg(arg)
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .env("SOFTWARE", "MyWork"),
        limit,
    )
}

/// Имена принтеров из вывода `lpstat -e`: по одному в строке (в имени CUPS нет пробелов).
pub(super) fn parse_lpstat_e(out: &str) -> Vec<String> {
    out.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(String::from)
        .collect()
}

/// Принтер по умолчанию из вывода `lpstat -d` (локаль C): «system default destination: X»; «no system default
/// destination» и всё прочее — `None`.
pub(super) fn parse_lpstat_d(out: &str) -> Option<String> {
    out.lines()
        .find_map(|line| line.strip_prefix("system default destination: "))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(String::from)
}

#[derive(Clone, Copy)]
enum Media {
    Sticker((f32, f32)),
    Roll((f32, f32), usize),
}

impl Media {
    fn roll(batch: &Batch<'_>) -> Self {
        Self::Roll(batch.media, batch.pages().len() * usize::from(batch.copies))
    }
}

/// Аргументы `lp`: принтер — одним аргументом после `-d`, копии, размер наклейки (только у наклеек) и файл.
fn lp_args(
    printer: &str,
    copies: u32,
    media: Option<Media>,
    color: Option<PrintColor>,
    path: &Path,
) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        "-d".into(),
        printer.into(),
        "-n".into(),
        copies.to_string().into(),
    ];
    if let Some(Media::Sticker((width, height)) | Media::Roll((width, height), _)) = media {
        args.push("-o".into());
        let size = format!("Custom.{width}x{height}mm");
        args.push(format!("media={size}").into());
        // Раскладку и повторы серии уже задал MyWork. Параметры действуют в этом задании.
        if let Some(Media::Roll(_, pages)) = media {
            // Сохранённые lpoptions могут отфильтровать часть серии, отразить
            // или повернуть лист даже при отключённом масштабировании.
            let range = format!("page-ranges=1-{pages}");
            for option in [
                "print-scaling=none",
                "number-up=1",
                "sides=one-sided",
                "outputorder=normal",
                "job-sheets=none",
                &range,
                "page-set=all",
                "orientation-requested=3",
                "mirror=false",
                "landscape=false",
                "page-label=",
                // У драйверов с PPD сохранённое значение A4 в этих полях
                // имеет приоритет над размером из media.
                &format!("PageSize={size}"),
                &format!("PageRegion={size}"),
            ] {
                args.push("-o".into());
                args.push(option.into());
            }
        }
    } else if let Some(color) = color {
        args.push("-o".into());
        args.push(
            match color {
                PrintColor::Color => "print-color-mode=color",
                PrintColor::Monochrome => "print-color-mode=monochrome",
            }
            .into(),
        );
    }
    args.push(path.into());
    args
}

/// Кладёт PDF во временный файл и отдаёт его программе `lp`; файл удаляется, когда `lp` завершилась (она
/// передаёт его CUPS целиком), — и при ошибке тоже.
fn send(
    lp: &OsStr,
    printer: &str,
    pdf: &[u8],
    copies: u32,
    media: Option<Media>,
    color: Option<PrintColor>,
    limit: Duration,
) -> Result<(), String> {
    let write_error = |e| format!("Ошибка печати: временный файл не записан: {e}");
    let mut file = tempfile::Builder::new()
        .prefix("mywork-print-")
        .suffix(".pdf")
        .tempfile_in(std::env::temp_dir())
        .map_err(write_error)?;
    file.write_all(pdf)
        .and_then(|()| file.flush())
        .map_err(write_error)?;
    let out = output(
        Command::new(lp).args(lp_args(printer, copies, media, color, file.path())),
        limit,
    );
    if let Err(e) = file.close() {
        tracing::warn!("временный файл печати не удалён: {e}");
    }
    let out = out.map_err(|e| match e.kind() {
        io::ErrorKind::TimedOut => {
            "Истекло время ожидания lp. Перед повтором проверьте очередь печати.".to_owned()
        }
        _ => format!("Ошибка печати: lp не запущена: {e}"),
    })?;
    if out.status.success() {
        Ok(())
    } else {
        // Имя принтера и вывод `lp` — в уведомлении, в журнале — только код.
        tracing::warn!("lp завершилась с ошибкой: {}", out.status);
        Err(format!("Ошибка печати: {}", output_text(&out)))
    }
}

/// Что программа сказала об ошибке: поток ошибок, иначе обычный вывод, иначе код выхода.
fn output_text(out: &Output) -> String {
    [&out.stderr, &out.stdout]
        .into_iter()
        .map(|text| String::from_utf8_lossy(text).trim().to_string())
        .find(|text| !text.is_empty())
        .unwrap_or_else(|| out.status.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    /// Тесты, что пишут и запускают программы, — по одному: в Linux сценарий, который в эту минуту держит
    /// открытым на запись потомок соседнего теста (между `fork` и `exec`), не запускается (`ETXTBSY`).
    fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
        static PROGRAMS: std::sync::Mutex<()> = std::sync::Mutex::new(());
        PROGRAMS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Исполняемый сценарий оболочки в `dir` — подмена `lpstat` или `lp`.
    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn printer(name: &str, is_default: bool) -> PrinterInfo {
        PrinterInfo {
            name: name.to_string(),
            is_default,
        }
    }

    /// CUPS не разрешает в имени пробелы, `/` и `#`: строка вывода — одно имя целиком; `/` — экземпляр
    /// (`lpoptions -p имя/экземпляр`), его тоже печатает `lp -d`.
    #[test]
    fn lpstat_e_gives_one_printer_per_line() {
        assert_eq!(
            parse_lpstat_e("Акты_HP\nZebra_ZD220\nНаклейки/58x40\n"),
            vec!["Акты_HP", "Zebra_ZD220", "Наклейки/58x40"]
        );
        assert_eq!(parse_lpstat_e("Принтер\r\n\r\n"), vec!["Принтер"]);
        assert!(parse_lpstat_e("").is_empty());
        assert!(parse_lpstat_e("\n\n").is_empty());
    }

    #[test]
    fn lpstat_d_names_the_default_printer_or_none() {
        assert_eq!(
            parse_lpstat_d("system default destination: Zebra_ZD220\n"),
            Some("Zebra_ZD220".to_string())
        );
        assert_eq!(
            parse_lpstat_d("system default destination: Наклейки/58x40\n"),
            Some("Наклейки/58x40".to_string())
        );
        assert_eq!(parse_lpstat_d("no system default destination\n"), None);
        assert_eq!(parse_lpstat_d(""), None);
        // Переведённый вывод не разбирается: `lpstat` запускается в локали C.
        assert_eq!(
            parse_lpstat_d("назначение системы по умолчанию: Zebra_ZD220\n"),
            None
        );
    }

    #[test]
    fn lp_gets_the_printer_as_one_argument_copies_and_media_only_for_labels() {
        let path = Path::new("/tmp/mywork-print-1.pdf");
        let args = |printer, copies, media| -> Vec<String> {
            lp_args(printer, copies, media, None, path)
                .into_iter()
                .map(|arg| arg.into_string().unwrap())
                .collect()
        };
        // Имя с пробелом и кириллицей (CUPS таких не создаёт, но и оно — один аргумент, без оболочки).
        assert_eq!(
            args("Офисный принтер; rm -rf ~", 1, None),
            [
                "-d",
                "Офисный принтер; rm -rf ~",
                "-n",
                "1",
                "/tmp/mywork-print-1.pdf"
            ]
        );
        assert_eq!(
            args("Zebra_ZD220", 3, Some(Media::Sticker((58.0, 40.0)))),
            [
                "-d",
                "Zebra_ZD220",
                "-n",
                "3",
                "-o",
                "media=Custom.58x40mm",
                "/tmp/mywork-print-1.pdf"
            ]
        );
        assert_eq!(
            args("Zebra_ZD220", 1, Some(Media::Sticker((57.5, 30.25))))[5],
            "media=Custom.57.5x30.25mm"
        );
    }

    #[test]
    fn roll_uses_one_label_per_sheet_in_series_order_without_scaling_or_banners() {
        let args = lp_args(
            "B1",
            1,
            Some(Media::Roll((40., 30.), 4)),
            None,
            Path::new("/test.pdf"),
        );
        assert_eq!(
            args,
            [
                "-d",
                "B1",
                "-n",
                "1",
                "-o",
                "media=Custom.40x30mm",
                "-o",
                "print-scaling=none",
                "-o",
                "number-up=1",
                "-o",
                "sides=one-sided",
                "-o",
                "outputorder=normal",
                "-o",
                "job-sheets=none",
                "-o",
                "page-ranges=1-4",
                "-o",
                "page-set=all",
                "-o",
                "orientation-requested=3",
                "-o",
                "mirror=false",
                "-o",
                "landscape=false",
                "-o",
                "page-label=",
                "-o",
                "PageSize=Custom.40x30mm",
                "-o",
                "PageRegion=Custom.40x30mm",
                "/test.pdf"
            ]
        );
    }

    #[test]
    fn pdf_roll_pages_keep_exact_size_and_share_one_image_per_frame_in_copy_order() {
        use mw_thermal::{Bitmap, LabelProfile};
        let profile = LabelProfile {
            width_mm: 12.7,
            height_mm: 25.4,
            q_length: 25,
            dpi: 203,
            ..LabelProfile::small()
        };
        let frames: Vec<_> = [0x80, 0x40]
            .into_iter()
            .map(|first| {
                let mut bits = vec![0; 13 * 202];
                bits[0] = first;
                Bitmap::from_bytes(&profile, bits).unwrap()
            })
            .collect();
        let batch = Batch::new(&profile, &frames, 2).unwrap();
        let pdf = labels_pdf(&batch).unwrap();
        assert!(matches!(Media::roll(&batch), Media::Roll(_, 4)));
        let content = String::from_utf8_lossy(&pdf);
        assert!(content.starts_with("%PDF-"));
        assert!(content.contains("/MediaBox [0 0 36 72]"));
        assert!(content.contains("36 0 0 72 0 0 cm"));
        assert!(content.contains("/Count 4"));
        assert_eq!(content.matches("/Subtype /Image").count(), 2);
        for part in [
            "/Width 102",
            "/Height 203",
            "/BitsPerComponent 1",
            "/Decode [1 0]",
        ] {
            assert_eq!(content.matches(part).count(), 2, "{part}");
        }
        let images: Vec<_> = content
            .split("/Label ")
            .skip(1)
            .filter_map(|s| s.split_whitespace().next()?.parse::<usize>().ok())
            .collect();
        assert_eq!(images.len(), 4);
        assert_eq!(images[0], images[1]);
        assert_ne!(images[1], images[2]);
        assert_eq!(images[2], images[3]);
        let batch = Batch::new(&profile, &frames[0..1], 999).unwrap();
        let pdf = labels_pdf(&batch).unwrap();
        assert!(matches!(Media::roll(&batch), Media::Roll(_, 999)));
        assert!(pdf.len() < 512 * 1024);
        assert_eq!(
            String::from_utf8_lossy(&pdf)
                .matches("/Subtype /Image")
                .count(),
            1
        );
    }

    #[test]
    fn cups_color_is_a_job_option_for_acts_only() {
        use crate::print::PrintColor;
        for (color, expected) in [
            (PrintColor::Color, "print-color-mode=color"),
            (PrintColor::Monochrome, "print-color-mode=monochrome"),
        ] {
            let args = lp_args("Акты", 1, None, Some(color), Path::new("/test.pdf"));
            assert_eq!(args, ["-d", "Акты", "-n", "1", "-o", expected, "/test.pdf"]);
        }
    }

    #[test]
    fn a_label_side_goes_from_15_to_200_mm() {
        assert_eq!(check_media(None), Ok(None));
        assert_eq!(check_media(Some((15.0, 200.0))), Ok(Some((15.0, 200.0))));
        assert_eq!(check_media(Some((58.0, 40.0))), Ok(Some((58.0, 40.0))));
        for media in [
            (14.9, 40.0),
            (58.0, 200.1),
            (0.0, 0.0),
            (-58.0, 40.0),
            (f32::NAN, 40.0),
            (58.0, f32::INFINITY),
        ] {
            assert_eq!(
                check_media(Some(media)),
                Err("Размер наклейки должен быть от 15 до 200 мм".to_string()),
                "{media:?}"
            );
        }
    }

    /// Подменённая `lp` записывает свои аргументы и копию файла и падает: ошибка — с её выводом, временный
    /// файл после её выхода удалён. При успехе — тоже.
    #[test]
    fn lp_prints_a_temporary_copy_that_is_removed_after_lp_exits() {
        let _serial = one_at_a_time();
        let dir = tempfile::tempdir().unwrap();
        let record = "for arg in \"$@\"; do printf '%s\\n' \"$arg\"; done > \"$(dirname \"$0\")/args.txt\"\n\
                      for last in \"$@\"; do :; done\n\
                      cp -p \"$last\" \"$(dirname \"$0\")/copy.pdf\"\n";
        let failing = script(
            dir.path(),
            "lp-failing",
            &format!("{record}echo 'lp: The printer or class does not exist.' >&2\nexit 1\n"),
        );
        let pdf = b"%PDF-1.7 label";
        assert_eq!(
            send(
                failing.as_os_str(),
                "Наклейки Zebra",
                pdf,
                2,
                Some(Media::Sticker((58.0, 40.0))),
                None,
                PRINT_TIMEOUT,
            ),
            Err("Ошибка печати: lp: The printer or class does not exist.".to_string())
        );
        let args = std::fs::read_to_string(dir.path().join("args.txt")).unwrap();
        let args: Vec<&str> = args.lines().collect();
        assert_eq!(
            args[..6],
            [
                "-d",
                "Наклейки Zebra",
                "-n",
                "2",
                "-o",
                "media=Custom.58x40mm"
            ]
        );
        assert_eq!(args.len(), 7);
        let printed = Path::new(args[6]);
        assert!(printed.is_absolute());
        let name = printed.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("mywork-print-") && name.ends_with(".pdf"));
        let copied = dir.path().join("copy.pdf");
        assert_eq!(
            std::fs::metadata(copied).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(std::fs::read(dir.path().join("copy.pdf")).unwrap(), pdf);
        assert!(!printed.exists(), "временный файл остался после ошибки");

        let succeeding = script(dir.path(), "lp-ok", &format!("{record}exit 0\n"));
        assert_eq!(
            send(
                succeeding.as_os_str(),
                "Акты",
                pdf,
                1,
                None,
                None,
                PRINT_TIMEOUT
            ),
            Ok(())
        );
        let args = std::fs::read_to_string(dir.path().join("args.txt")).unwrap();
        let printed = PathBuf::from(args.lines().last().unwrap());
        assert!(!printed.exists(), "временный файл остался после печати");

        // Без вывода — код выхода; программы нет — так и сказано.
        let silent = script(dir.path(), "lp-silent", "exit 3\n");
        let error = send(
            silent.as_os_str(),
            "Акты",
            pdf,
            1,
            None,
            None,
            PRINT_TIMEOUT,
        )
        .unwrap_err();
        assert!(error.starts_with("Ошибка печати: "), "{error}");
        assert!(error.contains('3'), "{error}");
        let missing = dir.path().join("no-such-lp");
        let error = send(
            missing.as_os_str(),
            "Акты",
            pdf,
            1,
            None,
            None,
            PRINT_TIMEOUT,
        )
        .unwrap_err();
        assert!(
            error.starts_with("Ошибка печати: lp не запущена"),
            "{error}"
        );
    }

    /// Остановка по сроку очищает PDF, ошибка опроса принтера по умолчанию сохраняет список.
    #[test]
    fn stalled_cups_processes_stop_and_the_pdf_is_removed() {
        let _serial = one_at_a_time();
        let dir = tempfile::tempdir().unwrap();
        let lp = script(
            dir.path(),
            "lp-hangs",
            r#"for last in "$@"; do :; done
               echo "$last" > "$0.path"
               exec sleep 3"#,
        );
        let started = std::time::Instant::now();
        let limit = Duration::from_millis(350);
        let error = send(lp.as_os_str(), "Акты", b"%PDF-1", 1, None, None, limit).unwrap_err();
        assert!(error.contains("время ожидания lp"), "{error}");
        let file = std::fs::read_to_string(dir.path().join("lp-hangs.path")).unwrap();
        assert!(!Path::new(file.trim()).exists(), "временный PDF остался");

        let list = script(dir.path(), "lpstat-hangs", "exec sleep 3");
        let error = printers_from(list.as_os_str(), limit).unwrap_err();
        assert!(error.contains("время ожидания lpstat"), "{error}");
        let default = script(
            dir.path(),
            "default-hangs",
            r#"if [ "$1" = "-e" ]; then echo Laser; else exec sleep 3; fi"#,
        );
        assert_eq!(
            printers_from(default.as_os_str(), limit),
            Ok(vec![printer("Laser", false)])
        );
        assert!(started.elapsed() < std::time::Duration::from_secs(3));
    }

    /// Подменённая `lpstat` отвечает, только если её запустили в локали C (и с `SOFTWARE`, иначе CUPS в macOS
    /// берёт язык системы).
    #[test]
    fn printers_come_from_lpstat_in_the_c_locale() {
        let _serial = one_at_a_time();
        let dir = tempfile::tempdir().unwrap();
        let lpstat = script(
            dir.path(),
            "lpstat",
            "[ \"$LC_ALL\" = C ] && [ \"$LANG\" = C ] && [ -n \"${SOFTWARE+set}\" ] || exit 9\n\
             case \"$1\" in\n\
             -e) printf 'Акты_HP\\nZebra_ZD220\\n' ;;\n\
             -d) echo 'system default destination: Zebra_ZD220' ;;\n\
             *) exit 2 ;;\n\
             esac\n",
        );
        assert_eq!(
            printers_from(lpstat.as_os_str(), QUERY_TIMEOUT),
            Ok(vec![
                printer("Акты_HP", false),
                printer("Zebra_ZD220", true)
            ])
        );

        // Принтера по умолчанию нет — или `lpstat -d` упал: список всё равно есть.
        let no_default = script(
            dir.path(),
            "lpstat-no-default",
            "case \"$1\" in -e) echo 'Акты_HP' ;; -d) exit 1 ;; esac\n",
        );
        assert_eq!(
            printers_from(no_default.as_os_str(), QUERY_TIMEOUT),
            Ok(vec![printer("Акты_HP", false)])
        );

        // Принтеров нет; CUPS не установлен — тоже пустой список.
        let empty = script(dir.path(), "lpstat-empty", "exit 0\n");
        assert_eq!(printers_from(empty.as_os_str(), QUERY_TIMEOUT), Ok(vec![]));
        let missing = dir.path().join("no-such-lpstat");
        assert_eq!(
            printers_from(missing.as_os_str(), QUERY_TIMEOUT),
            Ok(vec![])
        );

        // `lpstat -e` упал — ошибка с его выводом.
        let failing = script(
            dir.path(),
            "lpstat-failing",
            "echo 'lpstat: Bad file descriptor' >&2\nexit 1\n",
        );
        assert_eq!(
            printers_from(failing.as_os_str(), QUERY_TIMEOUT),
            Err("Не удалось получить список принтеров: lpstat: Bad file descriptor".to_string())
        );
    }

    /// Вместо ручной проверки `list_printers` в отладочной сборке: настоящий `lpstat` этого компьютера отвечает
    /// без ошибки (без принтеров — пустой список) и по-английски, хотя язык системы может быть другим. Имена
    /// принтеров в вывод теста не попадают.
    #[test]
    fn the_real_lpstat_of_this_computer_lists_printers_without_error() {
        let _serial = one_at_a_time();
        let listed = printers();
        assert!(listed.is_ok(), "{:?}", listed.err());
        let listed = listed.unwrap_or_default();
        assert!(listed.iter().filter(|p| p.is_default).count() <= 1);
        assert!(listed.iter().all(|p| !p.name.trim().is_empty()));
        match lpstat_output(OsStr::new(LPSTAT), "-d", QUERY_TIMEOUT) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => panic!("lpstat -d не запущен: {e}"),
            Ok(out) => {
                let text = String::from_utf8_lossy(&out.stdout);
                let english = [
                    "system default destination: ",
                    "no system default destination",
                    "lpstat: error - ",
                ];
                assert!(
                    english.iter().any(|known| text.starts_with(known)),
                    "вывод `lpstat -d` не в локали C: принтер по умолчанию не определится"
                );
            }
        }
    }
}
