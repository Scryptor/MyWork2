//! Ссылка для клиента. В отличие от номера заказа и штрихкода, ключ не угадывается.
use mw_db::entity::{order, status};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect, QueryTrait};

use crate::{Core, CoreError};

pub(crate) fn new_status_token() -> Result<String, CoreError> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes)
        .map_err(|_| CoreError::Internal("не удалось получить ключ статуса заказа".into()))?;
    Ok(hex::encode(bytes))
}

impl Core {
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
