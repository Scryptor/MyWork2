#![allow(clippy::unwrap_used)]
use chrono::NaiveDate;
use image::{Rgba, RgbaImage};
use mw_thermal::{Images, LabelProfile, LabelSpec, catalog, prepare, raster, search_icons};
use serde_json::json;

#[test]
fn every_form_uses_the_same_axes_and_visible_ink() {
    let mut images = Images::new();
    images.insert(
        "demo".to_string(),
        RgbaImage::from_pixel(8, 8, Rgba([0, 0, 0, 255])),
    );
    for t in catalog() {
        for p in [LabelProfile::small(), LabelProfile::large()] {
            for rotated in [false, true] {
                let mut values = json!({"orientation":if rotated {"portrait"} else {"landscape"}});
                match t.id.as_str() {
                    "text" => values["text"] = json!("Ж ё № ₽ × Ø ± µ Ω →\nКабели USB-C"),
                    "image" => values["image"] = json!("demo"),
                    "cable_flag" if rotated => values["diameter"] = json!(1),
                    _ => {}
                }
                let form = prepare(&LabelSpec::new(&t.id, values), NaiveDate::MIN).unwrap();
                let r = form.render(&p, 0, &images);
                if rotated && p.width_mm == 43. && t.id == "cable_flag" {
                    assert!(r.is_err_and(|e| e.contains("6 мм") && e.contains("альбомн")));
                    continue;
                }
                let r = r.unwrap_or_else(|e| panic!("{} {} {} {e}", t.id, p.id, rotated));
                assert_eq!(r.rotated, rotated);
                assert!(
                    r.image.iter().filter(|v| **v < 150).count() > 30,
                    "{}",
                    t.id
                );
                assert!(
                    r.warnings.is_empty(),
                    "{} {} {} {:?}",
                    t.id,
                    p.id,
                    rotated,
                    r.warnings
                );
                let b = raster(&p, &r.image, rotated).unwrap();
                assert!(!b.clipped, "{} {}", t.id, p.id);
                assert_eq!(
                    b.preview(&p, rotated).unwrap().dimensions(),
                    r.image.dimensions()
                );
            }
        }
    }
}

#[test]
fn icons_and_layout_are_validated() {
    for (q, id) in [
        ("чип", "fx:el_ic"),
        ("PCB", "fx:pcb"),
        ("разъём", "fx:usb_c"),
        ("SOIC", "fx:soic8"),
        ("резистор", "fx:el_resistor"),
        ("cpu", "ti:cpu"),
    ] {
        assert!(search_icons(q).iter().any(|entry| entry.id == id), "{q}");
        assert_eq!(
            search_icons(id).first().map(|icon| icon.id.as_str()),
            Some(id)
        );
    }
    let render = |l| {
        prepare(
            &LabelSpec::new(
                "editor",
                json!({"layout":{"width":43,"height":15,"layers":[l]}}),
            ),
            NaiveDate::MIN,
        )
        .and_then(|s| s.render(&LabelProfile::small(), 0, &Images::new()))
    };
    for kind in ["other", "image", "icon"] {
        assert!(render(json!({"kind":kind,"x":0,"y":0,"w":10,"h":10})).is_err());
    }
    let mut text = json!({"kind":"text","x":1,"y":1,"w":15,"h":6,"runs":[{"text":"Стенд","size":28,"bold":true}],"auto":false});
    assert!(!render(text.clone()).unwrap().warnings.is_empty());
    text["auto"] = json!(true);
    assert!(render(text.clone()).unwrap().warnings.is_empty());
    text["x"] = json!(-1);
    assert!(render(text).is_err());
}

#[test]
fn center_of_a_cable_flag_is_empty() {
    let s = prepare(
        &LabelSpec::new("cable_flag", json!({"diameter":5,"marks":false})),
        NaiveDate::MIN,
    )
    .unwrap();
    let mut p = LabelProfile::small();
    let r = s.render(&p, 0, &Images::new()).unwrap();
    let half = ((std::f64::consts::PI * 5. + 1.) * p.dots_per_mm() / 2.).floor() as i32;
    let center = r.image.width() as i32 / 2;
    assert!(
        r.image
            .enumerate_pixels()
            .all(|(x, _, c)| (x as i32 - center).abs() >= half || c.0[0] == 255)
    );
    p.width_mm = 27.;
    assert!(s.render(&p, 0, &Images::new()).is_err());

    let with_marks = prepare(
        &LabelSpec::new(
            "cable_flag",
            json!({"text":"USB-C · стенд 2","diameter":5,"marks":true}),
        ),
        NaiveDate::MIN,
    )
    .unwrap();
    for mut roll in [LabelProfile::small(), LabelProfile::large()] {
        let flag = with_marks.render(&roll, 0, &Images::new()).unwrap();
        let boundary = (flag.image.width()
            - ((std::f64::consts::PI * 5. + 1.) * roll.dots_per_mm()).round() as u32)
            / 2;
        for y in [12, flag.image.height() - 13] {
            assert_eq!(
                flag.image[(boundary, y)].0[0],
                0,
                "метка сгиба на расстоянии 1 мм"
            );
        }
        for shift in [1, 5, -5] {
            roll.y_shift = shift;
            assert!(
                !raster(&roll, &flag.image, false).unwrap().clipped,
                "{} сдвиг {shift}",
                roll.name
            );
        }
    }
    let narrow = prepare(
        &LabelSpec::new("cable_flag", json!({"diameter":5,"orientation":"portrait"})),
        NaiveDate::MIN,
    )
    .unwrap();
    assert!(
        narrow
            .render(&LabelProfile::small(), 0, &Images::new())
            .is_err_and(|e| e.contains("альбомн"))
    );
}

#[test]
fn narrow_image_and_transparent_edges_do_not_leak_black_ink() {
    let mut images = Images::new();
    images.insert(
        "line".into(),
        RgbaImage::from_pixel(1, 1024, Rgba([0, 0, 0, 0])),
    );
    let s = prepare(
        &LabelSpec::new("image", json!({"image":"line","dither":true})),
        NaiveDate::MIN,
    )
    .unwrap();
    let r = s.render(&LabelProfile::small(), 0, &images).unwrap();
    assert!(r.image.iter().all(|v| *v == 255));
    assert!(!r.warnings.is_empty());
}

#[test]
fn narrow_title_does_not_push_subtitle_to_bottom_and_unknown_ink_is_reported() {
    let p = LabelProfile::large();
    let render = |text: &str, font: &str| {
        prepare(
            &LabelSpec::new("text", json!({"text":text,"font":font})),
            NaiveDate::MIN,
        )
        .and_then(|s| s.render(&p, 0, &Images::new()))
        .unwrap()
    };
    let r = render("Кабели USB-C\nСтенд 2", "sans");
    let rows: Vec<_> = r
        .image
        .rows()
        .enumerate()
        .filter(|(_, row)| row.clone().any(|px| px[0] < 150))
        .map(|(i, _)| i)
        .collect();
    assert!(rows.windows(2).all(|pair| pair[1] - pair[0] < 60));
    let fonts = mw_thermal::font_list();
    assert_eq!(fonts.len(), 26);
    for (id, _) in fonts {
        let r = render("Ж ё № ₽ × ⌀ ± µ Ω →", id);
        assert!(r.warnings.is_empty(), "{id} {:?}", r.warnings);
    }
    assert!(!render("Модуль 🧰", "sans").warnings.is_empty());
}

#[test]
fn layer_order_hidden_layers_and_code_fields_are_preserved() {
    let image = json!({"kind":"image","src":"white","x":0,"y":0,"w":30,"h":15});
    let rect = json!({"kind":"rect","filled":true,"x":5,"y":3,"w":10,"h":9});
    let code = json!({"kind":"code","code":"qr","data":"МК-1","x":4,"y":1,"w":12,"h":12});
    let mut images = Images::new();
    images.insert(
        "white".into(),
        RgbaImage::from_pixel(2, 1, Rgba([255, 255, 255, 255])),
    );
    let render = |layers| {
        prepare(
            &LabelSpec::new(
                "editor",
                json!({"layout":{"width":43,"height":15,"layers":layers}}),
            ),
            NaiveDate::MIN,
        )
        .and_then(|s| s.render(&LabelProfile::small(), 0, &images))
        .unwrap()
    };
    assert!(render(json!([image, rect])).image.iter().all(|c| *c == 255));
    assert!(render(json!([rect, image])).warnings.is_empty());
    assert!(!render(json!([rect, code])).warnings.is_empty());
    let mut hidden = rect.clone();
    hidden["hidden"] = json!(true);
    let clean = render(json!([hidden, code]));
    assert!(clean.warnings.is_empty());
    assert_eq!(clean.codes, ["МК-1"]);
}

#[test]
fn narrow_roll_probe_keeps_the_frame_and_the_sequence_number() {
    let probe = prepare(
        &LabelSpec::new("probe", json!({"count":10})),
        NaiveDate::MIN,
    )
    .unwrap();
    for (width_mm, height_mm) in [
        (5., 5.),
        (5., 10.),
        (10., 5.),
        (9., 6.),
        (8., 31.),
        (7., 12.),
        (12., 12.),
    ] {
        let p = LabelProfile {
            width_mm,
            height_mm,
            q_length: height_mm as u16,
            window_mm: width_mm as u16,
            name: "Термоэтикетки · мелкие детали".into(),
            ..LabelProfile::large()
        };
        let images = Images::new();
        let mut results = vec![];
        for n in [0, 9] {
            let r = probe
                .render(&p, n, &images)
                .unwrap_or_else(|e| panic!("{width_mm} x {height_mm}: {e}"));
            assert!(
                r.warnings.is_empty(),
                "{width_mm} x {height_mm}: {:?}",
                r.warnings
            );
            let (w, h) = r.image.dimensions();
            // При 300 dpi отступ 1,35 мм равен 16 точкам, толщина рамки — 3.
            let dark = |x: u32, y: u32| r.image[(x, y)][0] < 150;
            assert_eq!((0..w).find(|&x| dark(x, h / 2)), Some(16));
            assert_eq!((0..w).rfind(|&x| dark(x, h / 2)), Some(w - 17));
            assert_eq!((0..h).find(|&y| dark(w / 2, y)), Some(16));
            assert_eq!((0..h).rfind(|&y| dark(w / 2, y)), Some(h - 17));
            assert!((20..w - 20).any(|x| (20..h - 20).any(|y| dark(x, y))));
            assert!(!raster(&p, &r.image, false).unwrap().clipped);
            results.push(r.image);
        }
        assert_ne!(results[0], results[1]);
    }
}
