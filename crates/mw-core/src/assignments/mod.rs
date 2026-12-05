//! Поручения сотрудников одной мастерской.
mod progress;
mod types;
pub use types::*;

use std::collections::{HashMap, HashSet};

use chrono::{Duration, NaiveDateTime, NaiveTime, SubsecRound};
use mw_db::entity::{assignment, assignment_assignee, role, user};
use mw_domain::{permission::Permission, search::normalize_search, validation::FieldError};
use sea_orm::sea_query::{Expr, JoinType, NullOrdering, Order, Query};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, EntityTrait, PaginatorTrait,
    QueryFilter, QueryOrder, QuerySelect, Set,
};

use crate::{
    Actor, Core, CoreError, NewAuditEntry, Page, PageRequest, page::validate_page, write_audit,
};

const ENTITY: &str = "поручение";
const MAX_TITLE: usize = 300;
const MAX_NOTE: usize = 4000;
const MAX_STEPS: usize = 100;
const MAX_ASSIGNEES: usize = 500;

fn validation(field: &'static str, code: &'static str) -> CoreError {
    CoreError::Validation(vec![FieldError::new(field, code)])
}

fn validate_text(
    value: &str,
    field: &'static str,
    max: usize,
    required: bool,
) -> Result<(), CoreError> {
    if required && value.trim().is_empty() {
        return Err(validation(field, "required"));
    }
    if value.trim().chars().count() > max {
        return Err(validation(field, "too_long"));
    }
    Ok(())
}

impl NewAssignment {
    fn validate(&self) -> Result<(), CoreError> {
        validate_text(&self.title, "title", MAX_TITLE, true)?;
        validate_text(&self.note, "note", MAX_NOTE, false)?;
        if self.whole_team != self.assignee_ids.is_empty() {
            return Err(validation("assignee_ids", "invalid"));
        }
        if self.assignee_ids.len() > MAX_ASSIGNEES
            || self.assignee_ids.iter().collect::<HashSet<_>>().len() != self.assignee_ids.len()
        {
            return Err(validation("assignee_ids", "invalid"));
        }
        if self.steps.len() > MAX_STEPS {
            return Err(validation("steps", "too_many"));
        }
        for step in &self.steps {
            validate_text(step, "steps", MAX_TITLE, true)?;
        }
        Ok(())
    }
}

fn encode_steps(steps: &[AssignmentStep]) -> Result<String, CoreError> {
    serde_json::to_string(steps)
        .map_err(|e| CoreError::Internal(format!("не удалось записать шаги поручения: {e}")))
}

fn card(
    row: assignment::Model,
    assignees: Vec<AssignmentPerson>,
    actor: &Actor,
    now: NaiveDateTime,
) -> Result<Assignment, CoreError> {
    let steps = serde_json::from_str(&row.steps).map_err(|e| {
        CoreError::Internal(format!(
            "не удалось прочитать шаги поручения №{}: {e}",
            row.id
        ))
    })?;
    let can_complete = row.whole_team
        || row.author_id == actor.user_id()
        || assignees.iter().any(|a| Some(a.id) == actor.user_id());
    Ok(Assignment {
        id: row.id,
        title: row.title,
        whole_team: row.whole_team,
        assignees,
        author_id: row.author_id,
        author_name: row.author_name,
        due_at: row.due_at,
        urgent: row.urgent,
        steps,
        note: row.note,
        done: row.done,
        overdue: !row.done && row.due_at.is_some_and(|due| due < now),
        today: !row.done && row.due_at.is_some_and(|due| due.date() == now.date()),
        can_complete,
        version: row.version,
    })
}

async fn recipients(
    conn: &impl ConnectionTrait,
    ids: Vec<i64>,
) -> Result<HashMap<i64, Vec<AssignmentPerson>>, CoreError> {
    let mut groups = HashMap::<i64, Vec<AssignmentPerson>>::new();
    if ids.is_empty() {
        return Ok(groups);
    }
    for link in assignment_assignee::Entity::find()
        .filter(assignment_assignee::Column::AssignmentId.is_in(ids))
        .order_by_asc(assignment_assignee::Column::UserId)
        .all(conn)
        .await?
    {
        groups
            .entry(link.assignment_id)
            .or_default()
            .push(AssignmentPerson {
                id: link.user_id,
                name: link.name,
            });
    }
    Ok(groups)
}

async fn load(
    conn: &impl ConnectionTrait,
    id: i64,
    actor: &Actor,
    now: NaiveDateTime,
) -> Result<Assignment, CoreError> {
    let row = assignment::Entity::find_by_id(id)
        .one(conn)
        .await?
        .ok_or(CoreError::NotFound { entity: ENTITY, id })?;
    let people = recipients(conn, vec![id])
        .await?
        .remove(&id)
        .unwrap_or_default();
    card(row, people, actor, now)
}

async fn log_change(
    conn: &impl ConnectionTrait,
    at: NaiveDateTime,
    actor: &Actor,
    action: &'static str,
    summary: &str,
    details: serde_json::Value,
) -> Result<(), CoreError> {
    write_audit(
        conn,
        at,
        actor,
        NewAuditEntry {
            action,
            summary: summary.to_owned(),
            details: Some(details),
            order_id: None,
            client_id: None,
            stock_item_id: None,
        },
    )
    .await
}

/// Исполнители, которым доступно поручение. В мастерской без входа распределяют дела и между
/// сотрудниками без личного рабочего места. В персональном режиме нужны вход и право на доску.
async fn eligible_people(
    conn: &impl ConnectionTrait,
    actor: &Actor,
    requested: Option<&[i64]>,
) -> Result<Vec<AssignmentPerson>, CoreError> {
    use user::Column as U;
    let mut select = user::Entity::find()
        .filter(U::Active.eq(true))
        .select_only()
        .column(U::Id)
        .expr_as(
            Expr::case(U::DisplayName.eq(""), Expr::col(U::Login))
                .finally(Expr::col(U::DisplayName)),
            "name",
        )
        .order_by_asc(U::Id);
    if let Some(ids) = requested {
        select = select.filter(U::Id.is_in(ids.iter().copied()));
    }
    if actor.user_id().is_none() && crate::auth::is_open_mode_on(conn).await? {
        return Ok(select.into_model::<AssignmentPerson>().all(conn).await?);
    }
    let candidates = select
        .filter(crate::auth::signs_in_condition())
        .join(
            JoinType::InnerJoin,
            user::Entity::belongs_to(role::Entity)
                .from(U::RoleId)
                .to(role::Column::Id)
                .into(),
        )
        .column(role::Column::Permissions)
        .into_tuple::<(i64, String, String)>()
        .all(conn)
        .await?;
    Ok(candidates
        .into_iter()
        .filter_map(|(id, name, permissions)| {
            crate::auth::parse_permissions(&permissions)
                .contains(Permission::AssignmentsUse)
                .then_some(AssignmentPerson { id, name })
        })
        .collect())
}

impl Core {
    pub async fn assignment_people(
        &self,
        actor: &Actor,
    ) -> Result<Vec<AssignmentPerson>, CoreError> {
        actor.require(Permission::AssignmentsUse)?;
        let mut people = eligible_people(&self.db, actor, None).await?;
        people.sort_by_cached_key(|p| (normalize_search(&p.name), p.id));
        Ok(people)
    }

    pub async fn assignment(&self, actor: &Actor, id: i64) -> Result<Assignment, CoreError> {
        actor.require(Permission::AssignmentsUse)?;
        load(&self.db, id, actor, self.now()).await
    }

    pub async fn list_assignments(
        &self,
        actor: &Actor,
        filter: &AssignmentFilter,
        page: PageRequest,
    ) -> Result<Page<Assignment>, CoreError> {
        use assignment::Column as A;
        actor.require(Permission::AssignmentsUse)?;
        validate_page(page.limit, page.offset)?;
        let now = self.now();
        let mut select = assignment::Entity::find();
        match filter.scope {
            AssignmentScope::Mine => {
                let mut mine = Condition::any().add(A::WholeTeam.eq(true));
                if let Some(id) = actor.user_id() {
                    let assigned = Query::select()
                        .column(assignment_assignee::Column::AssignmentId)
                        .from(assignment_assignee::Entity)
                        .and_where(assignment_assignee::Column::UserId.eq(id))
                        .to_owned();
                    mine = mine.add(A::Id.in_subquery(assigned));
                }
                select = select.filter(mine);
            }
            AssignmentScope::Given => {
                select = select.filter(match actor.user_id() {
                    Some(id) => A::AuthorId.eq(id),
                    None => A::AuthorId.is_null(),
                });
            }
            AssignmentScope::All => {}
        }
        if filter.urgent {
            select = select.filter(A::Urgent.eq(true));
        }
        match filter.period {
            AssignmentPeriod::Today => {
                let midnight = now.date().and_time(NaiveTime::MIN);
                // Сроки записываются с точностью до секунды.
                select = select
                    .filter(A::Done.eq(false))
                    .filter(A::DueAt.between(midnight, midnight + Duration::seconds(86_399)));
            }
            AssignmentPeriod::Overdue => {
                select = select.filter(A::Done.eq(false)).filter(A::DueAt.lt(now))
            }
            AssignmentPeriod::Any => {}
        }
        let total = select.clone().count(&self.db).await?;
        let rows = select
            .order_by_asc(A::Done)
            .order_by_with_nulls(A::DueAt, Order::Asc, NullOrdering::Last)
            .order_by_desc(A::Id)
            .limit(page.limit)
            .offset(page.offset)
            .all(&self.db)
            .await?;
        let mut groups = recipients(&self.db, rows.iter().map(|r| r.id).collect()).await?;
        let items = rows
            .into_iter()
            .map(|row| {
                let people = groups.remove(&row.id).unwrap_or_default();
                card(row, people, actor, now)
            })
            .collect::<Result<_, _>>()?;
        Ok(Page { items, total })
    }

    pub async fn create_assignment(
        &self,
        actor: &Actor,
        new: NewAssignment,
    ) -> Result<Assignment, CoreError> {
        actor.require(Permission::AssignmentsUse)?;
        new.validate()?;
        let tx = self.begin_write().await?;
        let assignees = if new.assignee_ids.is_empty() {
            Vec::new()
        } else {
            let people = eligible_people(&tx, actor, Some(&new.assignee_ids)).await?;
            if people.len() != new.assignee_ids.len() {
                return Err(CoreError::Validation(vec![FieldError::with_message(
                    "assignee_ids",
                    "unavailable",
                    "Один из выбранных сотрудников больше недоступен",
                )]));
            }
            people
        };
        let steps: Vec<_> = new
            .steps
            .iter()
            .map(|s| AssignmentStep {
                title: s.trim().to_owned(),
                done: false,
            })
            .collect();
        let row = assignment::ActiveModel {
            title: Set(new.title.trim().to_owned()),
            whole_team: Set(new.whole_team),
            author_id: Set(actor.user_id()),
            author_name: Set(actor.name().to_owned()),
            due_at: Set(new.due_at.map(|d| d.trunc_subsecs(0))),
            urgent: Set(new.urgent),
            note: Set(new.note.trim().to_owned()),
            steps: Set(encode_steps(&steps)?),
            done: Set(false),
            version: Set(1),
            ..Default::default()
        }
        .insert(&tx)
        .await?;
        if !assignees.is_empty() {
            assignment_assignee::Entity::insert_many(assignees.iter().map(|p| {
                assignment_assignee::ActiveModel {
                    assignment_id: Set(row.id),
                    user_id: Set(p.id),
                    name: Set(p.name.clone()),
                }
            }))
            .exec_without_returning(&tx)
            .await?;
        }
        let now = self.now();
        log_change(
            &tx,
            now,
            actor,
            "assignment.create",
            "Создано поручение",
            serde_json::json!({"assignment_id":row.id}),
        )
        .await?;
        let result = card(row, assignees, actor, now)?;
        tx.commit().await?;
        Ok(result)
    }
}
