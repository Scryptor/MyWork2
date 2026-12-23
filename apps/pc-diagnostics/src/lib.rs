//! Переносимое ядро осмотра ПК. Часы и результаты проверок передаёт вызывающая сторона.

pub mod checks;
pub mod delivery;
pub mod devices;
pub mod inventory;
pub mod load;
pub mod model;
pub mod report;
pub mod session;
pub mod telemetry;
#[cfg(windows)]
pub mod win;

pub use devices::*;
pub use model::*;
pub use session::*;
pub use uuid::Uuid;

pub mod package;
pub mod ui;
