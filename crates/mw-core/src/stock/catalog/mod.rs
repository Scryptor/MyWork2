//! Предложения поставщиков. Совпадение ключа не означает совпадения складских позиций.
pub(super) mod read;
mod types;
mod write;

pub use types::*;

use mw_db::entity::stock_offer;
use mw_domain::search::normalize_search;
use mw_domain::stock::MAX_STOCK_PRICE;
use mw_domain::validation::FieldError;

use super::MAX_TEXT_CHARS;
use crate::CoreError;

const ENTITY: &str = "предложение поставщика";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct OfferKey {
    pub supplier_key: String,
    pub identity_kind: &'static str,
    pub identity_key: String,
}

/// Внешний артикул — точный текст с нулями, регистром и разделителями.
pub(super) fn identity(supplier: &str, sku: &str, name: &str) -> OfferKey {
    let (identity_kind, identity_key) = match sku.trim() {
        "" => ("name", normalize_search(name)),
        code => ("sku", code.to_owned()),
    };
    OfferKey {
        supplier_key: normalize_search(supplier),
        identity_kind,
        identity_key,
    }
}

/// Собственный индекс справочника не затрагивает поиск позиций и заказов.
pub(super) fn set_offer_keys(row: &mut stock_offer::Model) {
    let key = identity(&row.supplier, &row.sku, &row.name);
    row.supplier_key = key.supplier_key;
    row.identity_kind = key.identity_kind.to_owned();
    row.identity_key = key.identity_key;
    row.name_key = normalize_search(&row.name);
    row.search_text = normalize_search(
        &[
            row.supplier.as_str(),
            &row.sku,
            &row.name,
            &row.brand,
            &row.model,
        ]
        .join(" "),
    );
}

pub(super) fn validate_text(errors: &mut Vec<FieldError>, field: &str, value: &str) {
    let limit = if field == "category_path" {
        1000
    } else {
        MAX_TEXT_CHARS
    };
    if value.chars().nth(limit).is_some() {
        errors.push(FieldError::with_message(
            field,
            "too_long",
            format!("Введите не больше {limit} знаков"),
        ));
    } else if value.contains('\0') {
        // PostgreSQL не принимает этот символ в текстовых полях.
        errors.push(FieldError::with_message(
            field,
            "invalid",
            "Удалите нулевой символ из текста",
        ));
    }
}

pub(super) fn validate_offer(row: &stock_offer::Model) -> Result<(), CoreError> {
    let mut errors = Vec::new();
    if row.name.trim().is_empty() {
        errors.push(FieldError::required("name"));
    }
    for (field, value) in [
        ("supplier", &row.supplier),
        ("sku", &row.sku),
        ("name", &row.name),
        ("category_path", &row.category_path),
        ("part_type", &row.part_type),
        ("device_type", &row.device_type),
        ("brand", &row.brand),
        ("model", &row.model),
        ("color", &row.color),
    ] {
        validate_text(&mut errors, field, value);
    }
    if let Some(price) = row.price
        && !(0..=MAX_STOCK_PRICE.kopecks()).contains(&price)
    {
        errors.push(FieldError::new("price", "out_of_range"));
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(CoreError::Validation(errors))
    }
}
