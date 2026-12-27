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
        // Прежние колонки и узкие этикетки сохраняют свои ограничения.
        let Some(print) = block.print else {
            return self;
        };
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
        self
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
        // Резервируем место для самой графики. Точную высоту штрихкода с цифрами
        // и QR с подставленной подписью можно измерить только при вёрстке заказа.
        let (min_width, height) = match block.body {
            BlockBody::Logo {
                width_mm,
                height_mm,
                ..
            } => (width_mm, height_mm),
            BlockBody::Qr {
                size_mm,
                ref caption,
                ..
            } => {
                let side = size_mm.min(pos.width_mm);
                let gap = if caption.trim().is_empty() {
                    0.0
                } else {
                    qr_caption_gap_mm(side.into()) as f32
                };
                (10.0, side + gap)
            }
            // UPC-A с тихими зонами, 113 модулей по 0,25 мм без заданного DPI.
            BlockBody::Barcode {
                height_mm, digits, ..
            } => {
                let gap = if digits { BARCODE_DIGITS_GAP_MM } else { 0.0 };
                (113.0 * 0.25, height_mm + gap)
            }
            _ => {
                errors.push(FieldError::new(field, "not_allowed"));
                continue;
            }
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
            let separate =
                filters.contains(&CopyFilter::Service) && filters.contains(&CopyFilter::Client);
            !separate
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
