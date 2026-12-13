//! Пароли, пользователи и роли. Сессии и вход — отдельный слой поверх этого модуля.

mod password;
mod roles;
pub(crate) mod sessions;
mod users;

pub use password::{PasswordScheme, hash_password, legacy_sha1_hex, verify_password};
pub(crate) use roles::parse_permissions;
pub use roles::{NewRole, Role, RolePatch};
pub use sessions::{LAST_SEEN_THROTTLE_SECS, SESSION_IDLE_DAYS, Session};
pub use users::{MasterUser, MergeUsers, NewUser, User, UserPatch};
pub(crate) use users::{is_open_mode_on, shown_name, signs_in_condition};

/// Минимальная длина пароля в символах (не в байтах).
pub const MIN_PASSWORD_CHARS: usize = 4;

/// Сколько вычислений Argon2 ядро выполняет одновременно; остальные ждут своей очереди.
pub const MAX_CONCURRENT_PASSWORD_HASHES: usize = 4;
