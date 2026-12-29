//! Только проверка выбранных JSON и соответствия загруженных файлов.
//! Сохраняет отмеченные строки обычный API шаблонов и профилей, с теми же правами и версиями.
use super::*;
use mw_domain::{
    labels::{LabelProfile, LabelSpec},
    search::normalize_search,
};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LabelImportInput {
    #[ts(type = "Record<string, unknown>")]
    #[schema(value_type=Object)]
    pub profiles: Value,
    #[ts(type = "unknown[]")]
    #[schema(value_type=Vec<Object>)]
    pub presets: Value,
    pub images: BTreeMap<String, String>,
}

#[derive(Clone, Default, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct LabelImportRow {
    pub name: String,
    pub issue: String,
    pub duplicate: bool,
    pub conflict: bool,
    pub previous_code: String,
    pub needs_choice: bool,
    #[schema(required = true)]
    pub template: Option<LabelTemplateEdit>,
    #[schema(required = true)]
    pub roll: Option<LabelRollEdit>,
}

#[derive(Clone, Default, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct LabelImportReview {
    pub templates: Vec<LabelImportRow>,
    pub rolls: Vec<LabelImportRow>,
}

fn map_image(value: &mut Value, images: &BTreeMap<String, String>) -> Result<()> {
    let token = value.as_str().unwrap_or_default();
    let valid = token
        .strip_suffix(".png")
        .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()));
    let Some(id) = images.get(token).filter(|_| valid) else {
        return Err(invalid(
            "Изображение недоступно. Выберите файл, замените слой или пропустите макет",
        ));
    };
    *value = json!(id);
    Ok(())
}

fn unique<T: PartialEq + Clone>(
    row: &mut LabelImportRow,
    content: T,
    known: &mut BTreeMap<String, T>,
) {
    let original = row.name.clone();
    for n in 0..=known.len() {
        let key = normalize_search(&row.name);
        if let Some(saved) = known.get(&key) {
            if *saved == content {
                row.duplicate = true;
                return;
            }
            row.conflict = true;
            row.name = format!(
                "{} ({})",
                original.chars().take(108).collect::<String>(),
                n + 2
            );
        } else {
            known.insert(key, content);
            return;
        }
    }
}

fn imported_spec(raw: &Value, images: &BTreeMap<String, String>) -> Result<LabelSpec> {
    let kind = raw["template"]
        .as_str()
        .ok_or_else(|| invalid("Не указана форма этикетки"))?;
    if kind == "probe" {
        return Err(invalid("Сервисные пробы доступны в разделе принтеров"));
    }
    let mut values = raw["values"].clone();
    if !values.is_object() {
        return Err(invalid("Проверьте поля шаблона"));
    }
    if kind == "image" {
        map_image(&mut values["image"], images)?
    }
    if kind == "editor" {
        let layers = values
            .get_mut("layout")
            .and_then(|l| l.get_mut("layers"))
            .and_then(Value::as_array_mut)
            .ok_or_else(|| invalid("В файле отсутствуют слои макета"))?;
        for (i, l) in layers.iter_mut().enumerate() {
            if l["kind"] == "image" {
                map_image(&mut l["src"], images)
                    .map_err(|e| invalid(format!("Слой {}. {e}", i + 1)))?;
                if let Some(obj) = l.as_object_mut() {
                    obj.remove("name");
                }
            }
        }
    }
    Ok(LabelSpec::new(kind, values))
}

impl Core {
    pub async fn inspect_label_import(
        &self,
        actor: &Actor,
        input: LabelImportInput,
    ) -> Result<LabelImportReview> {
        check(&self.db, actor, MANAGE).await?;
        let presets = input
            .presets
            .as_array()
            .ok_or_else(|| invalid("В presets.json ожидается список макетов"))?;
        let incoming = input
            .profiles
            .as_object()
            .ok_or_else(|| invalid("В settings.json ожидается таблица profiles"))?;
        if presets.len() > 200 || incoming.len() > 100 || input.images.len() > 100 {
            return Err(invalid(
                "За раз проверяем до 200 макетов, 100 рулонов и 100 рисунков",
            ));
        }
        let mut review = LabelImportReview::default();
        let mut rolls = BTreeMap::new();
        let mut profiles = BTreeMap::new();
        for p in [LabelProfile::large(), LabelProfile::small()] {
            profiles.insert(p.id.clone(), p);
        }
        for mut r in self.label_rolls(actor).await? {
            profiles.insert(r.profile.id.clone(), r.profile.clone());
            let key = normalize_search(&r.profile.name);
            r.profile.name.clear();
            rolls.insert(key, r.profile);
        }
        for (id, raw) in incoming {
            let mut row = LabelImportRow {
                name: id.to_string(),
                ..Default::default()
            };
            match serde_json::from_value::<LabelProfile>(raw.clone()) {
                Ok(mut profile) if profile.id == *id && profile.dimensions().is_ok() => {
                    row.name = profile.name.clone();
                    let mut content = profile.clone();
                    content.name.clear();
                    unique(&mut row, content, &mut rolls);
                    // Идентификатор старого профиля сопоставляем до переименования копии.
                    profiles.insert(id.to_owned(), profile.clone());
                    profile.name.clone_from(&row.name);
                    row.roll = Some(LabelRollEdit {
                        id: None,
                        version: 0,
                        profile,
                    });
                }
                _ => {
                    profiles.remove(id);
                    row.issue = "Проверьте размеры, параметры головки и идентификатор рулона".into()
                }
            }
            review.rolls.push(row);
        }
        let mut known = BTreeMap::new();
        for t in self
            .label_templates(actor)
            .await?
            .into_iter()
            .filter(|t| t.shared)
        {
            known.insert(normalize_search(&t.name), (t.spec, t.profile));
        }
        let today = self.now().date();
        for raw in presets {
            let name = raw["name"].as_str().unwrap_or_default().trim().to_owned();
            let mut row = LabelImportRow {
                name,
                ..Default::default()
            };
            let result: Result<LabelTemplateEdit> = async {
                if row.name.is_empty() || row.name.chars().count() > 120 {
                    return Err(invalid("Проверьте имя макета"));
                }
                let spec = imported_spec(raw, &input.images)?;
                let key = raw["profile"].as_str().unwrap_or("43x15");
                let profile = profiles
                    .get(key)
                    .ok_or_else(|| {
                        invalid("Профиль не найден. Добавьте settings.json или выберите рулон")
                    })?
                    .clone();
                let source = spec.clone();
                let p = self
                    .render_gate
                    .run(move || mw_thermal::prepare(&source, today))
                    .await?
                    .map_err(invalid)?;
                for id in p.image_ids() {
                    self.label_image_bytes(actor, &id).await?;
                }
                if spec.template == "serial"
                    && let Some(code) = &p.pages[0].code
                {
                    let full = &p.pages[0].lines[0];
                    row.previous_code = full
                        .chars()
                        .filter(|c| (' '..='~').contains(c))
                        .collect::<String>()
                        .trim()
                        .to_owned();
                    if row.previous_code.is_empty() {
                        row.previous_code.clone_from(&code.data)
                    }
                    row.needs_choice = spec.values.get("code_source").is_none()
                        && (row.previous_code != code.data || row.previous_code != *full);
                }
                unique(&mut row, (spec.clone(), profile.clone()), &mut known);
                Ok(LabelTemplateEdit {
                    id: None,
                    version: 0,
                    name: row.name.clone(),
                    shared: true,
                    spec,
                    profile,
                })
            }
            .await;
            match result {
                Ok(t) => row.template = Some(t),
                Err(CoreError::InUse(reason)) => row.issue = reason,
                Err(e) => return Err(e),
            }
            review.templates.push(row);
        }
        Ok(review)
    }
}
