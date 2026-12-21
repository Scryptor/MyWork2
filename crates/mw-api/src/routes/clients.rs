//! Клиенты.

use axum::extract::State;
use axum::http::StatusCode;
use mw_core::{Client, ClientListItem, ClientPatch, MergeClients, NewClient};

use crate::DEFAULT_PAGE_LIMIT;
use crate::auth::CurrentActor;
use crate::dto::{ClientListQuery, ClientPage, ClientSuggestionsQuery, PhoneQuery, VersionParam};
use crate::error::ApiError;
use crate::extract::{Json, Path, Query};
use crate::state::AppState;

/// Список и поиск клиентов (право `clients_view` или `orders_create`).
#[utoipa::path(
    get,
    path = "/api/v1/clients",
    tag = "Клиенты",
    security(("bearer" = [])),
    params(ClientListQuery),
    responses((status = 200, description = "Страница клиентов", body = ClientPage))
)]
pub(super) async fn list_clients(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<ClientListQuery>,
) -> Result<Json<ClientPage>, ApiError> {
    let page = state
        .core
        .list_clients(
            &actor,
            &q.filter(),
            q.limit.unwrap_or(DEFAULT_PAGE_LIMIT),
            q.offset.unwrap_or(0),
        )
        .await?;
    Ok(Json(page.into()))
}

/// Клиенты с указанным телефоном (право `clients_view` или `orders_create`).
#[utoipa::path(
    get,
    path = "/api/v1/clients/by-phone",
    tag = "Клиенты",
    security(("bearer" = [])),
    params(PhoneQuery),
    responses((status = 200, description = "Найденные клиенты", body = Vec<Client>))
)]
pub(super) async fn clients_by_phone(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<PhoneQuery>,
) -> Result<Json<Vec<Client>>, ApiError> {
    Ok(Json(
        state.core.find_clients_by_phone(&actor, &q.phone).await?,
    ))
}

/// Подбор клиента по началу телефона или фрагментам ФИО (право `clients_view` или `orders_create`).
#[utoipa::path(
    get,
    path = "/api/v1/clients/suggestions",
    tag = "Клиенты",
    security(("bearer" = [])),
    params(ClientSuggestionsQuery),
    responses((status = 200, description = "До 20 клиентов по ФИО и номеру записи", body = Vec<Client>))
)]
pub(super) async fn client_suggestions(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<ClientSuggestionsQuery>,
) -> Result<Json<Vec<Client>>, ApiError> {
    Ok(Json(
        state
            .core
            .suggest_clients(&actor, q.field, &q.q, q.country.as_deref())
            .await?,
    ))
}

/// Куда перенесены данные клиента после объединения, включая последующие объединения.
#[utoipa::path(
    get, path = "/api/v1/clients/{id}/merged-into", tag = "Клиенты",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер прежней карточки")),
    responses((status = 200, description = "Действующая карточка", body = Client),
              (status = 404, description = "Нет объединённой карточки"))
)]
pub(super) async fn merged_client(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
) -> Result<Json<Client>, ApiError> {
    Ok(Json(state.core.merged_client(&actor, id).await?))
}

/// Карточка клиента (достаточно войти).
/// Без прав `clients_view` и `orders_create` адрес, источник и заметка равны `null`.
#[utoipa::path(
    get,
    path = "/api/v1/clients/{id}",
    tag = "Клиенты",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер клиента")),
    responses((status = 200, description = "Клиент", body = Client))
)]
pub(super) async fn get_client(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
) -> Result<Json<Client>, ApiError> {
    Ok(Json(state.core.get_client(&actor, id).await?))
}

/// Новый клиент (право `clients_create` или `orders_create`).
#[utoipa::path(
    post,
    path = "/api/v1/clients",
    tag = "Клиенты",
    security(("bearer" = [])),
    request_body = NewClient,
    responses((status = 201, description = "Клиент создан", body = Client))
)]
pub(super) async fn create_client(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(new): Json<NewClient>,
) -> Result<(StatusCode, Json<Client>), ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(state.core.create_client(&actor, new).await?),
    ))
}

/// Изменение клиента по версии записи (право `clients_edit` или `orders_edit`). Правка без различий
/// успешна и версию не проверяет.
#[utoipa::path(
    patch,
    path = "/api/v1/clients/{id}",
    tag = "Клиенты",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер клиента"), VersionParam),
    request_body = ClientPatch,
    responses((status = 200, description = "Клиент после изменения", body = Client))
)]
pub(super) async fn update_client(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Query(v): Query<VersionParam>,
    Json(patch): Json<ClientPatch>,
) -> Result<Json<Client>, ApiError> {
    Ok(Json(
        state
            .core
            .update_client(&actor, id, v.version, patch)
            .await?,
    ))
}

/// Клиенты, похожие на этого: то же имя или общий телефон; не больше 20, по имени (право `clients_view` или `orders_create`).
#[utoipa::path(
    get,
    path = "/api/v1/clients/{id}/similar",
    tag = "Клиенты",
    security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер клиента")),
    responses((status = 200, description = "Похожие клиенты", body = Vec<ClientListItem>))
)]
pub(super) async fn similar_clients(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
) -> Result<Json<Vec<ClientListItem>>, ApiError> {
    Ok(Json(state.core.similar_clients(&actor, id).await?))
}

/// Объединение клиентов (право `clients_merge`): источники вливаются в цель и удаляются. Любая
/// устаревшая версия даёт 409 и ничего не меняет.
#[utoipa::path(
    post,
    path = "/api/v1/clients/merge",
    tag = "Клиенты",
    security(("bearer" = [])),
    request_body = MergeClients,
    responses((status = 200, description = "Клиент после объединения", body = Client))
)]
pub(super) async fn merge_clients(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(m): Json<MergeClients>,
) -> Result<Json<Client>, ApiError> {
    Ok(Json(state.core.merge_clients(&actor, m).await?))
}
