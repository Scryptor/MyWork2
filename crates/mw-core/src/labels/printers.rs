use super::*;
use crate::error::check_version;
use mw_db::entity::{label_binding as binding, label_printer as printer};
use mw_domain::labels::LabelProfile;
use sea_orm::{ActiveModelTrait, QueryOrder, Set};

pub(super) const ENTITY: &str = "термопринтер";
pub(super) const OFFLINE: &str = "Компьютер с принтером недоступен";
pub(super) const UNKNOWN: &str = "Результат неизвестен. Проверьте ленту";
pub(super) const HEARTBEAT_SECS: i64 = 25;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LabelPrinterEdit {
    #[serde(deserialize_with = "crate::patch::required_nullable")]
    #[schema(required = true)]
    pub id: Option<i64>,
    pub version: i64,
    pub name: String,
    pub station: String,
    pub profile: LabelProfile,
    pub shared: bool,
    pub emulator: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct LabelPrinter {
    pub id: i64,
    pub version: i64,
    pub name: String,
    pub station: String,
    pub profile: LabelProfile,
    pub shared: bool,
    pub emulator: bool,
    pub paired: bool,
    pub online: bool,
    pub pending: bool,
    pub paused: bool,
    pub status: String,
    #[schema(required = true)]
    pub last_seen_seconds: Option<i64>,
}

pub(super) async fn find_printer(db: &impl ConnectionTrait, id: i64) -> Result<printer::Model> {
    printer::Entity::find_by_id(id)
        .filter(printer::Column::Retired.eq(false))
        .one(db)
        .await?
        .ok_or_else(|| not_found(ENTITY, id))
}

pub(super) fn printer_state(
    r: &printer::Model,
    b: Option<&binding::Model>,
    now: i64,
) -> Result<LabelPrinter> {
    let age = b.map(|b| (now - b.seen_utc).max(0));
    let online =
        age.is_some_and(|secs| secs < HEARTBEAT_SECS) && b.is_some_and(|b| b.state != "offline");
    let pending = !r.pending.is_empty();
    let status = if r.paused {
        UNKNOWN
    } else if b.is_none() {
        "Требуется подключение"
    } else if !online {
        OFFLINE
    } else if pending {
        "Настройка рулона не завершена"
    } else {
        b.map_or(OFFLINE, |b| b.detail.as_str())
    };
    Ok(LabelPrinter {
        id: r.id,
        version: r.version,
        name: r.name.clone(),
        station: r.station.clone(),
        profile: decode(&r.profile)?,
        shared: r.shared,
        emulator: r.emulator,
        paired: b.is_some(),
        online,
        pending,
        paused: r.paused,
        status: status.into(),
        last_seen_seconds: age,
    })
}

pub(super) async fn cancel_waiting(
    tx: &DatabaseTransaction,
    printer: i64,
    remote_only: bool,
    reason: &str,
) -> Result<()> {
    use label_job::Column as J;
    let mut update = label_job::Entity::update_many()
        .col_expr(J::Status, Expr::value("cancelled"))
        .col_expr(J::Reason, Expr::value(reason))
        .filter(J::PrinterId.eq(printer))
        .filter(J::Status.is_in(["queued", "reserved", "blocked"]));
    if remote_only {
        update = update.filter(J::Local.eq(false));
    }
    update.exec(tx).await?;
    Ok(())
}

impl Core {
    pub async fn label_printers(&self, actor: &Actor) -> Result<Vec<LabelPrinter>> {
        check(&self.db, actor, USE).await?;
        let mut query = printer::Entity::find().filter(printer::Column::Retired.eq(false));
        // Ответственный видит и неподключённые устройства, но это не разрешение печатать.
        if !actor.permissions().contains(Permission::LabelsManage) {
            query = query.filter(printer::Column::Shared.eq(true));
        }
        let rows = query
            .order_by_asc(printer::Column::Id)
            .all(&self.db)
            .await?;
        let bindings = binding::Entity::find().all(&self.db).await?;
        let now = self.now_utc().timestamp();
        rows.iter()
            .map(|r| printer_state(r, bindings.iter().find(|b| b.printer_id == r.id), now))
            .collect()
    }

    pub async fn save_label_printer(
        &self,
        actor: &Actor,
        input: LabelPrinterEdit,
    ) -> Result<LabelPrinter> {
        let (tx, actor) = self.label_write(actor, MANAGE).await?;
        let (name, station) = (input.name.trim(), input.station.trim());
        if [name, station]
            .iter()
            .any(|s| s.is_empty() || s.chars().count() > 80 || s.contains(char::is_control))
        {
            return Err(invalid(
                "Укажите название принтера и рабочее место до 80 знаков",
            ));
        }
        input.profile.dimensions().map_err(invalid)?;
        if !input.emulator && input.profile.dpi != 300 {
            return Err(invalid("Для GoDEX GE330 требуется 300 dpi"));
        }
        let profile = encode(&input.profile)?;
        let model = if let Some(id) = input.id {
            let row = find_printer(&tx, id).await?;
            if row.emulator != input.emulator || row.profile != profile {
                return Err(invalid(
                    "Для смены рулона откройте настройку подключённого принтера",
                ));
            }
            if row.name == name && row.station == station && row.shared == input.shared {
                let b = binding::Entity::find_by_id(id).one(&tx).await?;
                tx.commit().await?;
                return printer_state(&row, b.as_ref(), self.now_utc().timestamp());
            }
            check_version(ENTITY, id, row.version, input.version)?;
            if row.shared && !input.shared {
                cancel_waiting(&tx, id, true, "Общий доступ отключён").await?;
                self.prune_rasters(&tx).await?;
            }
            printer::ActiveModel {
                id: Set(id),
                name: Set(name.into()),
                station: Set(station.into()),
                shared: Set(input.shared),
                version: Set(row.version + 1),
                ..Default::default()
            }
            .update(&tx)
            .await?
        } else {
            if input.version != 0 {
                return Err(invalid("У нового принтера не должно быть версии"));
            }
            printer::ActiveModel {
                name: Set(name.into()),
                station: Set(station.into()),
                shared: Set(input.shared),
                emulator: Set(input.emulator),
                paused: Set(false),
                retired: Set(false),
                pending: Set(if input.emulator {
                    String::new()
                } else {
                    profile.clone()
                }),
                profile: Set(profile),
                version: Set(1),
                ..Default::default()
            }
            .insert(&tx)
            .await?
        };
        let b = binding::Entity::find_by_id(model.id).one(&tx).await?;
        self.label_audit(
            &tx,
            &actor,
            "labels.printer",
            if model.shared {
                "Принтер доступен другим рабочим местам"
            } else {
                "Принтер доступен на своём рабочем месте"
            },
            model.id,
        )
        .await?;
        tx.commit().await?;
        printer_state(&model, b.as_ref(), self.now_utc().timestamp())
    }

    pub async fn delete_label_printer(&self, actor: &Actor, id: i64, version: i64) -> Result<()> {
        let (tx, actor) = self.label_write(actor, MANAGE).await?;
        let row = find_printer(&tx, id).await?;
        check_version(ENTITY, id, row.version, version)?;
        if label_job::Entity::find()
            .filter(label_job::Column::PrinterId.eq(id))
            .filter(label_job::Column::Status.eq("sending"))
            .one(&tx)
            .await?
            .is_some()
        {
            return Err(invalid("Дождитесь окончания отправки"));
        }
        cancel_waiting(&tx, id, false, "Принтер отключён").await?;
        self.prune_rasters(&tx).await?;
        binding::Entity::delete_by_id(id).exec(&tx).await?;
        printer::ActiveModel {
            id: Set(id),
            retired: Set(true),
            shared: Set(false),
            version: Set(row.version + 1),
            ..Default::default()
        }
        .update(&tx)
        .await?;
        self.label_audit(
            &tx,
            &actor,
            "labels.printer_deleted",
            "Принтер отключён",
            id,
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }
}
