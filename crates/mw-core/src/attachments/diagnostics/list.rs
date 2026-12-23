//! Очередь и история читаются в одном снимке БД. Для списка достаточно
//! метаданных и двух пакетных запросов к заказам.
use super::{
    Actor, Core, CoreError, DiagnosticEntry, DiagnosticFilter, DiagnosticOrder, DiagnosticPage,
    DiagnosticReceipt, damaged, read_snapshot, store,
};
use crate::{orders::live_order, page::validate_page};
use mw_db::entity::{diagnostic as d, order};
use mw_domain::barcode::normalize_scanned;
use sea_orm::sea_query::{Expr, Query};
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, EntityTrait, ExprTrait, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect,
};
use std::collections::{HashMap, HashSet};

impl DiagnosticOrder {
    pub(super) fn matches(&self, order: &order::Model) -> bool {
        match self {
            Self::Number { id } => *id == order.id,
            Self::Barcode { value } => {
                !order.barcode.is_empty() && normalize_scanned(value) == order.barcode
            }
        }
    }
}

fn pending(core: &Core) -> Condition {
    Condition::all()
        .add(d::Column::State.eq("pending"))
        .add(d::Column::ReceivedUtc.gt((core.now_utc() - store::TTL).naive_utc()))
}

pub(super) fn accepted() -> Condition {
    let mut live = Query::select();
    live.expr(Expr::val(1))
        .from(order::Entity)
        .and_where(Expr::col(order::Column::Id).equals((d::Entity, d::Column::OrderId)))
        .and_where(order::Column::DeletedAt.is_null());
    Condition::all()
        .add(d::Column::State.eq("accepted"))
        .add(Expr::exists(live))
}

pub(super) async fn latest<'a>(
    core: &Core,
    db: &impl ConnectionTrait,
    ids: impl IntoIterator<Item = &'a str>,
) -> Result<HashMap<String, u32>, CoreError> {
    let ids = ids.into_iter().collect::<HashSet<_>>();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    d::Entity::find()
        .select_only()
        .column(d::Column::ReportId)
        .column_as(d::Column::Revision.max(), "latest")
        .filter(d::Column::ReportId.is_in(ids))
        .filter(Condition::any().add(pending(core)).add(accepted()))
        .group_by(d::Column::ReportId)
        .into_tuple::<(String, i64)>()
        .all(db)
        .await?
        .into_iter()
        .map(|(key, revision)| Ok((key, u32::try_from(revision).map_err(|_| damaged())?)))
        .collect()
}

#[derive(Default)]
struct Suggestions {
    numbers: HashSet<i64>,
    barcodes: HashMap<String, i64>,
}

impl Suggestions {
    async fn lookup(
        db: &impl ConnectionTrait,
        receipts: &[DiagnosticReceipt],
    ) -> Result<Self, CoreError> {
        let mut numbers = HashSet::new();
        let mut barcodes = HashSet::new();
        for r in receipts {
            match &r.target {
                Some(DiagnosticOrder::Number { id }) => {
                    numbers.insert(*id);
                }
                Some(DiagnosticOrder::Barcode { value }) => {
                    barcodes.insert(normalize_scanned(value));
                }
                None => {}
            }
        }
        let mut found = Self::default();
        if !numbers.is_empty() {
            found.numbers = order::Entity::find()
                .select_only()
                .column(order::Column::Id)
                .filter(order::Column::Id.is_in(numbers))
                .filter(order::Column::DeletedAt.is_null())
                .into_tuple::<i64>()
                .all(db)
                .await?
                .into_iter()
                .collect();
        }
        barcodes.remove("");
        if !barcodes.is_empty() {
            found.barcodes = order::Entity::find()
                .select_only()
                .column(order::Column::Barcode)
                .column_as(order::Column::Id.min(), "candidate")
                .filter(order::Column::Barcode.is_in(barcodes))
                .filter(order::Column::DeletedAt.is_null())
                .group_by(order::Column::Barcode)
                .having(order::Column::Id.count().eq(1))
                .into_tuple::<(String, i64)>()
                .all(db)
                .await?
                .into_iter()
                .collect();
        }
        Ok(found)
    }

    fn get(&self, r: &DiagnosticReceipt) -> Option<i64> {
        match r.target.as_ref()? {
            DiagnosticOrder::Number { id } => self.numbers.get(id).copied(),
            DiagnosticOrder::Barcode { value } => {
                self.barcodes.get(&normalize_scanned(value)).copied()
            }
        }
    }
}

fn receipts(rows: Vec<d::Model>) -> Result<Vec<DiagnosticReceipt>, CoreError> {
    rows.into_iter().map(TryInto::try_into).collect()
}

impl Core {
    pub async fn diagnostics(
        &self,
        actor: &Actor,
        filter: DiagnosticFilter,
    ) -> Result<DiagnosticPage, CoreError> {
        self.check_diagnostics_access(actor)?;
        let DiagnosticFilter {
            order_id,
            limit,
            offset,
        } = filter;
        validate_page(limit, offset)?;
        let tx = read_snapshot(&self.db).await?;
        let queue = d::Entity::find()
            .filter(pending(self))
            .order_by_desc(d::Column::Id);
        let mut waiting = Vec::new();
        let query = if let Some(id) = order_id {
            let card = live_order(&tx, id).await?;
            // Квота ограничивает всю очередь сотней записей.
            for receipt in receipts(queue.all(&tx).await?)? {
                if receipt.target.as_ref().is_some_and(|t| t.matches(&card)) {
                    waiting.push(receipt);
                }
            }
            d::Entity::find()
                .filter(d::Column::OrderId.eq(id))
                .filter(d::Column::State.eq("accepted"))
                .order_by_desc(d::Column::Id)
        } else {
            queue
        };
        let total = query.clone().count(&tx).await?;
        if total == 0 && waiting.is_empty() {
            tx.commit().await?;
            return Ok(DiagnosticPage {
                items: Vec::new(),
                total,
                waiting: Vec::new(),
            });
        }
        let items = receipts(query.limit(limit).offset(offset).all(&tx).await?)?;
        let revisions = latest(
            self,
            &tx,
            items.iter().chain(&waiting).map(|r| r.report_id.as_str()),
        )
        .await?;
        let matches =
            Suggestions::lookup(&tx, if order_id.is_some() { &waiting } else { &items }).await?;
        tx.commit().await?;
        let entry = |receipt: DiagnosticReceipt| DiagnosticEntry {
            latest_revision: revisions
                .get(&receipt.report_id)
                .copied()
                .unwrap_or(receipt.revision),
            suggested_order_id: receipt.order_id.or_else(|| matches.get(&receipt)),
            receipt,
        };
        Ok(DiagnosticPage {
            items: items.into_iter().map(entry).collect(),
            total,
            waiting: waiting.into_iter().map(entry).collect(),
        })
    }
}
