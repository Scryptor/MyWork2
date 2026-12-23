//! Набор операций для приёмника. Внешнему компьютеру не нужны ни сеанс
//! сотрудника, ни поиск заказа. Состояние определяется только квитанцией.
use super::{Core, CoreError, DiagnosticOrder, DiagnosticStage, damaged, invalid, store};
use mw_db::entity::diagnostic as d;
use pcd::{
    Uuid,
    delivery::{
        ReceiptStatus,
        wire::{Descriptor, Offer, Proof, Rejection, Reply, Submission},
    },
};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

/// Вызывать на границе протокола вместо передачи текста внутренней ошибки.
pub fn diagnostic_rejection(error: &CoreError) -> Rejection {
    let CoreError::Validation(fields) = error else {
        return Rejection::Busy;
    };
    match fields.first().map(|f| f.code.as_str()) {
        Some("unsupported") => Rejection::Version,
        Some("intent") => Rejection::Intent,
        Some("content_conflict") => Rejection::ContentConflict,
        Some("order_conflict") => Rejection::OrderConflict,
        Some("no_room") => Rejection::Full,
        Some("unknown") => Rejection::Unknown,
        _ => Rejection::Archive,
    }
}

fn unknown() -> CoreError {
    invalid("receipt", "unknown", "Не удалось подтвердить квитанцию")
}

fn wrong_intent() -> CoreError {
    invalid(
        "report",
        "intent",
        "Сведения отправки не совпадают с отчётом",
    )
}

fn reply(core: &Core, row: d::Model, report: Descriptor) -> Result<Reply, CoreError> {
    let now = core.now_utc();
    let status = match row.state.as_str() {
        "pending" if row.received_utc > (now - store::TTL).naive_utc() => {
            ReceiptStatus::PendingReview
        }
        "pending" => ReceiptStatus::Rejected,
        "accepted" => ReceiptStatus::Accepted,
        "rejected"
            if row
                .decided_utc
                .is_some_and(|at| at > (now - store::KEEP_REJECTION).naive_utc()) =>
        {
            ReceiptStatus::Rejected
        }
        "rejected" => return Err(unknown()),
        _ => return Err(damaged()),
    };
    Ok(Reply {
        offer: Offer::current(),
        id: Uuid::parse_str(&row.receipt).map_err(|_| damaged())?,
        report,
        status,
    })
}

impl Core {
    /// Вызывается встроенным хостом после проверки подсети, разового допуска и длины.
    pub async fn receive_diagnostic(
        &self,
        intent: Submission,
        bytes: Vec<u8>,
    ) -> Result<Reply, CoreError> {
        let _access = self.try_hold_api_access()?;
        intent.check().map_err(|err| match err {
            Rejection::Version => {
                invalid("report", "unsupported", "Не поддерживается версия обмена")
            }
            _ => wrong_intent(),
        })?;
        if intent.size != bytes.len() as u64 {
            return Err(wrong_intent());
        }
        let report = intent.report;
        let target = DiagnosticOrder::from_order(&report.target_order)?;
        let incoming = store::check_file(self, bytes).await?;
        if incoming.report_id != report.key.report_id.to_string()
            || incoming.revision != i64::from(report.key.revision)
            || incoming.sha256 != hex::encode(report.sha256)
            || incoming.summary.stage != DiagnosticStage::from(report.stage)
            || incoming
                .summary
                .order
                .as_ref()
                .is_some_and(|order| *order != target)
        {
            return Err(wrong_intent());
        }
        let row = store::save(self, incoming, store::Origin::Lan(target)).await?;
        reply(self, row, report)
    }

    pub async fn diagnostic_status(&self, proof: Proof) -> Result<Reply, CoreError> {
        let _access = self.try_hold_api_access()?;
        if !proof.valid() {
            return Err(unknown());
        }
        let report = proof.report;
        let target = DiagnosticOrder::from_order(&report.target_order).map_err(|_| unknown())?;
        let receipt = proof.id.to_string();
        let fingerprint = store::target_hash(&receipt, Some(&target), report.stage.into())?;
        let row = d::Entity::find()
            .filter(d::Column::Receipt.eq(receipt))
            .filter(d::Column::ReportId.eq(report.key.report_id.to_string()))
            .filter(d::Column::Revision.eq(i64::from(report.key.revision)))
            .filter(d::Column::Sha256.eq(hex::encode(report.sha256)))
            .filter(d::Column::TargetHash.eq(fingerprint))
            .one(&self.db)
            .await?
            .ok_or_else(unknown)?;
        reply(self, row, report)
    }
}
