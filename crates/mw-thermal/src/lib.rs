//! Растр термоэтикетки и проверяемые команды принтера. Нет обращения к устройствам или БД.
mod ezpl;
mod raster;
pub use ezpl::{build_job, media_commands};
pub use mw_domain::labels::{LabelMode, LabelProfile};
pub use raster::{Bitmap, raster};

pub type Result<T> = std::result::Result<T, String>;

pub const MAX_LABELS: usize = 500;
pub const MAX_COPIES: usize = 999;
pub const MAX_PAYLOAD: usize = 32 * 1024 * 1024;

pub fn check_batch(count: usize, copies: u16, profile: &LabelProfile) -> Result<()> {
    let (w, h) = profile.dimensions()?;
    if !(1..=MAX_LABELS).contains(&count) || copies == 0 || count * usize::from(copies) > MAX_COPIES
    {
        return Err("В задании допустимо до 500 этикеток и до 999 отпечатков с копиями".into());
    }
    let size = (w + profile.x_shift.max(0) as u32).div_ceil(8) as usize * (h - 1) as usize;
    if size * count > MAX_PAYLOAD {
        return Err("Слишком большой объём печати. Сократите серию".into());
    }
    Ok(())
}
pub mod calibrate;
mod catalog;
mod codes;
pub mod device;
mod editor;
mod electronics;
mod fonts;
mod forms;
mod icons;
mod render;
mod series;
mod workshop;

pub use catalog::{Form, catalog, font_list};
pub use editor::example;
pub use forms::{Page, Prepared, prepare};
pub use icons::{Icon, icon_groups, render_icon, search_icons};
pub use mw_domain::labels::LabelSpec;
pub use render::{Images, RenderedLabel};
