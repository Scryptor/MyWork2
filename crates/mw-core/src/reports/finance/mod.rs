//! Расчёт мастерской над отчётом по выдачам. Нет операций с деньгами.
mod calculate;
mod history;

use chrono::NaiveDate;
use mw_domain::money::Money;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use utoipa::ToSchema;

pub(super) use calculate::finance;
pub(super) use history::require_edit;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FinanceMode {
    #[default]
    Orders,
    Shares,
}

/// Имя сохраняется вместе с долей и не зависит от переименования сотрудника.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FinanceParticipant {
    pub name: String,
    /// Сотые доли процента, 4000 соответствует 40 %.
    #[schema(maximum = 10000)]
    pub bps: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FinanceRule {
    /// День начала включительно, по календарю мастерской.
    pub start: NaiveDate,
    pub mode: FinanceMode,
    pub categories: Vec<String>,
    pub participants: Vec<FinanceParticipant>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FinanceReserve {
    pub day: NaiveDate,
    /// 0 — общая касса без точки.
    pub point_id: i64,
    pub name: String,
    pub amount: Money,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FinanceHistory {
    pub version: i64,
    pub rules: Vec<FinanceRule>,
    pub reserves: Vec<FinanceReserve>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FinanceChange {
    pub history: FinanceHistory,
    #[serde(default)]
    #[schema(default = false)]
    pub confirm_past: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
pub struct FinanceCost {
    pub category: String,
    pub amount: Money,
    pub included: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
pub struct FinancePayout {
    pub name: String,
    /// В режиме «По заказам» ставка может меняться внутри периода.
    #[schema(required = true)]
    pub bps: Option<u16>,
    pub amount: Money,
}

/// Суммы одного отрезка действия правила внутри выбранного периода.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
pub struct FinancePeriod {
    #[schema(required = true)]
    pub from: Option<NaiveDate>,
    #[schema(required = true)]
    pub to: Option<NaiveDate>,
    pub mode: FinanceMode,
    pub profit: Money,
    pub costs: Vec<FinanceCost>,
    pub reserves: Vec<FinanceReserve>,
    pub expenses: Money,
    /// Прибыль после выбранных расходов и резервов, до начислений.
    pub after_expenses: Money,
    pub payouts: Vec<FinancePayout>,
    pub paid: Money,
    pub workshop: Money,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
pub struct OrderFinance {
    pub periods: Vec<FinancePeriod>,
    pub expenses: Money,
    pub paid: Money,
    pub workshop: Money,
    /// Доступные названия для редактора. Архивные сохраняются в отчётах за прежние периоды.
    pub categories: Vec<String>,
    /// Полная история настроек доступна только редактору.
    #[schema(required = true)]
    pub history: Option<FinanceHistory>,
}
