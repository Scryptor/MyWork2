//! Удостоверение рабочего места отделено от прав пользователя.
//! Сеанс сотрудника не позволяет скачать растры из очереди или разрешить их выдачу.
use super::{printers::*, runtime::Grant, *};
use crate::{
    VersionedId,
    auth::{
        is_open_mode_on,
        sessions::{actor_for, current_permissions, token_hash},
        signs_in_condition,
    },
    error::check_version,
};
use mw_db::entity::{label_binding as binding, label_printer as printer, user};
use sea_orm::{ActiveModelTrait, ExprTrait, Set};

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum LabelDeviceState {
    Ready,
    Busy,
    NoPaper,
    Jam,
    Ribbon,
    HeadOpen,
    Paused,
    Error,
    Timeout,
    Offline,
}
impl LabelDeviceState {
    pub(super) fn detail(self) -> (&'static str, &'static str) {
        match self {
            Self::Ready => ("ready", "Готов"),
            Self::Busy => ("busy", "Принтер занят"),
            Self::NoPaper => ("no_paper", "Закончились этикетки"),
            Self::Jam => ("jam", "Замятие бумаги"),
            Self::Ribbon => ("ribbon", "Проверьте риббон"),
            Self::HeadOpen => ("head_open", "Открыта печатающая головка"),
            Self::Paused => ("paused", "Печать приостановлена на принтере"),
            Self::Error => ("error", "Ошибка принтера"),
            Self::Timeout => ("timeout", "Принтер не ответил вовремя"),
            Self::Offline => ("offline", OFFLINE),
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LabelPurpose {
    Print { token: String },
    Resume { id: i64 },
    Show,
    Inspect,
}

pub(super) async fn live_actor(db: &impl ConnectionTrait, id: i64) -> Result<Actor> {
    if id == 0 && is_open_mode_on(db).await? {
        return Ok(Actor::unrestricted("Без входа"));
    }
    let u = user::Entity::find_by_id(id)
        .filter(signs_in_condition())
        .one(db)
        .await?
        .ok_or(CoreError::Unauthenticated)?;
    Ok(actor_for(&u, current_permissions(db, u.role_id).await?))
}

fn full_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(super) async fn executor(db: &impl ConnectionTrait, key: &str) -> Result<binding::Model> {
    if !full_key(key) {
        return Err(CoreError::Unauthenticated);
    }
    binding::Entity::find()
        .filter(binding::Column::Verifier.eq(token_hash(key)))
        .one(db)
        .await?
        .ok_or(CoreError::Unauthenticated)
}

pub(super) async fn paired(db: &impl ConnectionTrait, printer_id: i64) -> Result<binding::Model> {
    binding::Entity::find_by_id(printer_id)
        .one(db)
        .await?
        .ok_or_else(|| invalid("Подключите принтер на его рабочем месте"))
}

/// Согласие на автопечать и предпросмотр относятся к конкретной привязке.
async fn renew_destination(
    tx: &DatabaseTransaction,
    row: &printer::Model,
) -> Result<printer::Model> {
    Ok(printer::ActiveModel {
        id: Set(row.id),
        version: Set(row.version + 1),
        ..Default::default()
    }
    .update(tx)
    .await?)
}

impl Core {
    pub async fn label_pair_ticket(
        &self,
        actor: &Actor,
        printer: VersionedId,
        system: bool,
    ) -> Result<String> {
        check(&self.db, actor, MANAGE).await?;
        let row = find_printer(&self.db, printer.id).await?;
        check_version(ENTITY, row.id, row.version, printer.version)?;
        // Старый клиент видит только флаг эмулятора и может принять очередь ОС за GoDEX.
        if row.system_driver != system {
            return Err(invalid(
                "Способ подключения не совпадает. Для печати через драйвер обновите MyWork на компьютере с принтером",
            ));
        }
        if binding::Entity::find_by_id(row.id)
            .one(&self.db)
            .await?
            .is_some()
        {
            return Err(invalid("Сначала отключите прежнюю привязку принтера"));
        }
        self.labels.ticket(
            self.now_utc().timestamp(),
            actor.clone(),
            printer,
            Grant::Pair,
        )
    }

    pub async fn pair_label_executor(
        &self,
        ticket: &str,
        device_key: &str,
        key: &str,
    ) -> Result<LabelPrinter> {
        if !full_key(device_key) || !full_key(key) {
            return Err(CoreError::Unauthenticated);
        }
        let grant = self.labels.consume(self.now_utc().timestamp(), ticket)?;
        if !matches!(grant.kind, Grant::Pair) {
            return Err(CoreError::Unauthenticated);
        }
        let (tx, actor) = self.label_write(&grant.actor, MANAGE).await?;
        let row = find_printer(&tx, grant.printer.id).await?;
        check_version(ENTITY, row.id, row.version, grant.printer.version)?;
        if binding::Entity::find()
            .filter(
                binding::Column::PrinterId
                    .eq(row.id)
                    .or(binding::Column::DeviceKey.eq(device_key))
                    .or(binding::Column::Verifier.eq(token_hash(key))),
            )
            .one(&tx)
            .await?
            .is_some()
        {
            return Err(invalid("Этот принтер уже подключён"));
        }
        let row = if row.system_driver {
            renew_destination(&tx, &row).await?
        } else {
            row
        };
        let now = self.now_utc().timestamp();
        let b = binding::ActiveModel {
            printer_id: Set(row.id),
            device_key: Set(device_key.into()),
            verifier: Set(token_hash(key)),
            seen_utc: Set(now),
            state: Set("offline".into()),
            detail: Set(OFFLINE.into()),
        }
        .insert(&tx)
        .await?;
        self.label_audit(
            &tx,
            &actor,
            "labels.paired",
            "Подключено рабочее место принтера",
            row.id,
        )
        .await?;
        tx.commit().await?;
        printer_state(&row, Some(&b), now)
    }

    pub async fn label_executor_enabled(&self, key: &str) -> Result<bool> {
        executor(&self.db, key).await?;
        enabled(&self.db).await
    }

    pub async fn label_heartbeat(
        &self,
        key: &str,
        state: LabelDeviceState,
    ) -> Result<LabelPrinter> {
        let b = executor(&self.db, key).await?;
        let now = self.now_utc().timestamp();
        let (code, detail) = state.detail();
        if !enabled(&self.db).await? {
            return Err(invalid("Раздел «Этикетки» выключен"));
        }
        if b.state == code && (0..5).contains(&(now - b.seen_utc)) {
            return printer_state(&find_printer(&self.db, b.printer_id).await?, Some(&b), now);
        }
        let tx = self.begin_write().await?;
        let b = executor(&tx, key).await?;
        if !enabled(&tx).await? {
            return Err(invalid("Раздел «Этикетки» выключен"));
        }
        let mut row = find_printer(&tx, b.printer_id).await?;
        // Пропавшую очередь ОС могут создать заново. Старые задания туда не отправляем.
        let missing = row.system_driver && state == LabelDeviceState::Error;
        if missing && b.state != code {
            self.interrupt_printer(&tx, b.printer_id, NO_QUEUE).await?;
            row = renew_destination(&tx, &row).await?;
        } else if now - b.seen_utc >= HEARTBEAT_SECS || state == LabelDeviceState::Offline {
            self.interrupt_printer(&tx, b.printer_id, OFFLINE).await?;
            // Передача с потерянным подтверждением могла поставить принтер на паузу.
            row = find_printer(&tx, b.printer_id).await?;
        }
        let b = binding::ActiveModel {
            printer_id: Set(row.id),
            state: Set(code.into()),
            detail: Set(if missing { NO_QUEUE } else { detail }.into()),
            seen_utc: Set(now),
            ..Default::default()
        }
        .update(&tx)
        .await?;
        tx.commit().await?;
        printer_state(&row, Some(&b), now)
    }

    pub async fn label_challenge(
        &self,
        actor: &Actor,
        printer_id: i64,
        purpose: LabelPurpose,
    ) -> Result<String> {
        check(&self.db, actor, USE).await?;
        let now = self.now_utc().timestamp();
        let row = find_printer(&self.db, printer_id).await?;
        match &purpose {
            LabelPurpose::Print { token } => {
                let s = self.labels.preview(token, actor, now)?;
                s.request.source.access(actor, true)?;
                if s.request
                    .printer
                    .as_ref()
                    .is_none_or(|id| id.id != row.id || id.version != row.version)
                {
                    return Err(invalid(STALE));
                }
            }
            LabelPurpose::Inspect => actor.require(Permission::LabelsManage)?,
            LabelPurpose::Resume { .. } | LabelPurpose::Show => {}
        }
        self.labels.ticket(
            now,
            actor.clone(),
            VersionedId {
                id: row.id,
                version: row.version,
            },
            Grant::Challenge(purpose),
        )
    }

    pub async fn prove_label_presence(&self, key: &str, ticket: &str) -> Result<String> {
        let now = self.now_utc().timestamp();
        let b = executor(&self.db, key).await?;
        let t = self.labels.consume(now, ticket)?;
        let Grant::Challenge(purpose) = t.kind else {
            return Err(CoreError::Unauthenticated);
        };
        if t.printer.id != b.printer_id {
            return Err(CoreError::Unauthenticated);
        }
        check(&self.db, &t.actor, USE).await?;
        self.labels
            .ticket(now, t.actor, t.printer, Grant::Proof(purpose, b.verifier))
    }

    pub(super) fn presence(
        &self,
        actor: &Actor,
        row: &printer::Model,
        b: &binding::Model,
        proof: Option<&str>,
        purpose: LabelPurpose,
    ) -> Result<()> {
        let Some(proof) = proof else {
            return Err(invalid(
                "Подтвердите действие в приложении на компьютере с принтером",
            ));
        };
        let expired = || {
            invalid(
                "Подтверждение рабочего места устарело. Повторите действие на компьютере с принтером",
            )
        };
        let t = self
            .labels
            .consume(self.now_utc().timestamp(), proof)
            .map_err(|_| expired())?;
        if owner(&t.actor) == owner(actor)
            && t.printer.id == row.id
            && t.printer.version == row.version
            && matches!(t.kind,Grant::Proof(what,verifier) if what==purpose&&verifier==b.verifier)
        {
            Ok(())
        } else {
            Err(expired())
        }
    }

    pub async fn local_label_printer(
        &self,
        actor: &Actor,
        id: i64,
        proof: &str,
    ) -> Result<LabelPrinter> {
        check(&self.db, actor, USE).await?;
        let row = find_printer(&self.db, id).await?;
        let b = paired(&self.db, id).await?;
        self.presence(actor, &row, &b, Some(proof), LabelPurpose::Show)?;
        printer_state(&row, Some(&b), self.now_utc().timestamp())
    }
}
impl Core {
    async fn interrupt_printer(
        &self,
        tx: &DatabaseTransaction,
        id: i64,
        reason: &str,
    ) -> Result<()> {
        let jobs = label_job::Entity::find()
            .filter(label_job::Column::PrinterId.eq(id))
            .filter(label_job::Column::Status.is_in(ACTIVE))
            .all(tx)
            .await?;
        for j in jobs {
            self.interrupt_label(tx, &j, reason).await?;
        }
        self.prune_rasters(tx).await
    }

    pub async fn revoke_label_executor(
        &self,
        actor: &Actor,
        id: VersionedId,
    ) -> Result<LabelPrinter> {
        let (tx, actor) = self.label_write(actor, MANAGE).await?;
        let row = find_printer(&tx, id.id).await?;
        check_version(ENTITY, row.id, row.version, id.version)?;
        self.interrupt_printer(&tx, row.id, "Привязка принтера отозвана")
            .await?;
        binding::Entity::delete_by_id(row.id).exec(&tx).await?;
        let row = printer::ActiveModel {
            id: Set(row.id),
            version: Set(row.version + 1),
            shared: Set(false),
            pending: Set(if row.emulator {
                String::new()
            } else {
                row.profile
            }),
            ..Default::default()
        }
        .update(&tx)
        .await?;
        self.label_audit(
            &tx,
            &actor,
            "labels.unpaired",
            "Привязка принтера отозвана",
            row.id,
        )
        .await?;
        tx.commit().await?;
        printer_state(&row, None, self.now_utc().timestamp())
    }

    pub async fn confirm_label_inspection(
        &self,
        actor: &Actor,
        id: i64,
        proof: &str,
    ) -> Result<LabelPrinter> {
        let (tx, actor) = self.label_write(actor, MANAGE).await?;
        let row = find_printer(&tx, id).await?;
        let b = paired(&tx, id).await?;
        self.presence(&actor, &row, &b, Some(proof), LabelPurpose::Inspect)?;
        let now = self.now_utc().timestamp();
        if !row.paused || b.state != "ready" || now - b.seen_utc >= HEARTBEAT_SECS {
            return Err(invalid("Проверьте готовность принтера и ленту"));
        }
        let row = printer::ActiveModel {
            id: Set(id),
            paused: Set(false),
            ..Default::default()
        }
        .update(&tx)
        .await?;
        self.label_audit(
            &tx,
            &actor,
            "labels.inspected",
            "Лента проверена, выдача заданий возобновлена",
            id,
        )
        .await?;
        tx.commit().await?;
        printer_state(&row, Some(&b), now)
    }
}
