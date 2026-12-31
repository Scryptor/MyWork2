use super::{executor::*, printers::*, runtime::Delivery, *};
use crate::{
    attachments::{
        labels::{clear_links, link_images},
        valid_key,
    },
    auth::sessions::token_hash,
};
use chrono::NaiveDateTime;
use mw_db::entity::{label_binding as binding, label_job as job, label_printer as printer};
use sea_orm::{ActiveModelTrait, QueryOrder, QuerySelect, Set};
use std::sync::Arc;

pub(super) const ACTIVE: [&str; 4] = ["queued", "reserved", "sending", "blocked"];
pub(super) const JOB: &str = "задание на печать";
pub(super) const RECHECK: &str = "Доступ или данные изменились. Обновите предпросмотр";

#[derive(Clone, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LabelSubmission {
    pub token: String,
    pub request_key: String,
    #[schema(required = true)]
    #[serde(deserialize_with = "crate::patch::required_nullable")]
    pub proof: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct LabelJob {
    pub id: i64,
    pub printer_id: i64,
    pub printer_name: String,
    pub author_name: String,
    pub count: i64,
    pub created_at: NaiveDateTime,
    pub status: String,
    pub reason: String,
    pub mine: bool,
}

impl LabelJob {
    pub(super) fn view(j: &job::Model, viewer: i64) -> Self {
        Self {
            id: j.id,
            printer_id: j.printer_id,
            printer_name: j.printer_name.clone(),
            author_name: j.author_name.clone(),
            count: j.count,
            created_at: j.created_at,
            status: j.status.clone(),
            reason: j.reason.clone(),
            mine: viewer == j.owner_id,
        }
    }
}

pub(super) async fn job_by_id(db: &impl ConnectionTrait, id: i64) -> Result<job::Model> {
    job::Entity::find_by_id(id)
        .one(db)
        .await?
        .ok_or_else(|| not_found(JOB, id))
}

pub(super) async fn head(db: &impl ConnectionTrait, id: i64) -> Result<Option<job::Model>> {
    Ok(job::Entity::find()
        .filter(job::Column::PrinterId.eq(id))
        .filter(job::Column::Status.is_in(ACTIVE))
        .order_by_asc(job::Column::Id)
        .one(db)
        .await?)
}

pub(super) fn require_online(row: &printer::Model, b: &binding::Model, now: i64) -> Result<()> {
    let p = printer_state(row, Some(b), now)?;
    if !p.online || p.paused || p.pending {
        return Err(invalid(p.status));
    }
    Ok(())
}

async fn hide(tx: &DatabaseTransaction, own: i64, keep: u64) -> Result<()> {
    loop {
        let ids = job::Entity::find()
            .select_only()
            .column(job::Column::Id)
            .filter(job::Column::OwnerId.eq(own))
            .filter(job::Column::Hidden.eq(false))
            .filter(job::Column::Status.is_not_in(ACTIVE))
            .order_by_desc(job::Column::Id)
            .offset(keep)
            .limit(200)
            .into_tuple::<i64>()
            .all(tx)
            .await?;
        if ids.is_empty() {
            return Ok(());
        }
        // Оставляем только квитанцию с ключом, чтобы потерянный ответ не вызвал повтор.
        job::Entity::update_many()
            .col_expr(job::Column::Hidden, Expr::value(true))
            .col_expr(job::Column::Request, Expr::value(""))
            .col_expr(job::Column::Profile, Expr::value(""))
            .col_expr(job::Column::Digest, Expr::value(""))
            .filter(job::Column::Id.is_in(ids.iter().copied()))
            .exec(tx)
            .await?;
        clear_links(tx, "job", ids).await?;
    }
}

impl Core {
    pub(super) async fn transition(
        &self,
        tx: &DatabaseTransaction,
        job: &job::Model,
        status: &str,
        reason: &str,
    ) -> Result<job::Model> {
        let updated = job::ActiveModel {
            id: Set(job.id),
            status: Set(status.into()),
            reason: Set(reason.into()),
            modified_utc: Set(self.now_utc().timestamp()),
            ..Default::default()
        }
        .update(tx)
        .await?;
        if !ACTIVE.contains(&status) {
            hide(tx, job.owner_id, 300).await?;
        }
        Ok(updated)
    }

    pub(super) async fn revalidate(
        &self,
        tx: &DatabaseTransaction,
        row: &printer::Model,
        j: &job::Model,
    ) -> Result<Arc<Snapshot>> {
        let s = self
            .labels
            .with(|m| m.jobs.get(&j.id).map(|d| d.snapshot.clone()))
            .ok_or_else(|| invalid(RECHECK))?;
        let actor = live_actor(tx, j.owner_id).await?;
        s.request.source.access(&actor, true)?;
        if !enabled(tx).await?
            || (!row.shared && !j.local)
            || row.version != j.printer_version
            || row.profile != j.profile
            || row.retired
            || row.paused
            || !row.pending.is_empty()
            || s.owner != j.owner_id
            || s.digest != j.digest
            || self.label_stamp(tx, &s.request.source).await? != s.stamp
        {
            return Err(invalid(RECHECK));
        }
        Ok(s)
    }

    pub async fn submit_label(&self, actor: &Actor, input: LabelSubmission) -> Result<LabelJob> {
        if !valid_key(&input.request_key) || input.token.len() != 64 {
            return Err(invalid("Проверьте ключ операции"));
        }
        let (tx, actor) = self.label_write(actor, USE).await?;
        let own = owner(&actor);
        let fingerprint = token_hash(&input.token);
        if let Some(j) = job::Entity::find()
            .filter(job::Column::OwnerId.eq(own))
            .filter(job::Column::RequestKey.eq(&input.request_key))
            .one(&tx)
            .await?
        {
            if j.fingerprint != fingerprint {
                return Err(invalid("Этот ключ относится к другому заданию"));
            }
            if !j.hidden {
                decode::<LabelRequest>(&j.request)?
                    .source
                    .access(&actor, true)?;
            }
            return Ok(LabelJob::view(&j, own));
        }
        let now = self.now_utc().timestamp();
        let s = self.labels.preview(&input.token, &actor, now)?;
        s.request.source.access(&actor, true)?;
        if !s.blockers.is_empty() {
            return Err(invalid("Исправьте замечания к макету перед печатью"));
        }
        let printer = s
            .request
            .printer
            .as_ref()
            .ok_or_else(|| invalid("Выберите термопринтер"))?;
        let row = find_printer(&tx, printer.id).await?;
        let b = paired(&tx, row.id).await?;
        require_online(&row, &b, now)?;
        if row.version != printer.version
            || row.profile != encode(&s.request.profile)?
            || self.label_stamp(&tx, &s.request.source).await? != s.stamp
        {
            return Err(invalid(STALE));
        }
        let local = input.proof.is_some();
        if local || !row.shared || s.request.source.probe() {
            self.presence(
                &actor,
                &row,
                &b,
                input.proof.as_deref(),
                LabelPurpose::Print {
                    token: input.token.clone(),
                },
            )?;
        }
        let j = job::ActiveModel {
            request_key: Set(input.request_key),
            fingerprint: Set(fingerprint),
            owner_id: Set(own),
            author_name: Set(if own == 0 {
                "Без входа".into()
            } else {
                actor.name().into()
            }),
            printer_id: Set(row.id),
            printer_name: Set(if row.system_driver {
                format!("Драйвер №{} · {} · {}", row.id, row.name, row.station)
            } else {
                let prefix = if row.emulator {
                    "Эмулятор · "
                } else {
                    ""
                };
                format!("{prefix}{} · {}", row.name, row.station)
            }),
            printer_version: Set(row.version),
            local: Set(local),
            profile: Set(row.profile),
            request: Set(encode(&s.request)?),
            digest: Set(s.digest.clone()),
            count: Set(s.frames.len() as i64 * i64::from(s.request.copies)),
            status: Set("queued".into()),
            reason: Set(String::new()),
            created_at: Set(self.now()),
            modified_utc: Set(now),
            hidden: Set(false),
            ..Default::default()
        }
        .insert(&tx)
        .await?;
        link_images(&tx, &actor, "job", j.id, false, &s.images).await?;
        self.label_audit(
            &tx,
            &actor,
            "labels.queued",
            "Этикетки добавлены в очередь",
            j.id,
        )
        .await?;
        self.labels.with(|m| {
            m.previews
                .remove(&input.token)
                .ok_or_else(|| invalid(STALE))?;
            m.jobs.insert(
                j.id,
                Delivery {
                    snapshot: s,
                    claim: None,
                },
            );
            Ok::<_, CoreError>(())
        })?;
        if let Err(e) = tx.commit().await {
            self.labels.with(|m| m.jobs.remove(&j.id));
            return Err(e.into());
        }
        Ok(LabelJob::view(&j, own))
    }

    pub async fn label_history(&self, actor: &Actor) -> Result<Vec<LabelJob>> {
        check(&self.db, actor, USE).await?;
        let own = owner(actor);
        let mut out = vec![];
        let mut completed = 0;
        for j in job::Entity::find()
            .filter(job::Column::OwnerId.eq(own))
            .filter(job::Column::Hidden.eq(false))
            .order_by_desc(job::Column::Id)
            .limit(600)
            .all(&self.db)
            .await?
        {
            if !ACTIVE.contains(&j.status.as_str()) {
                completed += 1;
                if completed > 300 {
                    continue;
                }
            }
            if decode::<LabelRequest>(&j.request)
                .is_ok_and(|r| r.source.access(actor, true).is_ok())
            {
                out.push(LabelJob::view(&j, own));
            }
        }
        Ok(out)
    }

    pub async fn label_queue(&self, actor: &Actor, printer_id: i64) -> Result<Vec<LabelJob>> {
        check(&self.db, actor, MANAGE).await?;
        Ok(job::Entity::find()
            .filter(job::Column::PrinterId.eq(printer_id))
            .filter(job::Column::Status.is_in(ACTIVE))
            .order_by_asc(job::Column::Id)
            .all(&self.db)
            .await?
            .iter()
            .map(|j| LabelJob::view(j, owner(actor)))
            .collect())
    }

    pub async fn clear_label_history(&self, actor: &Actor) -> Result<()> {
        let (tx, actor) = self.label_write(actor, USE).await?;
        hide(&tx, owner(&actor), 0).await?;
        self.label_audit(
            &tx,
            &actor,
            "labels.history",
            "История печати этикеток очищена",
            0,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn repeat_label(&self, actor: &Actor, id: i64) -> Result<LabelRequest> {
        check(&self.db, actor, USE).await?;
        let j = job_by_id(&self.db, id).await?;
        if j.hidden || j.owner_id != owner(actor) || ACTIVE.contains(&j.status.as_str()) {
            return Err(not_found(JOB, id));
        }
        let mut r: LabelRequest = decode(&j.request)?;
        r.source.access(actor, true)?;
        self.label_stamp(&self.db, &r.source).await?;
        r.copies = 1;
        Ok(r)
    }

    pub async fn cancel_label_job(&self, actor: &Actor, id: i64, reason: &str) -> Result<LabelJob> {
        let (tx, actor) = self.label_write(actor, USE).await?;
        let j = job_by_id(&tx, id).await?;
        let reason = reason.trim();
        let text = if owner(&actor) != j.owner_id {
            actor.require(Permission::LabelsManage)?;
            if j.status != "blocked"
                || reason.is_empty()
                || reason.chars().count() > 160
                || reason.contains(char::is_control)
            {
                return Err(invalid(
                    "Снять можно только остановившееся задание. Укажите причину до 160 знаков",
                ));
            }
            format!("Снял сотрудник {}. {reason}", actor.name())
        } else {
            if !matches!(j.status.as_str(), "queued" | "reserved" | "blocked") {
                return Err(invalid("Отменить передачу уже нельзя"));
            }
            "Отменено автором".into()
        };
        let j = self.transition(&tx, &j, "cancelled", &text).await?;
        self.label_audit(
            &tx,
            &actor,
            "labels.cancelled",
            "Задание печати снято с очереди",
            id,
        )
        .await?;
        tx.commit().await?;
        self.labels.with(|m| m.jobs.remove(&id));
        Ok(LabelJob::view(&j, owner(&actor)))
    }

    pub async fn resume_label_job(
        &self,
        actor: &Actor,
        id: i64,
        proof: Option<String>,
    ) -> Result<LabelJob> {
        let (tx, actor) = self.label_write(actor, USE).await?;
        let j = job_by_id(&tx, id).await?;
        if j.owner_id != owner(&actor) || j.status != "blocked" {
            return Err(invalid(
                "Продолжить печать может только автор ожидающего задания",
            ));
        }
        let row = find_printer(&tx, j.printer_id).await?;
        let b = paired(&tx, row.id).await?;
        require_online(&row, &b, self.now_utc().timestamp())?;
        if b.state != "ready" {
            return Err(invalid(b.detail));
        }
        let s = self.revalidate(&tx, &row, &j).await?;
        if !row.shared || s.request.source.probe() {
            self.presence(
                &actor,
                &row,
                &b,
                proof.as_deref(),
                LabelPurpose::Resume { id },
            )?;
        }
        let j = self.transition(&tx, &j, "queued", "").await?;
        self.label_audit(
            &tx,
            &actor,
            "labels.resume",
            "Автор подтвердил продолжение печати",
            id,
        )
        .await?;
        tx.commit().await?;
        Ok(LabelJob::view(&j, owner(&actor)))
    }
}
