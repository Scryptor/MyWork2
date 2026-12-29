//! Размер носителя и его калибровка. Поворот страницы не меняет физические оси.
use serde::{Deserialize, Serialize};

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
pub enum LabelMode {
    #[serde(rename = "D")]
    Direct,
    #[serde(rename = "T")]
    Transfer,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LabelProfile {
    pub id: String,
    pub name: String,
    pub width_mm: f64,
    pub height_mm: f64,
    pub q_length: u16,
    pub q_gap: u16,
    pub window_mm: u16,
    pub x_shift: i32,
    pub y_shift: i32,
    pub dpi: u16,
    pub mode: LabelMode,
    #[schema(required = true)]
    pub darkness: Option<u8>,
    #[schema(required = true)]
    pub speed: Option<u8>,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub calibrated: String,
}

impl LabelProfile {
    pub fn small() -> Self {
        Self {
            id: "43x15".into(),
            name: "43 × 15 мм · риббон".into(),
            width_mm: 43.,
            height_mm: 15.,
            q_length: 15,
            q_gap: 3,
            window_mm: 43,
            x_shift: 0,
            y_shift: 0,
            dpi: 300,
            mode: LabelMode::Transfer,
            darkness: None,
            speed: None,
            notes: String::new(),
            calibrated: String::new(),
        }
    }

    pub fn large() -> Self {
        Self {
            id: "58x40-d".into(),
            name: "58 × 40 мм · термо".into(),
            width_mm: 58.,
            height_mm: 40.,
            q_length: 40,
            q_gap: 2,
            window_mm: 58,
            mode: LabelMode::Direct,
            ..Self::small()
        }
    }

    pub fn dots_per_mm(&self) -> f64 {
        f64::from(self.dpi) / 25.4
    }

    /// Половины округляем к чётному числу точек, как в сохранённых макетах.
    pub fn dimensions(&self) -> Result<(u32, u32), &'static str> {
        if !(5.0..=105.7).contains(&self.width_mm)
            || !(5.0..=200.).contains(&self.height_mm)
            || !matches!(self.dpi, 203 | 300 | 600)
            || !(1..=106).contains(&self.window_mm)
            || !(1..=200).contains(&self.q_length)
            || self.q_gap > 30
            || (self.height_mm - f64::from(self.q_length)).abs() > 1.0
            || self.x_shift.unsigned_abs() > 200
            || self.y_shift.unsigned_abs() > 200
            || self.darkness.is_some_and(|v| v > 19)
            || self.speed.is_some_and(|v| !(2..=4).contains(&v))
        {
            return Err("Проверьте размер рулона, шаг, окно, сдвиг и настройки головки");
        }
        if self.id.is_empty()
            || self.id.len() > 64
            || !self
                .id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
            || self.name.trim().is_empty()
            || self.name.chars().count() > 120
            || self.notes.len() > 4000
            || self.calibrated.len() > 2000
        {
            return Err("Проверьте имя и описание рулона");
        }
        let dots = |v: f64| (v * self.dots_per_mm()).round_ties_even() as u32;
        let (w, h) = (dots(self.width_mm), dots(self.height_mm));
        if self.x_shift.unsigned_abs() >= w || self.y_shift.unsigned_abs() >= h - 1 {
            return Err("Сдвиг выходит за границы этикетки");
        }
        Ok((w, h))
    }
}

/// Внешний формат формы. Состав полей проверяется по версии встроенного каталога.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LabelSpec {
    pub template: String,
    pub version: u16,
    #[ts(type = "Record<string, unknown>")]
    #[schema(value_type = Object)]
    pub values: serde_json::Value,
}

impl LabelSpec {
    pub fn new(template: &str, values: serde_json::Value) -> Self {
        Self {
            template: template.into(),
            version: 1,
            values,
        }
    }
}
