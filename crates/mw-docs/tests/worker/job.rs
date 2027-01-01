//! Задание рендера: один или несколько документов, пределы страниц и пикселей, бюджет времени.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use mw_docs::model::{Align, Block, BlockBody, CopyFilter, Layout, PageSize, Template};
use mw_docs::{
    DocsError, Job, JobBytes, JobLimits, JobOutput, JobResult, RenderOptions, render, run_job,
    sample_data, standard_template,
};
use mw_domain::documents::DocumentKind;
use mw_domain::pages::PageSelection;

fn sticker() -> Template {
    standard_template(DocumentKind::Sticker)
}

fn job(template: Template, docs: usize, output: JobOutput) -> Job {
    Job {
        template,
        options: RenderOptions::default(),
        logo: None,
        link_icons: Default::default(),
        docs: vec![sample_data(DocumentKind::Sticker); docs],
        output,
        limits: JobLimits {
            max_pages: 50,
            max_total_pages: 200,
            max_raster_pixels: 36_000_000.0,
            budget: Duration::from_secs(60),
        },
        pages: None,
        include_regions: false,
    }
}

fn run(job: &Job) -> Result<JobResult, DocsError> {
    run_job(job, &mut |_| {})
}

fn pdf(result: &JobResult) -> &[u8] {
    match &result.bytes {
        JobBytes::Pdf(pdf) => pdf,
        other => panic!("ждали PDF: {other:?}"),
    }
}

fn pages(result: &JobResult) -> &[Vec<u8>] {
    match &result.bytes {
        JobBytes::Png(pages) => pages,
        other => panic!("ждали PNG: {other:?}"),
    }
}

/// Цветной логотип для проверки передачи цвета до растровой страницы.
fn png(width: u32, height: u32) -> Arc<[u8]> {
    let image = image::RgbImage::from_pixel(width, height, image::Rgb([40, 90, 160]));
    let mut bytes = std::io::Cursor::new(Vec::new());
    image.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    Arc::from(bytes.into_inner())
}

#[test]
fn one_document_job_matches_render() {
    let job = job(sticker(), 1, JobOutput::Pdf);
    let rendered = render(&job.template, &job.docs[0], &job.options).unwrap();
    let result = run(&job).unwrap();
    assert_eq!(result.page_count, rendered.page_count());
    assert_eq!(result.page_size_mm, rendered.page_size_mm());
    assert!(pdf(&result).starts_with(b"%PDF"));
}

#[test]
fn batch_job_merges_and_reports_each() {
    let job = job(sticker(), 3, JobOutput::Pdf);
    let mut compiled = Vec::new();
    let result = run_job(&job, &mut |i| compiled.push(i)).unwrap();
    assert_eq!(result.page_count, 3);
    assert_eq!(compiled, vec![0, 1, 2]);
    assert!(pdf(&result).starts_with(b"%PDF"));
}

/// Округление высоты листа в PNG может отнять до половины пикселя.
#[test]
fn act_signatures_at_the_zero_margin_keep_their_last_pixel() {
    use mw_domain::act_terms::TERMS_V1;
    use mw_domain::document_regions::RegionPart;

    let kind = DocumentKind::IntakeAct;
    let mut task = job(standard_template(kind), 1, JobOutput::Png { dpi: 110 });
    task.include_regions = true;
    let mut data = sample_data(kind);
    data.values
        .insert("firm.intake_terms".into(), TERMS_V1.into());
    data.intake_terms_formatted = true;
    task.docs = vec![data];
    let last = task.template.blocks.len() - 1;
    let before = task.template.blocks[last].print.unwrap().before_mm.unwrap();
    let signature_bottom = |result: &JobResult| {
        result.editor_pages.as_ref().unwrap()[0]
            .regions
            .iter()
            .filter(|r| {
                matches!(
                    r.part,
                    RegionPart::SignatureLeft | RegionPart::SignatureRight
                )
            })
            .map(|r| r.rect_mm.y + r.rect_mm.height)
            .reduce(f64::max)
            .unwrap()
    };
    let original = run(&task).unwrap();
    assert_eq!(original.page_count, 1);
    assert_eq!(task.template.page.margins_mm.bottom, 0.0);
    // Положение зависит от метрик шрифта. Отсчитываем шаги редактора от
    // измеренного края подписей, независимо от высоты остальных блоков.
    let last_step = ((210.0 - signature_bottom(&original)) * 10.0).floor();
    for (steps, expected_pages) in [(last_step - 2.0, 1), (last_step, 4)] {
        task.template.blocks[last].print.as_mut().unwrap().before_mm =
            Some(before + (steps / 10.0) as f32);
        task.template.validate().unwrap();
        let preview = run(&task).unwrap();
        assert_eq!(preview.page_count, expected_pages);
        assert_eq!(preview.split_acts, u32::from(expected_pages > 1));
        if expected_pages == 1 {
            let bottom = signature_bottom(&preview);
            assert!((bottom - signature_bottom(&original) - steps / 10.0).abs() < 0.001);
            assert!(bottom <= 210.0 - 25.4 / 110.0 / 2.0);
        }
        let printed = run(&Job {
            output: JobOutput::Pdf,
            ..task.clone()
        })
        .unwrap();
        assert_eq!(printed.page_count, expected_pages);
        assert_eq!(printed.split_acts, preview.split_acts);
    }
}

#[test]
fn split_acts_count_original_documents() {
    let kind = DocumentKind::IntakeAct;
    let short = sample_data(kind);
    let mut long = short.clone();
    long.values
        .insert("order.malfunction".into(), "осмотр ".repeat(1000));
    let mut task = job(standard_template(kind), 2, JobOutput::Pdf);
    task.docs = vec![short, long.clone()];
    let mut compiled = Vec::new();
    let batch = run_job(&task, &mut |i| compiled.push(i)).unwrap();
    assert_eq!(compiled, [0, 1]);
    assert!(batch.page_count > 3);
    assert_eq!(batch.split_acts, 1);

    task.docs = vec![long];
    task.pages = Some(PageSelection::parse("1").unwrap());
    let first_page = run(&task).unwrap();
    assert_eq!(first_page.page_count, 1);
    assert_eq!(first_page.split_acts, 1);
    task.output = JobOutput::Png { dpi: 72 };
    let png = run(&task).unwrap();
    assert_eq!(pages(&png).len(), 1);
    assert_eq!(png.split_acts, 1);

    task.pages = None;
    task.output = JobOutput::Pdf;
    task.options.intake_copies = Some(mw_docs::IntakeCopies::Client);
    let one_client = run(&task).unwrap();
    assert!(one_client.page_count > 1);
    assert_eq!(one_client.split_acts, 0);
    task.options.intake_copies = None;
    task.template.layout = Layout::SheetPerCopy;
    let sheet_per_copy = run(&task).unwrap();
    assert!(sheet_per_copy.page_count > 1);
    assert_eq!(sheet_per_copy.split_acts, 0);
}

#[test]
fn png_job_gives_a_page_each() {
    let result = run(&job(sticker(), 2, JobOutput::Png { dpi: 72 })).unwrap();
    let pages = pages(&result);
    assert_eq!((pages.len(), result.page_count), (2, 2));
    assert!(pages.iter().all(|p| p.starts_with(b"\x89PNG")));
}

#[test]
fn page_limits_hold() {
    let mut one = job(sticker(), 1, JobOutput::Pdf);
    one.limits.max_pages = 0;
    let r = run(&one);
    assert!(matches!(r, Err(DocsError::TooManyPages(1))), "{r:?}");

    let mut two = job(sticker(), 2, JobOutput::Pdf);
    two.limits.max_total_pages = 1;
    let mut compiled = Vec::new();
    let r = run_job(&two, &mut |i| compiled.push(i));
    assert!(matches!(r, Err(DocsError::TooManyPages(2))), "{r:?}");
    assert!(
        compiled.is_empty(),
        "у двух документов не меньше двух страниц"
    );

    let mut copies = job(
        standard_template(DocumentKind::IntakeAct),
        2,
        JobOutput::Pdf,
    );
    copies.template.layout = Layout::SheetPerCopy;
    copies.limits.max_total_pages = 3;
    let result = run_job(&copies, &mut |i| compiled.push(i));
    assert!(
        matches!(result, Err(DocsError::TooManyPages(4))),
        "{result:?}"
    );
    assert!(
        compiled.is_empty(),
        "по два отдельных листа на каждый заказ"
    );
}

/// Растр проверяется до построения: PDF того же задания предел пикселей не трогает.
#[test]
fn raster_limit_holds() {
    let mut raster = job(sticker(), 1, JobOutput::Png { dpi: 72 });
    raster.limits.max_raster_pixels = 1.0;
    let mut compiled = Vec::new();
    let r = run_job(&raster, &mut |i| compiled.push(i));
    assert!(matches!(r, Err(DocsError::TooManyPixels)), "{r:?}");
    assert!(
        compiled.is_empty(),
        "размер наклейки известен до компиляции"
    );
    raster.output = JobOutput::Pdf;
    run(&raster).unwrap();
}

#[test]
fn raster_preflight_uses_the_effective_page_size_and_rounds_like_png() {
    let mut raster = job(sticker(), 1, JobOutput::Png { dpi: 600 });
    raster.template.page.size = PageSize::Custom {
        width_mm: 420.0,
        height_mm: 420.0,
    };
    let mut compiled = Vec::new();
    let result = run_job(&raster, &mut |i| compiled.push(i));
    assert!(
        matches!(result, Err(DocsError::TooManyPixels)),
        "{result:?}"
    );
    assert!(compiled.is_empty());

    // Введённый размер заменяет размер шаблона. 58×40 мм при 203 dpi — 464×320 точек.
    raster.output = JobOutput::Png { dpi: 203 };
    raster.options.label_mm = Some((58.0, 40.0));
    raster.limits.max_raster_pixels = 148_480.0;
    let result = run(&raster).unwrap();
    let image = image::load_from_memory(&pages(&result)[0]).unwrap();
    assert_eq!((image.width(), image.height()), (464, 320));
    raster.limits.max_raster_pixels = 148_479.0;
    let result = run_job(&raster, &mut |i| compiled.push(i));
    assert!(
        matches!(result, Err(DocsError::TooManyPixels)),
        "{result:?}"
    );
    assert!(compiled.is_empty());
}

#[test]
fn budget_includes_the_last_compile_notification_and_building_the_file() {
    let mut task = job(sticker(), 1, JobOutput::Png { dpi: 72 });
    run(&task).unwrap();
    task.limits.budget = Duration::from_millis(500);
    let mut notified = false;
    let result = run_job(&task, &mut |_| {
        notified = true;
        std::thread::sleep(Duration::from_millis(510));
    });
    assert!(notified);
    assert!(matches!(result, Err(DocsError::TooSlow)), "{result:?}");
}

#[test]
fn budget_stops_between_documents() {
    let mut job = job(sticker(), 2, JobOutput::Pdf);
    job.limits.budget = Duration::ZERO;
    let mut compiled = Vec::new();
    let r = run_job(&job, &mut |i| compiled.push(i));
    assert!(matches!(r, Err(DocsError::TooSlow)), "{r:?}");
    assert!(compiled.is_empty(), "{compiled:?}");
}

#[test]
fn job_logo_reaches_every_document() {
    let mut template = sticker();
    template.blocks = vec![Block {
        print: None,
        copies: CopyFilter::Both,
        body: BlockBody::Logo {
            width_mm: 30.0,
            height_mm: 15.0,
            align: Align::Center,
        },
    }];
    let mut with_logo = job(template.clone(), 2, JobOutput::Pdf);
    with_logo.logo = Some(png(40, 20));
    let image = b"/Image";
    let printed = run(&with_logo).unwrap();
    assert!(
        pdf(&printed).windows(image.len()).any(|w| w == image),
        "в PDF нет картинки"
    );

    // Логотип задания — на каждом листе; свой логотип документа не читается.
    with_logo.output = JobOutput::Png { dpi: 72 };
    let mut without = job(template, 2, JobOutput::Png { dpi: 72 });
    for doc in &mut without.docs {
        doc.logo = Some(png(40, 20));
    }
    let with_logo = run(&with_logo).unwrap();
    let without = run(&without).unwrap();
    let (with_logo, without) = (pages(&with_logo), pages(&without));
    assert_eq!((with_logo.len(), without.len()), (2, 2));
    for (i, (a, b)) in with_logo.iter().zip(without).enumerate() {
        assert_ne!(a, b, "лист {i}: логотипа нет");
        let page = image::load_from_memory(a).unwrap().into_rgb8();
        assert!(
            page.pixels().any(|p| p.0 == [40, 90, 160]),
            "лист {i}: потерян цвет логотипа"
        );
    }
}

#[test]
fn qr_advice_uses_the_printed_column_and_only_selected_labels() {
    let mut job = job(sticker(), 4, JobOutput::Png { dpi: 110 });
    job.options.dpi = Some(203);
    job.options.label_mm = Some((26.0, 40.0));
    job.template.page.margins_mm = mw_docs::model::Margins {
        left: 2.0,
        right: 2.0,
        top: 2.0,
        bottom: 2.0,
    };
    // У блока 20 мм, но в колонке остаётся 10 мм.
    let code = Block {
        print: None,
        copies: CopyFilter::Both,
        body: BlockBody::Qr {
            qr_icon: None,
            link: "{фирма.телеграм}".into(),
            size_mm: 20.0,
            caption: String::new(),
            align: Align::Center,
        },
    };
    job.template.blocks = vec![Block {
        print: None,
        copies: CopyFilter::Both,
        body: BlockBody::Columns {
            columns: vec![vec![code], vec![]],
            gap_mm: 2.0,
        },
    }];
    // 14, 80 и 60 байт занимают 21, 37 и 33 модуля. Пустая ссылка не рисуется.
    for (doc, text) in job.docs.iter_mut().zip([
        "a".repeat(14),
        "я".repeat(40),
        "b".repeat(60),
        String::new(),
    ]) {
        doc.values.insert("link.telegram".into(), text);
    }
    assert_eq!(job.template.validate(), Ok(()));
    let all = run(&job).unwrap();
    assert_eq!(all.page_count, 4);
    assert_eq!(all.qr_min_size_mm, Some(14));
    for (pages, expected) in [("1,4", None), ("2", Some(14)), ("3", Some(13))] {
        job.pages = Some(PageSelection::parse(pages).unwrap());
        assert_eq!(run(&job).unwrap().qr_min_size_mm, expected, "{pages}");
    }
    job.pages = None;
    job.options.label_mm = Some((40.0, 40.0));
    assert_eq!(run(&job).unwrap().qr_min_size_mm, None);
}

#[test]
fn qr_advice_clears_at_exactly_three_dots_per_module() {
    let mut job = job(sticker(), 1, JobOutput::Png { dpi: 110 });
    job.options.dpi = Some(127);
    for (size_mm, expected) in [(14.99, Some(15)), (15.0, None)] {
        job.template.blocks = vec![Block {
            print: None,
            copies: CopyFilter::Both,
            body: BlockBody::Qr {
                qr_icon: None,
                link: "https://example.org/".into(),
                size_mm,
                caption: String::new(),
                align: Align::Center,
            },
        }];
        assert_eq!(run(&job).unwrap().qr_min_size_mm, expected, "{size_mm} мм");
    }
}

#[test]
fn qr_advice_requires_a_label_and_a_known_printer() {
    let mut job = job(sticker(), 1, JobOutput::Png { dpi: 72 });
    job.template.blocks = vec![Block {
        print: None,
        copies: CopyFilter::Both,
        body: BlockBody::Qr {
            qr_icon: None,
            link: "x".repeat(60),
            size_mm: 10.0,
            caption: String::new(),
            align: Align::Center,
        },
    }];
    assert_eq!(run(&job).unwrap().qr_min_size_mm, None);
    job.options.dpi = Some(203);
    job.template.kind = DocumentKind::CellSticker;
    assert_eq!(run(&job).unwrap().qr_min_size_mm, Some(13));
    job.template.kind = DocumentKind::IssueAct;
    assert_eq!(run(&job).unwrap().qr_min_size_mm, None);
}

#[test]
fn job_round_trips_as_json() {
    let mut job = job(sticker(), 2, JobOutput::Png { dpi: 203 });
    job.options = RenderOptions {
        intake_copies: None,
        label_mm: Some((58.0, 40.0)),
        offset_mm: (0.5, -1.25),
        dpi: Some(203),
    };
    job.docs[1].blank = true;
    job.docs[1].barcode = None;
    job.limits.budget = Duration::from_millis(25_500);
    job.pages = Some(PageSelection::parse("2").unwrap());
    let back: Job = serde_json::from_str(&serde_json::to_string(&job).unwrap()).unwrap();
    assert_eq!(back, job);

    // Задание без `pages` — все страницы: так читается и кадр, где выбора страниц нет.
    let mut without = serde_json::to_value(&job).unwrap();
    assert!(without.as_object_mut().unwrap().remove("pages").is_some());
    assert!(without.get("include_regions").is_none());
    let back: Job = serde_json::from_value(without).unwrap();
    assert!(!back.include_regions);
    assert_eq!(back.pages, None);

    // Логотип в JSON не входит: по проводу он идёт отдельно.
    job.logo = Some(png(4, 4));
    job.docs[0].logo = Some(png(4, 4));
    let back: Job = serde_json::from_str(&serde_json::to_string(&job).unwrap()).unwrap();
    assert!(
        back.logo.is_none() && back.docs[0].logo.is_none(),
        "{back:?}"
    );
}

/// С выбором страниц в файле только они, и `page_count` — их число; страница за концом — `NoPages`.
#[test]
fn a_job_exports_only_the_chosen_pages() {
    let mut job = job(sticker(), 2, JobOutput::Png { dpi: 72 });
    // Вторая наклейка без штрихкода: листы различимы.
    job.docs[1].barcode = None;
    let full = run(&job).unwrap();
    let all = pages(&full);
    assert_ne!(all[0], all[1]);

    job.pages = Some(PageSelection::parse("2").unwrap());
    let chosen = run(&job).unwrap();
    assert_eq!(chosen.page_count, 1);
    assert_eq!(pages(&chosen), &all[1..]);

    job.output = JobOutput::Pdf;
    let pdf_result = run(&job).unwrap();
    assert_eq!(pdf_result.page_count, 1);
    assert!(pdf(&pdf_result).starts_with(b"%PDF"));

    job.pages = Some(PageSelection::parse("1,3").unwrap());
    let r = run(&job);
    assert!(matches!(r, Err(DocsError::NoPages)), "{r:?}");
}

#[test]
fn debug_never_contains_customer_data_or_logo_bytes() {
    let mut job = job(sticker(), 1, JobOutput::Pdf);
    let logo: Arc<[u8]> = Arc::from([203, 121, 119, 89]);
    job.logo = Some(logo.clone());
    let data = &mut job.docs[0];
    data.logo = Some(logo);
    data.values
        .insert("client.name".into(), "Тестов Секрет".into());
    data.values.insert("other".into(), "zz-private".into());
    data.barcode = Some("private-code".into());
    for text in [
        format!("{data:?}"),
        format!("{data:#?}"),
        format!("{job:?}"),
        format!("{job:#?}"),
    ] {
        for secret in ["Секрет", "203", "zz-private", "private-code"] {
            assert!(!text.contains(secret), "утечка в Debug");
        }
    }
}

#[test]
fn editor_regions_only_for_a_single_complete_png_preview() {
    let mut task = job(sticker(), 1, JobOutput::Png { dpi: 72 });
    let ordinary = run(&task).unwrap();
    assert!(ordinary.editor_pages.is_none());
    task.include_regions = true;
    let marked = run(&task).unwrap();
    assert!(pages(&marked) == pages(&ordinary));
    assert!(!marked.editor_pages.unwrap()[0].regions.is_empty());
    task.pages = Some(PageSelection::parse("1").unwrap());
    assert!(run(&task).unwrap().editor_pages.is_none());
    task.pages = None;
    task.docs.push(sample_data(DocumentKind::Sticker));
    assert!(run(&task).unwrap().editor_pages.is_none());
    task.docs.pop();
    task.output = JobOutput::Pdf;
    assert!(run(&task).unwrap().editor_pages.is_none());
}
