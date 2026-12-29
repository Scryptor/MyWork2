use super::{delivery::LEASE_SECS, printers::*, queue::ACTIVE, *};
use mw_db::entity::{label_binding as binding, label_job as job};
use sea_orm::QuerySelect;
use std::collections::HashSet;

impl Core {
    /// При запуске сервера нет подтверждённых исполнителей или растров старого процесса.
    pub async fn recover_label_queue(&self) -> Result<()> {
        let tx = self.begin_write().await?;
        binding::Entity::update_many()
            .col_expr(binding::Column::State, Expr::value("offline"))
            .col_expr(binding::Column::Detail, Expr::value(OFFLINE))
            .filter(binding::Column::State.ne("offline"))
            .exec(&tx)
            .await?;
        for j in job::Entity::find()
            .filter(job::Column::Status.is_in(ACTIVE))
            .all(&tx)
            .await?
        {
            self.interrupt_label(&tx, &j, "Сервер перезапущен. Проверьте макет перед печатью")
                .await?;
        }
        tx.commit().await?;
        self.clear_label_runtime();
        Ok(())
    }

    /// Предпросмотры, растры и разрешения действуют только для прежнего состава сотрудников.
    pub(crate) fn clear_label_runtime(&self) {
        self.labels.with(|m| *m = Default::default());
    }

    pub(super) async fn interrupt_label(
        &self,
        tx: &DatabaseTransaction,
        j: &job::Model,
        reason: &str,
    ) -> Result<()> {
        let end = if j.status == "sending" {
            self.unknown_delivery(tx, j).await?
        } else {
            self.transition(tx, j, "cancelled", reason).await?
        };
        self.label_audit(
            tx,
            &Actor::unrestricted("MyWork"),
            "labels.interrupted",
            &end.reason,
            j.id,
        )
        .await
    }

    pub(super) async fn prune_rasters(&self, tx: &DatabaseTransaction) -> Result<()> {
        let remaining: HashSet<_> = job::Entity::find()
            .select_only()
            .column(job::Column::Id)
            .filter(job::Column::Status.is_in(ACTIVE))
            .into_tuple::<i64>()
            .all(tx)
            .await?
            .into_iter()
            .collect();
        self.labels
            .with(|m| m.jobs.retain(|id, _| remaining.contains(id)));
        Ok(())
    }

    pub async fn sweep_label_queue(&self) -> Result<()> {
        let now = self.now_utc().timestamp();
        self.labels.purge(now);
        if self.labels.with(|m| m.jobs.is_empty()) {
            return Ok(());
        }
        // Пока делается копия перед обновлением или меняется база, обойдём очередь в следующий раз.
        let Ok(_access) = self.try_hold_api_access() else {
            return Ok(());
        };
        let bindings = binding::Entity::find().all(&self.db).await?;
        let active = job::Entity::find()
            .select_only()
            .columns([
                job::Column::Id,
                job::Column::PrinterId,
                job::Column::Status,
                job::Column::ModifiedUtc,
            ])
            .filter(job::Column::Status.is_in(ACTIVE))
            .into_tuple::<(i64, i64, String, i64)>()
            .all(&self.db)
            .await?;
        let expired = |status: &str, when: i64, b: Option<&binding::Model>| {
            b.is_none_or(|b| b.state == "offline" || now - b.seen_utc >= HEARTBEAT_SECS)
                || (status == "reserved" && now - when >= LEASE_SECS)
                || now - when >= 3600
        };
        if !active.iter().any(|(_, p, state, when)| {
            expired(state, *when, bindings.iter().find(|b| b.printer_id == *p))
        }) && active.len() == self.labels.with(|m| m.jobs.len())
        {
            return Ok(());
        }
        let tx = self.begin_write().await?;
        let bindings = binding::Entity::find().all(&tx).await?;
        for j in job::Entity::find()
            .filter(job::Column::Status.is_in(ACTIVE))
            .all(&tx)
            .await?
        {
            if expired(
                &j.status,
                j.modified_utc,
                bindings.iter().find(|b| b.printer_id == j.printer_id),
            ) {
                self.interrupt_label(
                    &tx,
                    &j,
                    "Время ожидания истекло. Проверьте подключение и макет",
                )
                .await?;
            }
        }
        self.prune_rasters(&tx).await?;
        tx.commit().await?;
        Ok(())
    }
}
