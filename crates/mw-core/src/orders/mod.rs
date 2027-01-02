//! Заказы: приём устройства, правки и список.

mod comments;
mod create;
mod dates;
pub(crate) mod devices;
mod handoff_write;
pub(crate) mod handoffs;
mod history;
mod list;
mod master;
mod payments;
mod public_status;
mod rewrite;
mod settlement;
mod summary;
pub use settlement::{
    BuyoutRequest, IssueDecision, IssueSettlement, OrderSettlement, SettlementAction,
    SettlementRequest,
};
pub(crate) use settlement::{merge_buyout_masters, paid as order_paid, reclassify};
mod types;
mod update;
mod visibility;

pub use comments::{NewOrderComment, OrderComment};
pub(crate) use devices::touch_clients;
pub use devices::{
    DeviceAction, DeviceChange, DeviceFilter, DeviceHistory, DeviceReference, DeviceSelection,
    DeviceSerialMatch, DeviceSummary, DeviceVisit, DeviceVisitDetails, DeviceWarranty,
    WarrantyDecision,
};
pub use handoffs::{HandoffActor, HandoffKind, HandoffPerson, HandoffStamp};
pub use history::OrderWarrantyCase;
pub use list::{
    IssuedFilter, OrderFilter, OrderListDetails, OrderListItem, OrderSort, OrderSortField,
};
pub(crate) use master::{available_master, master_unavailable};
pub use payments::{
    NewOrderPayment, OrderPayment, OrderPayments, PaymentStatus, PaymentStatusRequest,
};
pub(crate) use payments::{PaymentSums, payment_sums_by_order};
pub(crate) use payments::{recount_prepayment, restage_payments_for_status};
pub use public_status::OrderStatusLink;
pub(crate) use public_status::{new_status_token, status_url};
pub use summary::{OrderSummary, OrderValueField, StatusCount};
#[cfg(feature = "testing")]
pub use types::LegacyWarrantyCase;
pub(crate) use types::warranty_columns;
pub(crate) use update::{live_order, load as load_order};

pub use types::{
    ClientPartInfo, ClientRef, IssueRequest, NewOrder, NewWarrantyCase, Order, OrderPatch,
    StatusChange, StatusDatePatch, StatusVisibilityPatch, WithoutRepair,
};

fn partner_order_number(value: Option<String>) -> Option<String> {
    let value = value?;
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Тип, бренд и модель через пробел, пустые пропускаются: «Смартфон Samsung Galaxy A52».
pub(crate) fn device_line(device_type: &str, brand: &str, model: &str) -> String {
    [device_type, brand, model]
        .map(str::trim)
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
