//! Две фазы настройки. Состояние «не завершена» фиксируем раньше первой команды.
//! Только подтверждение от того же исполнителя разрешает снять блокировку.
use super::{executor::*, printers::*, runtime::Grant, *};
use crate::{VersionedId, error::check_version};
use mw_db::entity::label_printer as printer;
use mw_domain::labels::LabelProfile;
pub use mw_thermal::{
    calibrate::{Measurement, Probe},
    device::Setting,
};
use sea_orm::{ActiveModelTrait, Set};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LabelService {
    Read,
    Feed,
    Apply { profile: LabelProfile, sense: bool },
    Setting { key: Setting, value: i16 },
}

#[derive(Clone, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LabelServiceRequest {
    pub printer: VersionedId,
    pub action: LabelService,
}

#[derive(Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct LabelServiceWork {
    pub nonce: String,
    pub action: LabelService,
    pub configure: bool,
    pub sense: bool,
}

impl LabelService {
    fn check(&self, row: &printer::Model) -> Result<()> {
        if row.system_driver && !matches!(self, Self::Apply { sense: false, .. }) {
            return Err(invalid(
                "Настройте устройство и датчик в драйвере системного принтера",
            ));
        }
        match self {
            Self::Apply { profile, .. } => {
                check_printer_profile(profile, row.emulator, row.system_driver)?;
            }
            Self::Setting { key, value } => {
                if !row.pending.is_empty() {
                    return Err(invalid("Сначала завершите настройку рулона"));
                }
                key.command(*value).map_err(invalid)?;
            }
            Self::Feed if !row.pending.is_empty() => {
                return Err(invalid("Сначала завершите настройку рулона"));
            }
            _ => {}
        }
        if row.paused && !matches!(self, Self::Read) {
            return Err(invalid(unknown_status(row.system_driver)));
        }
        Ok(())
    }
}

impl Core {
    pub(super) fn servicing(&self, id: i64) -> bool {
        let now = self.now_utc().timestamp();
        self.labels.with(|m| {
            m.tickets.values().any(|t| {
                t.printer.id == id && t.expires > now && matches!(t.kind, Grant::Working(..))
            })
        })
    }

    pub async fn label_service_ticket(
        &self,
        actor: &Actor,
        input: LabelServiceRequest,
    ) -> Result<String> {
        check(&self.db, actor, MANAGE).await?;
        let row = find_printer(&self.db, input.printer.id).await?;
        check_version(ENTITY, row.id, row.version, input.printer.version)?;
        input.action.check(&row)?;
        self.labels.ticket(
            self.now_utc().timestamp(),
            actor.clone(),
            input.printer,
            Grant::Service(Box::new(input.action)),
        )
    }

    pub async fn begin_label_service(&self, key: &str, ticket: &str) -> Result<LabelServiceWork> {
        executor(&self.db, key).await?;
        let t = self.labels.consume(self.now_utc().timestamp(), ticket)?;
        let Grant::Service(action) = t.kind else {
            return Err(CoreError::Unauthenticated);
        };
        let (tx, actor) = self.label_write(&t.actor, MANAGE).await?;
        let b = executor(&tx, key).await?;
        if t.printer.id != b.printer_id {
            return Err(CoreError::Unauthenticated);
        }
        let mut row = find_printer(&tx, b.printer_id).await?;
        check_version(ENTITY, row.id, row.version, t.printer.version)?;
        action.check(&row)?;
        if self.servicing(row.id)
            || head(&tx, row.id)
                .await?
                .is_some_and(|j| matches!(j.status.as_str(), "reserved" | "sending"))
        {
            return Err(invalid("Дождитесь завершения текущей операции принтера"));
        }
        let mut profile: LabelProfile = decode(&row.profile)?;
        let mut sense = false;
        let mut configure = false;
        let change = match action.as_ref() {
            LabelService::Apply {
                profile: desired,
                sense: scan,
            } => {
                if !row.system_driver {
                    let geometry = profile.q_length != desired.q_length
                        || profile.q_gap != desired.q_gap
                        || profile.mode != desired.mode;
                    sense = (*scan || geometry || !row.pending.is_empty()) && desired.q_gap > 0;
                    configure = sense
                        || !row.pending.is_empty()
                        || mw_thermal::media_commands(&profile).map_err(invalid)?
                            != mw_thermal::media_commands(desired).map_err(invalid)?;
                }
                let changed = !row.system_driver || !row.pending.is_empty() || &profile != desired;
                profile = desired.clone();
                changed
            }
            LabelService::Setting { key, value } => {
                match key {
                    Setting::Darkness => profile.darkness = Some(*value as u8),
                    Setting::Speed => profile.speed = Some(*value as u8),
                    _ => {}
                }
                true
            }
            LabelService::Feed | LabelService::Read => false,
        };
        if change {
            cancel_waiting(
                &tx,
                row.id,
                false,
                "Настройки принтера изменились. Сверьте макет",
            )
            .await?;
            self.prune_rasters(&tx).await?;
            row = printer::ActiveModel {
                id: Set(row.id),
                pending: Set(encode(&profile)?),
                version: Set(row.version + 1),
                ..Default::default()
            }
            .update(&tx)
            .await?;
        }
        let nonce = self.labels.ticket(
            self.now_utc().timestamp(),
            actor.clone(),
            VersionedId {
                id: row.id,
                version: row.version,
            },
            Grant::Working(b.verifier, change),
        )?;
        if change || matches!(*action, LabelService::Feed) {
            self.label_audit(
                &tx,
                &actor,
                "labels.service",
                "Начато обслуживание термопринтера",
                row.id,
            )
            .await?;
        }
        tx.commit().await?;
        Ok(LabelServiceWork {
            nonce,
            action: *action,
            sense,
            configure,
        })
    }

    pub async fn finish_label_service(
        &self,
        key: &str,
        nonce: &str,
        success: bool,
    ) -> Result<LabelPrinter> {
        let tx = self.begin_write().await?;
        let b = executor(&tx, key).await?;
        let t = self.labels.consume(self.now_utc().timestamp(), nonce)?;
        let Grant::Working(verifier, change) = t.kind else {
            return Err(CoreError::Unauthenticated);
        };
        if t.printer.id != b.printer_id || b.verifier != verifier {
            return Err(CoreError::Unauthenticated);
        }
        let mut row = find_printer(&tx, b.printer_id).await?;
        check_version(ENTITY, row.id, row.version, t.printer.version)?;
        if change {
            if success {
                let actor = live_actor(&tx, owner(&t.actor)).await?;
                check(&tx, &actor, MANAGE).await?;
                row = printer::ActiveModel {
                    id: Set(row.id),
                    profile: Set(row.pending),
                    pending: Set(String::new()),
                    version: Set(row.version + 1),
                    ..Default::default()
                }
                .update(&tx)
                .await?;
            }
            self.label_audit(
                &tx,
                &t.actor,
                "labels.configured",
                if success {
                    "Настройка термопринтера подтверждена"
                } else {
                    "Настройка термопринтера не завершена"
                },
                row.id,
            )
            .await?;
        }
        tx.commit().await?;
        printer_state(&row, Some(&b), self.now_utc().timestamp())
    }

    pub async fn measure_label_photo(
        &self,
        actor: &Actor,
        printer: VersionedId,
        rotate: u16,
        photo: Vec<u8>,
    ) -> Result<Measurement> {
        check(&self.db, actor, MANAGE).await?;
        let row = find_printer(&self.db, printer.id).await?;
        check_version(ENTITY, row.id, row.version, printer.version)?;
        if photo.len() > crate::attachments::labels::MAX_BYTES {
            return Err(invalid("Фото не должно превышать 10 МиБ"));
        }
        let profile = decode(&row.profile)?;
        self.render_gate
            .run(move || {
                let image = crate::attachments::labels::decode(&photo)?.into_rgb8();
                mw_thermal::calibrate::measure(&image, &profile, rotate).map_err(invalid)
            })
            .await?
    }
}
