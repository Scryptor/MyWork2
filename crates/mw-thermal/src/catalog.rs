use crate::{LabelSpec, Result, editor, icons};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::LazyLock;

#[derive(Debug, Deserialize, Serialize)]
pub struct Form {
    pub id: String,
    pub version: u16,
    pub name: String,
    pub description: String,
    pub fields: Vec<Value>,
    pub icon: String,
    pub group: String,
    pub multi: bool,
}

pub(crate) static TABLES: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/tables.json"))
        .unwrap_or_else(|e| panic!("Справочник мастерской повреждён: {e}"))
});
static FORMS: LazyLock<Vec<Form>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../assets/forms.json"))
        .unwrap_or_else(|e| panic!("Список форм повреждён: {e}"))
});

pub fn catalog() -> &'static [Form] {
    &FORMS
}
pub fn font_list() -> Vec<(&'static str, &'static str)> {
    crate::fonts::ASSETS.iter().map(|a| (a.0, a.1)).collect()
}

fn known(f: &Value, v: &Value) -> bool {
    f["options"]
        .as_array()
        .is_some_and(|opts| opts.iter().any(|o| o[0] == *v))
}

pub(crate) fn validated(input: &LabelSpec, today: NaiveDate) -> Result<LabelSpec> {
    let Some(t) = catalog()
        .iter()
        .find(|t| t.id == input.template && t.version == input.version)
    else {
        return Err("Неизвестная форма или версия этикетки".into());
    };
    let mut spec = input.clone();
    let values = spec.values.as_object_mut().ok_or("Требуются поля формы")?;
    if values
        .keys()
        .any(|k| k != "orientation" && !t.fields.iter().any(|f| f["name"] == k.as_str()))
    {
        return Err("В макете есть неизвестные поля".into());
    }
    if values.get("orientation").is_some_and(|v| {
        !matches!(
            v.as_str(),
            Some("portrait" | "landscape" | "native" | "auto")
        )
    }) {
        return Err("Неизвестная ориентация макета".into());
    }
    for f in &t.fields {
        let key = f["name"].as_str().unwrap_or_default();
        let label = f["label"].as_str().unwrap_or(key);
        let v = values.entry(key).or_insert_with(|| f["default"].clone());
        let text = v.as_str().unwrap_or_default();
        let ok = match f["type"].as_str().unwrap_or_default() {
            "select" if key == "font" => crate::fonts::ASSETS.iter().any(|a| a.0 == text),
            "select" => known(f, v),
            "multi" => v.as_array().is_some_and(|l| {
                l.len() <= 4
                    && l.iter()
                        .enumerate()
                        .all(|(i, k)| known(f, k) && !l[..i].contains(k))
            }),
            "checkbox" => v.is_boolean(),
            "date" => {
                if text.is_empty() && v.is_string() {
                    *v = json!(today);
                }
                v.as_str().is_some_and(|s| s.parse::<NaiveDate>().is_ok())
            }
            "layout" => {
                if v.is_null() {
                    *v = editor::example(58., 40.);
                }
                true
            }
            "range" | "number" => v.as_f64().is_some_and(|n| {
                n >= f["min"].as_f64().unwrap_or(-1e12)
                    && n <= f["max"]
                        .as_f64()
                        .unwrap_or(if matches!(key, "every" | "shelf") {
                            1e6
                        } else {
                            1e12
                        })
                    && (f["integer"] != true || n.fract() == 0.)
            }),
            "qr_icon" => v.is_string(),
            "image" => v.is_string() && valid_image_id(text),
            "icon" => v.is_string() && (text.is_empty() || icons::exists(text)),
            "text" | "textarea" => {
                v.is_string()
                    && text.chars().count() <= 4000
                    && (f["type"] == "textarea" || !text.contains(['\n', '\r']))
            }
            _ => false,
        };
        if !ok {
            return Err(match f["type"].as_str() {
                Some("multi") => format!("«{label}» — выберите до четырёх разных знаков"),
                Some("image") => "Выберите изображение для печати".into(),
                Some("number" | "range") => {
                    format!("Проверьте число в поле «{label}» и его границы")
                }
                _ => format!("Проверьте поле «{label}»"),
            });
        }
    }
    // Сохраняем прежний вид макета без значка.
    if values.get("qr_icon").is_some_and(|v| v == "") {
        values.remove("qr_icon");
    }
    Ok(spec)
}

pub(crate) fn valid_image_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 96
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && !s.contains("..")
}
