//! Мастер заказа — пользователь с отметкой «Мастер»; в заказ записывается и его имя (снимок).

use mw_db::entity::{order, user};
use mw_domain::permission::Permission;
use mw_domain::spelling::has_letter;
use mw_domain::validation::FieldError;
use sea_orm::{ConnectionTrait, EntityTrait};

use crate::auth::shown_name;
use crate::{Actor, CoreError};

/// Мастера нет, он отключён или без отметки «Мастер».
const MASTER_UNAVAILABLE: &str = "Мастер не найден или отключён";

/// Только для фактической смены назначения. Взять свободный заказ может сам мастер.
/// В старых заказах защищаем и имя без ссылки на пользователя, но не прочерки.
pub(super) fn require_master_assignment(
    actor: &Actor,
    current: Option<&order::Model>,
    target: Option<i64>,
) -> Result<(), CoreError> {
    let free = current.is_none_or(|o| o.master_user_id.is_none() && !has_letter(&o.master));
    if free && target.is_some() && target == actor.user_id() {
        return Ok(());
    }
    actor.require(Permission::OrderMasterAssign)
}

/// Ошибка поля `field`: такого мастера выбрать нельзя.
pub(crate) fn master_unavailable(field: &'static str) -> FieldError {
    FieldError::with_message(field, "invalid", MASTER_UNAVAILABLE)
}

/// Имя мастера `id` для нового выбора: активный пользователь с отметкой «Мастер» — его имя
/// (отображаемое, а если пустое — логин); иначе `None`.
pub(crate) async fn available_master(
    conn: &impl ConnectionTrait,
    id: i64,
) -> Result<Option<String>, CoreError> {
    Ok(user::Entity::find_by_id(id)
        .one(conn)
        .await?
        .filter(|u| u.is_master && u.active)
        .map(|u| shown_name(&u).to_owned()))
}
