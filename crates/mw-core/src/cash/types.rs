//! Публичные типы кассы. Сервер отличает ручной ввод от операций по платежам.
use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use mw_domain::{cash::CashKind, money::Money, payment::PaymentMethod};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use utoipa::ToSchema;

#[derive(
    Debug, Default, Clone, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema, utoipa::IntoParams,
)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct CashFilter {
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    /// Без фильтра — сеть, 0 — касса без привязки к точке.
    pub point_id: Option<i64>,
    /// Пустая строка отбирает записи без статьи. Отсутствие параметра снимает фильтр.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub category: Option<String>,
    /// Пустая строка отбирает записи без сотрудника.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    pub employee: Option<String>,
    /// cash, card, transfer либо unknown.
    pub method: Option<String>,
    pub kind: Option<CashKind>,
    pub search: Option<String>,
    pub limit: Option<u64>,
    pub offset: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema, utoipa::IntoParams)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct CashOpeningQuery {
    pub day: NaiveDate,
    /// Без фильтра — сеть, 0 — касса без привязки к точке.
    #[param(minimum = 0)]
    pub point_id: Option<i64>,
    #[param(minimum = 1, maximum = 500)]
    pub limit: Option<u64>,
    #[param(maximum = 9_223_372_036_854_775_807i64)]
    pub offset: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
pub struct CashOpening {
    /// Остаток по всем страницам.
    pub amount: Money,
    pub total: u64,
    pub items: Vec<CashLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CashCommand {
    pub request_key: String,
    pub operation: CashOperation,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CashOperation {
    Income {
        day: NaiveDate,
        point_id: i64,
        method: PaymentMethod,
        amount: Money,
        category: String,
        contact: String,
        note: String,
    },
    Expense {
        day: NaiveDate,
        point_id: i64,
        method: PaymentMethod,
        amount: Money,
        category: String,
        contact: String,
        note: String,
    },
    Transfer {
        day: NaiveDate,
        point_id: i64,
        target_point_id: i64,
        method: PaymentMethod,
        amount: Money,
        note: String,
    },
    Opening {
        day: NaiveDate,
        point_id: i64,
        /// Явный null позволяет сверить старый остаток без способа оплаты.
        #[serde(deserialize_with = "crate::patch::required_nullable")]
        #[schema(required = true)]
        method: Option<PaymentMethod>,
        expected: Money,
        counted: Money,
        note: String,
    },
    Refund {
        entry_id: i64,
        point_id: i64,
        method: PaymentMethod,
        amount: Money,
        /// Не возвращённая часть платежа, которую видел сотрудник.
        expected: Money,
        note: String,
    },
    WarrantyRefund {
        expected: WarrantyRefund,
        point_id: i64,
        method: PaymentMethod,
        amount: Money,
        note: String,
    },
    OpenShift {
        point_id: i64,
        counted: Money,
        note: String,
    },
    CloseShift {
        entry_id: i64,
        expected: Money,
        counted: Money,
        note: String,
    },
    Reverse {
        entry_id: i64,
        note: String,
    },
}

/// Снимок для подтверждения. Под блокировкой записи сервер повторяет расчёт целиком.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct WarrantyRefund {
    pub warranty_id: i64,
    pub warranty_version: i64,
    pub order_id: i64,
    pub order_version: i64,
    pub paid: Money,
    pub payments: Vec<WarrantyPayment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct WarrantyPayment {
    pub entry_id: i64,
    pub day: NaiveDate,
    pub point_id: i64,
    pub method: PaymentMethod,
    pub available: Money,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
pub struct CashPosted {
    pub id: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
pub struct CashTotals {
    pub opening: Money,
    pub income: Money,
    pub expense: Money,
    /// Чистое изменение от передачи между точками.
    pub transfer: Money,
    pub adjustment: Money,
    pub closing: Money,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
pub struct CashGroup {
    pub key: String,
    pub label: String,
    pub totals: CashTotals,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
pub struct CashLine {
    pub id: i64,
    pub kind: CashKind,
    pub day: NaiveDate,
    #[schema(required = true)]
    pub payment_time: Option<NaiveTime>,
    pub created_at: NaiveDateTime,
    pub point_id: i64,
    pub point: String,
    #[schema(required = true)]
    pub target_point_id: Option<i64>,
    #[schema(required = true)]
    pub target_point: Option<String>,
    #[schema(required = true)]
    pub method: Option<PaymentMethod>,
    /// Изменение в выбранной точке, для перевода в сводке сети — в точке отправления.
    pub amount: Money,
    pub category: String,
    pub contact: String,
    pub note: String,
    pub employee: String,
    pub received_by: String,
    #[schema(required = true)]
    pub order_id: Option<i64>,
    #[schema(required = true)]
    pub related_id: Option<i64>,
    pub estimated: bool,
    #[schema(required = true)]
    pub expected: Option<Money>,
    #[schema(required = true)]
    pub counted: Option<Money>,
    pub can_reverse: bool,
    /// Доступная к возврату сумма с учётом уже записанных возвратов и их отмен.
    pub refundable: Money,
    // Запись связана с уступкой за предыдущий ремонт.
    #[serde(default)]
    #[schema(required = true)]
    pub warranty_order_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
pub struct CashShift {
    pub entry_id: i64,
    pub opened_at: NaiveDateTime,
    pub employee: String,
    pub opening: Money,
    pub expected: Money,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
pub struct CashBook {
    /// Текущая смена выбранной точки независимо от периода журнала.
    #[schema(required = true)]
    pub shift: Option<CashShift>,
    pub totals: CashTotals,
    pub selected: CashTotals,
    pub by_point: Vec<CashGroup>,
    pub by_method: Vec<CashGroup>,
    pub by_category: Vec<CashGroup>,
    pub by_employee: Vec<CashGroup>,
    pub items: Vec<CashLine>,
    pub total: u64,
    pub estimated: bool,
}

/// Точка и страница относятся только к списку заказов. Итоги всегда по всей сети.
#[derive(
    Debug, Default, Clone, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema, utoipa::IntoParams,
)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
#[into_params(parameter_in = Query)]
pub struct LegacyCashQuery {
    #[param(minimum = 0)]
    pub point_id: Option<i64>,
    #[param(minimum = 1, maximum = 500)]
    pub limit: Option<u64>,
    #[param(maximum = 9_223_372_036_854_775_807i64)]
    pub offset: Option<u64>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
pub struct LegacyCashReview {
    #[schema(required = true)]
    pub import_id: Option<i64>,
    #[schema(required = true)]
    pub imported_at: Option<NaiveDateTime>,
    /// Дата корректировки для перенесённых предоплат.
    #[schema(required = true)]
    pub day: Option<NaiveDate>,
    pub points: Vec<LegacyCashPoint>,
    pub total: u64,
    pub items: Vec<LegacyCashItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
pub struct LegacyCashPoint {
    pub point_id: i64,
    pub point: String,
    /// Сумма действующих предоплат по перенесённым заказам.
    pub amount: Money,
    /// Остаток без способа оплаты до и после предлагаемой корректировки.
    pub unknown: Money,
    pub after: Money,
    pub count: u64,
    pub pending: bool,
    pub can_exclude: bool,
    pub reviewed: bool,
    pub revision: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
pub struct LegacyCashItem {
    pub order_id: i64,
    pub day: NaiveDate,
    pub amount: Money,
    pub point_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LegacyCashDecision {
    pub point_id: i64,
    /// Версия расчёта, которую проверил сотрудник.
    pub revision: String,
    /// false сохраняет остаток, true записывает корректировку.
    pub exclude: bool,
}
