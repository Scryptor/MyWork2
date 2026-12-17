//! Связь локальной диагностики с базой и текущей задачей запроса.
use crate::{Core, CoreError};
use mw_db::entity::setting;
use sea_orm::{DbErr, EntityTrait, RuntimeErr};
use std::cell::RefCell;

const KEY: &str = "support_scope";

/// Настройка создаётся в уже открытой транзакции запуска или импорта.
/// Даже если при первом запросе СУБД недоступна, можно записать причину в файл.
pub(crate) async fn ensure_scope(tx: &sea_orm::DatabaseTransaction) -> Result<String, CoreError> {
    if let Some(id) = setting::Entity::find_by_id(KEY)
        .one(tx)
        .await?
        .and_then(|row| serde_json::from_str::<String>(&row.value).ok())
        .filter(|id| {
            id.len() == 32
                && id
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
    {
        return Ok(id);
    }
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes)
        .map_err(|_| CoreError::Internal("Не удалось создать номер базы".into()))?;
    let id = format!("{:032x}", u128::from_le_bytes(bytes));
    crate::settings::put(tx, KEY, &serde_json::json!(id)).await?;
    Ok(id)
}

impl Core {
    /// Непривилегированный номер базы. Смена данных заменяет и весь кэш настроек.
    pub fn support_scope(&self) -> String {
        self.settings
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .support_scope
            .clone()
    }
}

/// Драйвер может передать полный состав строки в Debug. Берём только поля ошибки.
pub fn error_detail(error: &CoreError) -> String {
    let mut detail = error.to_string();
    if let CoreError::Db(
        DbErr::Query(RuntimeErr::SqlxError(e)) | DbErr::Exec(RuntimeErr::SqlxError(e)),
    ) = error
        && let Some(db) = e.as_database_error()
    {
        for (label, value) in [
            ("код", db.code().as_deref()),
            ("таблица", db.table()),
            ("ограничение", db.constraint()),
        ] {
            if let Some(value) = value {
                detail.push_str(&format!(", {label} {value}"));
            }
        }
    }
    detail
}

tokio::task_local! { static RENDER: RefCell<Option<String>>; }

/// Причина остаётся в пределах запроса, даже если сработал запасной шаблон.
pub async fn with_render_detail<F: Future>(request: F) -> (F::Output, Option<String>) {
    RENDER
        .scope(RefCell::default(), async {
            let result = request.await;
            (result, RENDER.with(|s| s.take()))
        })
        .await
}

pub(crate) fn render_failure(kind: &str, error: impl std::fmt::Display) {
    let _ = RENDER.try_with(|s| s.replace(Some(format!("Документ {kind}, рендерер: {error}"))));
}
