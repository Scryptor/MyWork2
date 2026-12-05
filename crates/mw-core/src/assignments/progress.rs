use mw_db::entity::{assignment, assignment_notice};
use mw_domain::{permission::Permission, validation::FieldError};
use sea_orm::{ActiveModelTrait, ConnectionTrait, EntityTrait, Set};
use serde_json::json;

use super::{
    Assignment, AssignmentMark, AssignmentNotice, AssignmentNoticeUpdate, MAX_NOTE, card,
    encode_steps, load, log_change, validate_text, validation,
};
use crate::{Actor, Core, CoreError};

const NOTICE_ID: i64 = 1;

async fn notice(conn: &impl ConnectionTrait) -> Result<AssignmentNotice, CoreError> {
    let row = assignment_notice::Entity::find_by_id(NOTICE_ID)
        .one(conn)
        .await?
        .ok_or_else(|| CoreError::Internal("не найдена запись объявления смены".to_owned()))?;
    Ok(AssignmentNotice {
        text: row.text,
        version: row.version,
    })
}

impl Core {
    pub async fn set_assignment_done(
        &self,
        actor: &Actor,
        id: i64,
        mark: AssignmentMark,
    ) -> Result<Assignment, CoreError> {
        self.mark_assignment(actor, id, None, mark).await
    }

    pub async fn set_assignment_step(
        &self,
        actor: &Actor,
        id: i64,
        index: usize,
        mark: AssignmentMark,
    ) -> Result<Assignment, CoreError> {
        self.mark_assignment(actor, id, Some(index), mark).await
    }

    /// Шаги после создания сохраняют свои номера. Под блокировкой писателя берётся свежая
    /// карточка: два сотрудника могут отметить разные пункты даже со старого экрана.
    async fn mark_assignment(
        &self,
        actor: &Actor,
        id: i64,
        index: Option<usize>,
        mark: AssignmentMark,
    ) -> Result<Assignment, CoreError> {
        actor.require(Permission::AssignmentsUse)?;
        let tx = self.begin_write().await?;
        let now = self.now();
        let mut current = load(&tx, id, actor, now).await?;
        if !current.can_complete {
            return Err(CoreError::AssignmentParticipationRequired);
        }
        let done = if let Some(index) = index {
            let step = current
                .steps
                .get_mut(index)
                .ok_or_else(|| validation("index", "out_of_range"))?;
            &mut step.done
        } else {
            if !current.steps.is_empty() {
                return Err(CoreError::Validation(vec![FieldError::with_message(
                    "steps",
                    "checklist",
                    "Отметьте выполненные шаги поручения",
                )]));
            }
            &mut current.done
        };
        if *done == mark.done {
            tx.commit().await?;
            return Ok(current);
        }
        *done = mark.done;
        if index.is_some() {
            current.done = current.steps.iter().all(|s| s.done);
        }
        let row = assignment::ActiveModel {
            id: Set(id),
            done: Set(current.done),
            steps: Set(encode_steps(&current.steps)?),
            version: Set(current.version + 1),
            ..Default::default()
        }
        .update(&tx)
        .await?;
        log_change(
            &tx,
            now,
            actor,
            "assignment.progress",
            "Изменена отметка выполнения поручения",
            json!({"assignment_id":id,"step":index,"done":mark.done}),
        )
        .await?;
        let result = card(row, current.assignees, actor, now)?;
        tx.commit().await?;
        Ok(result)
    }

    pub async fn assignment_notice(&self, actor: &Actor) -> Result<AssignmentNotice, CoreError> {
        actor.require(Permission::AssignmentsUse)?;
        notice(&self.db).await
    }

    pub async fn set_assignment_notice(
        &self,
        actor: &Actor,
        new: AssignmentNoticeUpdate,
    ) -> Result<AssignmentNotice, CoreError> {
        actor.require(Permission::AssignmentsUse)?;
        validate_text(&new.text, "text", MAX_NOTE, false)?;
        let text = new.text.trim();
        let tx = self.begin_write().await?;
        let current = notice(&tx).await?;
        if current.text == text {
            tx.commit().await?;
            return Ok(current);
        }
        if current.version != new.version {
            return Err(CoreError::Conflict {
                entity: "объявление смены",
                id: NOTICE_ID,
                current_version: current.version,
            });
        }
        let row = assignment_notice::ActiveModel {
            id: Set(NOTICE_ID),
            text: Set(text.to_owned()),
            version: Set(current.version + 1),
        }
        .update(&tx)
        .await?;
        log_change(
            &tx,
            self.now(),
            actor,
            "assignment.notice",
            "Изменено объявление смены",
            json!({"version":row.version}),
        )
        .await?;
        tx.commit().await?;
        Ok(AssignmentNotice {
            text: row.text,
            version: row.version,
        })
    }
}
