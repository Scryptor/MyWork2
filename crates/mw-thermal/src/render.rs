use crate::{LabelProfile, Page, Prepared, Result, fonts::Text, forms::Fields, icons};
use image::{GrayImage, Luma, RgbaImage, imageops};
use std::collections::BTreeMap;

pub type Images = BTreeMap<String, RgbaImage>;

#[derive(Debug)]
pub struct RenderedLabel {
    pub image: GrayImage,
    pub rotated: bool,
    pub warnings: Vec<String>,
    pub codes: Vec<String>,
}

#[derive(Copy, Clone)]
pub(crate) struct Area {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Area {
    pub(crate) fn intersects(self, b: Self) -> bool {
        self.x < b.x + b.w && b.x < self.x + self.w && self.y < b.y + b.h && b.y < self.y + self.h
    }
    pub(crate) fn clear(self, img: &mut GrayImage) {
        for y in self.y..self.y + self.h {
            for x in self.x..self.x + self.w {
                img[(x, y)] = Luma([255]);
            }
        }
    }
    pub(crate) fn paste(self, img: &mut GrayImage, src: &GrayImage) {
        let ox = self.x + self.w.saturating_sub(src.width()) / 2;
        let oy = self.y + self.h.saturating_sub(src.height()) / 2;
        for (x, y, c) in src.enumerate_pixels() {
            if x < self.w && y < self.h {
                let old = &mut img[(ox + x, oy + y)][0];
                *old = (*old).min(c[0]);
            }
        }
    }
    fn inset(self, m: u32) -> Result<Area> {
        if self.w <= 2 * m || self.h <= 2 * m {
            return Err("Поля больше этикетки. Уменьшите отступ".into());
        }
        Ok(Area {
            x: self.x + m,
            y: self.y + m,
            w: self.w - 2 * m,
            h: self.h - 2 * m,
        })
    }

    fn split(self, vertical: bool, n: u32, gap: u32) -> Result<(Self, Self)> {
        if n == 0 || (if vertical { self.h } else { self.w }) <= n + gap {
            return Err("На этикетке не хватает места".into());
        }
        Ok(if vertical {
            (
                Self { h: n, ..self },
                Self {
                    y: self.y + n + gap,
                    h: self.h - n - gap,
                    ..self
                },
            )
        } else {
            (
                Self { w: n, ..self },
                Self {
                    x: self.x + n + gap,
                    w: self.w - n - gap,
                    ..self
                },
            )
        })
    }

    fn frame(self, img: &mut GrayImage, stroke: u32) {
        for i in 0..stroke.min(self.w / 2).min(self.h / 2) {
            for x in self.x + i..self.x + self.w - i {
                for y in [self.y + i, self.y + self.h - 1 - i] {
                    img[(x, y)] = Luma([0]);
                }
            }
            for y in self.y + i..self.y + self.h - i {
                for x in [self.x + i, self.x + self.w - 1 - i] {
                    img[(x, y)] = Luma([0]);
                }
            }
        }
    }
}

pub(crate) struct Picture<'a> {
    pub turn: u16,
    pub flip: bool,
    pub threshold: u8,
    pub dither: bool,
    pub invert: bool,
    pub transparent: bool,
    pub fit: &'a str,
}

impl Picture<'_> {
    pub(crate) fn draw(&self, src: &RgbaImage, img: &mut GrayImage, b: Area) -> Result<()> {
        if src.width() == 0 || src.height() == 0 {
            return Err("Пустое изображение".into());
        }
        let sideways = matches!(self.turn, 90 | 270);
        let (w, h) = if sideways { (b.h, b.w) } else { (b.w, b.h) };
        let (iw, ih) = (f64::from(src.width()), f64::from(src.height()));
        let (sx, sy) = (f64::from(w) / iw, f64::from(h) / ih);
        let mut pic = match self.fit {
            "stretch" => imageops::resize(src, w, h, imageops::FilterType::Triangle),
            "cover" => {
                // Обрезаем исходник до изменения размера. Узкий длинный файл не создаёт огромный буфер.
                let scale = sx.max(sy);
                let cw = ((f64::from(w) / scale).round() as u32).clamp(1, src.width());
                let ch = ((f64::from(h) / scale).round() as u32).clamp(1, src.height());
                let view = imageops::crop_imm(
                    src,
                    (src.width() - cw) / 2,
                    (src.height() - ch) / 2,
                    cw,
                    ch,
                );
                imageops::resize(&*view, w, h, imageops::FilterType::Triangle)
            }
            _ => {
                let scale = sx.min(sy);
                imageops::resize(
                    src,
                    ((iw * scale).round() as u32).clamp(1, w),
                    ((ih * scale).round() as u32).clamp(1, h),
                    imageops::FilterType::Triangle,
                )
            }
        };
        if self.flip {
            imageops::flip_horizontal_in_place(&mut pic)
        }
        let pic = match self.turn {
            90 => imageops::rotate90(&pic),
            180 => imageops::rotate180(&pic),
            270 => imageops::rotate270(&pic),
            _ => pic,
        };
        let mut gray = GrayImage::from_fn(pic.width(), pic.height(), |x, y| {
            let [r, g, blue, _] = pic[(x, y)].0;
            let lum = ((u32::from(r) * 299 + u32::from(g) * 587 + u32::from(blue) * 114 + 500)
                / 1000) as u8;
            Luma([if self.invert { 255 - lum } else { lum }])
        });
        // Рассеивание ошибки обращается к соседнему столбцу.
        if self.dither && gray.width() > 1 {
            imageops::dither(&mut gray, &imageops::BiLevel)
        }
        let (ox, oy) = (
            b.x + (b.w - pic.width()) / 2,
            b.y + (b.h - pic.height()) / 2,
        );
        for (x, y, c) in gray.enumerate_pixels() {
            let white = c[0] >= self.threshold;
            if self.transparent && white {
                continue;
            }
            let alpha = u32::from(pic[(x, y)][3]);
            let pixel = &mut img[(ox + x, oy + y)][0];
            *pixel = ((u32::from(*pixel) * (255 - alpha) + u32::from(white) * 255 * alpha + 127)
                / 255) as u8;
        }
        Ok(())
    }
}

impl Prepared {
    pub fn render(&self, p: &LabelProfile, index: usize, images: &Images) -> Result<RenderedLabel> {
        let page = self.pages.get(index).ok_or("Этикетка за пределами серии")?;
        let v = &self.spec.values;
        let form = self.spec.template.as_str();
        let (mut w, mut h) = p.dimensions()?;
        let rotated = match v.s("orientation") {
            "portrait" => w > h,
            "landscape" => w < h,
            _ => false,
        };
        if rotated {
            std::mem::swap(&mut w, &mut h);
        }
        let mut result = RenderedLabel {
            image: GrayImage::from_pixel(w, h, Luma([255])),
            rotated,
            warnings: vec![],
            codes: vec![],
        };
        let mm = |mm: f64| (mm * p.dots_per_mm()).round_ties_even() as u32;
        let full = Area { x: 0, y: 0, w, h };
        let mut pad = mm(v["margin_mm"].as_f64().unwrap_or(1.));
        if v.flag("frame") || form == "probe" {
            let stroke = mm(0.23).max(1);
            let offset = mm(1.35);
            full.inset(offset)?.frame(&mut result.image, stroke);
            // Сохраняем базу измерения 1,35 мм. На узкой ленте уменьшаем
            // только просвет между внутренним краем рамки и надписью.
            let inner = w.min(h).saturating_sub(2 * (offset + stroke));
            pad = pad.max(offset + stroke + mm(0.9).min(inner / 6));
        }
        let font = match v.s("font") {
            "" => "sans",
            name => name,
        };
        let mut text = Text {
            family: font,
            bold: v["bold_first"].as_bool().unwrap_or(true),
            align: v.s("align"),
            weight: 2.2,
        };
        if let Some(layout) = &self.layout {
            layout.draw(
                &mut result.image,
                images,
                &mut result.warnings,
                &mut result.codes,
            )?;
        } else if form == "image" {
            let src = images
                .get(v.s("image"))
                .ok_or("Изображение недоступно. Загрузите его заново")?;
            let picture = Picture {
                turn: v.s("rotate").parse().map_err(|_| "Проверьте угол")?,
                flip: false,
                threshold: v.num("threshold") as u8,
                dither: v.flag("dither"),
                invert: v.flag("invert"),
                transparent: false,
                fit: v.s("fit"),
            };
            picture.draw(src, &mut result.image, full.inset(pad)?)?;
        } else if form == "cable_flag" {
            let center = mm(std::f64::consts::PI * v.num("diameter") + 1.);
            let half = w.saturating_sub(center) / 2;
            if half < mm(6.) {
                let hint = if h.saturating_sub(center) / 2 >= mm(6.) {
                    "Выберите альбомную ориентацию"
                } else {
                    "Выберите более широкую этикетку"
                };
                return Err(format!(
                    "Для флажка требуется не меньше 6 мм с каждой стороны. {hint}"
                ));
            }
            text.weight = if text.bold { 1.35 } else { 1. };
            text.align = "center";
            let area = Area { w: half, ..full }.inset(pad)?;
            let block = text.fit(&page.lines, (area.w, area.h), &mut result.warnings)?;
            area.paste(&mut result.image, &block);
            Area {
                x: w - half + pad,
                ..area
            }
            .paste(&mut result.image, &block);
            if v.flag("marks") {
                for start in [half, w - half] {
                    for x in start..start + mm(0.2).max(2) {
                        // Запас для калибровки и последней строки, которую EZPL оставляет пустой.
                        for y in mm(0.8)..mm(2.4) {
                            result.image[(x, y)] = Luma([0]);
                            result.image[(x, h - y - 1)] = Luma([0]);
                        }
                    }
                }
            }
        } else {
            let mut b = full.inset(pad)?;
            let mut lines = page.lines.clone();
            match form {
                "probe" => {
                    text.align = "center";
                    text.weight = 1.4;
                    // Длинное имя профиля не должно заслонять номер пробы.
                    // Введённые мастером текст и пометку сохраняем всегда.
                    let mut with_name = lines.clone();
                    with_name.insert(1, p.name.clone());
                    let mut warnings = Vec::new();
                    let label = text.fit(&with_name, (b.w, b.h), &mut warnings)?;
                    if warnings.is_empty() {
                        b.paste(&mut result.image, &label);
                        lines.clear();
                    } else if v.s("text") == "Проба" && b.w < mm(3.5) {
                        lines[0] = (index + 1).to_string();
                    }
                }
                "text" | "text_qr" | "icon_text" => text.weight = if text.bold { 1.35 } else { 1. },
                "price" | "serial" => {
                    text.weight = 2.;
                    text.align = "center";
                }
                "barcode" | "code2d" => {
                    text.weight = 1.;
                    text.bold = false;
                    text.align = "center";
                }
                "maintenance" | "chemicals" => text.weight = 1.7,
                _ => {}
            }
            if !page.icons.is_empty() {
                b = place_icons(page, form, &mut result.image, b, mm(1.))?;
            }
            if let Some(code) = &page.code {
                result.codes.push(code.data.clone());
                let target = if lines.is_empty() {
                    b
                } else if code.linear() {
                    let top = match form {
                        "price" => b.h * 68 / 100,
                        "serial" => b.h * 48 / 100,
                        _ => b.h * 66 / 100,
                    };
                    let (a, d) = b.split(true, top, mm(0.6))?;
                    if matches!(form, "price" | "serial") {
                        b = a;
                        d
                    } else {
                        b = d;
                        a
                    }
                } else {
                    let portrait = b.w <= b.h;
                    let side = b.w.min(b.h).min(b.w.max(b.h) * 56 / 100);
                    let gap = mm(0.5);
                    if portrait {
                        let (a, d) = b.split(true, side, gap)?;
                        b = d;
                        text.align = "center";
                        a
                    } else {
                        let (a, d) = b.split(false, b.w.saturating_sub(side + gap), gap)?;
                        b = a;
                        d
                    }
                };
                target.paste(&mut result.image, &code.image(target.w, target.h)?);
            }
            if !lines.is_empty() {
                b.paste(
                    &mut result.image,
                    &text.fit(&lines, (b.w, b.h), &mut result.warnings)?,
                );
            }
        }
        if !result.image.iter().any(|v| *v < 150) {
            result.warnings.push("Этикетка пустая".into());
        }
        Ok(result)
    }
}

fn place_icons(page: &Page, form: &str, img: &mut GrayImage, b: Area, gap: u32) -> Result<Area> {
    let vertical = b.h > b.w;
    let first = &page.icons[0];
    let wide = icons::aspect(first) >= 1.9;
    let length = if vertical {
        b.h * 36 / 100
    } else if wide || page.icons.len() > 1 {
        b.w * 40 / 100
    } else {
        b.w * 30 / 100
    };
    let (a, remaining) = b.split(vertical, length, gap)?;
    if form == "chemicals" {
        let n = page.icons.len() as u32;
        let step = if n > 1 { 0.53 } else { 0. };
        let side = (a.h as f32 / (1. + step))
            .min(a.w as f32 / (1. + (n - 1) as f32 * step))
            .floor() as u32;
        let offset = (side as f32 * step) as u32;
        for (i, id) in page.icons.iter().enumerate() {
            let x = a.x + (a.w - side - (n - 1) * offset) / 2 + i as u32 * offset;
            let y = a.y + (a.h - side - offset) / 2 + (i as u32 % 2) * offset;
            Area {
                x,
                y,
                w: side,
                h: side,
            }
            .paste(img, &icons::render_icon(id, side, side)?);
        }
    } else if let Some(second) = page.icons.get(1) {
        let (main, sub) = a.split(true, a.h * 65 / 100, 1)?;
        for (id, area) in [(first, main), (second, sub)] {
            area.paste(img, &icons::render_icon(id, area.w, area.h)?);
        }
    } else {
        a.paste(img, &icons::render_icon(first, a.w, a.h)?);
    }
    Ok(remaining)
}
