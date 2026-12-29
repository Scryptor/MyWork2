use crate::{Result, fonts, forms::Fields};
use image::GrayImage;
use mw_domain::search::{normalize_search, search_tokens};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    sync::LazyLock,
};
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, Stroke, Transform};
use ttf_parser::Face;

#[derive(Debug, Clone, Serialize)]
pub struct Icon {
    pub id: String,
    pub title: String,
    pub group: String,
    pub aspect: f32,
    #[serde(skip)]
    keywords: String,
    #[serde(skip)]
    glyph: Option<char>,
}
#[derive(Deserialize)]
struct Index {
    categories: Vec<String>,
    icons: Vec<(String, u32, usize, String)>,
}
type PathList = Vec<(u8, f32, Vec<(f32, f32)>)>;
static SHAPES: LazyLock<BTreeMap<String, PathList>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/icons/paths.json"))
        .unwrap_or_else(|e| panic!("Ошибка контуров: {e}"))
});
static TABLER: LazyLock<Face<'static>> = LazyLock::new(|| {
    Face::parse(include_bytes!("../assets/icons/tabler-icons.ttf"), 0)
        .unwrap_or_else(|_| panic!("Ошибка шрифта значков"))
});
static CATALOG: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/icons/catalog.json"))
        .unwrap_or_else(|e| panic!("Ошибка списка значков: {e}"))
});
static ICONS: LazyLock<BTreeMap<String, Icon>> = LazyLock::new(|| {
    let mut all = BTreeMap::new();
    let index: Index = serde_json::from_str(include_str!("../assets/icons/tabler.json"))
        .unwrap_or_else(|e| panic!("Ошибка справочника значков: {e}"));
    let mut ru = HashMap::<&str, String>::new();
    for (word, refs) in CATALOG["ru"].as_object().into_iter().flatten() {
        for id in refs
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            let entry = ru.entry(id).or_default();
            entry.push(' ');
            entry.push_str(word);
        }
    }
    for (name, s) in CATALOG["pictograms"].as_object().into_iter().flatten() {
        let id = format!("fx:{name}");
        let title = s.s("title").to_string();
        let group = s.s("group").to_string();
        let keys = normalize_search(&format!(
            "{title} {group} {name} {} {}",
            s.s("keywords"),
            ru.remove(id.as_str()).unwrap_or_default()
        ));
        all.insert(
            id.clone(),
            Icon {
                id,
                title,
                group,
                aspect: s.num("aspect") as f32,
                keywords: keys,
                glyph: None,
            },
        );
    }
    for (name, code, category, tags) in index.icons {
        let id = format!("ti:{name}");
        let group = index.categories[category].clone();
        let keywords = normalize_search(&format!(
            "{name} {group} {tags} {}",
            ru.remove(id.as_str()).unwrap_or_default()
        ));
        all.insert(
            id.clone(),
            Icon {
                id,
                title: name,
                group,
                aspect: 1.,
                keywords,
                glyph: char::from_u32(code),
            },
        );
    }
    all
});

pub fn icon_groups() -> &'static Value {
    &CATALOG["groups"]
}
pub fn search_icons(query: &str) -> Vec<Icon> {
    let q = normalize_search(query);
    if let Some(icon) = ICONS.get(&q) {
        return vec![icon.clone()];
    }
    let tokens = search_tokens(query);
    let mut matches: Vec<_> = ICONS
        .values()
        .filter(|s| tokens.iter().all(|t| s.keywords.contains(t)))
        .collect();
    matches.sort_by_key(|s| {
        let title = normalize_search(&s.title);
        (title != q, !s.id.starts_with("fx:"), !title.starts_with(&q))
    });
    matches.into_iter().cloned().collect()
}
pub(crate) fn exists(id: &str) -> bool {
    ICONS.contains_key(id)
}
pub(crate) fn aspect(id: &str) -> f32 {
    ICONS.get(id).map_or(1., |s| s.aspect)
}

pub fn render_icon(id: &str, width: u32, height: u32) -> Result<GrayImage> {
    let icon = ICONS.get(id).ok_or("Значок отсутствует в каталоге")?;
    if let Some(c) = icon.glyph {
        return fonts::symbol(&TABLER, c, width, height);
    }
    let paths = SHAPES.get(&id[3..]).ok_or("Контур не найден")?;
    let mut image = fonts::canvas(width, height)?;
    let factor = (width as f32 / icon.aspect).min(height as f32) / 100.;
    let x = (width as f32 - 100. * factor * icon.aspect) / 2.;
    let y = (height as f32 - 100. * factor) / 2.;
    let t = Transform::from_row(factor, 0., 0., factor, x, y);
    for (color, stroke, pts) in paths {
        let Some((&(x, y), rest)) = pts.split_first() else {
            continue;
        };
        let mut pen = PathBuilder::new();
        pen.move_to(x, y);
        for &(x, y) in rest {
            pen.line_to(x, y);
        }
        if *stroke == 0. {
            pen.close()
        }
        let Some(path) = pen.finish() else { continue };
        let mut paint = Paint::default();
        paint.set_color_rgba8(*color, *color, *color, 255);
        if *stroke == 0. {
            image.fill_path(&path, &paint, FillRule::Winding, t, None)
        } else {
            let style = Stroke {
                width: *stroke,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            image.stroke_path(&path, &paint, &style, t, None);
        }
    }
    Ok(fonts::grayscale(&image))
}
