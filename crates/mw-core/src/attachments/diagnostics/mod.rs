//! Один и тот же оригинал попадает во входящие с флешки или от настольного хоста.
//! До решения мастера запись не является частью заказа.
mod comparison;
mod decision;
mod events;
mod list;
mod network;
mod review;
mod store;
mod types;
mod view;
mod view_types;
pub use network::diagnostic_rejection;
pub use types::*;
pub use view_types::*;

use crate::{Actor, Core, CoreError, core::read_snapshot};
use mw_domain::permission::Permission;
use mw_domain::validation::FieldError;

pub const MAX_DIAGNOSTIC_BYTES: usize = pcd::report::MAX_ARCHIVE_BYTES;
const ENTITY: &str = "отчёт диагностики";

fn damaged() -> CoreError {
    CoreError::Unavailable(
        "Не удалось сверить сохранённый отчёт диагностики. Проверьте резервную копию",
    )
}

fn invalid(
    field: &str,
    code: &str,
    message: impl Into<std::borrow::Cow<'static, str>>,
) -> CoreError {
    CoreError::Validation(vec![FieldError::with_message(field, code, message)])
}

fn not_found(id: i64) -> CoreError {
    CoreError::NotFound { entity: ENTITY, id }
}

impl Core {
    pub fn check_diagnostics_access(&self, actor: &Actor) -> Result<(), CoreError> {
        actor.require(Permission::OrdersEdit)
    }

    pub async fn import_diagnostic(
        &self,
        actor: &Actor,
        order_id: Option<i64>,
        bytes: Vec<u8>,
    ) -> Result<DiagnosticReceipt, CoreError> {
        self.check_diagnostics_access(actor)?;
        let incoming = store::check_file(self, bytes).await?;
        let row = store::save(self, incoming, store::Origin::File(order_id)).await?;
        row.try_into()
    }

    pub async fn diagnostic_original(&self, actor: &Actor, id: i64) -> Result<Vec<u8>, CoreError> {
        self.check_diagnostics_access(actor)?;
        let _slot = self
            .diagnostic_reads
            .acquire()
            .await
            .map_err(|_| damaged())?;
        let tx = read_snapshot(&self.db).await?;
        let row = store::visible(self, &tx, id).await?;
        let bytes = store::read(&tx, &row).await?;
        tx.commit().await?;
        store::verified(self, bytes, row.sha256).await
    }

    /// Очистка часового задания, повторная проверка также при каждом поступлении.
    pub async fn prune_diagnostics(&self) -> Result<u64, CoreError> {
        // На старте не мешаем подготовке копии, когда удалять нечего.
        // Условия перепроверяем в транзакции после получения доступа.
        if !store::maintenance_due(self).await? {
            return Ok(0);
        }
        let _guard = self.try_hold_api_access()?;
        let tx = self.begin_write().await?;
        let n = store::prune(self, &tx).await?;
        tx.commit().await?;
        Ok(n)
    }
}
