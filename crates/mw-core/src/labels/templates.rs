use super::*;
use crate::{attachments::labels as pictures, error::check_version};
use chrono::NaiveDateTime;
use mw_db::entity::label_template as row;
use mw_domain::{
    labels::{LabelProfile, LabelSpec},
    search::normalize_search,
};
use sea_orm::{ActiveModelTrait, Condition, NotSet, QueryOrder, Set};

const ENTITY: &str = "макет этикетки";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LabelTemplateEdit {
    #[serde(deserialize_with = "crate::patch::required_nullable")]
    #[schema(required = true)]
    pub id: Option<i64>,
    pub version: i64,
    pub name: String,
    pub shared: bool,
    pub spec: LabelSpec,
    pub profile: LabelProfile,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct LabelTemplate {
    pub id: i64,
    pub version: i64,
    pub name: String,
    pub shared: bool,
    pub spec: LabelSpec,
    pub profile: LabelProfile,
    pub updated_at: NaiveDateTime,
}

fn response(r: row::Model) -> Result<LabelTemplate> {
    Ok(LabelTemplate {
        id: r.id,
        version: r.version,
        name: r.name,
        shared: r.shared,
        spec: decode(&r.spec)?,
        profile: decode(&r.profile)?,
        updated_at: r.updated_at,
    })
}

fn can_change(r: &row::Model, actor: &Actor) -> Result<()> {
    if r.shared {
        actor.require(Permission::LabelsManage)
    } else if r.owner_id != owner(actor) {
        Err(not_found(ENTITY, r.id))
    } else {
        Ok(())
    }
}

impl Core {
    pub async fn label_templates(&self, actor: &Actor) -> Result<Vec<LabelTemplate>> {
        check(&self.db, actor, USE).await?;
        row::Entity::find()
            .filter(
                Condition::any()
                    .add(row::Column::Shared.eq(true))
                    .add(row::Column::OwnerId.eq(owner(actor))),
            )
            .order_by_asc(row::Column::NameKey)
            .all(&self.db)
            .await?
            .into_iter()
            .map(response)
            .collect()
    }

    /// Импорт и сохранение проверяют все страницы с теми же поправками, что и предпросмотр.
    /// Растры проверяем по одному, без добавления в очередь и кеш предпросмотра.
    pub(super) async fn check_label_template(
        &self,
        actor: &Actor,
        spec: &LabelSpec,
        profile: &LabelProfile,
    ) -> Result<mw_thermal::Prepared> {
        if spec.template == "probe" {
            return Err(invalid("Проба доступна в настройках принтера"));
        }
        let today = self.now().date();
        let spec = spec.clone();
        let prepared = self
            .render_gate
            .run(move || mw_thermal::prepare(&spec, today))
            .await?
            .map_err(invalid)?;
        mw_thermal::check_batch(prepared.pages.len(), 1, profile).map_err(invalid)?;
        let images = self.label_images(actor, &prepared.image_ids()).await?;
        let profile = profile.clone();
        self.render_gate
            .run(move || {
                for i in 0..prepared.pages.len() {
                    let mut r = prepared.render(&profile, i, &images)?;
                    render::checked_bitmap(&profile, &mut r)?;
                    if let Some(w) = r.warnings.first() {
                        return Err(format!("Этикетка №{} — {w}", i + 1));
                    }
                }
                Ok::<_, String>(prepared)
            })
            .await?
            .map_err(invalid)
    }

    pub async fn save_label_template(
        &self,
        actor: &Actor,
        input: LabelTemplateEdit,
    ) -> Result<LabelTemplate> {
        let permissions = if input.shared { MANAGE } else { USE };
        check(&self.db, actor, permissions).await?;
        let name = input.name.trim();
        if name.is_empty() || name.chars().count() > 120 {
            return Err(invalid("Укажите имя макета до 120 знаков"));
        }
        let ids = self
            .check_label_template(actor, &input.spec, &input.profile)
            .await?
            .image_ids();
        let (tx, actor) = self.label_write(actor, permissions).await?;
        let owner_id = if input.shared { -1 } else { owner(&actor) };
        let key = format!("{owner_id}:{}", normalize_search(name));
        let mut version = 1;
        if let Some(id) = input.id {
            let cur = row::Entity::find_by_id(id)
                .one(&tx)
                .await?
                .ok_or_else(|| not_found(ENTITY, id))?;
            can_change(&cur, &actor)?;
            if cur.shared != input.shared {
                return Err(invalid(
                    "Для другого уровня доступа сохраните отдельную копию",
                ));
            }
            let current = response(cur)?;
            if current.name == name
                && current.profile == input.profile
                && current.spec == input.spec
            {
                tx.commit().await?;
                return Ok(current);
            }
            check_version(ENTITY, id, current.version, input.version)?;
            version = current.version + 1;
        } else if input.version != 0 {
            return Err(invalid("У нового макета не должно быть версии"));
        }
        if let Some(existing) = row::Entity::find()
            .filter(row::Column::NameKey.eq(&key))
            .one(&tx)
            .await?
            && Some(existing.id) != input.id
        {
            return Err(invalid("Макет с таким именем уже есть. Укажите другое имя"));
        }
        let active = row::ActiveModel {
            id: input.id.map_or(NotSet, Set),
            name: Set(name.into()),
            name_key: Set(key),
            owner_id: Set(owner_id),
            shared: Set(input.shared),
            spec: Set(encode(&input.spec)?),
            profile: Set(encode(&input.profile)?),
            version: Set(version),
            updated_at: Set(self.now()),
        };
        let saved = if input.id.is_some() {
            active.update(&tx).await?
        } else {
            active.insert(&tx).await?
        };
        pictures::link_images(&tx, &actor, "template", saved.id, input.shared, &ids).await?;
        self.label_audit(
            &tx,
            &actor,
            "labels.template",
            "Сохранён макет этикетки",
            saved.id,
        )
        .await?;
        tx.commit().await?;
        response(saved)
    }

    pub async fn delete_label_template(&self, actor: &Actor, id: i64, version: i64) -> Result<()> {
        let (tx, actor) = self.label_write(actor, USE).await?;
        let current = row::Entity::find_by_id(id)
            .one(&tx)
            .await?
            .ok_or_else(|| not_found(ENTITY, id))?;
        can_change(&current, &actor)?;
        check_version(ENTITY, id, current.version, version)?;
        pictures::clear_links(&tx, "template", vec![id]).await?;
        row::Entity::delete_by_id(id).exec(&tx).await?;
        self.label_audit(
            &tx,
            &actor,
            "labels.template_deleted",
            "Удалён макет этикетки",
            id,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }
}
