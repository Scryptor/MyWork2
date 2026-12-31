use crate::{
    Result,
    catalog::valid_image_id,
    codes::Code,
    fonts::{self, RichText, Style},
    icons,
    render::{Area, Images, Picture},
};
use image::{GrayImage, Luma};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Layout {
    width: f64,
    height: f64,
    pub layers: Vec<Layer>,
}

fn sans() -> String {
    "sans".into()
}
fn nine() -> f32 {
    9.
}
fn spacing() -> f32 {
    1.15
}
fn stroke() -> f64 {
    0.2
}
fn threshold() -> u8 {
    145
}
fn left() -> String {
    "left".into()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Run {
    text: String,
    #[serde(default = "sans")]
    font: String,
    #[serde(default = "nine")]
    size: f32,
    #[serde(default)]
    bold: bool,
    #[serde(default)]
    italic: bool,
    #[serde(default)]
    underline: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Layer {
    pub kind: String,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    #[serde(default)]
    hidden: bool,
    #[serde(default)]
    runs: Vec<Run>,
    #[serde(default = "left")]
    align: String,
    #[serde(default = "spacing")]
    line: f32,
    #[serde(default)]
    auto: bool,
    #[serde(default = "stroke")]
    stroke: f64,
    #[serde(default)]
    filled: bool,
    #[serde(default)]
    pub src: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    ratio: Option<f64>,
    #[serde(default)]
    flip: bool,
    #[serde(default)]
    turn: u16,
    #[serde(default = "threshold")]
    threshold: u8,
    #[serde(default)]
    dither: bool,
    #[serde(default)]
    transparent: bool,
    #[serde(default)]
    invert: bool,
    #[serde(default)]
    icon: String,
    #[serde(default)]
    code: String,
    #[serde(default)]
    qr_icon: String,
    #[serde(skip)]
    prepared_code: Option<Code>,
    #[serde(default)]
    data: String,
}

impl Layer {
    fn validate(&mut self, width: f64, height: f64) -> Result<()> {
        if self.x < 0.
            || self.y < 0.
            || self.w < 0.01
            || self.h < 0.01
            || self.x + self.w > width + 0.001
            || self.y + self.h > height + 0.001
        {
            return Err("Блок выходит за границы этикетки".into());
        }
        if !(0.05..=5.).contains(&self.stroke)
            || !matches!(self.turn, 0 | 90 | 180 | 270)
            || !(1..=254).contains(&self.threshold)
            || self.name.len() > 1024
            || self.ratio.is_some_and(|n| n <= 0.)
        {
            return Err("Проверьте параметры слоя".into());
        }
        if !self.qr_icon.is_empty() && self.kind != "code" {
            return Err("Значок QR-кода доступен только в слое кода".into());
        }
        match self.kind.as_str() {
            "line" | "tree" | "divider" | "ellipse" | "diamond" | "frame" | "rect" => {}
            "code" => {
                let icon = mw_qr::Icon::parse(&self.qr_icon)?;
                self.prepared_code = Some(Code::with_icon(&self.code, &self.data, icon)?);
            }
            "icon" if !icons::exists(&self.icon) => return Err("Выберите значок".into()),
            "image" if !valid_image_id(&self.src) => return Err("Выберите изображение".into()),
            "image" | "icon" => {}
            "text" => {
                if !matches!(self.align.as_str(), "left" | "right" | "center")
                    || !(0.8..=3.).contains(&self.line)
                    || !(1..=512).contains(&self.runs.len())
                    || self
                        .runs
                        .iter()
                        .map(|r| r.text.chars().count())
                        .sum::<usize>()
                        > 4000
                {
                    return Err("В надписи допустимо до 512 фрагментов и 4 000 знаков. Проверьте выравнивание и интервал".into());
                }
                for r in &self.runs {
                    if !(1.0..=144.).contains(&r.size)
                        || !fonts::ASSETS.iter().any(|f| r.font == f.0)
                    {
                        return Err("Укажите шрифт из списка и размер от 1 до 144 пунктов".into());
                    }
                }
            }
            _ => return Err("Неизвестный вид слоя".into()),
        }
        Ok(())
    }

    fn shape(&self, w: u32, h: u32, k: f64) -> GrayImage {
        let s = (self.stroke * k).round().max(1.);
        let (cx, cy) = (f64::from(w) / 2., f64::from(h) / 2.);
        let r = cy.min(cx / 5.);
        GrayImage::from_fn(w, h, |x, y| {
            let x = (f64::from(x) + 0.5 - cx).abs();
            let y = f64::from(y) + 0.5;
            let dy = (y - cy).abs();
            let edge = (cx - x).min(cy - dy);
            let ink = match self.kind.as_str() {
                "line" => true,
                "tree" => {
                    let v = y / (2. * cy);
                    (v > 0.75 && x < cx * 0.14)
                        || [(0., 0.4, 0.64), (0.18, 0.6, 0.8), (0.37, 0.82, 1.)]
                            .iter()
                            .any(|&(a, b, w)| v >= a && v <= b && x < cx * w * (v - a) / (b - a))
                }
                "frame" => {
                    let r = cx.min(cy) * 0.13;
                    let d = (cx - x).hypot(cy - dy);
                    if d > r {
                        edge < s
                    } else {
                        d > r - s
                            || (cx - x - 0.32 * r).abs() + (cy - dy - 0.32 * r).abs() < r * 0.2
                    }
                }
                "divider" => {
                    x + dy <= r
                        || (x - 2. * r).abs() + dy <= r / 2.
                        || (x >= 2. * r && dy <= s / 2.)
                }
                "ellipse" => {
                    (x / cx).hypot(dy / cy) <= 1.
                        && (self.filled
                            || s >= cx.min(cy)
                            || (x / (cx - s)).hypot(dy / (cy - s)) >= 1.)
                }
                "diamond" => x / cx + dy / cy <= 1.,
                _ => self.filled || edge < s,
            };
            Luma([if ink { 0 } else { 255 }])
        })
    }
}

pub(crate) fn parse(v: &Value) -> Result<Layout> {
    let layers = v["layers"].as_array().ok_or("Нужен макет со слоями")?;
    if layers.len() > 100 {
        return Err("В макете допустимо до 100 слоёв".into());
    }
    let width = v["width"].as_f64().ok_or("Укажите ширину этикетки")?;
    let height = v["height"].as_f64().ok_or("Укажите высоту этикетки")?;
    if !(1.0..=2000.).contains(&width)
        || !(1.0..=2000.).contains(&height)
        || v.as_object().is_none_or(|o| o.len() != 3)
    {
        return Err("Проверьте размеры и версию макета".into());
    }
    let mut parsed = vec![];
    for (i, item) in layers.iter().enumerate() {
        let mut layer: Layer = serde_json::from_value(item.clone())
            .map_err(|_| format!("Слой {}. Проверьте типы полей и координаты", i + 1))?;
        layer
            .validate(width, height)
            .map_err(|e| format!("Слой {}. {e}", i + 1))?;
        parsed.push(layer)
    }
    Ok(Layout {
        width,
        height,
        layers: parsed,
    })
}

/// Размеры в миллиметрах. В коротком варианте оставляем только маркировку, корпус и адрес ячейки.
pub fn example(width: f64, height: f64) -> Value {
    let mut layers = vec![];
    let mut add = |kind: &str,
                   x: f64,
                   y: f64,
                   w: f64,
                   h: f64,
                   text: &str,
                   sz: f64,
                   bold: bool,
                   align: &str| {
        let mut layer = json!({"kind":kind,"x":x*width,"y":y*height,"w":w*width,"h":h*height});
        match kind {
            "text" => {
                layer["runs"] = json!([{"text":text,"font":"golos","size":sz,"bold":bold}]);
                layer["align"] = json!(align);
                layer["auto"] = json!(true);
            }
            "icon" => layer["icon"] = json!("fx:el_ic"),
            _ => {}
        }
        layers.push(layer)
    };
    if height > width {
        add("icon", 0.15, 0.04, 0.7, 0.31, "", 0., false, "");
        add(
            "text",
            0.05,
            0.39,
            0.90,
            0.16,
            "NE555",
            width * 0.68,
            true,
            "center",
        );
        add(
            "text",
            0.05,
            0.57,
            0.90,
            0.13,
            "DIP-8",
            width * 0.48,
            false,
            "center",
        );
        add(
            "text",
            0.05,
            0.75,
            0.90,
            0.19,
            "A-12",
            width * 0.56,
            true,
            "center",
        );
    } else if height <= 20. {
        add("icon", 0.022, 0.12, 0.28, 0.76, "", 0., false, "");
        add(
            "text",
            0.33,
            0.07,
            0.36,
            0.43,
            "NE555",
            height * 1.02,
            true,
            "left",
        );
        add(
            "text",
            0.33,
            0.53,
            0.40,
            0.36,
            "DIP-8",
            height * 0.75,
            false,
            "left",
        );
        add(
            "text",
            0.74,
            0.08,
            0.23,
            0.41,
            "A-12",
            height * 0.81,
            true,
            "right",
        );
    } else {
        add("icon", 0.04, 0.08, 0.39, 0.5, "", 0., false, "");
        add(
            "text",
            0.49,
            0.08,
            0.476,
            0.25,
            "NE555",
            height * 0.56,
            true,
            "left",
        );
        add(
            "text",
            0.49,
            0.36,
            0.476,
            0.20,
            "DIP-8",
            height * 0.44,
            false,
            "left",
        );
        add("line", 0.04, 0.655, 0.92, 0.008, "", 0., false, "");
        add(
            "text",
            0.04,
            0.71,
            0.5,
            0.23,
            "Ячейка",
            height * 0.40,
            false,
            "left",
        );
        add(
            "text",
            0.55,
            0.71,
            0.41,
            0.23,
            "A-12",
            height * 0.54,
            true,
            "right",
        );
    }
    json!({"width":width,"height":height,"layers":layers})
}

impl Layout {
    pub(crate) fn draw(
        &self,
        img: &mut GrayImage,
        images: &Images,
        warnings: &mut Vec<String>,
        codes: &mut Vec<String>,
    ) -> Result<()> {
        let (w, h) = (f64::from(img.width()), f64::from(img.height()));
        let k = (w / self.width).min(h / self.height);
        let (dx, dy) = ((w - self.width * k) / 2., (h - self.height * k) / 2.);
        let mut workload = 0u64;
        let mut protected = vec![];
        for (index, l) in self.layers.iter().enumerate().rev() {
            if l.hidden {
                continue;
            }
            let n = index + 1;
            let x = (dx + l.x * k).round() as u32;
            let y = (dy + l.y * k).round() as u32;
            let right = (dx + (l.x + l.w) * k).round() as u32;
            let bottom = (dy + (l.y + l.h) * k).round() as u32;
            if right <= x || bottom <= y || right > img.width() || bottom > img.height() {
                return Err(format!("Слой {n}. Размер меньше точки или за краем"));
            }
            let b = Area {
                x,
                y,
                w: right - x,
                h: bottom - y,
            };
            workload += u64::from(b.w) * u64::from(b.h);
            if workload > 80_000_000 {
                return Err("Слишком много крупных слоёв. Сократите макет".into());
            }
            if protected.iter().any(|code: &Area| b.intersects(*code)) {
                warnings.push(format!("Слой {n} закрывает код или его поля"));
            }
            let pic = match l.kind.as_str() {
                "text" => {
                    let runs = l
                        .runs
                        .iter()
                        .map(|r| {
                            (
                                r.text.as_str(),
                                Style {
                                    font: &r.font,
                                    px: r.size * (25.4 / 72. * k) as f32,
                                    bold: r.bold,
                                    italic: r.italic,
                                    underline: r.underline,
                                },
                            )
                        })
                        .collect();
                    let (pic, overflow) = RichText {
                        runs,
                        align: &l.align,
                        auto: l.auto,
                        spacing: l.line,
                    }
                    .render((b.w, b.h), warnings)?;
                    if overflow {
                        warnings.push(format!(
                            "Текст слоя {n} не помещается. Увеличьте блок или включите авторазмер"
                        ));
                    }
                    pic
                }
                "image" => {
                    let image = images
                        .get(&l.src)
                        .ok_or_else(|| format!("Слой {n}. Изображение недоступно"))?;
                    Picture {
                        turn: l.turn,
                        flip: l.flip,
                        dither: l.dither,
                        invert: l.invert,
                        threshold: l.threshold,
                        fit: "contain",
                        transparent: l.transparent,
                    }
                    .draw(image, img, b)?;
                    continue;
                }
                "icon" => icons::render_icon(&l.icon, b.w, b.h)?,
                "code" => {
                    let code = l.prepared_code.as_ref().ok_or("Нет данных кода")?;
                    let pic = code.image(b.w, b.h).map_err(|e| format!("Слой {n}. {e}"))?;
                    codes.push(code.data.clone());
                    b.clear(img);
                    protected.push(b);
                    pic
                }
                _ => l.shape(b.w, b.h, k),
            };
            b.paste(img, &pic);
        }
        Ok(())
    }
}
