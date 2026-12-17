//! Истории ставок. Старый ключ master_percent остаётся исходной ставкой мастерской.
use std::collections::{HashMap, HashSet};

use chrono::{NaiveDateTime, Timelike};
use mw_db::entity::{order, order_rate_source, setting, status, user};
use mw_domain::permission::Permission;
use mw_domain::status::StatusKind;
use mw_domain::validation::FieldError;
use sea_orm::sea_query::{Expr, Query};
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DatabaseTransaction, EntityTrait, QueryFilter,
    QuerySelect, Set,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    Actor, AppSettings, Core, CoreError, NewAuditEntry, core::read_snapshot, settings, write_audit,
};

pub(crate) const GENERAL: &str = "master_rates";

fn key(master_user_id: Option<i64>) -> String {
    master_user_id.map_or_else(|| GENERAL.to_owned(), |id| format!("{GENERAL}:{id}"))
}

/// Ставка с указанной секунды включительно.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct MasterRate {
    pub effective_at: NaiveDateTime,
    /// Личный процент или возврат к общей ставке (null).
    #[schema(required = true)]
    pub percent: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct MasterRateHistory {
    #[schema(required = true)]
    pub master_user_id: Option<i64>,
    /// Местное время мастерской.
    pub now: NaiveDateTime,
    /// Общая ставка до начала истории.
    pub initial_percent: u8,
    /// Общая ставка сейчас.
    pub general_percent: u8,
    /// Действующий процент с учётом возврата к общей ставке.
    pub current_percent: u8,
    /// Начало действия текущей ставки. Для исходной без изменений — null.
    #[schema(required = true)]
    pub effective_at: Option<NaiveDateTime>,
    pub version: i64,
    /// История одной ставки, включая будущие изменения, в порядке начала действия.
    pub rates: Vec<MasterRate>,
}

/// Назначение, исправление или удаление записи с указанным временем.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MasterRateChange {
    pub version: i64,
    /// Время мастерской с точностью до целой секунды. null — сейчас. Для удаления укажите время.
    #[serde(deserialize_with = "crate::patch::required_nullable")]
    #[schema(
        required = true,
        pattern = r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.0{1,9})?$"
    )]
    pub effective_at: Option<NaiveDateTime>,
    /// От 0 до 100. null — вернуть общую ставку мастеру или удалить запись при delete.
    #[serde(deserialize_with = "crate::patch::required_nullable")]
    #[schema(required = true, maximum = 100)]
    pub percent: Option<u8>,
    #[serde(default)]
    #[schema(default = false)]
    pub delete: bool,
    #[serde(default)]
    #[schema(default = false)]
    pub confirm_past: bool,
}

fn invalid(field: &'static str, code: &'static str) -> CoreError {
    CoreError::Validation(vec![FieldError::new(field, code)])
}

impl MasterRateChange {
    fn validate(&self, personal: bool) -> Result<(), CoreError> {
        if self.delete && self.effective_at.is_none() {
            return Err(invalid("effective_at", "required"));
        }
        if self.effective_at.is_some_and(|at| at.nanosecond() != 0) {
            return Err(invalid("effective_at", "invalid"));
        }
        if self.delete && self.percent.is_some() {
            return Err(invalid("percent", "invalid"));
        }
        if !self.delete && !personal && self.percent.is_none() {
            return Err(invalid("percent", "required"));
        }
        if self.percent.is_some_and(|p| p > 100) {
            return Err(invalid("percent", "out_of_range"));
        }
        Ok(())
    }
}

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Schedule {
    version: i64,
    rates: Vec<MasterRate>,
}

impl Schedule {
    fn parse(value: &str) -> Result<Self, CoreError> {
        serde_json::from_str(value)
            .map_err(|_| CoreError::Internal("Не удалось прочитать историю ставок".into()))
    }

    pub(crate) async fn load(
        conn: &impl ConnectionTrait,
        id: Option<i64>,
    ) -> Result<Self, CoreError> {
        match setting::Entity::find_by_id(key(id)).one(conn).await? {
            Some(row) => Self::parse(&row.value),
            None => Ok(Self::default()),
        }
    }

    fn at(&self, at: NaiveDateTime) -> Option<&MasterRate> {
        let end = self.rates.partition_point(|r| r.effective_at <= at);
        self.rates[..end].last()
    }

    pub(crate) fn percent(&self, at: NaiveDateTime, initial: u8) -> u8 {
        self.at(at).and_then(|r| r.percent).unwrap_or(initial)
    }

    /// Одна запись на секунду. При повторном запросе с «сейчас» не создаём
    /// новую запись, даже если с первого запроса прошла секунда.
    fn apply(
        &mut self,
        id: Option<i64>,
        initial: u8,
        now: NaiveDateTime,
        change: &MasterRateChange,
    ) -> Result<bool, CoreError> {
        let at = change.effective_at.unwrap_or(now);
        let current = self
            .at(now)
            .and_then(|r| r.percent)
            .or(id.is_none().then_some(initial));
        if change.effective_at.is_none() && current == change.percent {
            return Ok(false);
        }
        let position = self.rates.binary_search_by_key(&at, |r| r.effective_at);
        let previous = position.ok().map(|i| self.rates[i].percent);
        if previous == (!change.delete).then_some(change.percent) {
            return Ok(false);
        }
        if change.version != self.version {
            return Err(CoreError::Conflict {
                entity: "ставка мастера",
                id: id.unwrap_or(0),
                current_version: self.version,
            });
        }
        if at < now && !change.confirm_past {
            return Err(CoreError::Validation(vec![FieldError::with_message(
                "confirm_past",
                "required",
                "Подтвердите пересчёт отчётов за прошлое время",
            )]));
        }
        match position {
            Ok(i) if change.delete => {
                self.rates.remove(i);
            }
            Ok(i) => self.rates[i].percent = change.percent,
            Err(i) => self.rates.insert(
                i,
                MasterRate {
                    effective_at: at,
                    percent: change.percent,
                },
            ),
        }
        self.version += 1;
        Ok(true)
    }

    async fn save(
        &self,
        tx: &DatabaseTransaction,
        id: Option<i64>,
        initial: u8,
    ) -> Result<(), CoreError> {
        // Если мастерская использовала умолчание, закрепляем и его.
        if self.version == 1
            && setting::Entity::find_by_id("master_percent")
                .one(tx)
                .await?
                .is_none()
        {
            settings::put(tx, "master_percent", &json!(initial)).await?;
        }
        settings::put(tx, &key(id), &json!(self)).await
    }

    /// Старая команда настроек уже проверила права и запишет общий журнал правки.
    pub(crate) async fn set_general(
        &mut self,
        tx: &DatabaseTransaction,
        initial: u8,
        now: NaiveDateTime,
        percent: u8,
    ) -> Result<(), CoreError> {
        let change = MasterRateChange {
            version: self.version,
            effective_at: None,
            percent: Some(percent),
            delete: false,
            confirm_past: false,
        };
        if self.apply(None, initial, now, &change)? {
            self.save(tx, None, initial).await?;
        }
        Ok(())
    }
}

fn require_access(actor: &Actor, id: Option<i64>) -> Result<(), CoreError> {
    actor.require(Permission::SettingsManage)?;
    if id.is_some() {
        actor.require(Permission::UsersManage)?;
    }
    Ok(())
}

struct History {
    base: AppSettings,
    general: Schedule,
    personal: Option<(i64, Schedule)>,
}

impl History {
    async fn load(tx: &DatabaseTransaction, id: Option<i64>) -> Result<Self, CoreError> {
        let personal = if let Some(id) = id {
            user::Entity::find_by_id(id)
                .filter(user::Column::IsMaster.eq(true))
                .one(tx)
                .await?
                .ok_or(CoreError::NotFound {
                    entity: "мастер",
                    id,
                })?;
            Some((id, Schedule::load(tx, Some(id)).await?))
        } else {
            None
        };
        Ok(Self {
            base: settings::load(tx).await?,
            general: Schedule::load(tx, None).await?,
            personal,
        })
    }

    fn response(self, now: NaiveDateTime) -> MasterRateHistory {
        let initial_percent = self.base.master_percent;
        let general = self.general.at(now);
        let general_percent = general.and_then(|r| r.percent).unwrap_or(initial_percent);
        let personal = self.personal.as_ref().and_then(|(_, s)| s.at(now));
        let current_percent = personal.and_then(|r| r.percent).unwrap_or(general_percent);
        let effective_at = match personal {
            Some(r) if r.percent.is_some() => Some(r.effective_at),
            _ => personal
                .map(|r| r.effective_at)
                .max(general.map(|r| r.effective_at)),
        };
        let master_user_id = self.personal.as_ref().map(|(id, _)| *id);
        let selected = self.personal.map_or(self.general, |(_, s)| s);
        MasterRateHistory {
            master_user_id,
            now,
            initial_percent,
            general_percent,
            current_percent,
            effective_at,
            version: selected.version,
            rates: selected.rates,
        }
    }
}

impl Core {
    pub async fn master_rates(
        &self,
        actor: &Actor,
        master_user_id: Option<i64>,
    ) -> Result<MasterRateHistory, CoreError> {
        require_access(actor, master_user_id)?;
        let tx = read_snapshot(&self.db).await?;
        let history = History::load(&tx, master_user_id).await?;
        let now = Self::in_timezone(self.now_utc(), &history.base.timezone);
        tx.commit().await?;
        Ok(history.response(now))
    }

    pub async fn change_master_rate(
        &self,
        actor: &Actor,
        master_user_id: Option<i64>,
        change: MasterRateChange,
    ) -> Result<MasterRateHistory, CoreError> {
        require_access(actor, master_user_id)?;
        change.validate(master_user_id.is_some())?;
        let tx = self.begin_write().await?;
        let mut history = History::load(&tx, master_user_id).await?;
        let now = Self::in_timezone(self.now_utc(), &history.base.timezone);
        let initial = history.base.master_percent;
        let selected = history
            .personal
            .as_mut()
            .map_or(&mut history.general, |(_, s)| s);
        if !selected.apply(master_user_id, initial, now, &change)? {
            return Ok(history.response(now));
        }
        selected.save(&tx, master_user_id, initial).await?;
        let at = change.effective_at.unwrap_or(now);
        let target = master_user_id.map_or_else(
            || "Общая ставка".to_owned(),
            |id| format!("Ставка мастера №{id}"),
        );
        let action = if change.delete {
            "запись удалена".to_owned()
        } else {
            change
                .percent
                .map_or_else(|| "возврат к общей ставке".to_owned(), |p| format!("{p} %"))
        };
        write_audit(
            &tx,
            now,
            actor,
            NewAuditEntry {
                action: "master_rate.changed",
                order_id: None,
                client_id: None,
                stock_item_id: None,
                summary: format!("{target} с {} — {action}", at.format("%d.%m.%Y %H:%M:%S")),
                details: Some(json!({
                    "master_user_id": master_user_id,
                    "effective_at": at,
                    "percent": change.percent,
                    "delete": change.delete,
                    "version": selected.version
                })),
            },
        )
        .await?;
        let reload = master_user_id.is_none().then(|| history.base.clone());
        self.commit_with_settings(tx, reload).await?;
        self.order_updates.send_replace(());
        Ok(history.response(now))
    }
}

const ARCHIVE: &str = "master_rates:archive:";

/// До замены мастера в заказах переносим историю на ключ, не зависящий от номера
/// сотрудника. Пустая история продолжает следовать за общей ставкой мастерской.
pub(crate) async fn archive_issues(
    tx: &DatabaseTransaction,
    ids: &HashSet<i64>,
    target: i64,
    name: &str,
) -> Result<(), CoreError> {
    use order::Column as O;
    let archives: HashMap<_, _> = ids
        .iter()
        .map(|&id| (id, format!("{ARCHIVE}{}", uuid::Uuid::new_v4())))
        .collect();
    let before_buyout = crate::orders::merge_buyout_masters(tx, &archives, target, name).await?;
    // Включаем удалённые выдачи и старые выдачи без даты. Архив предыдущего
    // объединения остаётся источником даже после повторного переноса.
    let issued = Query::select()
        .column(status::Column::Id)
        .from(status::Entity)
        .and_where(status::Column::Kind.eq(StatusKind::Issued.as_str()))
        .to_owned();
    let linked = Query::select()
        .column(order_rate_source::Column::OrderId)
        .from(order_rate_source::Entity)
        .to_owned();
    let orders = order::Entity::find()
        .select_only()
        .columns([O::MasterUserId, O::Id])
        .filter(O::MasterUserId.is_in(ids.iter().copied()))
        .filter(O::StatusId.in_subquery(issued))
        .filter(O::Id.not_in_subquery(linked))
        .into_tuple::<(i64, i64)>()
        .all(tx)
        .await?;
    let mut by_master: HashMap<i64, Vec<i64>> = HashMap::new();
    for (master, order) in orders {
        by_master.entry(master).or_default().push(order);
    }
    for (id, archive) in archives {
        let moved = setting::Entity::update_many()
            .col_expr(setting::Column::Key, Expr::value(archive.clone()))
            .filter(setting::Column::Key.eq(key(Some(id))))
            .exec(tx)
            .await?;
        if moved.rows_affected == 0 && (by_master.contains_key(&id) || before_buyout.contains(&id))
        {
            settings::put(tx, &archive, &json!(Schedule::default())).await?;
        }
        let Some(orders) = by_master.get(&id) else {
            continue;
        };
        for chunk in orders.chunks(crate::sql::ID_CHUNK) {
            order_rate_source::Entity::insert_many(chunk.iter().map(|order_id| {
                order_rate_source::ActiveModel {
                    order_id: Set(*order_id),
                    rate_key: Set(archive.clone()),
                }
            }))
            .exec_without_returning(tx)
            .await?;
        }
    }
    Ok(())
}

pub(crate) async fn clear_source(tx: &DatabaseTransaction, order_id: i64) -> Result<(), CoreError> {
    order_rate_source::Entity::delete_by_id(order_id)
        .exec(tx)
        .await?;
    Ok(())
}

/// Один набор историй на весь отчёт.
pub(crate) struct ReportRates {
    initial: u8,
    general: Schedule,
    personal: HashMap<i64, Schedule>,
    archived: HashMap<String, Schedule>,
}

impl ReportRates {
    pub(crate) async fn load(tx: &DatabaseTransaction) -> Result<Self, CoreError> {
        let rows = setting::Entity::find()
            .filter(
                Condition::any()
                    .add(setting::Column::Key.eq("master_percent"))
                    .add(setting::Column::Key.starts_with(GENERAL)),
            )
            .all(tx)
            .await?;
        let mut rates = Self {
            initial: AppSettings::default().master_percent,
            general: Schedule::default(),
            personal: HashMap::new(),
            archived: HashMap::new(),
        };
        for row in rows {
            match row.key.as_str() {
                "master_percent" => {
                    rates.initial = serde_json::from_str(&row.value).unwrap_or(rates.initial)
                }
                GENERAL => rates.general = Schedule::parse(&row.value)?,
                s if s.starts_with(ARCHIVE) => {
                    rates.archived.insert(row.key, Schedule::parse(&row.value)?);
                }
                _ => {
                    if let Some(id) = row
                        .key
                        .strip_prefix("master_rates:")
                        .and_then(|s| s.parse().ok())
                    {
                        rates.personal.insert(id, Schedule::parse(&row.value)?);
                    }
                }
            }
        }
        Ok(rates)
    }

    pub(crate) fn percent(
        &self,
        master_user_id: Option<i64>,
        issued_at: Option<NaiveDateTime>,
        rate_key: Option<&str>,
    ) -> u8 {
        let Some(at) = issued_at else {
            return self.initial;
        };
        let personal = match rate_key {
            Some(key) => self.archived.get(key),
            None => master_user_id.and_then(|id| self.personal.get(&id)),
        };
        personal
            .and_then(|s| s.at(at))
            .and_then(|r| r.percent)
            .unwrap_or_else(|| self.general.percent(at, self.initial))
    }
}
