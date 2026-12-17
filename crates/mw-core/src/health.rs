//! Сверка на одном снимке перед допуском записей. Не пересчитывает и не исправляет данные.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
};

use mw_db::entity::order;
use mw_domain::money::Money;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, DbBackend, EntityTrait, QueryFilter,
    QueryOrder, QuerySelect, Statement,
};

use crate::{
    Core, CoreError, attachments::transfer::verify_references, orders::payment_sums_by_order,
};

pub async fn verify(db: &DatabaseConnection, data: &Path) -> Result<(), CoreError> {
    let tx = crate::core::read_snapshot(db).await?;
    verify_snapshot(&tx, data).await?;
    tx.rollback().await?;
    Ok(())
}

async fn verify_snapshot(tx: &impl ConnectionTrait, data: &Path) -> Result<(), CoreError> {
    let backend = tx.get_database_backend();
    if tx.query_one_raw(Statement::from_string(backend,
        "SELECT 1 FROM order_payments p LEFT JOIN orders o ON o.id = p.order_id WHERE o.id IS NULL LIMIT 1",
    )).await?.is_some() {
        return Err(CoreError::Unavailable("Обнаружен платёж без заказа"));
    }
    if tx
        .query_one_raw(Statement::from_string(
            backend,
            "SELECT 1 FROM order_payments p LEFT JOIN payment_requests r ON r.payment_id = p.id
         WHERE (p.request_key IS NOT NULL AND r.payment_id IS NULL)
            OR (r.payment_id IS NOT NULL AND (p.order_id <> r.order_id
                OR p.request_key IS DISTINCT FROM r.request_key
                OR p.added_by_id IS DISTINCT FROM r.added_by_id)) LIMIT 1",
        ))
        .await?
        .is_some()
    {
        return Err(CoreError::Unavailable(
            "Не совпадают платежи и ключи их приёма",
        ));
    }
    // У старых удалённых заказов может не быть строки кассы. Для остальных
    // проверяем также цепочку платёж → возврат → отмена возврата.
    if tx.query_one_raw(Statement::from_string(backend,
        "SELECT 1 FROM order_payments p
         JOIN orders o ON o.id = p.order_id
         LEFT JOIN cash_entries e ON e.payment_id = p.id
         LEFT JOIN cash_entries src ON src.id = e.related_id
         WHERE (e.id IS NULL AND o.deleted_at IS NULL AND (p.amount > 0 OR p.reversal_of IS NOT NULL))
            OR (e.id IS NOT NULL AND (
                 e.amount <> p.amount OR e.order_id IS DISTINCT FROM p.order_id OR e.day <> p.day
                 OR e.method IS DISTINCT FROM p.payment_method
                 OR (p.reversal_of IS NULL AND e.kind <> 'payment')
                 OR (p.reversal_of IS NOT NULL AND (src.payment_id IS DISTINCT FROM p.reversal_of
                     OR src.order_id IS DISTINCT FROM p.order_id
                     OR NOT ((e.kind='refund' AND p.amount<0 AND src.kind='payment')
                          OR (e.kind='reverse' AND p.amount>0 AND src.kind='refund'))))))
         LIMIT 1",
    )).await?.is_some(){
        return Err(CoreError::Unavailable("Не совпадают операции кассы и платежи заказов"));
    }
    // Проверяем и обратную связь. При штатном удалении оплаты внешний ключ
    // обнуляется, а в кассе остаётся ровно одна равная ей встречная запись.
    let cash_links = "SELECT 1 FROM cash_entries e
        LEFT JOIN order_payments p ON p.id = e.payment_id
        LEFT JOIN cash_entries src ON src.id = e.related_id
        WHERE (e.payment_id IS NOT NULL AND p.id IS NULL)
           OR (e.kind = 'payment' AND e.payment_id IS NULL AND
               (SELECT COUNT(*) FROM cash_entries c
                WHERE c.related_id = e.id AND c.kind = 'payment_cancel') <> 1)
           OR (e.kind = 'payment_cancel' AND (
                 src.id IS NULL OR src.kind <> 'payment' OR src.payment_id IS NOT NULL
                 OR e.order_id IS NULL OR e.order_id IS DISTINCT FROM src.order_id
                 OR e.point_id <> src.point_id OR e.method IS DISTINCT FROM src.method
                 OR e.amount <> -src.amount))
           OR (e.payment_id IS NULL AND (e.kind = 'refund'
               OR (e.kind = 'reverse' AND (e.order_id IS NOT NULL OR src.kind = 'refund'))))
        LIMIT 1";
    if tx
        .query_one_raw(Statement::from_string(backend, cash_links))
        .await?
        .is_some()
    {
        return Err(CoreError::Unavailable(
            "Нарушена связь оплаты, возврата или отмены с кассой",
        ));
    }
    let mut after = None;
    loop {
        let mut query = order::Entity::find()
            .select_only()
            .columns([order::Column::Id, order::Column::Prepayment])
            .order_by_asc(order::Column::Id)
            .limit(256);
        if let Some(id) = after {
            query = query.filter(order::Column::Id.gt(id));
        }
        let rows: Vec<(i64, i64)> = query.into_tuple().all(tx).await?;
        let Some(last) = rows.last() else { break };
        after = Some(last.0);
        let ids: Vec<_> = rows.iter().map(|row| row.0).collect();
        let mut sums = payment_sums_by_order(tx, &ids).await?;
        for (id, prepaid) in rows {
            if sums.remove(&id).unwrap_or_default().prepayment != Money::from_kopecks(prepaid) {
                return Err(CoreError::Unavailable(
                    "Предоплата заказа отличается от суммы платежей",
                ));
            }
        }
    }
    verify_references(tx, data).await
}

pub(crate) struct RestartCheck {
    generation: AtomicI64,
    dir: PathBuf,
    #[cfg(test)]
    scans: std::sync::atomic::AtomicUsize,
}

const INSTANCE: &str = "(extract(epoch FROM pg_postmaster_start_time()) * 1000000)::bigint";

impl Core {
    /// На работающем сервере различаем восстановление сети и перезапуск самой СУБД.
    pub async fn with_restart_check(mut self) -> Result<Self, CoreError> {
        if self.db.get_database_backend() == DbBackend::Postgres {
            let generation: i64 = self
                .db
                .query_one_raw(Statement::from_string(
                    DbBackend::Postgres,
                    format!("SELECT {INSTANCE}"),
                ))
                .await?
                .ok_or(CoreError::Unavailable("Нет ответа PostgreSQL"))?
                .try_get_by_index(0)?;
            self.restart_check = Some(Arc::new(RestartCheck {
                generation: AtomicI64::new(generation),
                dir: self
                    .data_dir
                    .clone()
                    .ok_or(CoreError::Unavailable("Не задана папка данных"))?,
                #[cfg(test)]
                scans: std::sync::atomic::AtomicUsize::new(0),
            }));
        }
        Ok(self)
    }
}

impl RestartCheck {
    /// Считываем признак запуска в том же запросе, которым берём замок писателя.
    /// При новом процессе один писатель сверяет данные, остальные ждут этот замок.
    pub(crate) async fn lock(&self, tx: &impl ConnectionTrait, key: i64) -> Result<(), CoreError> {
        let current: i64 = tx
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                format!("SELECT {INSTANCE}, pg_advisory_xact_lock($1)"),
                [key.into()],
            ))
            .await?
            .ok_or(CoreError::Unavailable("Нет ответа PostgreSQL"))?
            .try_get_by_index(0)?;
        let known = self.generation.load(Ordering::Acquire);
        if current == known {
            return Ok(());
        }
        if known == -current {
            return Err(CoreError::Unavailable(
                "Запись остановлена после проверки базы",
            ));
        }
        #[cfg(test)]
        self.scans.fetch_add(1, Ordering::Relaxed);
        if mw_db::health::probe(tx).await? != mw_db::health::DatabaseProbe::Ready {
            return Err(CoreError::Unavailable(
                "Не удалось проверить рабочую базу PostgreSQL",
            ));
        }
        match verify_snapshot(tx, &self.dir).await {
            Ok(()) => self.generation.store(current, Ordering::Release),
            Err(error @ CoreError::Db(_)) => return Err(error),
            Err(error) => {
                self.generation.store(-current, Ordering::Release);
                return Err(error);
            }
        }
        Ok(())
    }
}

/// Идентификатор отчёта, не связанный с учётной записью и данными предприятия.
pub fn run_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, atomic::Ordering};

    use crate::{Core, SystemClock};

    #[tokio::test]
    async fn ten_clients_share_one_check() {
        for (label, db) in mw_db::testing::all_backends().await {
            let folder = tempfile::tempdir().unwrap();
            let core = Core::open(db, Arc::new(SystemClock), "UTC")
                .await
                .unwrap()
                .with_attachments_dir(folder.path().to_owned())
                .with_restart_check()
                .await
                .unwrap();
            if label == "postgres" {
                let check = core.restart_check.as_ref().unwrap();
                // Имитируем смену процесса PostgreSQL, не останавливая соседние тесты.
                check.generation.store(1, Ordering::Release);
                let mut tasks = tokio::task::JoinSet::new();
                for _ in 0..10 {
                    let core = core.clone();
                    tasks.spawn(async move {
                        core.begin_write().await.unwrap().rollback().await.unwrap();
                    });
                }
                while let Some(task) = tasks.join_next().await {
                    task.unwrap();
                }
                assert_eq!(check.scans.load(Ordering::Acquire), 1);
            } else {
                assert!(core.restart_check.is_none());
            }
        }
    }
}
