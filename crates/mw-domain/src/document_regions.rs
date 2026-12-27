//! Области предпросмотра относятся только к одной раскладке. Здесь нет содержимого заказа.

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use utoipa::ToSchema;

code_enum! { PageRole {
    Service => "service",
    Client => "client",
    Single => "single",
}}

code_enum! { RegionPart {
    Block => "block",
    Text => "text",
    Label => "label",
    Value => "value",
    SignatureLeft => "signature_left",
    SignatureRight => "signature_right",
    Graphic => "graphic",
}}

code_enum! { LayoutIssueCode {
    Overlap => "overlap",
    Outside => "outside",
    RegionLimit => "region_limit",
    Ambiguous => "ambiguous",
}}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
pub struct LayoutIssue {
    pub path: Vec<usize>,
    pub code: LayoutIssueCode,
}

/// От верхнего левого угла физического листа, в миллиметрах.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS, ToSchema)]
pub struct RectMm {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Видимая область элемента. В `path` идут индексы исходного шаблона, включая
/// колонку и вложенный блок. В `row` передаётся индекс строки до скрытия пустых полей.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, ToSchema)]
pub struct EditorRegion {
    pub role: PageRole,
    pub path: Vec<usize>,
    pub part: RegionPart,
    #[schema(required = true)]
    pub row: Option<usize>,
    pub rect_mm: RectMm,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, ToSchema)]
pub struct EditorPage {
    pub width_mm: f64,
    pub height_mm: f64,
    pub regions: Vec<EditorRegion>,
    pub issues: Vec<LayoutIssue>,
}
