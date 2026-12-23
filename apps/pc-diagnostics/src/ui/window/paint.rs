//! Двойная буферизация GDI. В WM_PAINT нет обращения к процессам,
//! источникам данных и файловой системе. Фигуры подготовил поток окна.
use super::{Action, px, scene::*, wide};
use std::{collections::BTreeMap, rc::Rc};
use windows_sys::{
    Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::GetClientRect},
    w,
};

#[derive(Clone)]
pub(super) struct Frame {
    pub scene: Rc<Scene>,
    pub dpi: i32,
    pub hover: Option<Action>,
    pub focus: Option<Action>,
}

pub(super) fn rgb(color: Color) -> u32 {
    color.swap_bytes() >> 8
}

pub(super) fn font(size: i32, bold: bool, dpi: i32) -> HFONT {
    unsafe {
        CreateFontW(
            -px(size, dpi),
            0,
            0,
            0,
            if bold { FW_SEMIBOLD } else { FW_NORMAL } as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET.into(),
            OUT_DEFAULT_PRECIS.into(),
            CLIP_DEFAULT_PRECIS.into(),
            CLEARTYPE_QUALITY.into(),
            DEFAULT_PITCH.into(),
            w!("Segoe UI"),
        )
    }
}

fn scale(r: Rect, dpi: i32) -> RECT {
    RECT {
        left: px(r.x, dpi),
        top: px(r.y, dpi),
        right: px(r.x + r.w, dpi),
        bottom: px(r.y + r.h, dpi),
    }
}

fn box_shape(dc: HDC, r: RECT, fill: Option<Color>, stroke: Color, radius: i32, weight: i32) {
    unsafe {
        let brush = GetStockObject(if fill.is_some() { DC_BRUSH } else { NULL_BRUSH });
        let previous = SelectObject(dc, brush);
        if let Some(color) = fill {
            SetDCBrushColor(dc, rgb(color));
        }
        let pen = CreatePen(PS_SOLID, weight, rgb(stroke));
        let old = SelectObject(dc, pen);
        if radius > 0 {
            RoundRect(dc, r.left, r.top, r.right, r.bottom, radius * 2, radius * 2);
        } else {
            Rectangle(dc, r.left, r.top, r.right, r.bottom);
        }
        SelectObject(dc, old);
        DeleteObject(pen);
        SelectObject(dc, previous);
    }
}

fn icon(dc: HDC, area: RECT, kind: Icon, color: Color) {
    let point = |x: i32, y: i32| POINT {
        x: area.left + (x * (area.right - area.left) + 12) / 24,
        y: area.top + (y * (area.bottom - area.top) + 12) / 24,
    };
    let line = |input: &[(i32, i32)]| {
        let points: Vec<_> = input.iter().map(|&(x, y)| point(x, y)).collect();
        unsafe {
            Polyline(dc, points.as_ptr(), points.len() as i32);
        }
    };
    let rect = |x, y, w, h| line(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x, y)]);
    let circle = |x, y, w, h| {
        let p = point(x, y);
        let q = point(x + w, y + h);
        unsafe {
            Ellipse(dc, p.x, p.y, q.x, q.y);
        }
    };
    unsafe {
        let pen = CreatePen(
            PS_SOLID,
            ((area.right - area.left + 6) / 13).max(1),
            rgb(color),
        );
        let before = SelectObject(dc, pen);
        let brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
        match kind {
            Icon::Scan => {
                line(&[(2, 8), (2, 3), (8, 3)]);
                line(&[(16, 3), (22, 3), (22, 8)]);
                line(&[(2, 16), (2, 21), (8, 21)]);
                line(&[(16, 21), (22, 21), (22, 16)]);
                line(&[(2, 12), (7, 12), (10, 7), (14, 17), (17, 12), (22, 12)]);
            }
            Icon::Folder => line(&[
                (2, 20),
                (2, 5),
                (9, 5),
                (11, 8),
                (22, 8),
                (22, 20),
                (2, 20),
                (5, 11),
                (22, 11),
            ]),
            Icon::Keyboard => {
                rect(1, 5, 22, 14);
                for y in [9, 12] {
                    for x in [4, 8, 12, 16, 20] {
                        line(&[(x, y), (x + 1, y)]);
                    }
                }
                line(&[(7, 16), (17, 16)]);
            }
            Icon::Camera => {
                line(&[
                    (2, 8),
                    (7, 8),
                    (9, 5),
                    (15, 5),
                    (17, 8),
                    (22, 8),
                    (22, 20),
                    (2, 20),
                    (2, 8),
                ]);
                circle(8, 10, 8, 8);
            }
            Icon::Sound => {
                line(&[(2, 9), (6, 9), (12, 4), (12, 20), (6, 15), (2, 15), (2, 9)]);
                line(&[(16, 8), (18, 11), (18, 13), (16, 16)]);
                line(&[(19, 5), (22, 10), (22, 14), (19, 19)]);
            }
            Icon::Mic => {
                circle(8, 2, 8, 13);
                line(&[
                    (5, 11),
                    (5, 14),
                    (8, 17),
                    (12, 18),
                    (16, 17),
                    (19, 14),
                    (19, 11),
                ]);
                line(&[(12, 18), (12, 22)]);
                line(&[(8, 22), (16, 22)]);
            }
            Icon::Wifi => {
                for offset in [0, 4, 8] {
                    line(&[
                        (1 + offset, 9 + offset),
                        (6 + offset / 2, 6 + offset),
                        (12, 5 + offset),
                        (18 - offset / 2, 6 + offset),
                        (23 - offset, 9 + offset),
                    ]);
                }
                circle(11, 19, 3, 3);
            }
            Icon::Display => {
                rect(2, 3, 20, 14);
                line(&[(12, 17), (12, 21)]);
                line(&[(7, 21), (17, 21)]);
            }
            Icon::Pointer => {
                rect(2, 4, 20, 16);
                line(&[(2, 15), (22, 15)]);
                line(&[(12, 15), (12, 20)]);
            }
            Icon::Grid => {
                for x in [3, 14] {
                    for y in [3, 14] {
                        rect(x, y, 7, 7);
                    }
                }
            }
            Icon::Network => {
                rect(3, 3, 18, 14);
                line(&[(12, 17), (12, 21)]);
                line(&[(3, 21), (21, 21)]);
            }
            Icon::Bluetooth => line(&[(5, 6), (18, 17), (11, 22), (11, 2), (18, 7), (5, 18)]),
            Icon::Usb => {
                line(&[(12, 22), (12, 2), (9, 6), (15, 6), (12, 2)]);
                line(&[(5, 9), (5, 13), (12, 17), (19, 13), (19, 9)]);
            }
            Icon::Power => line(&[
                (14, 2),
                (4, 14),
                (11, 14),
                (10, 22),
                (20, 9),
                (13, 9),
                (14, 2),
            ]),
            Icon::Save => {
                line(&[(3, 3), (17, 3), (21, 7), (21, 21), (3, 21), (3, 3)]);
                rect(7, 3, 9, 6);
                rect(7, 14, 10, 7);
            }
            Icon::Send => line(&[
                (2, 11),
                (22, 2),
                (14, 22),
                (10, 14),
                (22, 2),
                (10, 14),
                (2, 11),
            ]),
            Icon::Stop => rect(4, 4, 16, 16),
            Icon::Check => line(&[(3, 12), (9, 18), (21, 5)]),
            Icon::Arrow => line(&[(8, 5), (15, 12), (8, 19)]),
        }
        SelectObject(dc, brush);
        SelectObject(dc, before);
        DeleteObject(pen);
    }
}

fn draw(dc: HDC, frame: &Frame) {
    let dpi = frame.dpi;
    let mut fonts = BTreeMap::new();
    unsafe {
        SetBkMode(dc, TRANSPARENT as i32);
        for shape in &frame.scene.shapes {
            match shape {
                Shape::Preview(r, image) => {
                    let Some(image) = image.upgrade() else {
                        continue;
                    };
                    let bound = scale(*r, dpi);
                    let (w, h) = (image.width as i32, image.height as i32);
                    let (width, height) = (bound.right - bound.left, bound.bottom - bound.top);
                    let zoom = (width as f64 / f64::from(w)).min(height as f64 / f64::from(h));
                    let dw = (zoom * f64::from(w)).round() as i32;
                    let dh = (zoom * f64::from(h)).round() as i32;
                    let info = BITMAPINFO {
                        bmiHeader: BITMAPINFOHEADER {
                            biSize: size_of::<BITMAPINFOHEADER>() as u32,
                            biWidth: w,
                            biHeight: -h,
                            biPlanes: 1,
                            biBitCount: 32,
                            biCompression: BI_RGB,
                            ..Default::default()
                        },
                        ..Default::default()
                    };
                    StretchDIBits(
                        dc,
                        bound.left + (width - dw) / 2,
                        bound.top + (height - dh) / 2,
                        dw,
                        dh,
                        0,
                        0,
                        w,
                        h,
                        image.pixels().as_ptr().cast(),
                        &info,
                        DIB_RGB_COLORS,
                        SRCCOPY,
                    );
                }
                Shape::Curve(points, color) => {
                    let points: Vec<_> = points
                        .iter()
                        .map(|&(x, y)| POINT {
                            x: px(x, dpi),
                            y: px(y, dpi),
                        })
                        .collect();
                    let pen = CreatePen(PS_SOLID, px(2, dpi).max(1), rgb(*color));
                    let old = SelectObject(dc, pen);
                    if points.len() > 1 {
                        Polyline(dc, points.as_ptr(), points.len() as i32);
                    }
                    if let Some(p) = points.last() {
                        let side = px(if points.len() == 1 { 3 } else { 2 }, dpi);
                        let brush = SelectObject(dc, GetStockObject(DC_BRUSH));
                        SetDCBrushColor(dc, rgb(*color));
                        Ellipse(dc, p.x - side, p.y - side, p.x + side + 1, p.y + side + 1);
                        SelectObject(dc, brush);
                    }
                    SelectObject(dc, old);
                    DeleteObject(pen);
                }
                Shape::Box(r, fill, stroke, radius) => box_shape(
                    dc,
                    scale(*r, dpi),
                    Some(*fill),
                    *stroke,
                    px(*radius, dpi),
                    1,
                ),
                Shape::Text(r, text, size, color, bold, align) => {
                    let mut area = scale(*r, dpi);
                    let font = *fonts
                        .entry((*size, *bold))
                        .or_insert_with(|| font(*size, *bold, dpi));
                    let old = SelectObject(dc, font);
                    SetTextColor(dc, rgb(*color));
                    let flags = DT_SINGLELINE
                        | DT_VCENTER
                        | DT_NOPREFIX
                        | DT_END_ELLIPSIS
                        | match align {
                            Align::Left => DT_LEFT,
                            Align::Center => DT_CENTER,
                            Align::Right => DT_RIGHT,
                        };
                    let text = wide(text);
                    DrawTextW(dc, text.as_ptr(), (text.len() - 1) as i32, &mut area, flags);
                    SelectObject(dc, old);
                }
                Shape::Icon(r, kind, color) => icon(dc, scale(*r, dpi), *kind, *color),
            }
        }
        for (action, color, width) in [(frame.hover, SOFT, 1), (frame.focus, AQUA, 2)] {
            if let Some(action) = action
                && let Some(bounds) = frame.scene.find(action)
            {
                box_shape(
                    dc,
                    scale(bounds, dpi),
                    None,
                    color,
                    px(7, dpi),
                    px(width, dpi).max(1),
                );
            }
        }
        for font in fonts.into_values() {
            DeleteObject(font);
        }
    }
}

pub(super) fn paint(hwnd: HWND, frame: Option<Frame>) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let target = BeginPaint(hwnd, &mut ps);
        let mut area = RECT::default();
        GetClientRect(hwnd, &mut area);
        if let Some(frame) = frame
            && !target.is_null()
            && area.right > 0
            && area.bottom > 0
        {
            let buffer = CreateCompatibleDC(target);
            let bitmap = CreateCompatibleBitmap(target, area.right, area.bottom);
            if buffer.is_null() || bitmap.is_null() {
                draw(target, &frame);
            } else {
                let old = SelectObject(buffer, bitmap);
                draw(buffer, &frame);
                BitBlt(target, 0, 0, area.right, area.bottom, buffer, 0, 0, SRCCOPY);
                SelectObject(buffer, old);
            }
            DeleteObject(bitmap);
            DeleteDC(buffer);
        }
        EndPaint(hwnd, &ps);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Timestamp,
        checks::media::Preview,
        ui::{LaunchMode, ViewState, compose},
    };
    use std::{sync::Arc, time::SystemTime};

    #[test]
    fn owned_preview_draws_top_down_bars_and_preserves_aspect() {
        let v = ViewState::new(
            LaunchMode::Inspect,
            Timestamp {
                utc: SystemTime::UNIX_EPOCH.into(),
                monotonic_ms: 0,
            },
        );
        let mut scene = compose(&v, 760, 360);
        scene.shapes.clear();
        let image = Arc::new(Preview::rgb32(1, 2, -4, &[255, 0, 0, 0, 0, 0, 255, 0]).unwrap());
        scene.block(Rect::new(0, 0, 40, 40), BACK, BACK, 0);
        scene.shapes.push(Shape::Preview(
            Rect::new(0, 0, 40, 40),
            Arc::downgrade(&image),
        ));
        let frame = Frame {
            scene: Rc::new(scene),
            dpi: 96,
            hover: None,
            focus: None,
        };
        unsafe {
            let display = GetDC(std::ptr::null_mut());
            let dc = CreateCompatibleDC(display);
            let bitmap = CreateCompatibleBitmap(display, 40, 40);
            let old = SelectObject(dc, bitmap);
            draw(dc, &frame);
            let pixels = [
                GetPixel(dc, 20, 8),
                GetPixel(dc, 20, 32),
                GetPixel(dc, 4, 10),
            ];
            drop(image);
            draw(dc, &frame);
            let cleared = GetPixel(dc, 20, 8);
            SelectObject(dc, old);
            DeleteObject(bitmap);
            DeleteDC(dc);
            ReleaseDC(std::ptr::null_mut(), display);
            assert_eq!(pixels, [rgb(0xff0000), rgb(0x0000ff), rgb(BACK)]);
            assert_eq!(cleared, rgb(BACK));
        }
    }
}
