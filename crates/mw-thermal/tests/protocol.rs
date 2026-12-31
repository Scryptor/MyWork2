#![allow(clippy::unwrap_used)]
use image::{GrayImage, Luma};
use mw_thermal::{LabelProfile, build_job, raster};

#[test]
fn driver_page_does_not_cut_black_pixels_even_in_a_partial_byte() {
    let mut page = mw_thermal::Bitmap {
        stride: 4,
        height: 2,
        data: vec![0xFF, 0x80, 0, 0, 0, 0, 0, 0],
        clipped: false,
    };
    for width in 1..=32 {
        for offset in 0..32 {
            page.data.fill(0);
            page.data[4 + offset / 8] = 0x80 >> (offset % 8);
            assert_eq!(
                page.exceeds_width(width),
                offset >= width as usize,
                "{offset}, {width}"
            );
        }
    }
}

#[test]
fn matches_roll_and_roundtrips() {
    let p = LabelProfile::small();
    let mut paper = GrayImage::from_pixel(508, 177, Luma([255]));
    paper.put_pixel(0, 0, Luma([149]));
    paper.put_pixel(1, 0, Luma([150]));
    paper.put_pixel(7, 0, Luma([0]));
    paper.put_pixel(507, 175, Luma([0]));
    let bits = raster(&p, &paper, false).unwrap();
    assert_eq!(
        (bits.stride, bits.height, bits.data.len()),
        (64, 176, 11264)
    );
    assert_eq!(bits.data[0], 0x81);
    assert_eq!(bits.data[11263], 0x10);
    paper.put_pixel(0, 0, Luma([0]));
    paper.put_pixel(1, 0, Luma([255]));
    assert_eq!(bits.preview(&p, false).unwrap(), paper);
    let mut other = bits.clone();
    other.data[0] = 1;
    let job = build_job(&p, &[bits.clone(), other.clone()], 2).unwrap();
    let header = b"^Q15,3\r\n^W43\r\n^AT\r\n^C1\r\n";
    let format = b"^P2\r\n^L\r\nQ0,0,64,176\r\n";
    let end = b"\r\nE\r\n";
    assert_eq!(
        job,
        [
            header.as_slice(),
            format,
            &bits.data,
            end,
            format,
            &other.data,
            end
        ]
        .concat()
    );
}

#[test]
fn rotates_before_physical_shift_and_does_not_duplicate_it() {
    let mut p = LabelProfile::large();
    p.x_shift = -12;
    p.y_shift = 6;
    let mut page = GrayImage::from_pixel(472, 685, Luma([255]));
    page.put_pixel(15, 20, Luma([0]));
    let b = raster(&p, &page, true).unwrap();
    assert_eq!((b.stride, b.height, b.data.len()), (86, 471, 40506));
    assert_eq!(b.data[21 * 86 + 81], 8);
    assert_eq!(b.preview(&p, true).unwrap(), page);
    page.put_pixel(468, 679, Luma([0]));
    let b = raster(&p, &page, true).unwrap();
    assert!(b.clipped);
    assert_eq!(b.preview(&p, true).unwrap()[(468, 679)], Luma([255]));
    p.x_shift = 12;
    assert_eq!(raster(&p, &page, true).unwrap().stride, 88);
}

#[test]
fn malformed_size_or_payload_never_produces_printer_bytes() {
    let mut p = LabelProfile::small();
    assert!(raster(&p, &GrayImage::new(15, 43), false).is_err());
    let img = GrayImage::new(508, 177);
    let mut b = raster(&p, &img, false).unwrap();
    for n in [0, 500, 1000] {
        assert!(build_job(&p, &[b.clone(), b.clone()], n).is_err());
    }
    b.data.pop();
    assert!(build_job(&p, &[b], 1).is_err());
    for size in [0., f64::NAN, f64::INFINITY, 1e20] {
        p.width_mm = size;
        assert!(raster(&p, &img, false).is_err());
    }
    let p = LabelProfile {
        dpi: 203,
        ..LabelProfile::large()
    };
    assert_eq!(p.dimensions().unwrap(), (464, 320));
}
