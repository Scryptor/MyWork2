#![allow(clippy::unwrap_used)]
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;

fn png(w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
    let mut bytes = Cursor::new(vec![]);
    RgbaImage::from_pixel(w, h, Rgba(color))
        .write_to(&mut bytes, ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

#[test]
fn accepts_only_small_visible_static_png() {
    let good = png(96, 96, [0, 0, 0, 128]);
    let parse = |bytes: &[u8]| Icon::parse(&format!("png:{}", STANDARD.encode(bytes)));
    assert!(parse(&good).unwrap().is_some());
    for bad in [
        png(97, 1, [0, 0, 0, 255]),
        png(1, 97, [0, 0, 0, 255]),
        png(2, 2, [255, 0, 0, 0]),
        png(3, 1, [255, 255, 255, 255]),
        good[..good.len() - 1].to_vec(),
        b"<svg/>".to_vec(),
        [good.clone(), b"<svg/>".to_vec()].concat(),
        [good.clone(), vec![0; 48 * 1024]].concat(),
    ] {
        assert!(parse(&bad).is_err());
    }
    let mut corrupt = good;
    corrupt[31] ^= 1;
    assert!(parse(&corrupt).is_err());
    assert!(Icon::parse("").unwrap().is_none());
    for bad in [
        "unknown",
        "png:",
        "png:#%",
        "/tmp/vk.png",
        "https://example.org/test.png",
    ] {
        assert!(Icon::parse(bad).is_err());
    }
}

#[test]
fn presets_keep_cyrillic_byte_data_and_maximum_capacity() {
    for text in ["АБВГД", "https://example.org/ИВАНОВ", &"a".repeat(1273)] {
        let code = icon_code(text).unwrap();
        assert_eq!(code.error_correction_level(), EcLevel::H);
        let mut images = std::collections::HashSet::new();
        for name in ["vk", "max", "telegram", "whatsapp", "yandex_maps", "2gis"] {
            let icon = Icon::parse(name).unwrap().unwrap();
            let overlay = icon.svg(&code, text).unwrap();
            assert!(overlay.contains("data:image/png;base64,"));
            // На длинных ссылках растущий рисунок может выглядеть для
            // сканера как дополнительный угловой маркер.
            assert!(overlay.contains(r#"width="5" height="5" xlink:href="#));
            assert!(images.insert(overlay));
            assert!(icon.svg(&code, "не та строка").is_err());
        }
    }
    assert!(icon_code(&"a".repeat(1274)).is_err());
}
