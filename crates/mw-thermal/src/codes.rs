use crate::Result;
use barcoders::sym::{code39::Code39, code128::Code128, ean8::EAN8, ean13::EAN13, tf::TF};
use datamatrix::{DataMatrix, SymbolList};
use image::{GrayImage, Luma};
use qrcode::{Color, QrCode};

/// Модули не проходят через интерполяцию. Свободная зона входит в размер кода.
#[derive(Debug, Clone)]
pub struct Code {
    pub kind: String,
    pub data: String,
    modules: Vec<bool>,
    width: u32,
    quiet: u32,
    icon: Option<mw_qr::Icon>,
}

fn retail(kind: &str, data: &str) -> Result<String> {
    let len = match kind {
        "ean13" => 13,
        "ean8" => 8,
        _ => 12,
    };
    if !data.bytes().all(|b| b.is_ascii_digit()) || !(len - 1..=len).contains(&data.len()) {
        return Err(format!(
            "Укажите {} цифр или {len} с контрольной цифрой",
            len - 1
        ));
    }
    let head = &data[..len - 1];
    let total: u32 = head
        .bytes()
        .rev()
        .enumerate()
        .map(|(i, b)| u32::from(b - b'0') * (if i % 2 == 0 { 3 } else { 1 }))
        .sum();
    let full = format!("{head}{}", (10 - total % 10) % 10);
    if data.len() == len && full != data {
        return Err("Не совпадает контрольная цифра штрихкода".into());
    }
    Ok(full)
}

impl Code {
    pub fn new(kind: &str, raw: &str) -> Result<Self> {
        Self::with_icon(kind, raw, None)
    }

    pub(crate) fn with_icon(kind: &str, raw: &str, icon: Option<mw_qr::Icon>) -> Result<Self> {
        if icon.is_some() && kind != "qr" {
            return Err("Значок доступен только для QR-кода".into());
        }
        let mut data = raw.to_string();
        if raw.trim().is_empty() {
            return Err("Введите данные кода".into());
        }
        if raw.len() > 3000 {
            return Err("Слишком много данных для кода".into());
        }
        let (modules, width, quiet) = match kind {
            "qr" => {
                let qr = if icon.is_some() {
                    mw_qr::icon_code(raw)?
                } else {
                    QrCode::new(raw.as_bytes()).map_err(|_| "Слишком много данных для QR")?
                };
                (
                    qr.to_colors()
                        .into_iter()
                        .map(|c| c == Color::Dark)
                        .collect(),
                    qr.width() as u32,
                    4,
                )
            }
            "datamatrix" | "gs1" => {
                let sizes = SymbolList::default().enforce_square();
                let dm = if kind == "gs1" {
                    for marker in ["<GS>", "{GS}", r"\x1d", r"\x1D", r"\u001d", "␝"] {
                        data = data.replace(marker, "\x1d");
                    }
                    DataMatrix::encode_gs1(data.as_bytes(), sizes)
                } else {
                    DataMatrix::encode_str(&data, sizes)
                }
                .map_err(|_| "Слишком много данных для DataMatrix")?;
                let map = dm.bitmap();
                (map.bits().to_vec(), map.width() as u32, 2)
            }
            _ => {
                if data.len() > 256 || data.bytes().any(|b| !(32..=126).contains(&b)) {
                    return Err("Линейный штрихкод требует печатные символы ASCII. Для кириллицы выберите QR или DataMatrix".into());
                }
                let bits = match kind {
                    "code128" => {
                        let set = if data.len().is_multiple_of(2)
                            && data.bytes().all(|b| b.is_ascii_digit())
                        {
                            "Ć"
                        } else {
                            "Ɓ"
                        };
                        Code128::new(format!("{set}{data}")).map(|b| b.encode())
                    }
                    "code39" => Code39::new(&data).map(|b| b.encode()),
                    "itf" if data.len().is_multiple_of(2) => {
                        TF::interleaved(&data).map(|b| b.encode())
                    }
                    "itf" => return Err("Для ITF нужно чётное число цифр".into()),
                    "ean13" | "ean8" | "upca" => {
                        data = retail(kind, &data)?;
                        match kind {
                            "ean8" => EAN8::new(&data).map(|b| b.encode()),
                            "upca" => EAN13::new(format!("0{data}")).map(|b| b.encode()),
                            _ => EAN13::new(&data).map(|b| b.encode()),
                        }
                    }
                    _ => return Err("Неизвестный тип кода".into()),
                }
                .map_err(|_| "Недопустимая длина или символы для выбранного штрихкода")?;
                let width = bits.len() as u32;
                (
                    bits.into_iter().map(|v| v != 0).collect(),
                    width,
                    if kind == "ean13" { 11 } else { 10 },
                )
            }
        };
        Ok(Self {
            kind: kind.into(),
            data,
            modules,
            width,
            quiet,
            icon,
        })
    }

    pub fn linear(&self) -> bool {
        self.modules.len() == self.width as usize
    }

    pub fn image(&self, w: u32, h: u32) -> Result<GrayImage> {
        let cols = self.width + 2 * self.quiet;
        let size = if self.linear() { w } else { w.min(h) } / cols;
        if self.icon.is_some() && size < 3 {
            return Err(mw_qr::TOO_SMALL.into());
        }
        if size == 0 || h < 8 || w > 5000 || h > 5000 {
            return Err(
                "Код с полями не помещается. Увеличьте область или сократите данные".into(),
            );
        }
        let row = if self.linear() { h } else { cols * size };
        let mut image = GrayImage::from_fn(cols * size, row, |x, y| {
            let col = (x / size).wrapping_sub(self.quiet);
            let line = if self.linear() {
                0
            } else {
                (y / size).wrapping_sub(self.quiet)
            };
            let black = col < self.width
                && line < self.width
                && self.modules[(line * self.width + col) as usize];
            Luma([if black { 0 } else { 255 }])
        });
        if let Some(icon) = &self.icon {
            icon.draw_thermal(&mut image, &self.data, size)?;
        }
        Ok(image)
    }
}
