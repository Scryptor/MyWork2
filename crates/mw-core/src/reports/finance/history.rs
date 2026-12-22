//! Расписание способов расчёта всей мастерской и разовые резервы.
use std::collections::BTreeSet;

use chrono::{Datelike, NaiveDate};
use mw_db::entity::{service_point, setting};
use mw_domain::{
    payment::amount_in_range, permission::Permission, search::normalize_search,
    validation::FieldError,
};
use sea_orm::{DatabaseTransaction, EntityTrait};
use serde_json::json;

use super::{FinanceChange, FinanceHistory, FinanceMode};
use crate::{Actor, Core, CoreError, NewAuditEntry, error::check_version, settings, write_audit};

const KEY: &str = "order_finance";

pub(in crate::reports) fn require_edit(actor: &Actor) -> Result<(), CoreError> {
    actor.require(Permission::ReportsView)?;
    actor.require(Permission::CashView)?;
    actor.require(Permission::SettingsManage)
}

fn invalid(field: &str, message: &'static str) -> CoreError {
    CoreError::Validation(vec![FieldError::with_message(field, "invalid", message)])
}

pub(super) fn allowed_category(name: &str) -> bool {
    !matches!(
        normalize_search(name).as_str(),
        "" | "зарплата" | "закупка запчастей"
    )
}

fn label(name: &mut String) -> Result<String, CoreError> {
    *name = name.trim().to_owned();
    let key = normalize_search(name);
    if key.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
        return Err(invalid("name", "Укажите имя или название до 100 знаков"));
    }
    Ok(key)
}

fn date(day: NaiveDate) -> Result<(), CoreError> {
    if !(1..=9999).contains(&day.year()) {
        return Err(invalid("day", "Проверьте дату расчёта"));
    }
    Ok(())
}

impl FinanceHistory {
    pub(super) async fn load(tx: &DatabaseTransaction) -> Result<Self, CoreError> {
        match setting::Entity::find_by_id(KEY).one(tx).await? {
            None => Ok(Self::default()),
            Some(row) => serde_json::from_str(&row.value).map_err(|_| {
                CoreError::Internal("Не удалось прочитать параметры расчёта мастерской".into())
            }),
        }
    }

    fn normalize(&mut self) -> Result<(), CoreError> {
        self.rules.sort_by_key(|r| r.start);
        let mut last = None;
        for r in &mut self.rules {
            date(r.start)?;
            if last == Some(r.start) {
                return Err(invalid(
                    "start",
                    "На одну дату можно сохранить одно правило",
                ));
            }
            last = Some(r.start);
            r.categories.sort();
            r.categories.dedup();
            for category in &r.categories {
                if !allowed_category(category) || category.chars().count() > 500 {
                    return Err(invalid(
                        "categories",
                        "Проверьте статьи расходов. Зарплата и закупка запчастей исключены",
                    ));
                }
            }
            if r.mode == FinanceMode::Shares && r.participants.is_empty() {
                return Err(invalid("participants", "Добавьте участника распределения"));
            }
            let mut names = BTreeSet::new();
            let mut total = 0_u16;
            for participant in &mut r.participants {
                if !names.insert(label(&mut participant.name)?) {
                    return Err(invalid("participants", "Участники не должны повторяться"));
                }
                total = total.saturating_add(participant.bps);
                if total > 10_000 {
                    return Err(invalid("bps", "Сумма долей не может превышать 100 %"));
                }
            }
        }
        let mut keys = BTreeSet::new();
        for r in &mut self.reserves {
            date(r.day)?;
            if !amount_in_range(r.amount) {
                return Err(invalid(
                    "amount",
                    "Проверьте сумму резерва. Она должна быть больше нуля",
                ));
            }
            if !keys.insert((r.day, r.point_id, label(&mut r.name)?)) {
                return Err(invalid(
                    "reserves",
                    "Резерв с таким названием уже есть на эту дату в этой точке",
                ));
            }
        }
        self.reserves
            .sort_by(|a, b| (a.day, a.point_id, &a.name).cmp(&(b.day, b.point_id, &b.name)));
        Ok(())
    }

    fn changes_past(&self, other: &Self, today: NaiveDate) -> bool {
        self.rules
            .iter()
            .filter(|r| r.start < today)
            .ne(other.rules.iter().filter(|r| r.start < today))
            || self
                .reserves
                .iter()
                .filter(|r| r.day < today)
                .ne(other.reserves.iter().filter(|r| r.day < today))
    }

    /// Пропускаем повтор уже принятой команды до проверки версии.
    pub(super) async fn changed(
        &self,
        tx: &DatabaseTransaction,
        mut next: Self,
    ) -> Result<Self, CoreError> {
        next.normalize()?;
        if self.rules == next.rules && self.reserves == next.reserves {
            return Ok(self.clone());
        }
        check_version("расчёт мастерской", 0, self.version, next.version)?;
        if !next.reserves.is_empty() {
            let ids: BTreeSet<_> = service_point::Entity::find()
                .all(tx)
                .await?
                .into_iter()
                .map(|p| p.id)
                .collect();
            if next
                .reserves
                .iter()
                .any(|r| r.point_id != 0 && !ids.contains(&r.point_id))
            {
                return Err(invalid("point_id", "Не удалось найти точку резерва"));
            }
        }
        Ok(next)
    }
}

impl Core {
    pub async fn save_order_finance(
        &self,
        actor: &Actor,
        change: FinanceChange,
    ) -> Result<FinanceHistory, CoreError> {
        require_edit(actor)?;
        let (tx, current) = self.begin_write_as(actor).await?;
        require_edit(&current)?;
        let history = FinanceHistory::load(&tx).await?;
        let mut next = history.changed(&tx, change.history).await?;
        if next == history {
            tx.commit().await?;
            return Ok(history);
        }
        let now = self.now();
        if !change.confirm_past && next.changes_past(&history, now.date()) {
            return Err(invalid(
                "confirm_past",
                "Подтвердите пересчёт за прошедшие дни",
            ));
        }
        next.version += 1;
        settings::put(&tx, KEY, &json!(next)).await?;
        write_audit(
            &tx,
            now,
            &current,
            NewAuditEntry {
                action: "order_finance.changed",
                order_id: None,
                client_id: None,
                stock_item_id: None,
                summary: "Изменён расчёт итогов мастерской".into(),
                details: Some(json!({"version":next.version})),
            },
        )
        .await?;
        tx.commit().await?;
        self.order_updates.send_replace(());
        Ok(next)
    }
}
