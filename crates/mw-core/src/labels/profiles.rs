//! Библиотека рулонов. Изменение рецепта никогда не переключает установленный носитель.
use super::*;
use crate::error::check_version;
use mw_db::entity::label_profile as row;
use mw_domain::{labels::LabelProfile, search::normalize_search};
use sea_orm::{ActiveModelTrait, NotSet, QueryOrder, Set};

const ENTITY: &str = "профиль рулона";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LabelRollEdit {
    #[serde(deserialize_with = "crate::patch::required_nullable")]
    #[schema(required = true)]
    pub id: Option<i64>,
    pub version: i64,
    pub profile: LabelProfile,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct LabelRoll {
    pub id: i64,
    pub version: i64,
    pub profile: LabelProfile,
}

fn response(r: row::Model) -> Result<LabelRoll> {
    Ok(LabelRoll {
        id: r.id,
        version: r.version,
        profile: decode(&r.profile)?,
    })
}

impl Core {
    pub async fn label_rolls(&self, actor: &Actor) -> Result<Vec<LabelRoll>> {
        check(&self.db, actor, USE).await?;
        row::Entity::find()
            .order_by_asc(row::Column::NameKey)
            .all(&self.db)
            .await?
            .into_iter()
            .map(response)
            .collect()
    }

    pub async fn save_label_roll(
        &self,
        actor: &Actor,
        mut edit: LabelRollEdit,
    ) -> Result<LabelRoll> {
        let (tx, actor) = self.label_write(actor, MANAGE).await?;
        edit.profile.name = edit.profile.name.trim().to_string();
        edit.profile.dimensions().map_err(invalid)?;
        let key = normalize_search(&edit.profile.name);
        let mut version = 1;
        if let Some(id) = edit.id {
            let current = response(
                row::Entity::find_by_id(id)
                    .one(&tx)
                    .await?
                    .ok_or_else(|| not_found(ENTITY, id))?,
            )?;
            if current.profile == edit.profile {
                tx.commit().await?;
                return Ok(current);
            }
            check_version(ENTITY, id, current.version, edit.version)?;
            version = current.version + 1;
        } else if edit.version != 0 {
            return Err(invalid("У нового профиля не должно быть версии"));
        }
        if let Some(existing) = row::Entity::find()
            .filter(row::Column::NameKey.eq(&key))
            .one(&tx)
            .await?
            && Some(existing.id) != edit.id
        {
            return Err(invalid("Такое имя рулона уже занято"));
        }
        let active = row::ActiveModel {
            id: edit.id.map_or(NotSet, Set),
            name_key: Set(key),
            profile: Set(encode(&edit.profile)?),
            version: Set(version),
        };
        let saved = if edit.id.is_some() {
            active.update(&tx).await?
        } else {
            active.insert(&tx).await?
        };
        self.label_audit(
            &tx,
            &actor,
            "labels.roll",
            "Сохранён профиль рулона",
            saved.id,
        )
        .await?;
        tx.commit().await?;
        response(saved)
    }

    pub async fn delete_label_roll(&self, actor: &Actor, id: i64, version: i64) -> Result<()> {
        let (tx, actor) = self.label_write(actor, MANAGE).await?;
        let r = row::Entity::find_by_id(id)
            .one(&tx)
            .await?
            .ok_or_else(|| not_found(ENTITY, id))?;
        check_version(ENTITY, id, r.version, version)?;
        row::Entity::delete_by_id(id).exec(&tx).await?;
        self.label_audit(
            &tx,
            &actor,
            "labels.roll_deleted",
            "Удалён профиль рулона",
            id,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }
}
