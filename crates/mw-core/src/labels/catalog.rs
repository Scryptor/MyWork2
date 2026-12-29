use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use mw_domain::labels::{LabelProfile, LabelSpec};
use serde_json::Value;
use std::{collections::BTreeMap, io::Cursor};

pub const LABEL_UPLOAD_BYTES: usize = crate::attachments::labels::MAX_BYTES;

#[derive(Serialize, ts_rs::TS, utoipa::ToSchema)]
pub struct LabelForm {
    pub id: String,
    pub version: u16,
    pub name: String,
    pub description: String,
    pub icon: String,
    pub group: String,
    pub multi: bool,
    #[ts(type = "Record<string, unknown>[]")]
    #[schema(value_type=Vec<Object>)]
    pub fields: Vec<Value>,
}
#[derive(Serialize, ts_rs::TS, utoipa::ToSchema)]
pub struct LabelCatalog {
    pub forms: Vec<LabelForm>,
    pub fonts: BTreeMap<String, String>,
    pub profiles: Vec<LabelProfile>,
    #[ts(type = "Record<string, unknown>")]
    #[schema(value_type=Object)]
    pub example: Value,
}
#[derive(Serialize, ts_rs::TS, utoipa::ToSchema)]
pub struct LabelIcon {
    pub id: String,
    pub title: String,
    pub group: String,
    pub aspect: f32,
    pub png: String,
}

impl Core {
    pub async fn label_catalog(&self, actor: &Actor) -> Result<LabelCatalog> {
        check(&self.db, actor, USE).await?;
        let forms = mw_thermal::catalog()
            .iter()
            .map(|f| LabelForm {
                id: f.id.clone(),
                version: f.version,
                name: f.name.clone(),
                description: f.description.clone(),
                icon: f.icon.clone(),
                group: f.group.clone(),
                multi: f.multi,
                fields: f.fields.clone(),
            })
            .collect();
        let fonts = mw_thermal::font_list()
            .into_iter()
            .map(|(id, name)| (id.into(), name.into()))
            .collect();
        Ok(LabelCatalog {
            forms,
            fonts,
            profiles: vec![LabelProfile::large(), LabelProfile::small()],
            example: mw_thermal::example(58., 40.),
        })
    }

    pub async fn label_example(&self, actor: &Actor, width: f64, height: f64) -> Result<LabelSpec> {
        check(&self.db, actor, USE).await?;
        if !(5.0..=200.).contains(&width) || !(5.0..=200.).contains(&height) {
            return Err(invalid("Проверьте размер этикетки"));
        }
        Ok(LabelSpec::new(
            "editor",
            json!({"layout":mw_thermal::example(width,height)}),
        ))
    }

    pub async fn label_icons(
        &self,
        actor: &Actor,
        query: String,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<LabelIcon>> {
        check(&self.db, actor, USE).await?;
        if query.chars().count() > 100 {
            return Err(invalid("Сократите запрос до 100 знаков"));
        }
        self.render_gate
            .run(move || {
                mw_thermal::search_icons(&query)
                    .into_iter()
                    .skip(offset as usize)
                    .take(limit.clamp(1, 96) as usize)
                    .map(|i| {
                        let pic = mw_thermal::render_icon(&i.id, 72, 72).map_err(invalid)?;
                        let mut png = Cursor::new(Vec::new());
                        pic.write_to(&mut png, image::ImageFormat::Png)
                            .map_err(|_| invalid("Не удалось построить значок"))?;
                        Ok(LabelIcon {
                            id: i.id,
                            title: i.title,
                            group: i.group,
                            aspect: i.aspect,
                            png: STANDARD.encode(png.into_inner()),
                        })
                    })
                    .collect()
            })
            .await?
    }
}
