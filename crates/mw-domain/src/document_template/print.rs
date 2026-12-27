//! Геометрия шаблона, известная до подстановки данных заказа.

use super::{
    BARCODE_DIGITS_GAP_MM, Block, BlockBody, CUT_GAP_MM, CopyFilter, FieldError, Layout,
    MAX_BLOCKS, MIN_CONTENT_MM, PicturePosition, Template, check_range, in_range,
    qr_caption_gap_mm,
};

// Сумма размеров в f32 может отличаться от координаты общей границы.
// Допуск меньше шага в 0,001 мм, с которым размеры передаются в Typst.
const EDGE_TOLERANCE_MM: f32 = 0.0001;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PrintSlot {
    Root,
    Column,
    Pictures,
}

#[derive(Clone, Copy)]
pub(super) struct PrintArea {
    left: f32,
    width: f32,
    height: f32,
    font_size_pt: f32,
    has_offsets: bool,
    single_only: bool,
    slot: PrintSlot,
}

impl PrintArea {
    pub(super) fn for_copy(template: &Template) -> Self {
        let page = template.page;
        let (w, h) = page.size.size_mm();
        let (w, h) = if page.landscape { (h, w) } else { (w, h) };
        let m = page.margins_mm;
        let mut width = w - m.left - m.right;
        let mut height = h - m.top - m.bottom;
        match template.layout {
            Layout::TwoAcross => width = (width - CUT_GAP_MM) / 2.0,
            Layout::TwoPerA4 => height = (height - CUT_GAP_MM) / 2.0,
            Layout::OnePerPage | Layout::SheetPerCopy => {}
        }
        Self {
            left: 0.0,
            width,
            height,
            font_size_pt: template.font_size_pt,
            has_offsets: false,
            // При приёме даже одиночный шаблон можно напечатать в двух экземплярах.
            single_only: template.layout == Layout::OnePerPage
                && template.kind != super::DocumentKind::IntakeAct,
            slot: PrintSlot::Root,
        }
    }

    pub(super) fn in_column(self) -> bool {
        self.slot != PrintSlot::Root
    }

    pub(super) fn for_block(
        mut self,
        template: &Template,
        block: &Block,
        at: &str,
        errors: &mut Vec<FieldError>,
    ) -> Self {
        // Учитываем и отступы родительских колонок. У прежних моделей
        // без print, включая узкие этикетки, ограничения не меняются.
        if block.print.is_none() && !self.has_offsets {
            return self;
        }
        let print = block.print.unwrap_or_default();
        let size_pt = match block.body {
            BlockBody::Text {
                size_pt: Some(size),
                ..
            } => size,
            _ => template.font_size_pt,
        };
        let em_mm = size_pt * 25.4 / 72.0;
        for (name, value, max) in [
            ("before_mm", print.before_mm, self.height),
            ("left_mm", print.left_mm, self.width),
            ("right_mm", print.right_mm, self.width),
            ("cell_y_mm", print.cell_y_mm, self.height / 2.0),
            ("gap_mm", print.gap_mm, self.height),
            ("leading_em", print.leading_em, self.height / em_mm),
        ] {
            if let Some(value) = value {
                check_range(errors, format!("{at}.print.{name}"), value, 0.0, max);
            }
        }
        if print.band
            && (template.kind.is_label()
                || self.slot != PrintSlot::Root
                || !matches!(&block.body, BlockBody::Columns { columns, .. } if columns.len() == 2))
        {
            errors.push(FieldError::new(format!("{at}.print.band"), "not_allowed"));
        }
        if print.picture.is_some() && self.slot != PrintSlot::Pictures {
            errors.push(FieldError::new(
                format!("{at}.print.picture"),
                "not_allowed",
            ));
        }
        if print.terms.is_some() && !matches!(block.body, BlockBody::Text { .. }) {
            errors.push(FieldError::new(format!("{at}.print.terms"), "not_allowed"));
        }
        if print.cell_y_mm.is_some() && !matches!(block.body, BlockBody::Fields { .. }) {
            errors.push(FieldError::new(
                format!("{at}.print.cell_y_mm"),
                "not_allowed",
            ));
        }
        let left = print.left_mm.unwrap_or_default();
        let right = print.right_mm.unwrap_or_default();
        let before = print.before_mm.unwrap_or_default();
        if self.slot == PrintSlot::Pictures {
            if left != 0.0 || right != 0.0 || before != 0.0 {
                errors.push(FieldError::with_message(
                    format!("{at}.print"),
                    "not_allowed",
                    "Для рисунка с координатами уберите отступы блока",
                ));
            }
            return self;
        }
        self.has_offsets |= left != 0.0 || right != 0.0 || before != 0.0;
        self.left += left;
        self.width -= left + right;
        self.height -= before;
        if self.width + EDGE_TOLERANCE_MM < MIN_CONTENT_MM {
            errors.push(no_text_room(at));
        }
        let spacing = 2.0 * print.cell_y_mm.unwrap_or_default()
            + print.leading_em.unwrap_or_default() * em_mm;
        if self.height <= spacing {
            errors.push(FieldError::with_message(
                format!("{at}.print"),
                "no_room",
                "Уменьшите вертикальные отступы блока",
            ));
        }
        if self.has_offsets && !self.fits_flow(&block.body) {
            errors.push(FieldError::with_message(
                format!("{at}.print"),
                "no_room",
                "Уменьшите отступы или размер блока, чтобы он помещался в экземпляре",
            ));
        }
        self
    }

    fn fits_flow(self, body: &BlockBody) -> bool {
        let (width, height) = match *body {
            BlockBody::Pattern { size_mm, .. } => (0.0, size_mm.min(self.width)),
            BlockBody::Spacer { mm } => (0.0, mm),
            _ => match picture_size(body, self.width, self.font_size_pt) {
                Some(size) => size,
                None => return true,
            },
        };
        width <= self.width + EDGE_TOLERANCE_MM && height <= self.height + EDGE_TOLERANCE_MM
    }

    pub(super) fn for_column(
        mut self,
        parent: &Block,
        index: usize,
        at: &str,
        errors: &mut Vec<FieldError>,
    ) -> Self {
        let BlockBody::Columns { columns, gap_mm } = &parent.body else {
            return self;
        };
        self.slot = PrintSlot::Column;
        if parent.print.is_some_and(|p| p.band) {
            // Основной текст может оказаться ниже графики и занять всю ширину.
            if index == 1 {
                self.slot = PrintSlot::Pictures;
                validate_pictures(&columns[index], at, parent.copies, self, errors);
            }
        } else {
            let count = columns.len() as f32;
            self.width = (self.width - (count - 1.0) * gap_mm) / count;
            if index == 0
                && parent.print.is_some()
                && self.width + EDGE_TOLERANCE_MM < MIN_CONTENT_MM
            {
                errors.push(no_text_room(at));
            }
        }
        self
    }
}

fn no_text_room(at: &str) -> FieldError {
    FieldError::with_message(
        format!("{at}.print"),
        "no_room",
        "Оставьте под текст не менее 10 мм по ширине",
    )
}

/// Генератор передаёт длины и кегли в Typst с тремя знаками после запятой.
/// При касании границы важно округлить каждую переданную величину отдельно.
fn printed(value: f64) -> f32 {
    ((value * 1000.0).round_ties_even() / 1000.0) as f32
}

/// Высота одной строки от верха прописных до базовой линии в Libertinus Serif.
/// Переносы, подстановки, другие коды и DPI проверяются при вёрстке. Сверка
/// с настоящим Typst в act_static_height_matches_the_printed_baseline_under_codes.
fn line_mm(size_pt: f32) -> f32 {
    const CAP_HEIGHT_EM: f32 = 658.0 / 1000.0;
    size_pt * CAP_HEIGHT_EM * 25.4 / 72.0
}

/// Минимальная ширина и занимаемая высота на данной ширине без DPI.
fn picture_size(body: &BlockBody, width: f32, font_size_pt: f32) -> Option<(f32, f32)> {
    match *body {
        BlockBody::Logo {
            width_mm,
            height_mm,
            ..
        } => Some((width_mm, height_mm)),
        BlockBody::Qr {
            size_mm,
            ref caption,
            ..
        } => {
            let side = f64::from(size_mm.min(width));
            let extra = if caption.trim().is_empty() {
                0.0
            } else {
                printed(qr_caption_gap_mm(side)) + line_mm(0.85 * printed(font_size_pt.into()))
            };
            Some((10.0, printed(side) + extra))
        }
        BlockBody::Barcode {
            height_mm,
            digits,
            stretch,
            ..
        } => {
            // UPC-A с тихими зонами. Защитные штрихи на пять модулей длиннее.
            const MODULES: f64 = 95.0 + 2.0 * 9.0;
            const MIN_MODULE_MM: f64 = 0.25;
            let widest = (f64::from(width) / MODULES).max(MIN_MODULE_MM);
            let module = if stretch { widest } else { widest.min(0.33) };
            let bars = printed(f64::from(height_mm) + 5.0 * module);
            let extra = if digits {
                let digits_pt = printed((module * 24.0).clamp(7.0, 14.0));
                BARCODE_DIGITS_GAP_MM + line_mm(digits_pt)
            } else {
                0.0
            };
            Some(((MODULES * MIN_MODULE_MM) as f32, bars + extra))
        }
        _ => None,
    }
}

fn validate_pictures(
    pictures: &[Block],
    at: &str,
    parent: CopyFilter,
    area: PrintArea,
    errors: &mut Vec<FieldError>,
) {
    // Общее число блоков уже проверено. Не сравниваем попарно заведомо слишком длинный список.
    if pictures.len() > MAX_BLOCKS {
        return;
    }
    let mut placed: Vec<(PicturePosition, f32, CopyFilter)> = Vec::new();
    for (i, block) in pictures.iter().enumerate() {
        let field = format!("{at}.columns.1.{i}.print.picture");
        let Some(pos) = block.print.and_then(|print| print.picture) else {
            errors.push(FieldError::required(field));
            continue;
        };
        let Some((min_width, height)) = picture_size(&block.body, pos.width_mm, area.font_size_pt)
        else {
            errors.push(FieldError::new(field, "not_allowed"));
            continue;
        };
        if !in_range(pos.width_mm, min_width, area.width + EDGE_TOLERANCE_MM)
            || !in_range(
                pos.x_mm,
                area.left,
                area.left + area.width - pos.width_mm + EDGE_TOLERANCE_MM,
            )
            || !in_range(pos.y_mm, 0.0, area.height - height + EDGE_TOLERANCE_MM)
        {
            errors.push(FieldError::with_message(
                field,
                "outside",
                "Проверьте размер рисунка и границы экземпляра",
            ));
            continue;
        }
        if placed.iter().any(|(other, other_height, copies)| {
            let filters = [parent, block.copies, *copies];
            let share_copy = if area.single_only {
                filters == [CopyFilter::Both; 3]
            } else {
                !filters.contains(&CopyFilter::Service) || !filters.contains(&CopyFilter::Client)
            };
            share_copy
                && pos.x_mm + EDGE_TOLERANCE_MM < other.x_mm + other.width_mm
                && other.x_mm + EDGE_TOLERANCE_MM < pos.x_mm + pos.width_mm
                && pos.y_mm + EDGE_TOLERANCE_MM < other.y_mm + other_height
                && other.y_mm + EDGE_TOLERANCE_MM < pos.y_mm + height
        }) {
            errors.push(FieldError::with_message(
                field,
                "overlap",
                "Рисунки на одном экземпляре перекрывают друг друга",
            ));
        }
        placed.push((pos, height, block.copies));
    }
}
