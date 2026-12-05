//! Поручения внутри мастерской.
use axum::extract::State;
use axum::http::StatusCode;
use mw_core::{
    Assignment, AssignmentFilter, AssignmentMark, AssignmentNotice, AssignmentNoticeUpdate,
    AssignmentPerson, NewAssignment, PageRequest,
};

use crate::auth::CurrentActor;
use crate::error::ApiError;
use crate::extract::{Json, Path, Query};
use crate::state::AppState;
use crate::{AssignmentListQuery, AssignmentPage, DEFAULT_PAGE_LIMIT};

/// Список поручений по исполнителю, автору, срочности и сроку (право `assignments_use`).
#[utoipa::path(
    get, path = "/api/v1/assignments", tag = "Поручения", security(("bearer" = [])),
    params(AssignmentListQuery),
    responses((status = 200, description = "Страница поручений", body = AssignmentPage))
)]
pub(super) async fn list_assignments(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Query(q): Query<AssignmentListQuery>,
) -> Result<Json<AssignmentPage>, ApiError> {
    let filter = AssignmentFilter {
        scope: q.scope.unwrap_or_default(),
        period: q.period.unwrap_or_default(),
        urgent: q.urgent.unwrap_or_default(),
    };
    let page = PageRequest {
        limit: q.limit.unwrap_or(DEFAULT_PAGE_LIMIT),
        offset: q.offset.unwrap_or_default(),
    };
    let result = state.core.list_assignments(&actor, &filter, page).await?;
    Ok(Json(AssignmentPage {
        items: result.items,
        total: result.total,
    }))
}

/// Новое поручение одному, нескольким сотрудникам или всей смене.
#[utoipa::path(
    post, path = "/api/v1/assignments", tag = "Поручения", security(("bearer" = [])),
    request_body = NewAssignment,
    responses((status = 201, description = "Поручение создано", body = Assignment))
)]
pub(super) async fn create_assignment(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(input): Json<NewAssignment>,
) -> Result<(StatusCode, Json<Assignment>), ApiError> {
    Ok((
        StatusCode::CREATED,
        Json(state.core.create_assignment(&actor, input).await?),
    ))
}

/// Карточка поручения с общим списком шагов.
#[utoipa::path(
    get, path = "/api/v1/assignments/{id}", tag = "Поручения", security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер поручения")),
    responses((status = 200, description = "Поручение", body = Assignment))
)]
pub(super) async fn get_assignment(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
) -> Result<Json<Assignment>, ApiError> {
    Ok(Json(state.core.assignment(&actor, id).await?))
}

/// Установить отметку выполнения поручения.
#[utoipa::path(
    put, path = "/api/v1/assignments/{id}/completion", tag = "Поручения", security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер поручения")), request_body = AssignmentMark,
    responses((status = 200, description = "Поручение после отметки", body = Assignment))
)]
pub(super) async fn set_assignment_done(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path(id): Path<i64>,
    Json(input): Json<AssignmentMark>,
) -> Result<Json<Assignment>, ApiError> {
    Ok(Json(
        state.core.set_assignment_done(&actor, id, input).await?,
    ))
}

/// Установить отметку одного шага в общем чек-листе.
#[utoipa::path(
    put, path = "/api/v1/assignments/{id}/steps/{index}", tag = "Поручения", security(("bearer" = [])),
    params(("id" = i64, Path, description = "Номер поручения"),
           ("index" = usize, Path, description = "Номер шага начиная с нуля")),
    request_body = AssignmentMark,
    responses((status = 200, description = "Поручение после отметки шага", body = Assignment))
)]
pub(super) async fn set_assignment_step(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Path((id, index)): Path<(i64, usize)>,
    Json(input): Json<AssignmentMark>,
) -> Result<Json<Assignment>, ApiError> {
    Ok(Json(
        state
            .core
            .set_assignment_step(&actor, id, index, input)
            .await?,
    ))
}

/// Сотрудники, которым можно поручить дело.
#[utoipa::path(
    get, path = "/api/v1/assignments/employees", tag = "Поручения", security(("bearer" = [])),
    responses((status = 200, description = "Сотрудники", body = Vec<AssignmentPerson>))
)]
pub(super) async fn assignment_employees(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Json<Vec<AssignmentPerson>>, ApiError> {
    Ok(Json(state.core.assignment_people(&actor).await?))
}

/// Закреплённое объявление для всей смены.
#[utoipa::path(
    get, path = "/api/v1/assignments/announcement", tag = "Поручения", security(("bearer" = [])),
    responses((status = 200, description = "Объявление смены", body = AssignmentNotice))
)]
pub(super) async fn assignment_notice(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
) -> Result<Json<AssignmentNotice>, ApiError> {
    Ok(Json(state.core.assignment_notice(&actor).await?))
}

/// Закрепить объявление или снять его, передав пустой текст.
#[utoipa::path(
    put, path = "/api/v1/assignments/announcement", tag = "Поручения", security(("bearer" = [])),
    request_body = AssignmentNoticeUpdate,
    responses((status = 200, description = "Объявление смены после изменения", body = AssignmentNotice))
)]
pub(super) async fn set_assignment_notice(
    State(state): State<AppState>,
    CurrentActor(actor): CurrentActor,
    Json(input): Json<AssignmentNoticeUpdate>,
) -> Result<Json<AssignmentNotice>, ApiError> {
    Ok(Json(state.core.set_assignment_notice(&actor, input).await?))
}
