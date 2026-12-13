//! Пользователи и роли.

use axum::extract::State;
use axum::http::StatusCode;
use mw_core::{MasterUser, MergeUsers, NewRole, NewUser, Role, RolePatch, User, UserPatch};

use crate::auth::CurrentActor;
use crate::dto::{SetPasswordRequest, VersionParam};
use crate::error::ApiError;
use crate::extract::{Json, Path, Query};
use crate::state::AppState;

/// Список пользователей (право `users_manage`).
#[utoipa::path(
    get,
    path = "/api/v1/users",
    tag = "Пользователи и роли",
    security(("bearer" = [])),
    responses((status = 200, description = "Пользователи", body = Vec<User>))
)]
pub(super) async fn list_users(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Json<Vec<User>>, ApiError> {
    Ok(Json(state.core.list_users(&actor).await?))
}

/// Новый пользователь (право `users_manage`). Со входом (`can_sign_in`) логин и пароль
/// обязательны; без входа их можно оставить пустыми, тогда нужно имя.
#[utoipa::path(
    post,
    path = "/api/v1/users",
    tag = "Пользователи и роли",
    security(("bearer" = [])),
    request_body = NewUser,
    responses((status = 201, description = "Пользователь создан", body = User))
)]
pub(super) async fn create_user(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(new): Json<NewUser>,
) -> Result<(StatusCode, Json<User>), ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(state.core.create_user(&actor, new).await?),
    ))
}

/// Объединение пользователей (право `users_manage`). У выбранной записи остаются имя, логин
/// и настройки входа. Если роли различаются, нужно выбрать одну из них.
/// Отметка «Мастер» сохраняется, если была хотя бы у одного пользователя.
/// Если у кого-то был пароль, администратор задаёт новый. Все сеансы выбранных пользователей закрываются.
#[utoipa::path(
    post,
    path = "/api/v1/users/merge",
    tag = "Пользователи и роли",
    security(("bearer" = [])),
    request_body = MergeUsers,
    responses(
        (status = 200, description = "Пользователь после объединения", body = User),
        (status = 409, description = "Версия пользователя или выбранной роли устарела", body = crate::ErrorBody),
        (status = 422, description = "Нельзя объединить пользователей с такими данными", body = crate::ErrorBody)
    )
)]
pub(super) async fn merge_users(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(m): Json<MergeUsers>,
) -> Result<Json<User>, ApiError> {
    Ok(Json(state.core.merge_users(&actor, m).await?))
}

/// Изменение пользователя по версии записи (право `users_manage`). Правка без различий
/// успешна и версию не проверяет. Включить вход можно, только если у пользователя будут логин
/// и пароль (прежние или из этой правки); выключение входа и новый пароль закрывают его сеансы.
#[utoipa::path(
    patch,
    path = "/api/v1/users/{id}",
    tag = "Пользователи и роли",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер пользователя"), VersionParam),
    request_body = UserPatch,
    responses((status = 200, description = "Пользователь после изменения", body = User))
)]
pub(super) async fn update_user(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(v): Query<VersionParam>,
    Json(patch): Json<UserPatch>,
) -> Result<Json<User>, ApiError> {
    Ok(Json(
        state.core.update_user(&actor, id, v.version, patch).await?,
    ))
}

/// Сброс пароля пользователя администратором (право `users_manage`). Пароль пользователю, у
/// которого его не было, может закончить режим без входа: если после этого войти сможет только
/// пользователь без права «Пользователи и права», — 422 `last_admin`.
#[utoipa::path(
    put,
    path = "/api/v1/users/{id}/password",
    tag = "Пользователи и роли",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер пользователя")),
    request_body = SetPasswordRequest,
    responses((status = 204, description = "Пароль задан"))
)]
pub(super) async fn set_user_password(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Json(body): Json<SetPasswordRequest>,
) -> Result<StatusCode, ApiError> {
    state.core.set_password(&actor, id, &body.password).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Список ролей (право `users_manage`).
#[utoipa::path(
    get,
    path = "/api/v1/roles",
    tag = "Пользователи и роли",
    security(("bearer" = [])),
    responses((status = 200, description = "Роли", body = Vec<Role>))
)]
pub(super) async fn list_roles(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Json<Vec<Role>>, ApiError> {
    Ok(Json(state.core.list_roles(&actor).await?))
}

/// Новая роль (право `users_manage`). Неизвестные права отбрасываются.
#[utoipa::path(
    post,
    path = "/api/v1/roles",
    tag = "Пользователи и роли",
    security(("bearer" = [])),
    request_body = NewRole,
    responses((status = 201, description = "Роль создана", body = Role))
)]
pub(super) async fn create_role(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(new): Json<NewRole>,
) -> Result<(StatusCode, Json<Role>), ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(state.core.create_role(&actor, new).await?),
    ))
}

/// Изменение роли по версии записи (право `users_manage`). Правка без различий
/// успешна и версию не проверяет. Право «Пользователи и права» нельзя снять с последней роли,
/// где оно есть (409), и так, чтобы не осталось входящего администратора (422 `last_admin`).
#[utoipa::path(
    patch,
    path = "/api/v1/roles/{id}",
    tag = "Пользователи и роли",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер роли"), VersionParam),
    request_body = RolePatch,
    responses((status = 200, description = "Роль после изменения", body = Role))
)]
pub(super) async fn update_role(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(v): Query<VersionParam>,
    Json(patch): Json<RolePatch>,
) -> Result<Json<Role>, ApiError> {
    Ok(Json(
        state.core.update_role(&actor, id, v.version, patch).await?,
    ))
}

/// Удаление роли по версии записи (право `users_manage`). Роль, в которой есть пользователи,
/// не удаляется: 409 с их числом. Последняя роль с правом `users_manage` тоже не удаляется (409).
#[utoipa::path(
    delete,
    path = "/api/v1/roles/{id}",
    tag = "Пользователи и роли",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер роли"), VersionParam),
    responses(
        (status = 204, description = "Роль удалена"),
        (status = 409, description = "Версия устарела, в роли есть пользователи или это последняя роль с правом «Пользователи и права»", body = crate::ErrorBody)
    )
)]
pub(super) async fn delete_role(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(v): Query<VersionParam>,
) -> Result<StatusCode, ApiError> {
    state.core.delete_role(&actor, id, v.version).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Мастера для выбора в заказе: пользователи с отметкой «Мастер», активные первыми, затем по
/// имени. Доступно любому вошедшему (и в режиме без входа), особого права не нужно.
#[utoipa::path(
    get,
    path = "/api/v1/masters",
    tag = "Пользователи и роли",
    security(("bearer" = [])),
    responses((status = 200, description = "Мастера", body = Vec<MasterUser>))
)]
pub(super) async fn list_masters(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Json<Vec<MasterUser>>, ApiError> {
    Ok(Json(state.core.list_masters(&actor).await?))
}
