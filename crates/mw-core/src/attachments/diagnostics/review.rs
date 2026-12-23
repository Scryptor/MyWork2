//! Сверка для предпросмотра и повторная сверка под блокировкой записи.
use super::{
    Actor, Core, CoreError, DiagnosticCandidate, DiagnosticOrder, DiagnosticReceipt,
    DiagnosticTarget, DiagnosticWarning as Warning, damaged, list, read_snapshot, store,
};
use crate::orders::live_order;
use mw_db::entity::{diagnostic as d, order};
use mw_domain::{barcode::normalize_scanned, search::normalize_search};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};

const MAX_MATCHES: usize = 20;

impl From<&order::Model> for DiagnosticCandidate {
    fn from(row: &order::Model) -> Self {
        Self {
            id: row.id,
            version: row.version,
            device_type: row.device_type.clone(),
            brand: row.brand.clone(),
            model: row.model.clone(),
            serial: row.serial.clone(),
        }
    }
}

async fn candidates(
    db: &impl ConnectionTrait,
    target: Option<&DiagnosticOrder>,
) -> Result<Vec<order::Model>, CoreError> {
    let filter = match target {
        Some(DiagnosticOrder::Number { id }) => order::Column::Id.eq(*id),
        Some(DiagnosticOrder::Barcode { value }) => {
            let code = normalize_scanned(value);
            if code.is_empty() {
                return Ok(vec![]);
            }
            order::Column::Barcode.eq(code)
        }
        None => return Ok(vec![]),
    };
    Ok(order::Entity::find()
        .filter(filter)
        .filter(order::Column::DeletedAt.is_null())
        .order_by_desc(order::Column::Id)
        .limit(MAX_MATCHES as u64 + 1)
        .all(db)
        .await?)
}

fn check_device(
    row: &order::Model,
    receipt: &DiagnosticReceipt,
    warnings: &mut Vec<Warning>,
) -> Result<(), CoreError> {
    let summary = receipt.summary.as_ref().ok_or_else(damaged)?;
    if receipt
        .target
        .iter()
        .chain(&summary.order)
        .any(|t| !t.matches(row))
    {
        warnings.push(Warning::DifferentOrder);
    }
    let model = normalize_search(&row.model);
    if !model.is_empty()
        && let Some(value) = summary.model.as_deref().map(normalize_search)
        && !value.is_empty()
        && value != model
        && value != normalize_search(&format!("{} {}", row.brand, row.model))
    {
        warnings.push(Warning::ModelMismatch);
    }
    let serial = normalize_search(&row.serial);
    if !serial.is_empty()
        && let Some(value) = summary.serial.as_deref().map(normalize_search)
        && !value.is_empty()
        && value != serial
    {
        warnings.push(Warning::SerialMismatch);
    }
    Ok(())
}

pub(super) struct Review {
    pub view: DiagnosticTarget,
    pub current: Option<order::Model>,
    pub selected: Option<order::Model>,
}

pub(super) async fn review(
    core: &Core,
    db: &impl ConnectionTrait,
    receipt: DiagnosticReceipt,
    order_id: Option<i64>,
) -> Result<Review, CoreError> {
    let current = match receipt.order_id {
        Some(id) => Some(live_order(db, id).await?),
        None => None,
    };
    let mut matches = candidates(db, receipt.target.as_ref()).await?;
    let more_matches = matches.len() > MAX_MATCHES;
    matches.truncate(MAX_MATCHES);
    let selected = match order_id {
        Some(id) => Some(live_order(db, id).await?),
        None if current.is_some() => current.clone(),
        None if matches.len() == 1 => matches.first().cloned(),
        None => None,
    };

    let latest_revision = list::latest(core, db, [receipt.report_id.as_str()])
        .await?
        .get(&receipt.report_id)
        .copied()
        .unwrap_or(receipt.revision);
    let mut warnings = Vec::new();
    if matches.len() > 1 {
        warnings.push(Warning::AmbiguousBarcode);
    }
    if receipt.revision < latest_revision {
        warnings.push(Warning::OlderRevision);
    }
    if let Some(selected) = selected.as_ref() {
        check_device(selected, &receipt, &mut warnings)?;
        if d::Entity::find()
            .select_only()
            .column(d::Column::Id)
            .filter(d::Column::ReportId.eq(&receipt.report_id))
            .filter(d::Column::Id.ne(receipt.id))
            .filter(list::accepted())
            .filter(d::Column::OrderId.ne(selected.id))
            .into_tuple::<i64>()
            .one(db)
            .await?
            .is_some()
        {
            warnings.push(Warning::OtherRevisionOrder);
        }
    }
    let view = DiagnosticTarget {
        receipt,
        matches: matches.iter().map(Into::into).collect(),
        more_matches,
        selected: selected.as_ref().map(Into::into),
        current_order: current.as_ref().map(Into::into),
        warnings,
        latest_revision,
    };
    Ok(Review {
        view,
        current,
        selected,
    })
}

impl Core {
    pub async fn diagnostic_target(
        &self,
        actor: &Actor,
        id: i64,
        order_id: Option<i64>,
    ) -> Result<DiagnosticTarget, CoreError> {
        self.check_diagnostics_access(actor)?;
        let tx = read_snapshot(&self.db).await?;
        let row = store::visible(self, &tx, id).await?;
        let checked = review(self, &tx, row.try_into()?, order_id).await?;
        tx.commit().await?;
        Ok(checked.view)
    }
}
