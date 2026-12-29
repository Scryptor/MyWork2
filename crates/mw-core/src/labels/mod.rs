//! Включение на уровне мастерской не меняет способ печати на рабочем месте.
mod catalog;
pub use catalog::*;
mod delivery;
mod executor;
mod import;
mod maintenance;
mod printers;
mod profiles;
mod queue;
mod render;
mod runtime;
mod service;
pub use service::*;
mod source;
mod templates;
pub use delivery::*;

pub use executor::*;
pub use queue::*;
pub use render::*;
pub(crate) use runtime::Runtime;

pub use crate::attachments::labels::LabelImage;
use crate::{Actor, Core, CoreError, NewAuditEntry, write_audit};
pub use import::*;
use mw_db::entity::{label_job, setting};
use mw_domain::permission::Permission;
pub use printers::*;
pub use profiles::*;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, QueryFilter, sea_query::Expr,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::json;
pub use templates::*;

type Result<T> = std::result::Result<T, CoreError>;
pub(crate) const ENABLED_KEY: &str = "thermal_labels_enabled";
const SCOPE: &str = "thermal_labels_scope";
pub(crate) const USE: &[Permission] = &[Permission::LabelsPrint, Permission::LabelsManage];
pub(crate) const MANAGE: &[Permission] = &[Permission::LabelsManage];

/// Состояние раздела и открытый идентификатор мастерской для личного выбора принтера на этом устройстве.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct LabelState {
    pub enabled: bool,
    pub scope: String,
}

async fn scope(db: &impl ConnectionTrait) -> Result<String> {
    setting::Entity::find_by_id(SCOPE)
        .one(db)
        .await?
        .map_or_else(|| Ok(String::new()), |s| decode(&s.value))
}

pub(crate) async fn assign_scope(db: &impl ConnectionTrait) -> Result<String> {
    let scope = crate::auth::sessions::new_token()?;
    crate::settings::put(db, SCOPE, &json!(scope)).await?;
    Ok(scope)
}

pub(crate) fn owner(actor: &Actor) -> i64 {
    actor.user_id().unwrap_or(0)
}

fn encode(value: &impl Serialize) -> Result<String> {
    serde_json::to_string(value)
        .map_err(|_| CoreError::Internal("Не удалось записать данные этикетки".into()))
}
fn decode<T: DeserializeOwned>(text: &str) -> Result<T> {
    serde_json::from_str(text)
        .map_err(|_| CoreError::InUse("Проверьте версию и целостность данных этикетки".into()))
}
fn not_found(entity: &'static str, id: i64) -> CoreError {
    CoreError::NotFound { entity, id }
}
fn invalid(reason: impl Into<String>) -> CoreError {
    CoreError::InUse(reason.into())
}

async fn enabled(db: &impl ConnectionTrait) -> Result<bool> {
    Ok(setting::Entity::find_by_id(ENABLED_KEY)
        .one(db)
        .await?
        .is_some_and(|s| s.value == "true"))
}

pub(crate) async fn check(
    db: &impl ConnectionTrait,
    actor: &Actor,
    permissions: &[Permission],
) -> Result<()> {
    actor.require_any(permissions)?;
    if !enabled(db).await? {
        return Err(invalid("Раздел «Этикетки» выключен в настройках печати"));
    }
    Ok(())
}

impl Core {
    pub(crate) async fn label_write(
        &self,
        actor: &Actor,
        permissions: &[Permission],
    ) -> Result<(DatabaseTransaction, Actor)> {
        let (tx, current) = self.begin_write_as(actor).await?;
        check(&tx, &current, permissions).await?;
        if current.user_id().is_none() && !crate::auth::is_open_mode_on(&tx).await? {
            return Err(CoreError::Unauthenticated);
        }
        Ok((tx, current))
    }

    pub(crate) async fn label_audit(
        &self,
        tx: &DatabaseTransaction,
        actor: &Actor,
        action: &'static str,
        summary: &str,
        id: i64,
    ) -> Result<()> {
        write_audit(
            tx,
            self.now(),
            actor,
            NewAuditEntry {
                action,
                order_id: None,
                client_id: None,
                stock_item_id: None,
                summary: summary.into(),
                details: (id > 0).then(|| json!({"id":id})),
            },
        )
        .await
    }

    pub async fn label_state(&self, actor: &Actor) -> Result<LabelState> {
        actor.require_any(&[
            Permission::LabelsPrint,
            Permission::LabelsManage,
            Permission::SettingsManage,
        ])?;
        Ok(LabelState {
            enabled: enabled(&self.db).await?,
            scope: scope(&self.db).await?,
        })
    }

    pub async fn enable_labels(&self, actor: &Actor, on: bool) -> Result<LabelState> {
        let (tx, actor) = self.begin_write_as(actor).await?;
        actor.require(Permission::SettingsManage)?;
        let mut scope = scope(&tx).await?;
        if on && scope.is_empty() {
            scope = assign_scope(&tx).await?;
        }
        if enabled(&tx).await? != on {
            crate::settings::put(&tx, ENABLED_KEY, &json!(on)).await?;
            if !on {
                use label_job::Column as J;
                label_job::Entity::update_many()
                    .col_expr(J::Status, Expr::value("cancelled"))
                    .col_expr(J::Reason, Expr::value("Раздел «Этикетки» выключен"))
                    .filter(J::Status.is_in(["queued", "reserved", "blocked"]))
                    .exec(&tx)
                    .await?;
                self.prune_rasters(&tx).await?;
                self.labels.with(|m| {
                    m.previews.clear();
                    m.tickets.clear();
                });
            }
            self.label_audit(
                &tx,
                &actor,
                "labels.enabled",
                if on {
                    "Включены этикетки"
                } else {
                    "Отключены этикетки"
                },
                0,
            )
            .await?;
        }
        tx.commit().await?;
        Ok(LabelState { enabled: on, scope })
    }
}
