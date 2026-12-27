//! Обходим готовые страницы в том же порядке и с теми же преобразованиями,
//! что и при выводе в PNG. По тексту или положению блока в шаблоне не ищем.

use std::collections::{BTreeMap, HashMap, HashSet};

use mw_domain::document_regions::{
    EditorPage, EditorRegion, LayoutIssue, LayoutIssueCode, RectMm, RegionPart,
};
use typst::foundations::StyleChain;
use typst::introspection::{Location, Tag};
use typst::layout::{Abs, Frame, FrameItem, GridCell, Point, Rect, Transform};
use typst::model::TableCell;
use typst::utils::Numeric;
use typst::visualize::{Curve, CurveItem};
use typst_layout::PagedDocument;

use crate::typst_gen::markers::MarkerIndex;

const MAX_REGIONS: usize = 4096;

pub(crate) fn collect_regions(doc: &PagedDocument, marks: &MarkerIndex) -> Vec<EditorPage> {
    let mut collector = Collector::default();
    let mut pages = Vec::new();
    let mut flow = None;
    for page in doc.pages() {
        let bounds = Rect::from_pos_size(Point::zero(), page.frame.size());
        let mut fragments = Fragments::default();
        collector.walk(
            &page.frame,
            Space {
                transform: Transform::identity(),
                clip: bounds,
                clipped: false,
            },
            marks,
            &mut flow,
            &mut fragments,
        );
        fragments.fit_cells(marks);
        pages.push((bounds, fragments));
    }
    collector.ambiguous.extend(collector.open.values());
    pages
        .into_iter()
        .map(|(bounds, fragments)| fragments.build(bounds, marks, &collector.ambiguous))
        .collect()
}

#[derive(Default)]
struct Collector {
    /// Метки, в том числе те, которые закроются на следующем листе.
    open: HashMap<Location, usize>,
    seen: HashSet<usize>,
    ambiguous: HashSet<usize>,
    /// Продолжение ячейки получает FrameParent вместо новых меток.
    cells: HashMap<Location, usize>,
    /// В колонках два потока могут продолжаться на одном и том же листе.
    columns: HashMap<Location, Option<usize>>,
}

impl Collector {
    fn walk(
        &mut self,
        frame: &Frame,
        space: Space,
        marks: &MarkerIndex,
        flow: &mut Option<usize>,
        fragments: &mut Fragments,
    ) {
        for (index, (pos, item)) in frame.items().enumerate() {
            let at = space.at(*pos);
            match item {
                FrameItem::Tag(Tag::Start(elem, flags)) => {
                    let Some(loc) = elem.location() else { continue };
                    let Some(id) = marks.marked(elem) else {
                        if flags.tagged && marks.generated_grid_cell(elem) {
                            self.columns.insert(loc, None);
                        }
                        continue;
                    };
                    let cell = elem.is::<TableCell>() || elem.is::<GridCell>();
                    if !self.seen.insert(id) {
                        self.ambiguous.insert(id);
                    }
                    self.open.insert(loc, id);
                    if cell {
                        self.cells.insert(loc, id);
                        let mut area = Rect::new(*pos, frame.size().to_point());
                        if frame.kind().is_hard()
                            && let Some(cell) = elem.to_packed::<TableCell>()
                        {
                            // Typst встраивает короткую строку без рамок прямо в поток
                            // страницы. Его низ может лежать за следующими блоками.
                            let inset = cell
                                .inset
                                .get(StyleChain::default())
                                .custom()
                                .unwrap_or_default();
                            let start = pos.y + inset.top.unwrap_or_default().abs.abs;
                            let items = &frame.items().as_slice()[index + 1..];
                            area.max.y = inline_bottom(items, loc, start)
                                + inset.bottom.unwrap_or_default().abs.abs;
                        }
                        if let Some(rect) = space.visible(area) {
                            fragments.cells.insert(id, rect);
                        }
                    } else if let Some(previous) = flow.replace(id) {
                        self.ambiguous.extend([previous, id]);
                    }
                }
                FrameItem::Tag(Tag::End(loc, ..)) => {
                    if let Some(id) = self.open.remove(loc)
                        && *flow == Some(id)
                    {
                        *flow = None;
                    }
                }
                FrameItem::Group(group) => {
                    let mut child = at;
                    child.transform = child.transform.pre_concat(group.transform);
                    if let Some(clip) = &group.clip {
                        child.clipped = true;
                        child.clip = child.intersect(clip.bbox(None));
                    }
                    // При наклонной или скруглённой обрезке в углах охватывающего
                    // прямоугольника могут остаться полностью невидимые элементы.
                    if child.clipped
                        && let Some(id) = *flow
                        && (!child.axis_aligned()
                            || group.clip.as_ref().is_some_and(|c| !rectangular(c)))
                    {
                        self.ambiguous.insert(id);
                    }
                    if let Some(parent) = group.parent {
                        if let Some(&id) = self.cells.get(&parent.location)
                            && let Some(rect) = child
                                .visible(Rect::from_pos_size(Point::zero(), group.frame.size()))
                        {
                            fragments.cells.insert(id, rect);
                        }
                        if let Some(mut column) = self.columns.remove(&parent.location) {
                            self.walk(&group.frame, child, marks, &mut column, fragments);
                            self.columns.insert(parent.location, column);
                            continue;
                        }
                    }
                    self.walk(&group.frame, child, marks, flow, fragments);
                }
                FrameItem::Text(text) => {
                    if let Some(id) = *flow {
                        fragments.add(id, at.visible(text.bbox()));
                    }
                }
                FrameItem::Shape(shape, _) => {
                    if let Some(id) = *flow {
                        // fill-line и short-line рисуют только нижнюю грань
                        // пустого box. Область должна включать и место для ввода.
                        let rect = if marks.targets[id].part == RegionPart::Text
                            && frame.kind().is_hard()
                            && frame.items().len() == 1
                        {
                            space.visible(Rect::from_pos_size(Point::zero(), frame.size()))
                        } else {
                            at.visible(shape.bbox(true))
                        };
                        fragments.add(id, rect);
                    }
                }
                FrameItem::Image(_, size, _) => {
                    if let Some(id) = *flow {
                        fragments.add(id, at.visible(Rect::from_pos_size(Point::zero(), *size)));
                    }
                }
                FrameItem::Link(..) => {}
            }
        }
    }
}

/// У текста в шаблонах нижняя граница строки совпадает с базовой линией.
/// Для линии ввода берём нижний край всего контейнера.
fn inline_bottom(items: &[(Point, FrameItem)], loc: Location, start: Abs) -> Abs {
    let mut bottom = start;
    for (pos, item) in items {
        match item {
            FrameItem::Tag(Tag::End(end, ..)) if *end == loc => break,
            FrameItem::Text(_) => bottom = bottom.max(pos.y),
            FrameItem::Group(g) => bottom = bottom.max(pos.y + g.frame.height()),
            _ => {}
        }
    }
    bottom
}

fn rectangular(clip: &Curve) -> bool {
    use CurveItem::{Close, Line, Move};
    matches!(
        clip.0.as_slice(),
        [Move(a), Line(b), Line(c), Line(d), Close]
            if a.y == b.y && b.x == c.x && c.y == d.y && d.x == a.x
    )
}

#[derive(Clone, Copy)]
struct Space {
    transform: Transform,
    clip: Rect,
    clipped: bool,
}

impl Space {
    fn axis_aligned(self) -> bool {
        let t = self.transform;
        (t.kx.is_zero() && t.ky.is_zero()) || (t.sx.is_zero() && t.sy.is_zero())
    }

    fn at(self, pos: Point) -> Self {
        Self {
            transform: self
                .transform
                .pre_concat(Transform::translate(pos.x, pos.y)),
            ..self
        }
    }

    fn intersect(self, rect: Rect) -> Rect {
        // У глифов ось Y направлена вверх. У повёрнутого рисунка
        // крайними могут стать любые два угла.
        let a = rect.min.transform(self.transform);
        let b = rect.max.transform(self.transform);
        let c = Point::new(rect.min.x, rect.max.y).transform(self.transform);
        let d = Point::new(rect.max.x, rect.min.y).transform(self.transform);
        Rect::new(
            a.min(b).min(c).min(d).max(self.clip.min),
            a.max(b).max(c).max(d).min(self.clip.max),
        )
    }

    fn visible(self, rect: Rect) -> Option<Rect> {
        if !rect.size().is_finite() {
            return None;
        }
        let visible = self.intersect(rect);
        let size = visible.size();
        (size.is_finite() && size.x > Abs::zero() && size.y > Abs::zero()).then_some(visible)
    }
}

#[derive(Default)]
struct Fragments {
    ink: BTreeMap<usize, Rect>,
    cells: BTreeMap<usize, Rect>,
}

impl Fragments {
    fn add(&mut self, id: usize, rect: Option<Rect>) {
        if let Some(rect) = rect {
            self.ink
                .entry(id)
                .and_modify(|area| {
                    area.min = area.min.min(rect.min);
                    area.max = area.max.max(rect.max);
                })
                .or_insert(rect);
        }
    }

    fn fit_cells(&mut self, marks: &MarkerIndex) {
        // Оба тега стоят в левом верхнем углу. При встраивании в общий
        // фрейм ограничиваем ячейку началом соседней колонки и следующей
        // строки. В подписях колонки равны, между ними есть зазор.
        let mut next_row = None;
        let mut right = None;
        for (id, mut rect) in std::mem::take(&mut self.cells).into_iter().rev() {
            let target = &marks.targets[id];
            if let Some((role, path, row, top)) = next_row
                && target.role == role
                && &target.path == path
                && target.row != row
            {
                rect.max.y = rect.max.y.min(top);
            }
            if matches!(target.part, RegionPart::Value | RegionPart::SignatureRight) {
                right = Some((id, rect));
            } else {
                if let Some((other, b)) = right.take()
                    && other == id + 1
                {
                    let end = if target.part == RegionPart::SignatureLeft {
                        rect.min.x + b.size().x
                    } else {
                        b.min.x
                    };
                    rect.max.x = rect.max.x.min(end);
                    rect.max.y = rect.max.y.max(b.max.y);
                    if let Some(value) = self.ink.get_mut(&other) {
                        value.max.y = rect.max.y;
                    }
                }
                next_row = Some((target.role, &target.path, target.row, rect.min.y));
            }
            self.add(id, Some(rect));
        }
    }

    fn build(self, bounds: Rect, marks: &MarkerIndex, ambiguous: &HashSet<usize>) -> EditorPage {
        let mut page = EditorPage {
            width_mm: bounds.size().x.to_mm(),
            height_mm: bounds.size().y.to_mm(),
            regions: Vec::new(),
            issues: Vec::new(),
        };
        if self.ink.len() > MAX_REGIONS {
            if let Some((&id, _)) = self.ink.iter().nth(MAX_REGIONS) {
                page.issues.push(LayoutIssue {
                    path: marks.targets[id].path.clone(),
                    code: LayoutIssueCode::RegionLimit,
                });
            }
            return page;
        }
        for (id, rect) in self.ink {
            let target = &marks.targets[id];
            let size = rect.size();
            if let Some(code) = target.issue {
                page.issues.push(LayoutIssue {
                    path: target.path.clone(),
                    code,
                });
            }
            if ambiguous.contains(&id) || size.x <= Abs::zero() || size.y <= Abs::zero() {
                page.issues.push(LayoutIssue {
                    path: target.path.clone(),
                    code: LayoutIssueCode::Ambiguous,
                });
                continue;
            }
            page.regions.push(EditorRegion {
                path: target.path.clone(),
                role: target.role,
                part: target.part,
                row: target.row,
                rect_mm: RectMm {
                    x: rect.min.x.to_mm(),
                    y: rect.min.y.to_mm(),
                    width: size.x.to_mm(),
                    height: size.y.to_mm(),
                },
            });
        }
        page
    }
}
