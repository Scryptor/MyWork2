//! Предлагаем сверить отдельные заказы. Идентичность аппаратов подтверждает сотрудник.
use super::{base, device_id, o, serial_key};
use crate::CoreError;
use chrono::NaiveDateTime;
use mw_db::entity::{device_serial as serial, order, order_device as link};
use mw_domain::search::normalize_search;
use sea_orm::sea_query::{Condition, ExprTrait, Order as Sort};
use sea_orm::{ConnectionTrait, FromQueryResult};
use serde::{Deserialize, Serialize};

#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    FromQueryResult,
    Serialize,
    Deserialize,
    ts_rs::TS,
    utoipa::ToSchema,
)]
pub struct DeviceSerialMatch {
    pub device_id: String,
    pub order_id: i64,
    pub version: i64,
    pub received_at: NaiveDateTime,
    pub device_type: String,
    pub brand: String,
    pub model: String,
    pub serial: String,
    pub malfunction: String,
    pub work_done: String,
}

fn useful_number(normalized: &str) -> bool {
    // Разделители игнорируем только при отсеве заглушек. Для сравнения они значимы.
    let symbols: String = normalized.chars().filter(|c| c.is_alphanumeric()).collect();
    if matches!(
        symbols.as_str(),
        "безномера"
            | "нетномера"
            | "неизвестно"
            | "неизвестен"
            | "неуказан"
            | "неуказано"
            | "отсутствует"
            | "unknown"
            | "noserial"
    ) {
        return false;
    }
    let mut chars = symbols.chars();
    chars.clone().count() >= 5 && chars.next().is_some_and(|first| chars.any(|c| c != first))
}

pub(super) async fn find(
    db: &impl ConnectionTrait,
    anchor: &order::Model,
    current_device: &str,
) -> Result<Vec<DeviceSerialMatch>, CoreError> {
    use order::Column as O;
    let number = normalize_search(&anchor.serial);
    if !useful_number(&number) {
        return Ok(Vec::new());
    }
    let mut q = base();
    q.inner_join(
        serial::Entity,
        o(O::Id).equals((serial::Entity, serial::Column::OrderId)),
    )
    .and_where(serial_key().eq(mw_db::backfill::device_serial_key(&anchor.serial)))
    .and_where(o(O::ClientId).eq(anchor.client_id))
    .and_where(device_id().ne(current_device))
    .expr(device_id())
    .column((link::Entity, link::Column::OrderId))
    .order_by_expr(o(O::ReceivedAt), Sort::Desc)
    .order_by_expr(o(O::Id), Sort::Desc);
    if let Some(kind) = &anchor.serial_kind {
        q.cond_where(
            Condition::any()
                .add(o(O::SerialKind).is_null())
                .add(o(O::SerialKind).eq(kind)),
        );
    }
    for col in [
        O::Version,
        O::ReceivedAt,
        O::DeviceType,
        O::Brand,
        O::Model,
        O::Serial,
        O::Malfunction,
        O::WorkDone,
    ] {
        q.expr(o(col));
    }
    let mut rows = Vec::new();
    for raw in db.query_all(&q).await? {
        let row = DeviceSerialMatch::from_query_result(&raw, "")?;
        // В индексе остаются старые номера, а длинный ключ ограничен 256 знаками.
        if normalize_search(&row.serial) == number {
            rows.push(row);
        }
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    #[test]
    fn useful_number_skips_placeholders_but_accepts_letters_and_leading_zeroes() {
        for serial in [
            "",
            " -- ",
            "AB-12",
            "00-0000",
            "ХХХХХ",
            "Не указан",
            "без номера",
            "UNKNOWN",
            "б/н",
        ] {
            assert!(
                !super::useful_number(&mw_domain::search::normalize_search(serial)),
                "{serial}"
            );
        }
        for serial in ["00001", "МЯ-123", "abcde", "S/N 01-02"] {
            assert!(
                super::useful_number(&mw_domain::search::normalize_search(serial)),
                "{serial}"
            );
        }
    }
}
