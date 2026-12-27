//! Номер служебной метки имеет смысл только в текущем файле генератора. Пути,
//! роли и исходные номера строк не читаем из Typst-кода.

use mw_domain::document_regions::{LayoutIssueCode, PageRole, RegionPart};
use typst::foundations::{Content, ContextElem};
use typst::layout::GridCell;
use typst::model::TableCell;
use typst::syntax::Source;

use super::page::CopyRole;
use crate::model::BlockBody;

const PREFIX: &str = "mw-region-";

pub(crate) struct Target {
    pub role: PageRole,
    pub path: Vec<usize>,
    pub part: RegionPart,
    pub row: Option<usize>,
    pub issue: Option<LayoutIssueCode>,
}

#[derive(Default)]
pub(crate) struct MarkerIndex {
    pub targets: Vec<Target>,
    pub source: Option<Source>,
}

impl MarkerIndex {
    fn register(
        &mut self,
        path: &[usize],
        copy: CopyRole,
        part: RegionPart,
        row: Option<usize>,
    ) -> usize {
        let id = self.targets.len();
        self.targets.push(Target {
            role: copy.into(),
            path: path.to_vec(),
            part,
            row,
            issue: None,
        });
        id
    }

    pub(super) fn block(
        &mut self,
        path: &[usize],
        copy: CopyRole,
        body: &BlockBody,
    ) -> Option<String> {
        let part = match body {
            BlockBody::Text { .. } => RegionPart::Text,
            BlockBody::Barcode { .. }
            | BlockBody::Logo { .. }
            | BlockBody::Qr { .. }
            | BlockBody::Pattern { .. } => RegionPart::Graphic,
            BlockBody::Separator {} | BlockBody::CopyLabel { .. } | BlockBody::TypstCode { .. } => {
                RegionPart::Block
            }
            // Ячейки содержат собственные метки. Пробелы не рисуются.
            BlockBody::Fields { .. }
            | BlockBody::Signatures { .. }
            | BlockBody::Columns { .. }
            | BlockBody::Spacer { .. }
            | BlockBody::CalibrationMarks {} => return None,
        };
        let id = self.register(path, copy, part, None);
        Some(format!("{PREFIX}{id}"))
    }

    /// В готовую страницу попадает только выбранная после измерения ветвь.
    /// У всех ветвей одна цель в шаблоне, даже если движок сдвинул рисунок.
    pub(super) fn picture(&mut self, path: &[usize], copy: CopyRole) -> String {
        let [normal, shifted, outside] = [
            None,
            Some(LayoutIssueCode::Overlap),
            Some(LayoutIssueCode::Outside),
        ]
        .map(|issue| {
            let id = self.register(path, copy, RegionPart::Graphic, None);
            self.targets[id].issue = issue;
            format!("context {{/*{PREFIX}{id}*/ item}}")
        });
        format!(
            "(item, shifted, outside) => if outside {{ {outside} }} else if shifted {{ {shifted} }} else {{ {normal} }}"
        )
    }

    /// Сохраняем пару штатных тегов ячейки. Дополнительный тег здесь
    /// меняет вложенность фреймов и округление координат при печати.
    pub(super) fn cells(
        &mut self,
        path: &[usize],
        copy: CopyRole,
        row: Option<usize>,
        values: [String; 2],
    ) -> [String; 2] {
        let (kind, parts) = if row.is_some() {
            ("table", [RegionPart::Label, RegionPart::Value])
        } else {
            (
                "grid",
                [RegionPart::SignatureLeft, RegionPart::SignatureRight],
            )
        };
        let mut mark = |part, body| {
            let id = self.register(path, copy, part, row);
            format!("{kind}.cell(/*{PREFIX}{id}*/{body})")
        };
        let [left, right] = values;
        [mark(parts[0], left), mark(parts[1], right)]
    }

    pub(crate) fn generated_grid_cell(&self, elem: &Content) -> bool {
        elem.is::<GridCell>()
            && self
                .source
                .as_ref()
                .is_some_and(|source| elem.span().id() == Some(source.id()))
    }

    pub(crate) fn marked(&self, elem: &Content) -> Option<usize> {
        let prefix = if elem.is::<TableCell>() {
            "table.cell(/*"
        } else if elem.is::<GridCell>() {
            "grid.cell(/*"
        } else if elem.is::<ContextElem>() {
            "{/*"
        } else {
            return None;
        };
        let source = self.source.as_ref()?;
        // find проверяет FileId. Одинаковый комментарий в отдельном файле
        // авторского кода не может подменить путь из нашего индекса.
        let node = source.find(elem.span())?;
        let text = source.text().get(node.range())?;
        let id = text
            .strip_prefix(prefix)?
            .strip_prefix(PREFIX)?
            .split_once("*/")?
            .0
            .parse::<usize>()
            .ok()?;
        (id < self.targets.len()).then_some(id)
    }
}
