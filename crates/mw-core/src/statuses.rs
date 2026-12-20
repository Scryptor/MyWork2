use mw_db::entity::status;
use mw_domain::permission::Permission;
use mw_domain::search::normalize_search;
use mw_domain::status::{StatusKind, is_status_color};
use mw_domain::validation::FieldError;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, NotSet, QueryFilter, QueryOrder,
    Set,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{Actor, Core, CoreError, NewAuditEntry, write_audit};

/// Статус заказа.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct Status {
    /// Номер статуса.
    pub id: i64,
    /// Название.
    pub name: String,
    /// Вид статуса: от него зависят правила заказа.
    pub kind: StatusKind,
    /// Цвет.
    pub color: String,
    /// Порядковый номер в списке.
    pub sort_order: i32,
    /// Скрыт из выбора (в архиве).
    pub archived: bool,
    /// Статус, в который переводится заказ при приёме по гарантии.
    pub warranty_intake: bool,
}

/// Данные нового статуса.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewStatus {
    /// Название.
    pub name: String,
    /// Вид.
    pub kind: StatusKind,
    /// Цвет.
    pub color: String,
}

/// Частичное изменение статуса; не переданное поле не меняется.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct StatusPatch {
    /// Название.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub name: Option<String>,
    /// Вид.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub kind: Option<StatusKind>,
    /// Цвет.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub color: Option<String>,
    /// Скрыт из выбора (в архиве).
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub archived: Option<bool>,
}

fn to_status(m: status::Model) -> Result<Status, CoreError> {
    let kind = m
        .kind
        .parse::<StatusKind>()
        .map_err(|e| CoreError::Internal(format!("статус №{}: {e:?}", m.id)))?;
    Ok(Status {
        id: m.id,
        name: m.name,
        kind,
        color: m.color,
        sort_order: m.sort_order,
        archived: m.archived,
        warranty_intake: m.warranty_intake,
    })
}

/// Для баз после переноса, в которых статус приёма по гарантии ещё не задан.
pub(crate) fn warranty_name(name: &str) -> bool {
    normalize_search(name) == normalize_search("Принят по гарантии")
}

fn is_live_issued(m: &status::Model) -> bool {
    m.kind == StatusKind::Issued.as_str() && !m.archived
}

/// Имя без пробелов по краям; пустое — `required`, совпавшее с чужим — `duplicate`.
pub(crate) fn check_name<'a>(
    name: &str,
    others: impl IntoIterator<Item = (i64, &'a str)>,
    own_id: Option<i64>,
) -> Result<String, CoreError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(CoreError::Validation(vec![FieldError::required("name")]));
    }
    let key = normalize_search(name);
    if others
        .into_iter()
        .any(|(id, other)| Some(id) != own_id && normalize_search(other) == key)
    {
        return Err(CoreError::Validation(vec![FieldError::new(
            "name",
            "duplicate",
        )]));
    }
    Ok(name.to_owned())
}

/// Цвет без пробелов по краям; не из палитры — `invalid`.
fn check_color(color: &str) -> Result<String, CoreError> {
    let color = color.trim();
    if is_status_color(color) {
        Ok(color.to_owned())
    } else {
        Err(CoreError::Validation(vec![FieldError::with_message(
            "color",
            "invalid",
            "Цвет статуса — одно из 12 имён палитры",
        )]))
    }
}

async fn all_rows(conn: &impl ConnectionTrait) -> Result<Vec<status::Model>, CoreError> {
    Ok(status::Entity::find()
        .order_by_asc(status::Column::SortOrder)
        .order_by_asc(status::Column::Id)
        .all(conn)
        .await?)
}

impl Core {
    pub async fn list_statuses(&self, include_archived: bool) -> Result<Vec<Status>, CoreError> {
        let mut query = status::Entity::find();
        if !include_archived {
            query = query.filter(status::Column::Archived.eq(false));
        }
        query
            .order_by_asc(status::Column::SortOrder)
            .order_by_asc(status::Column::Id)
            .all(&self.db)
            .await?
            .into_iter()
            .map(to_status)
            .collect()
    }

    pub async fn create_status(&self, actor: &Actor, new: NewStatus) -> Result<Status, CoreError> {
        actor.require(Permission::SettingsManage)?;
        let tx = self.begin_write().await?;
        let rows = all_rows(&tx).await?;
        let name = check_name(
            &new.name,
            rows.iter().map(|r| (r.id, r.name.as_str())),
            None,
        )?;
        let color = check_color(&new.color)?;
        let sort_order = rows.iter().map(|r| r.sort_order).max().map_or(0, |m| m + 1);
        let model = status::ActiveModel {
            id: NotSet,
            name: Set(name.clone()),
            kind: Set(new.kind.as_str().to_owned()),
            color: Set(color),
            sort_order: Set(sort_order),
            archived: Set(false),
            warranty_intake: Set(!rows.iter().any(|r| r.warranty_intake) && warranty_name(&name)),
        }
        .insert(&tx)
        .await?;
        write_audit(
            &tx,
            self.now(),
            actor,
            NewAuditEntry {
                action: "status.created",
                order_id: None,
                client_id: None,
                stock_item_id: None,
                summary: format!("Добавлен статус «{name}»"),
                details: Some(json!({ "id": model.id, "kind": new.kind.as_str() })),
            },
        )
        .await?;
        tx.commit().await?;
        to_status(model)
    }

    pub async fn update_status(
        &self,
        actor: &Actor,
        id: i64,
        patch: StatusPatch,
    ) -> Result<Status, CoreError> {
        actor.require(Permission::SettingsManage)?;
        let tx = self.begin_write().await?;
        let rows = all_rows(&tx).await?;
        let current = rows
            .iter()
            .find(|r| r.id == id)
            .cloned()
            .ok_or(CoreError::NotFound {
                entity: "статус",
                id,
            })?;
        let new_name = patch.name.as_deref().map(str::trim);
        let kind = patch
            .kind
            .map_or(current.kind.clone(), |k| k.as_str().to_owned());
        let archived = patch.archived.unwrap_or(current.archived);
        let color = match patch.color.as_deref().map(str::trim) {
            Some(c) if c != current.color => check_color(c)?,
            _ => current.color.clone(),
        };

        let mut changed = serde_json::Map::new();
        if let Some(n) = new_name
            && n != current.name
        {
            changed.insert("name".into(), json!(n));
        }
        let kind_changed = kind != current.kind;
        if kind_changed {
            changed.insert("kind".into(), json!(kind));
        }
        if color != current.color {
            changed.insert("color".into(), json!(color));
        }
        if archived != current.archived {
            changed.insert("archived".into(), json!(archived));
        }
        if changed.is_empty() {
            return to_status(current);
        }
        let name = match &patch.name {
            Some(n) if n.trim() != current.name => {
                check_name(n, rows.iter().map(|r| (r.id, r.name.as_str())), Some(id))?
            }
            Some(_) => current.name.clone(),
            None => current.name.clone(),
        };

        let after = status::Model {
            kind: kind.clone(),
            archived,
            ..current.clone()
        };
        if is_live_issued(&current)
            && !is_live_issued(&after)
            && !rows.iter().any(|r| r.id != id && is_live_issued(r))
        {
            let field = if archived && !current.archived {
                "archived"
            } else {
                "kind"
            };
            return Err(CoreError::Validation(vec![FieldError::new(
                field,
                "last_issued_status",
            )]));
        }

        if (current.kind == StatusKind::Issued.as_str()) != (kind == StatusKind::Issued.as_str()) {
            crate::orders::reclassify(&tx, id, kind == StatusKind::Issued.as_str()).await?;
            crate::orders::restage_payments_for_status(&tx, id).await?;
        }
        let mut active: status::ActiveModel = current.into();
        if !rows.iter().any(|r| r.warranty_intake) && warranty_name(&name) {
            active.warranty_intake = Set(true);
        }
        active.name = Set(name.clone());
        active.kind = Set(kind);
        active.color = Set(color);
        active.archived = Set(archived);
        let model = active.update(&tx).await?;
        write_audit(
            &tx,
            self.now(),
            actor,
            NewAuditEntry {
                action: "status.updated",
                order_id: None,
                client_id: None,
                stock_item_id: None,
                summary: format!("Изменён статус «{name}»"),
                details: Some(json!({ "id": id, "changed": changed })),
            },
        )
        .await?;
        tx.commit().await?;
        if kind_changed {
            self.order_updates.send_replace(());
        }
        to_status(model)
    }

    /// Принимает перестановку всех id статусов (включая архивные); `sort_order` = позиция.
    pub async fn reorder_statuses(
        &self,
        actor: &Actor,
        ordered_ids: &[i64],
        seen_ids: Option<&[i64]>,
    ) -> Result<(), CoreError> {
        actor.require(Permission::SettingsManage)?;
        let tx = self.begin_write().await?;
        let rows = all_rows(&tx).await?;
        let current: Vec<_> = rows.into_iter().map(|r| (r.id, r.sort_order)).collect();
        if !order_changed(ordered_ids, seen_ids, &current)? {
            return Ok(());
        }
        for (position, id) in (0_i32..).zip(ordered_ids) {
            status::ActiveModel {
                id: Set(*id),
                sort_order: Set(position),
                ..Default::default()
            }
            .update(&tx)
            .await?;
        }
        write_audit(
            &tx,
            self.now(),
            actor,
            NewAuditEntry {
                action: "statuses.reordered",
                order_id: None,
                client_id: None,
                stock_item_id: None,
                summary: "Изменён порядок статусов".to_owned(),
                details: Some(json!({ "ordered_ids": ordered_ids })),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

/// Совпавший порядок уже сохранён и не требует проверки `seen`.
pub(crate) fn order_changed(
    ordered: &[i64],
    seen: Option<&[i64]>,
    current: &[(i64, i32)],
) -> Result<bool, CoreError> {
    check_permutation(ordered, current.iter().map(|r| r.0))?;
    if current.iter().map(|r| r.0).eq(ordered.iter().copied()) {
        return Ok(false);
    }
    if let Some(seen) = seen {
        check_seen_order(seen, current.iter().copied())?;
    }
    Ok(true)
}

/// Порядок, который видел экран (`seen`), всё ещё верен: тот же набор номеров, и `sort_order` вдоль него
/// не убывает (равные — в любом порядке). Иначе порядок тем временем изменили с другого экрана —
/// `ordered_ids: stale`: экран перечитает список и повторит своё перемещение, не затирая чужое.
fn check_seen_order(
    seen: &[i64],
    current: impl Iterator<Item = (i64, i32)>,
) -> Result<(), CoreError> {
    let by_id: std::collections::HashMap<i64, i32> = current.collect();
    let mut ids = seen.to_vec();
    ids.sort_unstable();
    ids.dedup();
    let positions: Option<Vec<i32>> = seen.iter().map(|id| by_id.get(id).copied()).collect();
    let fresh = ids.len() == seen.len()
        && seen.len() == by_id.len()
        && positions.is_some_and(|p| p.windows(2).all(|w| w[0] <= w[1]));
    if fresh {
        Ok(())
    } else {
        Err(CoreError::Validation(vec![FieldError::new(
            "ordered_ids",
            "stale",
        )]))
    }
}

/// `ordered_ids` должен содержать каждый существующий id ровно один раз.
fn check_permutation(
    ordered_ids: &[i64],
    existing: impl Iterator<Item = i64>,
) -> Result<(), CoreError> {
    let mut want: Vec<i64> = existing.collect();
    let mut got = ordered_ids.to_vec();
    want.sort_unstable();
    got.sort_unstable();
    if want == got {
        Ok(())
    } else {
        Err(CoreError::Validation(vec![FieldError::new(
            "ordered_ids",
            "invalid",
        )]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_changed_checks_set_then_order_then_seen() {
        let current = &[(1, 0), (2, 0), (3, 1)];
        let stale = Some(&[3, 1, 2][..]);
        assert!(matches!(
            order_changed(&[1,2,2], stale, current),
            Err(CoreError::Validation(fields)) if fields == [FieldError::new("ordered_ids","invalid")]
        ));
        assert!(matches!(
            order_changed(&[1, 2, 3], stale, current),
            Ok(false)
        ));
        assert!(matches!(
            order_changed(&[2,3,1], stale, current),
            Err(CoreError::Validation(fields)) if fields == [FieldError::new("ordered_ids","stale")]
        ));
        assert!(matches!(
            order_changed(&[2, 3, 1], Some(&[2, 1, 3]), current),
            Ok(true)
        ));
        assert!(matches!(order_changed(&[2, 3, 1], None, current), Ok(true)));
    }

    #[test]
    fn check_name_trims_and_finds_duplicates() -> Result<(), CoreError> {
        let others = [(1, "Ремонт"), (2, "Выдан")];
        assert_eq!(check_name("   Готов  ", others, None)?, "Готов");
        assert_eq!(check_name(" РЕМОНТ  ", others, Some(1))?, "РЕМОНТ");
        assert!(matches!(
            check_name(" РЕМОНТ ",others,Some(2)),
            Err(CoreError::Validation(fields)) if fields == [FieldError::new("name","duplicate")]
        ));
        assert!(matches!(
            check_name("   ",others,None),
            Err(CoreError::Validation(fields)) if fields == [FieldError::required("name")]
        ));
        Ok(())
    }
}
