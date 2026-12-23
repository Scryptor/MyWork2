//! Публичные сведения о приёме. Секрет квитанции ни в один тип сотрудника не входит.
use chrono::NaiveDateTime;
use mw_db::entity::diagnostic;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use utoipa::ToSchema;

use super::damaged;
use crate::{Core, CoreError};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticState {
    Pending,
    Accepted,
    Rejected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticStage {
    Before,
    After,
    Standalone,
}

impl From<pcd::Stage> for DiagnosticStage {
    fn from(stage: pcd::Stage) -> Self {
        match stage {
            pcd::Stage::Before => Self::Before,
            pcd::Stage::After => Self::After,
            pcd::Stage::Standalone => Self::Standalone,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticSource {
    File,
    Lan,
}

impl DiagnosticSource {
    pub(super) fn code(self) -> &'static str {
        match self {
            Self::File => "file",
            Self::Lan => "lan",
        }
    }
}

/// Цифры штрихкода могут начинаться с нуля и не обозначают номер.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum DiagnosticOrder {
    Number { id: i64 },
    Barcode { value: String },
}

impl DiagnosticOrder {
    pub(super) fn from_order(value: &pcd::Order) -> Result<Self, CoreError> {
        if !pcd::delivery::intent::valid_order(value) {
            return Err(super::invalid(
                "order_id",
                "invalid",
                "Укажите номер заказа или штрихкод акта",
            ));
        }
        Ok(match value {
            pcd::Order::Number(id) => Self::Number {
                id: id.parse().map_err(|_| damaged())?,
            },
            pcd::Order::Barcode(value) => Self::Barcode {
                value: value.clone(),
            },
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum InspectionState {
    Running,
    Completed,
    Interrupted,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct DiagnosticSummary {
    pub stage: DiagnosticStage,
    /// Дата снимка по часам проверяемого компьютера в часовом поясе мастерской.
    pub captured_at: NaiveDateTime,
    pub progress: InspectionState,
    pub app_version: String,
    #[schema(required = true)]
    pub order: Option<DiagnosticOrder>,
    #[schema(required = true)]
    pub model: Option<String>,
    #[schema(required = true)]
    pub serial: Option<String>,
    pub demo: bool,
    pub full: bool,
    pub protected: bool,
    pub attempts: u32,
    pub channels: u32,
}

impl DiagnosticSummary {
    pub(super) fn from_report(core: &Core, report: &pcd::Report) -> Result<Self, CoreError> {
        Ok(Self {
            stage: report.stage.into(),
            captured_at: core.local_time(report.captured_at),
            progress: match report.state {
                pcd::State::Running => InspectionState::Running,
                pcd::State::Completed => InspectionState::Completed,
                pcd::State::Interrupted => InspectionState::Interrupted,
            },
            app_version: report.app_version.clone(),
            order: report
                .order
                .as_ref()
                .map(DiagnosticOrder::from_order)
                .transpose()?,
            model: report.machine.model.clone(),
            serial: report.machine.serial.clone(),
            // У отдельной проверки без датчиков в v1 есть только пометка автора.
            demo: report.channels.iter().any(|c| c.source == "demo")
                || report
                    .note
                    .trim_start()
                    .strip_prefix("Учебный пример")
                    .is_some_and(|tail| tail.is_empty() || tail.starts_with(['.', ' ', '\n'])),
            full: report.collection.mode == pcd::CollectionMode::Full,
            protected: report.run.state == pcd::RunState::Protected,
            attempts: report.checks.len() as u32,
            channels: report.channels.len() as u32,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct DiagnosticReceipt {
    pub id: i64,
    pub report_id: String,
    pub revision: u32,
    pub sha256: String,
    pub state: DiagnosticState,
    pub source: DiagnosticSource,
    pub size: i64,
    #[schema(required = true)]
    pub summary: Option<DiagnosticSummary>,
    /// Предложение отправителя. Окончательный выбор хранится отдельно.
    #[schema(required = true)]
    pub target: Option<DiagnosticOrder>,
    #[schema(required = true)]
    pub order_id: Option<i64>,
    pub received_at: NaiveDateTime,
    #[schema(required = true)]
    pub decided_at: Option<NaiveDateTime>,
    #[schema(required = true)]
    pub decided_by: Option<String>,
    #[schema(required = true)]
    pub note: Option<String>,
    pub version: i64,
}

impl TryFrom<diagnostic::Model> for DiagnosticReceipt {
    type Error = CoreError;
    fn try_from(m: diagnostic::Model) -> Result<Self, Self::Error> {
        let state = match m.state.as_str() {
            "pending" => DiagnosticState::Pending,
            "accepted" => DiagnosticState::Accepted,
            "rejected" => DiagnosticState::Rejected,
            _ => return Err(damaged()),
        };
        let source = match m.source.as_str() {
            "file" => DiagnosticSource::File,
            "lan" => DiagnosticSource::Lan,
            _ => return Err(damaged()),
        };
        Ok(Self {
            id: m.id,
            report_id: m.report_id,
            revision: u32::try_from(m.revision).map_err(|_| damaged())?,
            sha256: m.sha256,
            state,
            source,
            size: m.size,
            summary: m
                .summary
                .as_deref()
                .map(serde_json::from_str)
                .transpose()
                .map_err(|_| damaged())?,
            target: m
                .target
                .as_deref()
                .map(serde_json::from_str)
                .transpose()
                .map_err(|_| damaged())?,
            order_id: m.order_id,
            received_at: m.received_at,
            decided_at: m.decided_at,
            decided_by: m.decided_by,
            note: m.note,
            version: m.version,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiagnosticFilter {
    pub order_id: Option<i64>,
    pub limit: u64,
    pub offset: u64,
}

impl Default for DiagnosticFilter {
    fn default() -> Self {
        Self {
            order_id: None,
            limit: 50,
            offset: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct DiagnosticEntry {
    pub receipt: DiagnosticReceipt,
    /// Однозначное совпадение среди живых заказов.
    #[schema(required = true)]
    pub suggested_order_id: Option<i64>,
    pub latest_revision: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct DiagnosticPage {
    pub items: Vec<DiagnosticEntry>,
    pub total: u64,
    /// Для карточки отдельно показываем входящие, подходящие по номеру или штрихкоду.
    pub waiting: Vec<DiagnosticEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct DiagnosticCandidate {
    pub id: i64,
    pub version: i64,
    pub device_type: String,
    pub brand: String,
    pub model: String,
    pub serial: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticWarning {
    DifferentOrder,
    AmbiguousBarcode,
    ModelMismatch,
    SerialMismatch,
    OlderRevision,
    OtherRevisionOrder,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct DiagnosticTarget {
    pub receipt: DiagnosticReceipt,
    pub matches: Vec<DiagnosticCandidate>,
    pub more_matches: bool,
    #[schema(required = true)]
    pub selected: Option<DiagnosticCandidate>,
    #[schema(required = true)]
    pub current_order: Option<DiagnosticCandidate>,
    pub warnings: Vec<DiagnosticWarning>,
    pub latest_revision: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum DiagnosticDecision {
    Accept {
        version: i64,
        order_id: i64,
        order_version: i64,
        reviewed: Vec<DiagnosticWarning>,
        note: String,
    },
    Reject {
        version: i64,
    },
    Move {
        version: i64,
        from_order_id: i64,
        from_order_version: i64,
        order_id: i64,
        order_version: i64,
        reviewed: Vec<DiagnosticWarning>,
        reason: String,
    },
}
