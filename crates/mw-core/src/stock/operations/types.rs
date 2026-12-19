use mw_domain::{money::Money, payment::PaymentMethod};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use utoipa::ToSchema;

/// Стоимость единицы фиксируется для этой партии и не меняет цену карточки.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StockLot {
    /// 0 соответствует строке «Без точки» и её кассе.
    pub point_id: i64,
    pub quantity: i64,
    pub unit_price: Money,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StockPayment {
    /// Фактическая сумма за всю партию, положительная в обоих направлениях.
    pub amount: Money,
    pub method: PaymentMethod,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StockOperation {
    Damage {
        lot: StockLot,
    },
    Loss {
        lot: StockLot,
    },
    Purchase {
        lot: StockLot,
        payment: StockPayment,
    },
    SupplierRefund {
        lot: StockLot,
        payment: StockPayment,
    },
    SupplierReturn {
        lot: StockLot,
    },
    Refund {
        return_id: i64,
        payment: StockPayment,
    },
    Replacement {
        return_id: i64,
    },
    Refusal {
        return_id: i64,
    },
    Reverse {
        operation_id: i64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StockOperationCommand {
    pub request_key: String,
    pub version: i64,
    pub note: String,
    pub operation: StockOperation,
}

/// Переданная поставщику партия до решения. Цена и точка известны на день передачи.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct StockOpenReturn {
    pub id: i64,
    pub stock_item_id: i64,
    pub item_name: String,
    pub created_at: chrono::NaiveDateTime,
    pub point_id: i64,
    pub point: String,
    pub quantity: i64,
    pub unit_price: Money,
    pub note: String,
}
