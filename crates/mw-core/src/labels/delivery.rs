use super::{executor::*, printers::*, queue::*, *};
use crate::auth::sessions::new_token;
use base64::{Engine, engine::general_purpose::STANDARD};
use mw_db::entity::{label_job as job, label_printer as printer};
use mw_domain::labels::LabelProfile;
use sea_orm::{ActiveModelTrait, Set};

pub(super) const LEASE_SECS: i64 = 60;

#[derive(Clone, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LabelClaim {
    pub job_id: i64,
    pub nonce: String,
}

/// Исполнитель получает только проверенные размеры и битовые карты.
#[derive(Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct LabelWork {
    pub claim: LabelClaim,
    pub profile: LabelProfile,
    pub copies: u16,
    pub pages: Vec<String>,
    pub probe: bool,
}

#[derive(Copy, Clone, PartialEq, Debug, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum LabelOutcome {
    Complete,
    MediaMismatch,
    NoPaper,
    Busy,
    Jam,
    Ribbon,
    HeadOpen,
    Paused,
    Error,
    Timeout,
    Unknown,
}

impl LabelOutcome {
    fn message(self) -> &'static str {
        use LabelDeviceState as D;
        match self {
            Self::Complete => return "Принтер подтвердил выполнение",
            Self::Unknown => return UNKNOWN,
            Self::MediaMismatch => return "Драйвер не принял настройки этикетки. Сверьте размер бумаги в драйвере с рулоном в MyWork. Укажите в драйвере масштаб 100 % и одну копию",
            Self::NoPaper => D::NoPaper,
            Self::Busy => D::Busy,
            Self::Jam => D::Jam,
            Self::Ribbon => D::Ribbon,
            Self::HeadOpen => D::HeadOpen,
            Self::Paused => D::Paused,
            Self::Error => D::Error,
            Self::Timeout => D::Timeout,
        }
        .detail()
        .1
    }
}

impl Core {
    pub(super) async fn unknown_delivery(
        &self,
        tx: &DatabaseTransaction,
        j: &job::Model,
    ) -> Result<job::Model> {
        let row = printer::ActiveModel {
            id: Set(j.printer_id),
            paused: Set(true),
            ..Default::default()
        }
        .update(tx)
        .await?;
        self.transition(tx, j, "unknown", unknown_status(row.system_driver))
            .await
    }

    async fn reject_stale(&self, tx: DatabaseTransaction, j: &job::Model) -> Result<()> {
        self.transition(&tx, j, "cancelled", RECHECK).await?;
        self.label_audit(
            &tx,
            &Actor::unrestricted("MyWork"),
            "labels.invalidated",
            RECHECK,
            j.id,
        )
        .await?;
        tx.commit().await?;
        self.labels.with(|m| m.jobs.remove(&j.id));
        Ok(())
    }

    pub async fn reserve_label_job(&self, key: &str) -> Result<Option<LabelWork>> {
        let b = executor(&self.db, key).await?;
        // На пустом опросе не занимаем блокировку писателя.
        if !enabled(&self.db).await?
            || head(&self.db, b.printer_id)
                .await?
                .is_none_or(|j| j.status != "queued")
        {
            return Ok(None);
        }
        let tx = self.begin_write().await?;
        let b = executor(&tx, key).await?;
        if !enabled(&tx).await? {
            return Ok(None);
        }
        let Some(j) = head(&tx, b.printer_id)
            .await?
            .filter(|j| j.status == "queued")
        else {
            return Ok(None);
        };
        let row = find_printer(&tx, b.printer_id).await?;
        if self.servicing(row.id) || require_online(&row, &b, self.now_utc().timestamp()).is_err() {
            return Ok(None);
        }
        let Ok(s) = self.revalidate(&tx, &row, &j).await else {
            self.reject_stale(tx, &j).await?;
            return Ok(None);
        };
        if b.state != "ready" {
            self.transition(&tx, &j, "blocked", &b.detail).await?;
            tx.commit().await?;
            return Ok(None);
        }
        let claim = LabelClaim {
            job_id: j.id,
            nonce: new_token()?,
        };
        self.transition(&tx, &j, "reserved", "").await?;
        self.labels.with(|m| {
            let d = m.jobs.get_mut(&j.id).ok_or_else(|| invalid(RECHECK))?;
            d.claim = Some(claim.nonce.clone());
            Ok::<_, CoreError>(())
        })?;
        tx.commit().await?;
        let pages = s
            .frames
            .iter()
            .map(|f| STANDARD.encode(&f.bitmap.data))
            .collect();
        Ok(Some(LabelWork {
            claim,
            profile: s.request.profile.clone(),
            copies: s.request.copies,
            pages,
            probe: s.request.source.probe(),
        }))
    }

    fn check_claim(&self, j: &job::Model, printer_id: i64, claim: &LabelClaim) -> Result<()> {
        if j.printer_id != printer_id
            || !self
                .labels
                .with(|m| m.jobs.get(&j.id).and_then(|d| d.claim.as_ref()) == Some(&claim.nonce))
        {
            // Секрет рабочего места уже проверен executor(). Устаревшая выдача
            // относится только к этому заданию и не отзывает сам принтер.
            return Err(invalid(RECHECK));
        }
        Ok(())
    }

    /// Единственное разрешение на первую запись. Потеря ответа не даёт права пробовать снова.
    pub async fn start_label_job(&self, key: &str, claim: &LabelClaim) -> Result<()> {
        let tx = self.begin_write().await?;
        let b = executor(&tx, key).await?;
        let j = job_by_id(&tx, claim.job_id).await?;
        self.check_claim(&j, b.printer_id, claim)?;
        if j.status != "reserved" {
            return Err(invalid("Разрешение на отправку уже использовано"));
        }
        let row = find_printer(&tx, b.printer_id).await?;
        let now = self.now_utc().timestamp();
        if now - j.modified_utc >= LEASE_SECS
            || require_online(&row, &b, now).is_err()
            || self.revalidate(&tx, &row, &j).await.is_err()
        {
            self.reject_stale(tx, &j).await?;
            return Err(invalid(RECHECK));
        }
        if b.state != "ready" {
            self.transition(&tx, &j, "blocked", &b.detail).await?;
            tx.commit().await?;
            return Err(invalid(b.detail));
        }
        self.transition(&tx, &j, "sending", "").await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn finish_label_job(
        &self,
        key: &str,
        claim: &LabelClaim,
        result: LabelOutcome,
    ) -> Result<LabelJob> {
        let tx = self.begin_write().await?;
        let b = executor(&tx, key).await?;
        let j = job_by_id(&tx, claim.job_id).await?;
        self.check_claim(&j, b.printer_id, claim)?;
        let printer = find_printer(&tx, b.printer_id).await?;
        let j = match (j.status.as_str(), result) {
            ("sending", LabelOutcome::Complete) if printer.system_driver => {
                self.transition(
                    &tx,
                    &j,
                    "spooled",
                    "Если этикетки не вышли, проверьте очередь печати на компьютере с принтером перед повтором",
                ).await?
            }
            ("sending", LabelOutcome::Complete) => {
                self.transition(&tx, &j, "complete", result.message())
                    .await?
            }
            ("sending", _) => self.unknown_delivery(&tx, &j).await?,
            ("reserved", LabelOutcome::Complete | LabelOutcome::Unknown) => {
                return Err(invalid("Передача ещё не разрешена"));
            }
            ("reserved", LabelOutcome::Error) if printer.system_driver => {
                self.transition(&tx, &j, "blocked", NO_QUEUE).await?
            }
            ("reserved", _) => {
                self.transition(&tx, &j, "blocked", result.message())
                    .await?
            }
            _ => return Err(invalid("Задание уже обработано")),
        };
        self.label_audit(
            &tx,
            &Actor::unrestricted("MyWork"),
            "labels.result",
            &j.reason,
            j.id,
        )
        .await?;
        tx.commit().await?;
        if j.status != "blocked" {
            self.labels.with(|m| m.jobs.remove(&j.id));
        }
        Ok(LabelJob::view(&j, -1))
    }
}
