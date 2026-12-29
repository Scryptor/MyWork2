//! Поиск белых проб на жёлтой подложке, измерение полей и предложение поправки.
use crate::{LabelProfile, Result};
use image::{RgbImage, imageops};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct Probe {
    #[schema(required = true)]
    pub left: Option<f64>,
    #[schema(required = true)]
    pub right: Option<f64>,
    #[schema(required = true)]
    pub top: Option<f64>,
    #[schema(required = true)]
    pub bottom: Option<f64>,
    #[schema(required = true)]
    pub dx: Option<f64>,
    #[schema(required = true)]
    pub dy: Option<f64>,
}
#[derive(Debug, Clone, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct Measurement {
    pub probes: Vec<Probe>,
    pub window_mm: u16,
    pub x_shift: i32,
    pub y_shift: i32,
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable_by(f64::total_cmp);
    Some((values[values.len() / 2] + values[(values.len() - 1) / 2]) * 0.5)
}

/// Ищем самую многочисленную группу отклонений в полосе 5 точек.
fn consensus(mut v: Vec<f64>, scale: f64) -> Option<f64> {
    v.sort_unstable_by(f64::total_cmp);
    let mut best = 0..0;
    let mut j = 0;
    for (i, n) in v.iter().enumerate() {
        while n - v[j] > 5. * scale {
            j += 1;
        }
        if i + 1 - j > best.len() {
            best = j..i + 1;
        }
    }
    if best.len() < 3 || best.len() * 5 < v.len() * 3 {
        return None;
    }
    median(v[best].to_vec()).map(|v| v / scale)
}

fn offset(a: Option<f64>, b: Option<f64>, inset: f64) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => Some((a - b) * 0.5),
        (Some(a), None) => Some(a - inset),
        (None, Some(b)) => Some(inset - b),
        _ => None,
    }
    .map(|n| (n * 10.).round() / 10.)
}

pub fn suggest(p: &LabelProfile, probes: Vec<Probe>) -> Result<Measurement> {
    p.dimensions()?;
    let dx = median(probes.iter().filter_map(|item| item.dx).collect());
    let dy = median(probes.iter().filter_map(|item| item.dy).collect());
    if dx.is_none() && dy.is_none() {
        return Err("Не видны края рамки. Снимите пробы целиком на жёлтой подложке".into());
    }
    let mut window = p.window_mm;
    let mut x = f64::from(p.x_shift) - dx.unwrap_or_default();
    if dx.is_some() {
        while x < -4. && window + 2 <= 105 {
            window += 2;
            x += p.dots_per_mm();
        }
        while x > 12. && f64::from(window) >= p.width_mm + 2. {
            window -= 2;
            x -= p.dots_per_mm();
        }
    }
    let m = Measurement {
        probes,
        window_mm: window,
        x_shift: x.round_ties_even() as i32,
        y_shift: p
            .y_shift
            .saturating_sub(dy.unwrap_or_default().round_ties_even() as i32),
    };
    LabelProfile {
        window_mm: m.window_mm,
        x_shift: m.x_shift,
        y_shift: m.y_shift,
        ..p.clone()
    }
    .dimensions()?;
    Ok(m)
}

#[derive(Default, Clone, Copy)]
struct Sample {
    yellow: f32,
    light: f32,
}
struct Frame {
    pixels: Vec<Sample>,
    width: usize,
    height: usize,
    threshold: f32,
}

/// Порог Оцу для отношения жёлтого к синему на освещённых участках, без чёрной краски.
fn threshold(hist: &[u32; 511]) -> Option<f32> {
    let count = hist.iter().copied().sum::<u32>();
    if count < 1000 {
        return None;
    }
    let total = hist
        .iter()
        .enumerate()
        .map(|(i, &n)| i as f64 * f64::from(n))
        .sum::<f64>();
    let mut best = 0.;
    let mut index = None;
    let (mut left, mut value) = (0., 0.);
    for (i, &n) in hist.iter().enumerate() {
        left += f64::from(n);
        value += f64::from(n) * i as f64;
        let right = f64::from(count) - left;
        if left <= 0. || right <= 0. {
            continue;
        }
        let distance = (value / left - (total - value) / right).abs();
        let score = left * right * distance * distance;
        if distance >= 6. && score > best {
            best = score;
            index = Some(i as f32 - 254.5);
        }
    }
    index
}

impl Frame {
    fn new(image: &RgbImage) -> Option<Self> {
        let (w, h) = (image.width() as usize, image.height() as usize);
        let mut pixels = vec![Sample::default(); w * h];
        let mut hist = [0; 511];
        // Два прохода усреднения по трём точкам без копирования исходного кадра.
        let row = |x: usize, y: usize| {
            let mut s = Sample::default();
            for i in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                let [r, g, b] = image[(i as u32, y as u32)].0.map(f32::from);
                s.yellow += (r + g) * 0.5 - b;
                s.light += r * 0.299 + g * 0.587 + b * 0.114;
            }
            s
        };
        for x in 1..w - 1 {
            let mut a = row(x, 0);
            let mut b = row(x, 1);
            for y in 1..h - 1 {
                let c = row(x, y + 1);
                let s = Sample {
                    yellow: (a.yellow + b.yellow + c.yellow) / 9.,
                    light: (a.light + b.light + c.light) / 9.,
                };
                if s.light > 110. {
                    hist[(s.yellow.round() as i32 + 255).clamp(0, 510) as usize] += 1;
                }
                pixels[y * w + x] = s;
                a = b;
                b = c;
            }
        }
        Some(Self {
            pixels,
            width: w,
            height: h,
            threshold: threshold(&hist)?,
        })
    }

    fn bands(&self) -> Vec<(usize, usize)> {
        let (start, end) = (self.width * 35 / 100, self.width * 65 / 100);
        let mut spans = Vec::new();
        let (mut first, mut last) = (None, 0);
        for y in 0..self.height {
            let row = &self.pixels[y * self.width + start..y * self.width + end];
            if row
                .iter()
                .filter(|s| s.light > 110. && s.yellow > self.threshold)
                .count()
                * 2
                < row.len()
            {
                first.get_or_insert(y);
                last = y;
            } else if let Some(a) = first
                && y - last > 12
            {
                if last - a >= 99 {
                    spans.push((a, last + 1));
                }
                first = None;
            }
        }
        if let Some(a) = first
            && last - a >= 99
        {
            spans.push((a, last + 1));
        }
        spans
    }

    fn line(&self, axis: usize, horizontal: bool, ink: f32) -> Line<'_> {
        let (begin, step, n) = if horizontal {
            (axis * self.width, 1, self.width)
        } else {
            (axis, self.width, self.height)
        };
        Line {
            frame: self,
            begin,
            step,
            n,
            ink,
        }
    }
}
struct Line<'a> {
    frame: &'a Frame,
    begin: usize,
    step: usize,
    n: usize,
    ink: f32,
}
impl Line<'_> {
    fn at(&self, i: usize) -> Sample {
        self.frame.pixels[self.begin + i * self.step]
    }
    fn edge(&self, start: usize, dir: isize) -> Option<f64> {
        let mut i = start;
        let t = self.frame.threshold;
        while i >= 6 && i + 6 < self.n {
            let val = self.at(i).yellow;
            if val <= t
                && (1..=6).all(|k| {
                    let s = self.at(i.wrapping_add_signed(dir * k));
                    if k <= 3 {
                        s.light > self.ink + 20. && s.yellow > t
                    } else {
                        s.light >= self.ink
                    }
                })
            {
                let next = self.at(i.wrapping_add_signed(dir)).yellow;
                return Some(i as f64 + dir as f64 * f64::from((t - val) / (next - val)));
            }
            i = i.wrapping_add_signed(dir);
        }
        None
    }
    fn margin(&self, edge: f64, dir: isize, limit: f64) -> Option<f64> {
        let mut i = (edge as usize).checked_add_signed(dir * 2)?;
        while i < self.n && (i as f64 - edge).abs() < limit {
            let j = i.checked_add_signed(dir)?;
            if j >= self.n {
                return None;
            }
            let (a, b) = (self.at(i).light, self.at(j).light);
            if a >= self.ink && b < self.ink {
                return Some(
                    (i as f64 + dir as f64 * f64::from((self.ink - a) / (b - a)) - edge).abs(),
                );
            }
            i = j;
        }
        None
    }
}

fn probe(frame: &Frame, a: usize, b: usize, p: &LabelProfile) -> Option<Probe> {
    let (w, h) = p.dimensions().ok()?;
    let mid = (a + b) / 2;
    let brightness = frame.pixels[a * frame.width..b * frame.width]
        .iter()
        .step_by(8)
        .filter(|s| s.light > 110. && s.yellow <= frame.threshold)
        .map(|s| f64::from(s.light))
        .collect();
    let ink = median(brightness)? as f32 / 2.;
    let rows = (a + (b - a) * 3 / 10..a + (b - a) * 7 / 10).step_by(4);
    let side = |dir| {
        median(
            rows.clone()
                .filter_map(|y| frame.line(y, true, ink).edge(frame.width / 2, dir))
                .collect(),
        )
    };
    let (left, right) = (side(-1)?, side(1)?);
    let width = right - left;
    if width < 30. {
        return None;
    }
    let mut heights = Vec::new();
    let (mut top, mut bottom) = (Vec::new(), Vec::new());
    for x in ((left + 0.25 * width) as usize..(right - 0.25 * width) as usize).step_by(3) {
        let line = frame.line(x, false, ink);
        if let (Some(t), Some(u)) = (line.edge(mid, -1), line.edge(mid, 1)) {
            heights.push(u - t);
            top.extend(line.margin(t, 1, 0.45 * (u - t)));
            bottom.extend(line.margin(u, -1, 0.45 * (u - t)));
        }
    }
    let hs = width / f64::from(w);
    let vs = median(heights)? / f64::from(h);
    if (vs / hs - 1.).abs() > 0.25 {
        return None;
    }
    let horizontal = |edge, dir| {
        consensus(
            rows.clone()
                .filter_map(|y| frame.line(y, true, ink).margin(edge, dir, 0.2 * width))
                .collect(),
            hs,
        )
    };
    let (left, right, top, bottom) = (
        horizontal(left, 1),
        horizontal(right, -1),
        consensus(top, vs),
        consensus(bottom, vs),
    );
    let inset = 1.35 * p.dots_per_mm();
    let (dx, dy) = (offset(left, right, inset), offset(top, bottom, inset));
    (dx.is_some() || dy.is_some()).then_some(Probe {
        left,
        right,
        top,
        bottom,
        dx,
        dy,
    })
}

pub fn measure(image: &RgbImage, profile: &LabelProfile, rotate: u16) -> Result<Measurement> {
    profile.dimensions()?;
    if image.width() < 100
        || image.height() < 100
        || u64::from(image.width()) * u64::from(image.height()) > 16_000_000
    {
        return Err("Нужна фотография от 100 точек по каждой стороне до 16 мегапикселей".into());
    }
    let rotated;
    let src = if rotate == 0 {
        image
    } else {
        rotated = match rotate {
            90 => imageops::rotate270(image),
            180 => imageops::rotate180(image),
            270 => imageops::rotate90(image),
            _ => return Err("Выберите поворот, кратный 90°".into()),
        };
        &rotated
    };
    let frame = Frame::new(src).ok_or("Не удалось отличить этикетки от жёлтой подложки")?;
    let found = frame
        .bands()
        .into_iter()
        .filter_map(|(a, b)| probe(&frame, a, b, profile))
        .take(10)
        .collect();
    suggest(profile, found)
}
