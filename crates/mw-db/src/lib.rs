//! Доступ к БД MyWork2: схема, подключение, нумерация. Единственное место, где код говорит с СУБД.

pub mod backfill;
pub mod backup;
pub mod connect;
pub mod entity;
pub mod health;
pub mod ids;
pub mod masters;
pub mod migration;
pub mod roles;
pub mod testing;
pub mod transfer;

pub use connect::{connect, sqlite_url};
pub use migration::{migrate, migrate_up_to};
