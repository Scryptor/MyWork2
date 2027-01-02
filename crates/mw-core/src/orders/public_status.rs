//! Ссылка для клиента. В отличие от номера заказа и штрихкода, ключ не угадывается.
use mw_db::entity::{order, status};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect, QueryTrait};
use serde::{Deserialize, Serialize};

use crate::{Actor, Core, CoreError};

/// Ссылка для клиента. Если публикация выключена, нет ключа или заказ удалён, строка пустая.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct OrderStatusLink {
    pub url: String,
}

pub(crate) fn status_url(row: &order::Model, origin: &str) -> String {
    match row.status_token.as_deref() {
        Some(key) if !key.is_empty() && !origin.is_empty() && row.deleted_at.is_none() => {
            format!("{origin}/status?key={key}")
        }
        _ => String::new(),
    }
}

pub(crate) fn new_status_token() -> Result<String, CoreError> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes)
        .map_err(|_| CoreError::Internal("не удалось получить ключ статуса заказа".into()))?;
    Ok(hex::encode(bytes))
}

impl Core {
    pub async fn order_status_link(
        &self,
        actor: &Actor,
        id: i64,
    ) -> Result<OrderStatusLink, CoreError> {
        let row = self.get_order_model(actor, id).await?;
        let settings = self.settings.read().unwrap_or_else(|e| e.into_inner());
        Ok(OrderStatusLink {
            url: status_url(&row, &settings.base.status_url),
        })
    }

    /// Единственное доступное по ссылке значение — название текущего статуса.
    /// Выключенная публикация, неизвестный ключ и удалённый заказ неразличимы.
    pub async fn public_order_status(&self, key: &str) -> Result<Option<String>, CoreError> {
        if key.len() != 32
            || !key.bytes().all(|c| c.is_ascii_hexdigit())
            || self.settings().status_url.is_empty()
        {
            return Ok(None);
        }
        let status_id = order::Entity::find()
            .select_only()
            .column(order::Column::StatusId)
            .filter(order::Column::StatusToken.eq(key))
            .filter(order::Column::DeletedAt.is_null())
            .into_query();
        Ok(status::Entity::find()
            .select_only()
            .column(status::Column::Name)
            .filter(status::Column::Id.in_subquery(status_id))
            .into_tuple::<String>()
            .one(&self.db)
            .await?)
    }
}
