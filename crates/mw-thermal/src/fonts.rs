//! Шрифт, базовая линия и контур общие для измерения и печати. Системные шрифты не нужны.
use crate::Result;
use image::{GrayImage, Luma};
use std::{collections::HashMap, sync::LazyLock};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Rect, Transform};
use ttf_parser::{Face, GlyphId, OutlineBuilder};

type Asset = (&'static str, &'static str, &'static [u8], &'static [u8]);
pub(crate) const ASSETS: &[Asset] = include!("font_assets.rs");
type Faces = HashMap<&'static str, [Face<'static>; 2]>;
static FACES: LazyLock<Faces> = LazyLock::new(|| {
    let mut out = Faces::new();
    for (id, _, normal, bold) in ASSETS {
        if let (Ok(a), Ok(b)) = (Face::parse(normal, 0), Face::parse(bold, 0)) {
            out.insert(id, [a, b]);
        }
    }
    out
});

struct Outline(PathBuilder);
impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y)
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y)
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, y1, x, y)
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.cubic_to(x1, y1, x2, y2, x, y)
    }
    fn close(&mut self) {
        self.0.close()
    }
}

fn ink() -> Paint<'static> {
    let mut fill = Paint::default();
    fill.set_color(Color::BLACK);
    fill
}

fn paint_glyph(canvas: &mut Pixmap, font: &Face<'_>, id: GlyphId, t: Transform) {
    let mut outline = Outline(PathBuilder::new());
    if font.outline_glyph(id, &mut outline).is_some()
        && let Some(path) = outline.0.finish()
    {
        canvas.fill_path(&path, &ink(), FillRule::Winding, t, None);
    }
}

pub(crate) fn canvas(w: u32, h: u32) -> Result<Pixmap> {
    if w == 0 || h == 0 || w > 5000 || h > 5000 {
        return Err("Проверьте размер блока".into());
    }
    Pixmap::new(w, h).ok_or_else(|| "Не удалось подготовить растр".into())
}

pub(crate) fn grayscale(map: &Pixmap) -> GrayImage {
    GrayImage::from_fn(map.width(), map.height(), |x, y| {
        let p = map.pixels()[(y * map.width() + x) as usize];
        Luma([255 - p.alpha() + p.red()])
    })
}

pub(crate) fn symbol(font: &Face<'_>, ch: char, w: u32, h: u32) -> Result<GrayImage> {
    let id = font.glyph_index(ch).ok_or("Значок не найден")?;
    let bb = font.glyph_bounding_box(id).ok_or("Пустой значок")?;
    let width = f32::from(bb.width());
    let height = f32::from(bb.height());
    let k = (w as f32 / width).min(h as f32 / height);
    let mut map = canvas(w, h)?;
    let x = (w as f32 - width * k) / 2. - f32::from(bb.x_min) * k;
    let y = (h as f32 - height * k) / 2. + f32::from(bb.y_max) * k;
    paint_glyph(&mut map, font, id, Transform::from_row(k, 0., 0., -k, x, y));
    Ok(grayscale(&map))
}

#[derive(Clone, Copy)]
pub(crate) struct Style<'a> {
    pub font: &'a str,
    pub px: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
}

#[derive(Clone, Copy)]
struct Glyph {
    face: &'static Face<'static>,
    id: GlyphId,
    factor: f32,
    shear: f32,
    advance: f32,
    top: f32,
    bottom: f32,
    left: f32,
    right: f32,
    space: bool,
    underline: bool,
    em: f32,
}

fn glyph(c: char, style: Style<'_>, warnings: &mut Vec<String>) -> Result<Glyph> {
    let ch = match c {
        '⌀' => 'Ø',
        '\t' | '\u{00a0}' | '\u{202f}' => ' ',
        _ => c,
    };
    let lookup = |name: &str, letter: char| {
        let face = &FACES.get(name)?[usize::from(style.bold)];
        Some((face, face.glyph_index(letter)?))
    };
    let (face, id) = if let Some(found) = [style.font, "sans", "golos", "roboto"]
        .iter()
        .find_map(|name| lookup(name, ch))
    {
        found
    } else {
        if warnings.len() < 8 {
            let msg = format!("В шрифтах нет символа «{c}»");
            if !warnings.contains(&msg) {
                warnings.push(msg);
            }
        }
        lookup("sans", '?').ok_or("Ошибка загрузки шрифта")?
    };
    let factor = style.px / f32::from(face.units_per_em());
    let advance = f32::from(face.glyph_hor_advance(id).unwrap_or(0)) * factor;
    let shear = if style.italic { 0.22 } else { 0. };
    let (left, top, right, mut bottom) = if let Some(bb) = face.glyph_bounding_box(id) {
        let top = f32::from(bb.y_max) * factor;
        let bottom = -f32::from(bb.y_min) * factor;
        (
            f32::from(bb.x_min) * factor - bottom * shear,
            top,
            f32::from(bb.x_max) * factor + top * shear,
            bottom,
        )
    } else {
        (0., 0., advance, 0.)
    };
    if style.underline {
        bottom = bottom.max(0.17 * style.px)
    }
    Ok(Glyph {
        face,
        id,
        factor,
        shear,
        advance,
        top,
        bottom,
        left,
        right,
        space: ch == ' ',
        underline: style.underline,
        em: style.px,
    })
}

#[derive(Default)]
struct Row {
    glyphs: Vec<Glyph>,
    top: f32,
    bottom: f32,
    left: f32,
    right: f32,
    pen: f32,
    em: f32,
}

impl Row {
    fn width(&self) -> f32 {
        self.right - self.left
    }
    fn height(&self) -> f32 {
        (self.top + self.bottom).max(self.em * 0.24)
    }
    fn push(&mut self, g: Glyph) {
        self.left = self.left.min(self.pen + g.left);
        self.right = self.right.max(self.pen + g.right);
        self.top = self.top.max(g.top);
        self.bottom = self.bottom.max(g.bottom);
        self.em = self.em.max(g.em);
        self.pen += g.advance;
        self.glyphs.push(g);
    }
    fn draw(&self, canvas: &mut Pixmap, k: f32, align: &str, y: f32) {
        let spare = (canvas.width() as f32 - self.width() * k).max(0.);
        let mut x = match align {
            "center" => spare / 2.,
            "right" => spare,
            _ => 0.,
        } - self.left * k;
        let baseline = y + self.top * k;
        for g in &self.glyphs {
            if x >= canvas.width() as f32 {
                break;
            }
            if !g.space {
                let f = k * g.factor;
                let t = Transform::from_row(f, 0., g.shear * f, -f, x, baseline);
                paint_glyph(canvas, g.face, g.id, t);
            }
            if g.underline
                && let Some(rect) = Rect::from_xywh(
                    x,
                    baseline + g.em * 0.1 * k,
                    g.advance * k,
                    (g.em * 0.055 * k).max(1.),
                )
            {
                canvas.fill_rect(rect, &ink(), Transform::identity(), None);
            }
            x += g.advance * k;
        }
    }
}

pub(crate) struct Text<'a> {
    pub family: &'a str,
    pub bold: bool,
    pub align: &'a str,
    pub weight: f32,
}

impl Text<'_> {
    pub fn fit(
        &self,
        lines: &[String],
        size: (u32, u32),
        warnings: &mut Vec<String>,
    ) -> Result<GrayImage> {
        let (w, h) = size;
        let mut canvas = canvas(w, h)?;
        let mut rows = vec![];
        for (i, line) in lines.iter().enumerate() {
            let mut row = Row {
                em: 1.,
                ..Row::default()
            };
            let style = Style {
                font: self.family,
                px: 1.,
                bold: self.bold && i == 0,
                italic: false,
                underline: false,
            };
            for c in line.chars() {
                row.push(glyph(c, style, warnings)?);
            }
            rows.push(row);
        }
        // Сначала ограничение по ширине, затем общий масштаб по фактической высоте чернил.
        let layout = |base: f32| {
            let mut total = 0.;
            let mut cap = f32::MAX;
            let mut sizes = Vec::with_capacity(rows.len());
            for (i, r) in rows.iter().enumerate() {
                let weight = if i == 0 { self.weight } else { 1. };
                let px = (base * weight)
                    .min(w as f32 / r.width().max(0.01))
                    .min(cap)
                    .max(6.);
                if i == 0 && self.weight > 1. {
                    cap = px * 0.75;
                }
                sizes.push(px);
                total += px * r.height();
            }
            let gap = (base * 0.18).min(sizes.iter().copied().fold(f32::MAX, f32::min) * 0.35);
            (
                sizes,
                total + gap * rows.len().saturating_sub(1) as f32,
                gap,
            )
        };
        let (mut lo, mut hi) = (0., h as f32 * 2.);
        for _ in 0..17 {
            let mid = (lo + hi) / 2.;
            if layout(mid).1 > h as f32 {
                hi = mid
            } else {
                lo = mid
            }
        }
        let (sizes, total, gap) = layout(lo);
        if total > h as f32
            || rows
                .iter()
                .zip(&sizes)
                .any(|(r, s)| r.width() * s > w as f32 + 0.01)
        {
            warnings.push("Текст не помещается. Сократите строки или увеличьте этикетку".into());
        }
        let mut y = ((h as f32 - total) / 2.).max(0.);
        for (r, k) in rows.iter().zip(sizes) {
            r.draw(&mut canvas, k, self.align, y);
            y += r.height() * k + gap;
        }
        Ok(grayscale(&canvas))
    }
}

pub(crate) struct RichText<'a> {
    pub runs: Vec<(&'a str, Style<'a>)>,
    pub align: &'a str,
    pub auto: bool,
    pub spacing: f32,
}

impl RichText<'_> {
    pub fn render(
        &self,
        size: (u32, u32),
        warnings: &mut Vec<String>,
    ) -> Result<(GrayImage, bool)> {
        let (w, h) = size;
        let mut map = canvas(w, h)?;
        // Граница фрагмента оформления не разрывает слово.
        let mut words = vec![];
        let mut word = Row::default();
        for &(s, style) in &self.runs {
            for c in s.chars().filter(|ch| *ch != '\r') {
                if matches!(c, ' ' | '\n' | '\t') {
                    if !word.glyphs.is_empty() {
                        words.push((false, std::mem::take(&mut word)));
                    }
                    let mut sep = Row {
                        em: style.px,
                        ..Row::default()
                    };
                    if c != '\n' {
                        sep.push(glyph(c, style, warnings)?);
                    }
                    words.push((c == '\n', sep));
                } else {
                    word.push(glyph(c, style, warnings)?);
                }
            }
        }
        if !word.glyphs.is_empty() {
            words.push((false, word))
        }
        let layout = |k: f32| {
            let mut rows = vec![];
            let mut row = Row::default();
            let limit = w as f32 / k;
            for (newline, word) in &words {
                if *newline {
                    if row.em == 0. {
                        row.em = word.em;
                        row.top = row.em * 0.7;
                    }
                    rows.push(std::mem::take(&mut row));
                    continue;
                }
                let space = word.glyphs.first().is_some_and(|g| g.space);
                if row.pen > 0. && !space && row.pen + word.width() > limit {
                    rows.push(std::mem::take(&mut row));
                }
                for &g in &word.glyphs {
                    if row.pen > 0. && row.pen + g.right > limit {
                        rows.push(std::mem::take(&mut row));
                        if g.space {
                            continue;
                        }
                    }
                    row.push(g);
                }
            }
            if !row.glyphs.is_empty() {
                rows.push(row)
            }
            let mut total = 0.;
            let mut width = 0f32;
            let mut prev: Option<&Row> = None;
            let mut positions = vec![];
            for row in &rows {
                if let Some(p) = prev {
                    total += (p.em.max(row.em) * self.spacing - p.bottom - row.top).max(0.);
                }
                positions.push(total * k);
                total += row.height();
                width = width.max(row.width());
                prev = Some(row);
            }
            (
                rows,
                positions,
                total * k,
                width * k > w as f32 + 0.01 || total * k > h as f32 + 0.01,
            )
        };
        let mut scale = 1.;
        if self.auto && layout(scale).3 {
            let (mut lo, mut hi) = (0f32, 1f32);
            for _ in 0..15 {
                let mid = (lo + hi) / 2.;
                if layout(mid).3 { hi = mid } else { lo = mid }
            }
            scale = lo.max(0.0001);
        }
        let (rows, positions, total, overflow) = layout(scale);
        let y = ((h as f32 - total) / 2.).max(0.);
        for (row, top) in rows.iter().zip(positions) {
            if top + y >= h as f32 {
                break;
            }
            row.draw(&mut map, scale, self.align, y + top);
        }
        let too_small = rows
            .iter()
            .any(|r| r.glyphs.iter().any(|g| !g.space && g.em * scale < 3.));
        Ok((grayscale(&map), overflow || too_small))
    }
}
