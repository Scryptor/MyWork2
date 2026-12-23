//! Обнаружение адресов мастерских и локальная подготовка к отправке.
pub mod discovery;
pub use discovery::{Workshop, parse_reply};
pub mod intent;
pub mod queue;
pub use intent::{Consent, Destination, SendRequest, on_milestone};
pub use queue::{PendingSend, QueueError, prepare};
