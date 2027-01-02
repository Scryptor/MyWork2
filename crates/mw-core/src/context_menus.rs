//! Личные настройки меню хранятся отдельно от настроек предприятия.
use mw_db::entity::setting;
use mw_domain::validation::FieldError;
use sea_orm::{ConnectionTrait, EntityTrait};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::auth::sessions::token_hash;
use crate::{Actor, Core, CoreError, NewAuditEntry, error::check_version, settings, write_audit};

pub(crate) const KEY_PREFIX: &str = "context-menus:";
const MAX_BYTES: usize = 256 * 1024;

/// Личные настройки контекстных меню. Начальная версия равна нулю.
/// Документ содержит объект JSON в виде строки до 256 КиБ в UTF-8.
/// Пустая строка возвращает стандартные меню.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ContextMenuPreferences {
    pub version: i64,
    pub document: String,
}

fn key(user_id: i64) -> String {
    format!("{KEY_PREFIX}{user_id}")
}

async fn load(
    conn: &impl ConnectionTrait,
    user_id: i64,
) -> Result<ContextMenuPreferences, CoreError> {
    let Some(row) = setting::Entity::find_by_id(key(user_id)).one(conn).await? else {
        return Ok(ContextMenuPreferences::default());
    };
    serde_json::from_str(&row.value)
        .map_err(|_| CoreError::Internal("Не удалось прочитать настройки контекстных меню".into()))
}

impl Core {
    pub async fn context_menu_preferences(
        &self,
        actor: &Actor,
    ) -> Result<ContextMenuPreferences, CoreError> {
        let user_id = actor.user_id().ok_or(CoreError::Unauthenticated)?;
        load(&self.db, user_id).await
    }

    pub async fn save_context_menu_preferences(
        &self,
        actor: &Actor,
        session_token: &str,
        mut next: ContextMenuPreferences,
    ) -> Result<ContextMenuPreferences, CoreError> {
        let user_id = actor.user_id().ok_or(CoreError::Unauthenticated)?;
        if next.document.len() > MAX_BYTES {
            return Err(CoreError::Validation(vec![FieldError::new(
                "document", "too_long",
            )]));
        }
        if !next.document.is_empty()
            && !serde_json::from_str::<Value>(&next.document).is_ok_and(|v| v.is_object())
        {
            return Err(CoreError::Validation(vec![FieldError::new(
                "document", "invalid",
            )]));
        }

        let hash = token_hash(session_token);
        let (tx, current_actor) = self.begin_write_as(actor).await?;
        // Пока передавался документ или мы ждали блокировку, сотрудник мог выйти.
        if self.session_user_id(&tx, &hash).await? != user_id {
            return Err(CoreError::Unauthenticated);
        }
        let current = load(&tx, user_id).await?;
        if current.document == next.document {
            tx.commit().await?;
            return Ok(current);
        }
        check_version("контекстные меню", user_id, current.version, next.version)?;
        // При сбросе оставляем новую версию, чтобы старое окно не вернуло прежнее меню.
        next.version = current.version.checked_add(1).ok_or_else(|| {
            CoreError::Internal("Исчерпаны версии настроек контекстных меню".into())
        })?;
        settings::put(&tx, &key(user_id), &json!(next)).await?;
        write_audit(
            &tx,
            self.now(),
            &current_actor,
            NewAuditEntry {
                action: "context_menus.updated",
                order_id: None,
                client_id: None,
                stock_item_id: None,
                summary: "Изменены личные настройки контекстных меню".into(),
                details: Some(json!({"version": next.version})),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(next)
    }
}
