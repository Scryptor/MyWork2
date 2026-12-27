//! Участок потока с независимыми позициями рисунков в пределах экземпляра.
//! Rust задаёт пути и размеры, а Typst видит фактические подстановки и высоты.

use std::fmt::Write;

use crate::model::{Block, BlockBody};

use super::blocks::{Generator, wrappers};
use super::code::CodeBlocks;
use super::page::{CopyRole, mm, pt};
use super::qr::quiet_zone;
use super::text::raw_expr;

/// Не добавляем эти функции в старые шаблоны и в /mw.typ.
/// Сначала измеряем весь рисунок, включая подпись. В порядке модели
/// сдвигаем только новый рисунок, перебирая занятые места сверху вниз.
/// Потом ищем максимальный разрыв между проекциями по X. Между равными
/// интервалами остаётся первый. Допуск соответствует округлению mm().
pub(super) const HELPERS: &str = r#"
#let mw-wrap(width, body) = {
  show regex("\\S+"): it => context {
    if measure(it).width > width { it.text.clusters().join(sym.zws) } else { it }
  }
  body
}
#let mw-band(width, limit, gap, flow, need, pictures) = if flow != none or pictures.any(p => p.body != none) {
  context {
    let eps = 0.0005mm
    let placed = ()
    let rest = ()
    let bottom = 0pt
    for p in pictures {
      if p.body == none { continue }
      let item = block(width: p.width, {
        set text(bottom-edge: "bounds")
        mw-wrap(p.width, p.body)
      })
      let h = measure(item).height
      let y = p.y
      let end = p.x + p.width
      for other in placed.sorted(key: o => o.y) {
        let space = calc.max(p.border, other.border)
        if p.x + eps < other.end + space and end + space > other.x + eps and (
          y + eps < other.bottom + calc.max(other.after, p.border)
          and y + h + calc.max(p.after, other.border) > other.y + eps
        ) {
          y = other.bottom + calc.max(other.after, p.border)
        }
      }
      let outside = p.x < -eps or end > width + eps or y + h > limit + eps
      let draw = (p.mark)(item, y > p.y + eps, outside)
      if outside {
        rest.push((x: calc.max(0pt, calc.min(p.x, width - p.width)), draw: draw))
      } else {
        placed.push((x: p.x, y: y, end: end, bottom: y + h, border: p.border, after: p.after, draw: draw))
        bottom = calc.max(bottom, calc.min(limit, y + h + p.after))
      }
    }
    let (start, free, cursor) = (0pt, 0pt, 0pt)
    for p in placed.sorted(key: p => p.x) {
      let space = calc.max(gap, p.border)
      let room = p.x - space - cursor
      if room > free + eps { (start, free) = (cursor, room) }
      cursor = calc.max(cursor, p.end + space)
    }
    if width - cursor > free + eps { (start, free) = (cursor, width - cursor) }
    let beside = flow != none and placed.len() > 0 and free + eps >= need()
    let h = if beside { measure(flow, width: free).height } else { 0pt }
    if h > limit { beside = false }
    if placed.len() > 0 {
      block(width: 100%, height: calc.max(bottom, if beside { h } else { 0pt }), breakable: false, {
        for p in placed { place(top + left, dx: p.x, dy: p.y, p.draw) }
        if beside { place(top + left, dx: start, block(width: free, flow)) }
      })
    }
    for p in rest { block(width: 100%, inset: (left: p.x), p.draw) }
    if not beside and flow != none { flow }
  }
}
"#;

impl Generator {
    pub(super) fn band(
        &self,
        block: &Block,
        path: &[usize],
        copy: CopyRole,
        width_mm: f64,
        code: &mut CodeBlocks,
    ) -> String {
        let BlockBody::Columns { columns, gap_mm } = &block.body else {
            return "none".into();
        };
        let [text, pictures] = columns.as_slice() else {
            return "none".into();
        };
        let print = block.print.unwrap_or_default();
        let left = f64::from(print.left_mm.unwrap_or_default());
        let limit = self.copy_mm.1 - f64::from(print.before_mm.unwrap_or_default());
        let width = mm(width_mm);
        let mut need = "10mm".to_owned();
        // Даже при фильтре Both в одиночном экземпляре нет надписи о роли.
        let mut visible = text
            .iter()
            .filter(|b| {
                copy.shows(b.copies)
                    && !(copy == CopyRole::Single && matches!(b.body, BlockBody::CopyLabel { .. }))
            })
            .peekable();
        let flow = if visible.peek().is_some() {
            for b in visible {
                let _ = write!(need, ", {}", required_width(b, &width));
            }
            self.flow(text, &[path, &[0]].concat(), copy, width_mm, code)
        } else {
            "none".into()
        };
        let mut items = String::new();
        for (index, picture) in pictures.iter().enumerate() {
            if !copy.shows(picture.copies) {
                continue;
            }
            let Some(pos) = picture.print.and_then(|print| print.picture) else {
                continue;
            };
            let at = [path, &[1, index]].concat();
            let slot_mm = f64::from(pos.width_mm);
            let (mut item, close) = wrappers(picture.print.unwrap_or_default(), None);
            self.block(&mut item, picture, &at, copy, slot_mm, code);
            item.push_str(&close);
            let mark = match &self.marks {
                Some(index) => index.borrow_mut().picture(&at, copy),
                None => "(item, shifted, outside) => item".into(),
            };
            let (border, after) = quiet_zone(&picture.body, slot_mm);
            let _ = writeln!(
                items,
                "(x: {}, y: {}, width: {}, border: {}, after: {}, body: {{{item}}}, mark: {mark}),",
                mm(f64::from(pos.x_mm) - left),
                mm(pos.y_mm.into()),
                mm(slot_mm),
                mm(border),
                mm(after),
            );
        }
        format!(
            "mw-band({width}, {}, {}, {flow}, () => calc.max({need}), ({items}))",
            mm(limit),
            mm((*gap_mm).into())
        )
    }
}

/// Для обычного текста нужна хотя бы первая часть до пробела, для строки
/// без переноса — вся строка. Данные не записываем в исходник. Блоки с
/// собственной раскладкой безопасно остаются в потоке на всю ширину.
fn required_width(block: &Block, width: &str) -> String {
    let print = block.print.unwrap_or_default();
    let inset = print.left_mm.unwrap_or_default() + print.right_mm.unwrap_or_default();
    match &block.body {
        BlockBody::Text {
            text,
            size_pt,
            bold,
            one_line,
            frame,
            numbered: false,
            ..
        } => {
            let raw = raw_expr(text);
            let first = if *one_line {
                raw
            } else {
                format!(r#"({raw}).trim().split(regex("\\s+")).first()"#)
            };
            let size = size_pt.map_or_else(String::new, |s| format!("size: {}, ", pt(s.into())));
            let weight = if *bold { "weight: \"bold\", " } else { "" };
            let inset = mm(f64::from(inset) + if *frame { 4.0 } else { 0.0 });
            format!("{inset} + calc.max(10mm, measure(text({size}{weight}{first})).width)")
        }
        BlockBody::Spacer { .. } | BlockBody::Separator {} => mm((inset + 10.0).into()),
        BlockBody::CopyLabel { .. } => format!(
            r#"{} + measure(text(style: "italic", "Экземпляр")).width"#,
            mm(inset.into())
        ),
        _ => width.to_owned(),
    }
}
