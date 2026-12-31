use crate::{LabelProfile, Result};
use image::{GrayImage, Luma};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bitmap {
    pub stride: usize,
    pub height: usize,
    pub data: Vec<u8>,
    pub clipped: bool,
}

fn shape(p: &LabelProfile) -> Result<(usize, usize)> {
    let (w, h) = p.dimensions()?;
    Ok((
        (w + p.x_shift.max(0) as u32).div_ceil(8) as usize,
        h as usize - 1,
    ))
}

impl Bitmap {
    pub fn from_bytes(p: &LabelProfile, data: Vec<u8>) -> Result<Self> {
        let (stride, height) = shape(p)?;
        let bits = Self {
            stride,
            height,
            data,
            clipped: false,
        };
        bits.validate(p)?;
        Ok(bits)
    }

    pub fn validate(&self, p: &LabelProfile) -> Result<()> {
        if shape(p)? != (self.stride, self.height) || self.data.len() != self.stride * self.height {
            return Err("Размер растра не совпадает с рулоном".into());
        }
        Ok(())
    }

    /// Для GoDEX в строке может быть запас под сдвиг. Драйвер ОС принимает
    /// только точки физической страницы, в том числе в последнем неполном байте.
    pub fn exceeds_width(&self, width: u32) -> bool {
        let col = width as usize / 8;
        if col >= self.stride {
            return false;
        }
        let mask = u8::MAX >> (width % 8);
        self.data
            .chunks_exact(self.stride)
            .any(|row| row[col] & mask != 0 || row[col + 1..].iter().any(|b| *b != 0))
    }

    fn dot(&self, p: &LabelProfile, x: u32, y: u32) -> Option<(usize, u8)> {
        let col = x.checked_add_signed(p.x_shift)? as usize;
        let row = y.checked_add_signed(p.y_shift)? as usize;
        (col < self.stride * 8 && row < self.height)
            .then_some((row * self.stride + col / 8, 0x80 >> (col % 8)))
    }

    /// Обратное отображение с пустыми точками там, где головка уже обрезала растр.
    pub fn preview(&self, p: &LabelProfile, rotated: bool) -> Result<GrayImage> {
        self.validate(p)?;
        let (w, h) = p.dimensions()?;
        let physical = GrayImage::from_fn(w, h, |x, y| {
            let black = self
                .dot(p, x, y)
                .is_some_and(|(i, bit)| self.data[i] & bit != 0);
            Luma([if black { 0 } else { 255 }])
        });
        Ok(if rotated {
            image::imageops::rotate270(&physical)
        } else {
            physical
        })
    }
}

pub fn raster(profile: &LabelProfile, image: &GrayImage, rotated: bool) -> Result<Bitmap> {
    let (w, h) = profile.dimensions()?;
    if image.dimensions() != if rotated { (h, w) } else { (w, h) } {
        return Err("Размер макета не совпадает с размером этикетки".into());
    }
    let (stride, height) = shape(profile)?;
    let mut bits = Bitmap {
        stride,
        height,
        data: vec![0; stride * height],
        clipped: false,
    };
    for (x, y, pixel) in image.enumerate_pixels() {
        if pixel.0[0] >= 150 {
            continue;
        }
        let (x, y) = if rotated { (w - 1 - y, x) } else { (x, y) };
        if let Some((i, bit)) = bits.dot(profile, x, y) {
            bits.data[i] |= bit;
        } else {
            bits.clipped = true;
        }
    }
    Ok(bits)
}
