#![allow(clippy::unwrap_used)]
use chrono::NaiveDate;
use mw_thermal::{Images, LabelProfile, LabelSpec, prepare, raster};
use serde_json::json;

// Один красный пиксель, при пороговой печати получается чёрный квадрат.
const RED_PNG: &str = "png:iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGN4rWEOAANMAUt//wpHAAAAAElFTkSuQmCC";

#[test]
fn code_payload_differs_from_display_only_by_explicit_choice() {
    let s = prepare(
        &LabelSpec::new("serial", json!({"start":42,"count":2})),
        NaiveDate::MIN,
    )
    .unwrap();
    assert_eq!(s.pages[0].lines[0], "№ 0042");
    assert_eq!(s.pages[0].code.as_ref().unwrap().data, "0042");
    let gs1 = |data| {
        prepare(
            &LabelSpec::new("code2d", json!({"kind":"gs1","data":data})),
            NaiveDate::MIN,
        )
        .unwrap()
    };
    for sep in ["<GS>", "{GS}", r"\x1d", "\x1d"] {
        let p = gs1(format!("10AAA{sep}21234"));
        assert_eq!(p.pages[0].code.as_ref().unwrap().data, "10AAA\x1d21234");
    }
}

#[test]
fn invalid_linear_symbols_are_rejected_before_printing() {
    for (kind, valid, invalid) in [
        ("code128", "0042", "№ 0042"),
        ("ean13", "4006381333931", "4006381333930"),
        ("ean8", "96385074", "96385071"),
        ("upca", "036000291452", "036000291450"),
        ("code39", "TEST-4", "4@"),
        ("itf", "123456", "123"),
    ] {
        for (data, ok) in [(valid, true), (invalid, false)] {
            let s = prepare(
                &LabelSpec::new("barcode", json!({"kind":kind,"data":data})),
                NaiveDate::MIN,
            );
            assert_eq!(s.is_ok(), ok, "{kind} {data}");
        }
    }
}

#[test]
fn qr_decodes_after_portrait_rotation_and_offsets() {
    let raw = "Плата · Ж-42";
    let p = LabelProfile {
        x_shift: 7,
        y_shift: -2,
        ..LabelProfile::large()
    };
    let s = prepare(
        &LabelSpec::new("code2d", json!({"data":raw,"orientation":"portrait"})),
        NaiveDate::MIN,
    )
    .unwrap();
    let r = s.render(&p, 0, &Images::new()).unwrap();
    let image = raster(&p, &r.image, true)
        .unwrap()
        .preview(&p, true)
        .unwrap();
    let mut prep = rqrr::PreparedImage::prepare_from_greyscale(
        image.width() as usize,
        image.height() as usize,
        |x, y| image[(x as u32, y as u32)][0],
    );
    assert_eq!(prep.detect_grids()[0].decode().unwrap().1, raw);
}

#[test]
fn qr_icons_survive_quick_forms_editor_and_thermal_raster() {
    let p = LabelProfile::large();
    let raw = "https://example.org/ИВАНОВ";
    for icon in ["telegram", RED_PNG] {
        for (name, values, expected) in [
            ("text_qr", json!({"data":raw,"qr_icon":icon}), raw),
            ("code2d", json!({"data":raw,"qr_icon":icon}), raw),
            (
                "serial",
                json!({"start":42,"count":1,"code":"qr","qr_icon":icon}),
                "0042",
            ),
            (
                "editor",
                json!({"layout":{"width":58,"height":40,"layers":[
                    {"kind":"code","code":"qr","data":raw,"qr_icon":icon,"x":4,"y":4,"w":30,"h":30}
                ]}}),
                raw,
            ),
        ] {
            let spec = LabelSpec::new(name, values);
            let s = prepare(&spec, NaiveDate::MIN).unwrap();
            let r = s.render(&p, 0, &Images::new()).unwrap();
            let image = raster(&p, &r.image, false)
                .unwrap()
                .preview(&p, false)
                .unwrap();
            assert!(image.iter().all(|c| matches!(c, 0 | 255)));
            let mut prep = rqrr::PreparedImage::prepare_from_greyscale(
                image.width() as usize,
                image.height() as usize,
                |x, y| image[(x as u32, y as u32)][0],
            );
            let grids = prep.detect_grids();
            assert_eq!(grids.len(), 1, "{name}");
            let (meta, text) = grids[0].decode().unwrap();
            assert_eq!(text, expected, "{name}");
            assert_eq!(meta.ecc_level, 2, "{name}");
        }
    }
}

#[test]
fn qr_icons_reject_invalid_input_and_unsafe_print_size() {
    for (name, values) in [
        ("code2d", json!({"qr_icon":"png:ZmFrZQ=="})),
        ("code2d", json!({"qr_icon":false})),
        ("text_qr", json!({"code":"datamatrix","qr_icon":"vk"})),
        ("serial", json!({"code":"none","qr_icon":"vk"})),
        (
            "editor",
            json!({"layout":{"width":58,"height":40,"layers":[
                {"kind":"code","code":"qr","data":"ok","qr_icon":"../logo.png","x":4,"y":4,"w":30,"h":30}
            ]}}),
        ),
    ] {
        assert!(
            prepare(&LabelSpec::new(name, values), NaiveDate::MIN).is_err(),
            "{name}"
        );
    }
    let spec = LabelSpec::new("code2d", json!({"data":"x","qr_icon":"vk"}));
    let s = prepare(&spec, NaiveDate::MIN).unwrap();
    let code = s.pages[0].code.as_ref().unwrap();
    for side in [12, 38, 98] {
        assert!(code.image(side, side).unwrap_err().contains("значок"));
    }
}

#[test]
fn qr_icon_preserves_integer_modules_backing_and_quiet_zone() {
    let make = |icon| {
        let spec = LabelSpec::new("code2d", json!({"data":"42","qr_icon":icon}));
        let s = prepare(&spec, NaiveDate::MIN).unwrap();
        s.pages[0].code.as_ref().unwrap().image(101, 105).unwrap()
    };
    // Версия 2, по три точки на модуль, четыре модуля поля с каждой стороны.
    let telegram = make("telegram");
    let custom = make(RED_PNG);
    assert_eq!(telegram.dimensions(), (99, 99));
    assert_ne!(telegram, custom);
    for (x, y, p) in custom.enumerate_pixels() {
        if (42..57).contains(&x) && (42..57).contains(&y) {
            assert_eq!(p[0], 0);
        } else {
            assert_eq!(*p, telegram[(x, y)]);
            assert_eq!(*p, custom[(x / 3 * 3, y / 3 * 3)]);
            if !(12..87).contains(&x)
                || !(12..87).contains(&y)
                || ((39..60).contains(&x) && (39..60).contains(&y))
            {
                assert_eq!(p[0], 255);
            }
        }
    }
}
