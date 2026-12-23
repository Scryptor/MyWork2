//! Исходные точки остаются в отчёте. Прореживание применяется только к отрисовке.
use crate::Sample;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub ms: u64,
    pub value: f64,
}

#[derive(Default, Debug)]
pub struct Series {
    pub start_ms: u64,
    pub duration_ms: u64,
    pub current: Option<f64>,
    pub min: Option<f64>,
    pub mean: Option<f64>,
    pub max: Option<f64>,
    pub valid: usize,
    /// Число отсутствующих отсчётов, включая целиком пропущенные строки.
    pub gaps: usize,
    pub segments: Vec<Vec<Point>>,
}

pub fn series(rows: &[Sample], channel: usize) -> Series {
    match (rows.first(), rows.last()) {
        (Some(first), Some(last)) => series_between(rows, channel, first.t_ms, last.t_ms),
        _ => Series::default(),
    }
}

/// Отсчёт от начала записываемой фазы, даже если первая строка потеряна.
pub fn series_between(rows: &[Sample], channel: usize, start_ms: u64, end_ms: u64) -> Series {
    let duration_ms = end_ms.saturating_sub(start_ms);
    let last = duration_ms / 1000 * 1000;
    let mut line = Series {
        start_ms,
        duration_ms,
        ..Default::default()
    };
    let mut previous = None;
    let mut mean = 0.0_f64;
    for row in rows {
        let Some(ms) = row.t_ms.checked_sub(start_ms) else {
            continue;
        };
        if ms > last || !ms.is_multiple_of(1000) || previous.is_some_and(|p| p >= ms) {
            continue;
        }
        let Some(value) = row
            .values
            .get(channel)
            .copied()
            .flatten()
            .filter(|v| v.is_finite())
        else {
            continue;
        };
        if previous != ms.checked_sub(1000) || previous.is_none() {
            line.segments.push(Vec::new());
        }
        line.segments.last_mut().unwrap().push(Point { ms, value });
        previous = Some(ms);
        line.min = Some(line.min.map_or(value, |m| m.min(value)));
        line.max = Some(line.max.map_or(value, |m| m.max(value)));
        line.valid += 1;
        // Среднее от конечных чисел не должно переполняться даже в чужом файле.
        let n = line.valid as f64;
        if mean.is_sign_positive() == value.is_sign_positive() {
            mean += (value - mean) / n;
        } else {
            mean = mean * ((n - 1.) / n) + value / n;
        }
        if ms == last {
            line.current = Some(value);
        }
    }
    line.mean = (line.valid > 0).then_some(mean);
    line.gaps = (last / 1000) as usize + 1 - line.valid;
    line
}

impl Series {
    /// В каждой колонке оставляем вход, оба экстремума и выход в исходном
    /// порядке. Разорванные отрезки не склеиваются даже в пределах пикселя.
    pub fn project(&self, width: usize) -> Vec<Vec<Point>> {
        if width == 0 {
            return vec![];
        }
        let column = |p: &Point| {
            u128::from(p.ms) * (width - 1) as u128 / u128::from(self.duration_ms.max(1))
        };
        self.segments
            .iter()
            .map(|points| {
                let mut projected = Vec::with_capacity(points.len().min(width.saturating_mul(4)));
                for group in points.chunk_by(|a, b| column(a) == column(b)) {
                    let (mut low, mut high) = (0, 0);
                    for (i, p) in group.iter().enumerate() {
                        if p.value < group[low].value {
                            low = i;
                        }
                        if p.value > group[high].value {
                            high = i;
                        }
                    }
                    let mut last = None;
                    for i in [0, low.min(high), low.max(high), group.len() - 1] {
                        if last != Some(i) {
                            projected.push(group[i]);
                            last = Some(i);
                        }
                    }
                }
                projected
            })
            .collect()
    }
}
