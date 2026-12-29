#![allow(clippy::unwrap_used)]
use image::{Rgb, RgbImage, imageops};
use mw_thermal::{LabelProfile, calibrate::*};

fn synthetic(dx: i32, dy: i32) -> RgbImage {
    RgbImage::from_fn(1704, 711, |x, y| {
        let (x, y) = (x as i32 - 90, y as i32 - 90);
        if !(0..1524).contains(&x) || !(0..531).contains(&y) {
            return Rgb([214, 206, 150]);
        }
        let (x, y) = (x - 3 * dx, y - 3 * dy);
        if ((48..1476).contains(&x)
            && (48..483).contains(&y)
            && (!(57..1467).contains(&x) || !(57..474).contains(&y)))
            || ((108..468).contains(&x) && (84..159).contains(&y))
        {
            Rgb([20, 20, 20])
        } else {
            Rgb([232, 230, 224])
        }
    })
}

#[test]
fn finds_shift_even_with_rotated_clipped_frame() {
    let p = LabelProfile::small();
    for (x, y, turn) in [(5, 9, 0), (-3, 30, 90)] {
        let mut image = synthetic(x, y);
        if turn != 0 {
            image = imageops::rotate90(&image);
        }
        let result = measure(&image, &p, turn).unwrap();
        assert_eq!(result.probes.len(), 1);
        let probe = &result.probes[0];
        let (dx, dy) = (probe.dx.unwrap(), probe.dy.unwrap());
        assert!((dx - f64::from(x)).abs() <= 0.7, "{dx}");
        assert!((dy - f64::from(y)).abs() <= 0.7, "{dy}");
        assert_eq!(result.y_shift, -y);
        if x == 5 {
            assert_eq!(result.window_mm, 45);
        }
        if y == 30 {
            assert_eq!(probe.bottom, None);
        }
    }
    let plain = RgbImage::from_pixel(600, 300, Rgb([245; 3]));
    assert!(measure(&plain, &p, 0).is_err());
    assert!(measure(&synthetic(0, 0), &p, 12).is_err());
}

#[test]
fn change_window_in_two_mm_steps_and_preserve_unmeasured_axis() {
    let mut p = LabelProfile::small();
    p.y_shift = 16;
    let m = suggest(
        &p,
        vec![Probe {
            dx: Some(25.5),
            ..Default::default()
        }],
    )
    .unwrap();
    assert_eq!((m.window_mm, m.x_shift, m.y_shift), (47, -2, 16));
}
