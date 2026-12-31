use crate::{LabelSpec, Result, catalog, codes::Code, editor, series, workshop};
use chrono::NaiveDate;
use mw_domain::money::{Kopecks, Money};
use serde_json::Value;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default)]
pub struct Page {
    pub lines: Vec<String>,
    pub icons: Vec<String>,
    pub code: Option<Code>,
}

impl Page {
    pub(crate) fn text(lines: impl IntoIterator<Item = String>) -> Self {
        Self {
            lines: lines.into_iter().filter(|s| !s.is_empty()).collect(),
            ..Self::default()
        }
    }
    pub(crate) fn icon(mut self, id: &str) -> Self {
        if !id.is_empty() {
            self.icons.push(id.to_owned());
        }
        self
    }
}

#[derive(Debug)]
pub struct Prepared {
    pub spec: LabelSpec,
    pub pages: Vec<Page>,
    pub(crate) layout: Option<editor::Layout>,
}

impl Prepared {
    pub fn image_ids(&self) -> BTreeSet<String> {
        let mut ids = BTreeSet::new();
        if self.spec.template == "image" {
            ids.insert(self.spec.values.s("image").to_owned());
        }
        if let Some(l) = &self.layout {
            ids.extend(
                l.layers
                    .iter()
                    .filter(|l| l.kind == "image")
                    .map(|l| l.src.clone()),
            );
        }
        ids
    }
}

pub(crate) trait Fields {
    fn s(&self, key: &str) -> &str;
    fn flag(&self, key: &str) -> bool;
    fn num(&self, key: &str) -> f64;
}

impl Fields for Value {
    fn s(&self, key: &str) -> &str {
        self[key].as_str().unwrap_or("")
    }
    fn flag(&self, key: &str) -> bool {
        self[key].as_bool().unwrap_or_default()
    }
    fn num(&self, key: &str) -> f64 {
        self[key].as_f64().unwrap_or_default()
    }
}

fn lines(v: &Value, key: &str, limit: usize, required: bool) -> Result<Vec<String>> {
    let text = v.s(key).trim();
    let out: Vec<_> = text.lines().map(str::to_owned).collect();
    if required && text.is_empty() {
        return Err("Введите текст этикетки".into());
    }
    if out.len() > limit {
        let name = match key {
            "title" => "Название",
            "caption" => "Подпись",
            _ => "Текст",
        };
        return Err(format!("«{name}» — не более {limit} строк"));
    }
    Ok(out)
}

fn serial(v: &Value, icon: Option<mw_qr::Icon>) -> Result<Vec<Page>> {
    if icon.is_some() && v["code"] == "none" {
        return Err("Значок доступен только для QR-кода".into());
    }
    let prefix = v.s("prefix");
    let suffix = v.s("suffix");
    let digits = v.num("digits") as usize;
    (0..v.num("count") as i64)
        .map(|i| {
            let n = v.num("start") as i64 + i * v.num("step") as i64;
            let number = format!("{n:0digits$}");
            let whole = format!("{prefix}{number}{suffix}");
            let mut p = Page::text([whole.clone(), v.s("caption").to_owned()]);
            if v["code"] != "none" {
                let data = if v["code_source"] == "number" {
                    &number
                } else {
                    &whole
                };
                p.code = Some(
                    Code::with_icon(v.s("code"), data, icon.clone())
                        .map_err(|e| format!("Этикетка {}. {e}", i + 1))?,
                );
            }
            Ok(p)
        })
        .collect()
}

pub fn prepare(input: &LabelSpec, today: NaiveDate) -> Result<Prepared> {
    let spec = catalog::validated(input, today)?;
    let v = &spec.values;
    let icon = mw_qr::Icon::parse(v.s("qr_icon"))?;
    let mut layout = None;
    let pages = match spec.template.as_str() {
        "text" | "text_qr" | "icon_text" | "cable_flag" => {
            let mut p = Page {
                lines: lines(v, "text", 8, true)?,
                ..Page::default()
            }
            .icon(v.s("icon"));
            if spec.template == "text_qr" {
                p.code = Some(Code::with_icon(v.s("code"), v.s("data"), icon)?);
            }
            vec![p]
        }
        "barcode" | "code2d" => {
            let code = Code::with_icon(v.s("kind"), v.s("data"), icon)?;
            let mut caption = lines(v, "caption", 8, false)?;
            if v.flag("show_text") {
                caption.insert(0, code.data.clone());
            }
            vec![Page {
                lines: caption,
                code: Some(code),
                ..Page::default()
            }]
        }
        "price" => {
            let price = Money::parse(v.s("price")).map_err(|e| format!("Проверьте цену, {e}"))?;
            if !price.is_json_safe() {
                return Err("Слишком большая цена".into());
            }
            let mut p =
                Page::text([
                    format!("{} {}", price.grouped(' ', Kopecks::IfAny), v.s("currency"))
                        .trim()
                        .to_string(),
                ]);
            p.lines.extend(lines(v, "title", 3, true)?);
            if !v.s("unit").is_empty() {
                p.lines.push(v.s("unit").to_string());
            }
            if v["barcode_kind"] != "none" {
                p.code = Some(Code::new(v.s("barcode_kind"), v.s("barcode"))?);
            }
            vec![p]
        }
        "serial" => serial(v, icon)?,
        "probe" => (1..=v.num("count") as u32)
            .map(|n| Page::text([format!("{} {n}", v.s("text")), v.s("note").into()]))
            .collect(),
        "editor" => {
            layout = Some(editor::parse(&v["layout"])?);
            vec![Page::default()]
        }
        "image" => vec![Page::default()],
        other => workshop::pages(other, v)?,
    };
    if pages.is_empty() {
        return Err("Укажите хотя бы одно значение серии".into());
    }
    series::check_len(pages.len())?;
    Ok(Prepared {
        spec,
        pages,
        layout,
    })
}
