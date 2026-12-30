//! Журнал денег по точкам. Записи неизменяемы, исправления идут отдельными строками.
mod legacy;
mod payments;
mod read;
mod refunds;
mod shifts;
mod stock;
mod types;
mod warranty;
mod write;

pub(crate) use legacy::import_cash_choice;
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
    a.checked_add(b)
        .filter(|v| v.is_json_safe())
        .ok_or_else(|| CoreError::Internal("Сумма кассы слишком велика".into()))
}

fn neg(amount: Money) -> Result<Money, CoreError> {
    Money::ZERO
        .checked_sub(amount)
        .ok_or_else(|| CoreError::Internal("Сумма кассы слишком велика".into()))
}
