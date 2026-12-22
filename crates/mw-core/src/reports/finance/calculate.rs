//! Один отрезок на фактическую смену правил. Убытки и расходы всех точек
//! сначала складываются внутри отрезка, затем к результату применяются доли.
use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use mw_db::entity::{
    cash_entry::{self as entry, Column as C},
    dictionary_item as item, stock_operation as stock,
};
use mw_domain::{
    cash::CashKind, dictionary::DictionaryKind, money::Money, permission::Permission,
    report::share_amount,
};
use sea_orm::{
    ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter, QuerySelect, QueryTrait,
};

use super::{
    FinanceChange, FinanceCost, FinanceHistory, FinanceMode, FinancePayout, FinancePeriod,
    FinanceRule, OrderFinance, history::allowed_category,
};
use crate::{
    Actor, CoreError, ReportFilter,
    reports::orders::{ReportOrderRow, add, sub},
};

/// Дата отмены не ограничена периодом. Исключается сама отменённая запись.
async fn cash_costs(
    tx: &DatabaseTransaction,
    f: &ReportFilter,
) -> Result<Vec<(NaiveDate, String, i64)>, CoreError> {
    let cancelled = entry::Entity::find()
        .select_only()
        .column(C::RelatedId)
        .filter(C::Kind.eq(CashKind::Reverse.as_str()))
        .filter(C::RelatedId.is_not_null())
        .into_query();
    let purchases = stock::Entity::find()
        .select_only()
        .column(stock::Column::CashEntryId)
        .filter(stock::Column::CashEntryId.is_not_null())
        .into_query();
    let mut query = entry::Entity::find()
        .select_only()
        .columns([C::Day, C::Category, C::Amount])
        .filter(C::Kind.eq(CashKind::Expense.as_str()))
        .filter(C::Id.not_in_subquery(cancelled))
        .filter(C::Id.not_in_subquery(purchases));
    if let Some(from) = f.from {
        query = query.filter(C::Day.gte(from));
    }
    if let Some(to) = f.to {
        query = query.filter(C::Day.lte(to));
    }
    if let Some(id) = f.service_point_id {
        query = query.filter(C::PointId.eq(id));
    }
    Ok(query.into_tuple().all(tx).await?)
}

#[derive(Default)]
struct Slice<'a> {
    rule: Option<&'a FinanceRule>,
    result: FinancePeriod,
    costs: BTreeMap<String, Money>,
    masters: BTreeMap<(Option<i64>, String), FinancePayout>,
    has_orders: bool,
}

impl Slice<'_> {
    fn order(&mut self, row: &ReportOrderRow) -> Result<(), CoreError> {
        self.has_orders = true;
        self.result.profit = add(self.result.profit, row.profit)?;
        if self.result.mode == FinanceMode::Orders
            && let Some(rate) = row.master_percent
        {
            let key = (
                row.master_user_id,
                if row.master_user_id.is_some() {
                    String::new()
                } else {
                    row.master_key.clone()
                },
            );
            let bps = Some(u16::from(rate) * 100);
            let payout = self.masters.entry(key).or_insert_with(|| FinancePayout {
                name: row.master.clone(),
                bps,
                amount: Money::ZERO,
            });
            if payout.bps != bps {
                payout.bps = None;
            }
            payout.amount = add(payout.amount, row.master_pay)?;
        }
        Ok(())
    }

    fn finish(self) -> Result<FinancePeriod, CoreError> {
        let mut result = self.result;
        for (category, amount) in self.costs {
            let included = self
                .rule
                .is_some_and(|r| r.categories.binary_search(&category).is_ok());
            if included {
                result.expenses = add(result.expenses, amount)?;
            }
            result.costs.push(FinanceCost {
                category,
                amount,
                included,
            });
        }
        for r in &result.reserves {
            result.expenses = add(result.expenses, r.amount)?;
        }
        result.after_expenses = sub(result.profit, result.expenses)?;
        if let Some(rule) = self.rule
            && rule.mode == FinanceMode::Shares
        {
            let mut start = 0;
            for participant in &rule.participants {
                let end = start + participant.bps;
                let amount = share_amount(result.after_expenses, start, end);
                result.payouts.push(FinancePayout {
                    name: participant.name.clone(),
                    bps: Some(participant.bps),
                    amount,
                });
                start = end;
            }
        } else {
            result.payouts = self.masters.into_values().collect();
        }
        for p in &result.payouts {
            result.paid = add(result.paid, p.amount)?;
        }
        result.workshop = sub(result.after_expenses, result.paid)?;
        Ok(result)
    }
}

fn slices<'a>(f: &ReportFilter, history: &'a FinanceHistory) -> Vec<Slice<'a>> {
    let mut parts = vec![Slice::default()];
    parts[0].result.from = f.from;
    parts[0].result.to = f.to;
    for rule in &history.rules {
        if f.to.is_some_and(|to| rule.start > to) {
            break;
        }
        let Some(last) = parts.last_mut() else { break };
        let same = last.rule.map_or_else(
            || rule.mode == FinanceMode::Orders && rule.categories.is_empty(),
            |prev| {
                prev.mode == rule.mode
                    && prev.categories == rule.categories
                    && (rule.mode == FinanceMode::Orders || prev.participants == rule.participants)
            },
        );
        if same {
            continue;
        }
        if f.from.is_some_and(|d| rule.start <= d) {
            last.rule = Some(rule);
            last.result.mode = rule.mode;
        } else {
            last.result.to = rule.start.pred_opt();
            parts.push(Slice {
                rule: Some(rule),
                result: FinancePeriod {
                    from: Some(rule.start),
                    to: f.to,
                    mode: rule.mode,
                    ..Default::default()
                },
                ..Default::default()
            });
        }
    }
    parts
}

fn segment<'a, 'b>(parts: &'b mut [Slice<'a>], day: Option<NaiveDate>) -> &'b mut Slice<'a> {
    let pos = parts.partition_point(|p| p.result.from <= day);
    &mut parts[pos.saturating_sub(1)]
}

pub(in crate::reports) async fn finance(
    tx: &DatabaseTransaction,
    actor: &Actor,
    f: &ReportFilter,
    orders: &[ReportOrderRow],
    today: NaiveDate,
    preview: Option<FinanceChange>,
) -> Result<Option<OrderFinance>, CoreError> {
    if !actor.permissions().contains(Permission::CashView)
        || f.master_user_id.is_some()
        || [&f.brand, &f.source, &f.device_type]
            .iter()
            .any(|value| value.as_ref().is_some_and(|v| !v.trim().is_empty()))
    {
        return Ok(None);
    }
    let mut history = FinanceHistory::load(tx).await?;
    if let Some(change) = preview {
        history = history.changed(tx, change.history).await?;
    }
    let edit = actor.permissions().contains(Permission::SettingsManage);
    let mut categories = BTreeSet::new();
    if edit {
        let names = item::Entity::find()
            .select_only()
            .column(item::Column::Value)
            .filter(item::Column::Kind.eq(DictionaryKind::CashExpense.as_str()))
            .filter(item::Column::Archived.eq(false))
            .into_tuple::<String>()
            .all(tx)
            .await?;
        categories.extend(names.into_iter().filter(|name| allowed_category(name)));
        for rule in &history.rules {
            categories.extend(rule.categories.iter().cloned());
        }
    }
    let mut parts = slices(f, &history);
    for o in orders {
        segment(&mut parts, o.issued_at.map(|d| d.date())).order(o)?;
    }
    for (day, name, amount) in cash_costs(tx, f).await? {
        if !allowed_category(&name) {
            continue;
        }
        if edit {
            categories.insert(name.clone());
        }
        let cost = segment(&mut parts, Some(day))
            .costs
            .entry(name)
            .or_default();
        *cost = sub(*cost, Money::from_kopecks(amount))?;
    }
    for r in &history.reserves {
        if f.from.is_none_or(|d| d <= r.day)
            && f.to.is_none_or(|d| d >= r.day)
            && f.service_point_id.is_none_or(|id| id == r.point_id)
        {
            segment(&mut parts, Some(r.day))
                .result
                .reserves
                .push(r.clone());
        }
    }
    let mut result = OrderFinance::default();
    let anchor = f.to.unwrap_or(today).max(f.from.unwrap_or(NaiveDate::MIN));
    for part in parts {
        // При открытой границе показываем данные и действующее правило.
        // Остальные пустые отрезки не должны менять режим сводки.
        if (f.from.is_none() || f.to.is_none())
            && (part.result.from.is_some_and(|d| d > anchor)
                || part.result.to.is_some_and(|d| d < anchor))
            && !part.has_orders
            && part.costs.is_empty()
            && part.result.reserves.is_empty()
        {
            continue;
        }
        let period = part.finish()?;
        result.expenses = add(result.expenses, period.expenses)?;
        result.paid = add(result.paid, period.paid)?;
        result.workshop = add(result.workshop, period.workshop)?;
        result.periods.push(period);
    }
    result.categories = categories.into_iter().collect();
    result.history = edit.then_some(history);
    Ok(Some(result))
}
