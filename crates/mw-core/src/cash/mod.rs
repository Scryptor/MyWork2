//! Журнал денег по точкам. Записи неизменяемы, исправления идут отдельными строками.
mod payments;
mod read;
mod refunds;
mod shifts;
mod stock;
mod types;
mod write;

pub(crate) use payments::{cancel_payment, check_replayed_point, record_payment};
pub use types::*;
pub(crate) use write::{check_amount, text as checked_text};

use crate::CoreError;
use mw_domain::money::Money;
use mw_domain::validation::FieldError;

fn invalid(field: &'static str, message: &'static str) -> CoreError {
    CoreError::Validation(vec![FieldError::with_message(field, "invalid", message)])
}

pub(crate) fn add(a: Money, b: Money) -> Result<Money, CoreError> {
    // Целое должно дойти до интерфейса без потери копеек.
    a.kopecks()
        .checked_add(b.kopecks())
        .filter(|v| v.unsigned_abs() <= 9_007_199_254_740_991)
        .map(Money::from_kopecks)
        .ok_or_else(|| CoreError::Internal("Сумма кассы слишком велика".into()))
}

fn neg(amount: Money) -> Result<Money, CoreError> {
    amount
        .kopecks()
        .checked_neg()
        .map(Money::from_kopecks)
        .ok_or_else(|| CoreError::Internal("Сумма кассы слишком велика".into()))
}
