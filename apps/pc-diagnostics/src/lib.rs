//! Переносимое ядро осмотра ПК. Часы и результаты проверок передаёт вызывающая сторона.

pub mod devices;
pub mod model;
pub mod session;

pub use devices::*;
pub use model::*;
pub use session::*;
pub use uuid::Uuid;
