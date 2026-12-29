#![allow(clippy::unwrap_used)]
use chrono::NaiveDate;
use mw_thermal::{Images, LabelProfile, LabelSpec, prepare, raster};
use serde_json::json;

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
