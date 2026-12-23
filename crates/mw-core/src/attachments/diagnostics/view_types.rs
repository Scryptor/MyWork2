//! Сведения для просмотра в карточке. Измерения идут отдельно по выбранному каналу.
use super::DiagnosticReceipt;
use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use utoipa::ToSchema;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticTone {
    Neutral,
    Muted,
    Info,
    Good,
    Warning,
    Problem,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct DiagnosticLine {
    pub label: String,
    pub value: String,
    pub tone: DiagnosticTone,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct DiagnosticDevice {
    pub number: u32,
    pub name: String,
    pub status: String,
    pub tone: DiagnosticTone,
    pub has_driver: bool,
    #[schema(required = true)]
    pub problem_code: Option<u32>,
    pub details: Vec<DiagnosticLine>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct DiagnosticProperty {
    #[schema(required = true)]
    pub device_number: Option<u32>,
    pub label: String,
    pub value: String,
    pub source: String,
    pub missing: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct DiagnosticAttempt {
    pub title: String,
    #[schema(required = true)]
    pub device_number: Option<u32>,
    #[schema(required = true)]
    pub location: Option<String>,
    pub attempt: u32,
    pub at_ms: u64,
    pub method: String,
    pub status: String,
    pub tone: DiagnosticTone,
    pub latest: bool,
    /// Последний подтверждённый итог, даже если более позднюю попытку пропустили.
    pub confirmed: bool,
    pub details: Vec<DiagnosticLine>,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct DiagnosticEvent {
    pub at_ms: u64,
    pub label: String,
    pub details: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct DiagnosticHistory {
    pub prior: bool,
    pub label: String,
    pub code: u32,
    pub count: u64,
    pub last_at: NaiveDateTime,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct DiagnosticPhase {
    pub label: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub completed: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, ToSchema)]
pub struct DiagnosticChannel {
    pub index: u32,
    pub device: String,
    pub label: String,
    pub metric: String,
    pub unit: String,
    pub source: String,
    /// От начала осмотра до начала сравниваемого интервала.
    pub start_ms: u64,
    pub duration_ms: u64,
    pub valid: u32,
    pub gaps: u32,
    #[schema(required = true)]
    pub min: Option<f64>,
    #[schema(required = true)]
    pub mean: Option<f64>,
    #[schema(required = true)]
    pub max: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, ToSchema)]
pub struct DiagnosticPoint {
    pub ms: u64,
    /// Пропущенный отсчёт разрывает линию.
    #[schema(required = true)]
    pub value: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, ToSchema)]
pub struct DiagnosticSeries {
    pub channel: DiagnosticChannel,
    pub phases: Vec<DiagnosticPhase>,
    pub points: Vec<DiagnosticPoint>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, ToSchema)]
pub struct DiagnosticView {
    pub receipt: DiagnosticReceipt,
    pub note: String,
    pub started_at: NaiveDateTime,
    pub elapsed_ms: u64,
    pub highlights: Vec<DiagnosticLine>,
    pub groups: Vec<DiagnosticLine>,
    pub devices: Vec<DiagnosticDevice>,
    pub properties: Vec<DiagnosticProperty>,
    pub checks: Vec<DiagnosticAttempt>,
    pub run: String,
    pub profile: Vec<DiagnosticLine>,
    pub history: Vec<DiagnosticHistory>,
    pub events: Vec<DiagnosticEvent>,
    pub channels: Vec<DiagnosticChannel>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct DiagnosticChange {
    pub title: String,
    pub before: String,
    pub after: String,
    pub note: String,
    pub tone: DiagnosticTone,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, ToSchema)]
pub struct DiagnosticMetric {
    #[schema(required = true)]
    pub before: Option<DiagnosticChannel>,
    #[schema(required = true)]
    pub after: Option<DiagnosticChannel>,
    /// Разница максимумов по исходным значениям, после минус до.
    #[schema(required = true)]
    pub delta: Option<f64>,
    #[schema(required = true)]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, TS, ToSchema)]
pub struct DiagnosticComparison {
    pub before: DiagnosticReceipt,
    pub after: DiagnosticReceipt,
    pub issues: Vec<String>,
    pub needs_confirmation: bool,
    pub conditions: Vec<DiagnosticChange>,
    pub devices: Vec<DiagnosticChange>,
    pub checks: Vec<DiagnosticChange>,
    pub smart: Vec<DiagnosticChange>,
    pub metrics: Vec<DiagnosticMetric>,
}
