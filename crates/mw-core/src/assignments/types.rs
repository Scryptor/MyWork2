use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};

/// Сотрудник при выборе исполнителей или в карточке поручения.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    ts_rs::TS,
    utoipa::ToSchema,
    sea_orm::FromQueryResult,
)]
pub struct AssignmentPerson {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct AssignmentStep {
    pub title: String,
    pub done: bool,
}

/// Одна карточка на всех исполнителей. Срок и признаки дня вычисляются по часам предприятия.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct Assignment {
    pub id: i64,
    pub title: String,
    pub whole_team: bool,
    pub assignees: Vec<AssignmentPerson>,
    #[schema(required = true)]
    pub author_id: Option<i64>,
    pub author_name: String,
    #[schema(required = true)]
    pub due_at: Option<NaiveDateTime>,
    pub urgent: bool,
    pub steps: Vec<AssignmentStep>,
    pub note: String,
    pub done: bool,
    pub overdue: bool,
    pub today: bool,
    /// Текущий сотрудник может менять состояние поручения и его шагов.
    pub can_complete: bool,
    pub version: i64,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewAssignment {
    pub title: String,
    /// Общая ответственность смены; список сотрудников при этом пуст.
    #[serde(default)]
    #[ts(optional, as = "Option<_>")]
    pub whole_team: bool,
    #[serde(default)]
    #[ts(optional, as = "Option<_>")]
    pub assignee_ids: Vec<i64>,
    #[ts(optional = nullable)]
    pub due_at: Option<NaiveDateTime>,
    #[serde(default)]
    #[ts(optional, as = "Option<_>")]
    pub urgent: bool,
    #[serde(default)]
    #[ts(optional, as = "Option<_>")]
    pub steps: Vec<String>,
    #[serde(default)]
    #[ts(optional, as = "Option<_>")]
    pub note: String,
}

#[derive(
    Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum AssignmentScope {
    #[default]
    Mine,
    Given,
    All,
}

#[derive(
    Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum AssignmentPeriod {
    #[default]
    Any,
    Today,
    Overdue,
}

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct AssignmentFilter {
    pub scope: AssignmentScope,
    pub period: AssignmentPeriod,
    pub urgent: bool,
}

/// Требуемое состояние одного шага или простого поручения. Повтор безопасен.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AssignmentMark {
    pub done: bool,
}

/// Закреплённое объявление смены. Пустой текст означает, что объявления нет.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct AssignmentNotice {
    pub text: String,
    pub version: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AssignmentNoticeUpdate {
    pub text: String,
    pub version: i64,
}
