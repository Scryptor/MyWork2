//! Поиск мастерских, локальная очередь и подтверждение доставки.
#[cfg(feature = "transport")]
mod client;
#[cfg(feature = "loopback-tests")]
#[doc(hidden)]
pub use client::inspect_loopback;
#[cfg(feature = "transport")]
pub use client::inspect_recipient;
mod recipient;
pub use recipient::Recipient;
pub mod discovery;
pub use discovery::{Workshop, parse_reply};
pub mod intent;
pub mod queue;
pub mod receipts;
pub mod transport;
pub mod wire;
pub use intent::{Consent, Destination, SendRequest, on_milestone};
pub use queue::{PendingSend, QueueError, prepare};
pub use receipts::{DeliveryState, Receipt, ReceiptStatus, reconcile};
pub use transport::{DeliveryError, Transport};
