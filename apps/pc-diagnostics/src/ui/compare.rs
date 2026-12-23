//! Файлы сравнения не подменяют текущий отчёт. Для окна фиксируем обе
//! стороны вместе, включая показания из ещё не законченного осмотра.
mod draw;
mod graph;
mod repeat;
mod table;

use super::*;
use crate::{
    Uuid,
    report::{
        self,
        compare::{Comparison, Issue, key},
    },
};
pub(super) use draw::draw;
pub(super) use repeat::repeat_panel;

pub(super) fn explain(issue: Issue) -> &'static str {
    table::reason(issue)
}

pub(super) fn export(a: &Report, b: &Report, result: &Comparison) -> presentation::Tables {
    let tables = table::Tables::new(a, b, result);
    let rows = |tab| {
        tables
            .rows(tab)
            .iter()
            .map(|row| presentation::Change {
                title: row.title.clone(),
                before: row.before.clone(),
                after: row.after.clone(),
                note: row.note.clone(),
                tone: presentation::tone(row.tone),
            })
            .collect()
    };
    presentation::Tables {
        conditions: rows(CompareTab::Conditions),
        devices: rows(CompareTab::Devices),
        checks: rows(CompareTab::Checks),
        smart: rows(CompareTab::Smart),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CompareTab {
    Graph,
    Devices,
    Checks,
    Smart,
    Conditions,
}

#[derive(Default)]
pub(super) struct Workspace {
    pair: Option<Box<ComparisonView>>,
    pending: Option<Uuid>,
    baseline: Option<Arc<Report>>,
}

pub struct ComparisonView {
    before: Arc<Report>,
    after: Arc<Report>,
    primary_first: bool,
    result: Comparison,
    tables: table::Tables,
    confirmed: bool,
    tab: CompareTab,
    detail: Option<(usize, usize)>,
}

impl ComparisonView {
    fn other(&self) -> Arc<Report> {
        if self.primary_first {
            self.after.clone()
        } else {
            self.before.clone()
        }
    }

    fn initial(&self) -> CompareTab {
        if !self.result.metrics.is_empty() {
            CompareTab::Graph
        } else if !self.result.checks.is_empty() {
            CompareTab::Checks
        } else if !self.result.smart.is_empty() {
            CompareTab::Smart
        } else if !self.result.devices.is_empty() {
            CompareTab::Devices
        } else {
            CompareTab::Conditions
        }
    }

    fn repeat_source(&self) -> Option<&Arc<Report>> {
        [&self.before, &self.after]
            .into_iter()
            .find(|r| r.run.profile.is_some() && r.revision > 0)
    }
}

enum Selection {
    Path(PathBuf),
    Cached(Arc<Report>),
}

pub struct CompareJob {
    pub(super) token: Uuid,
    primary: Arc<Report>,
    other: Selection,
    first: Option<bool>,
}

fn primary_first(a: &Report, b: &Report) -> bool {
    if a.report_id == b.report_id {
        return a.revision > 0 && (b.revision == 0 || a.revision < b.revision);
    }
    if a.baseline.is_some_and(|k| k.report_id == b.report_id) {
        return false;
    }
    if b.baseline.is_some_and(|k| k.report_id == a.report_id) {
        return true;
    }
    !matches!((a.stage, b.stage), (Stage::After, Stage::Before))
}

impl CompareJob {
    /// Выполняется вне потока окна и очереди сохранения. Путь берём
    /// только из выбора мастера. Никаких поисков файла по baseline.
    pub fn execute(self) -> UiEvent {
        UiEvent::Compared(self.token, self.build())
    }
    fn build(self) -> Result<Box<ComparisonView>, String> {
        let second = match self.other {
            Selection::Cached(r) => r,
            Selection::Path(path) => Arc::new(
                SavedRevision::open_report(&path)
                    .map_err(|e| e.to_string())?
                    .1,
            ),
        };
        let primary_first = self
            .first
            .unwrap_or_else(|| primary_first(&self.primary, &second));
        let (before, after) = if primary_first {
            (self.primary, second)
        } else {
            (second, self.primary)
        };
        let result = report::compare(&before, &after);
        if let Some(reason) = result.refusal {
            return Err(reason.to_string());
        }
        let mut pair = Box::new(ComparisonView {
            tables: table::Tables::new(&before, &after, &result),
            before,
            after,
            primary_first,
            confirmed: !result.needs_confirmation,
            result,
            tab: CompareTab::Conditions,
            detail: None,
        });
        if pair.confirmed {
            pair.tab = pair.initial();
        }
        Ok(pair)
    }
}

impl ViewState {
    fn current_comparison_source(&self) -> Option<Arc<Report>> {
        self.opened
            .as_ref()
            .map(|o| o.report.clone())
            .or_else(|| self.live.as_ref().map(Session::preview))
    }

    pub(super) fn comparing(&self) -> bool {
        self.comparison.pending.is_some()
    }

    fn schedule_comparison(
        &mut self,
        other: Selection,
        first: Option<bool>,
        effects: &mut Vec<Effect>,
    ) {
        if self.comparing() || self.active_check.is_some() {
            return;
        }
        let Some(primary) = self.current_comparison_source() else {
            return;
        };
        let token = Uuid::new_v4();
        self.comparison.pending = Some(token);
        self.panel = None;
        if !matches!(self.page, Page::Summary(_) | Page::Comparison) {
            self.go(Page::Summary(Tab::Overview));
        }
        effects.push(Effect::Compare(Box::new(CompareJob {
            token,
            primary,
            other,
            first,
        })));
    }

    pub(super) fn compare_path(&mut self, path: PathBuf, effects: &mut Vec<Effect>) {
        self.schedule_comparison(
            Selection::Path(path),
            self.live.is_some().then_some(false),
            effects,
        );
    }

    pub(super) fn compared(
        &mut self,
        token: Uuid,
        reply: Result<Box<ComparisonView>, String>,
    ) -> Result<(), String> {
        if self.comparison.pending != Some(token) {
            return Ok(());
        }
        self.comparison.pending = None;
        let pair = reply?;
        let primary = if pair.primary_first {
            &pair.before
        } else {
            &pair.after
        };
        if self
            .report()
            .is_none_or(|r| r.report_id != primary.report_id)
        {
            return Ok(());
        }
        self.comparison.pair = Some(pair);
        if self.panel.is_none() && matches!(self.page, Page::Summary(_) | Page::Comparison) {
            self.go(Page::Comparison);
        }
        Ok(())
    }

    pub(super) fn compare_action(&mut self, action: Action, effects: &mut Vec<Effect>) {
        if self.comparing() || self.active_check.is_some() {
            return;
        }
        match action {
            Action::Compare | Action::ChooseOther => {
                if action == Action::Compare {
                    if self.opened.is_some() && self.comparison.pair.is_some() {
                        self.go(Page::Comparison);
                        return;
                    }
                    if let Some(other) = self
                        .comparison
                        .pair
                        .as_ref()
                        .map(|p| p.other())
                        .or_else(|| self.comparison.baseline.clone())
                    {
                        self.schedule_comparison(Selection::Cached(other), Some(false), effects);
                        return;
                    }
                }
                self.panel = Some(Panel::Compare);
                self.input.clear();
                self.choose(Picker::Compare, effects);
            }
            Action::RepeatProfile if self.profile_source().is_some() => {
                self.stage = if self.running() {
                    self.report().unwrap().stage
                } else {
                    Stage::After
                };
                self.panel = Some(Panel::RepeatProfile);
            }
            _ if self.page == Page::Comparison && self.panel.is_none() => {
                let Some(pair) = &mut self.comparison.pair else {
                    return;
                };
                match action {
                    Action::ConfirmComparison if !pair.confirmed => {
                        pair.confirmed = true;
                        pair.tab = pair.initial();
                    }
                    Action::Swap => {
                        let next = (!pair.primary_first, Selection::Cached(pair.other()));
                        return self.schedule_comparison(next.1, Some(next.0), effects);
                    }
                    Action::CompareTab(tab) if pair.confirmed => {
                        pair.tab = tab;
                        pair.detail = None;
                    }
                    Action::CompareDetail(i) if pair.tables.rows(pair.tab).get(i).is_some() => {
                        pair.detail = Some((i, self.page_number));
                    }
                    _ => return,
                }
                self.page_number = 0;
            }
            _ => (),
        }
    }

    pub(super) fn back_from_comparison(&mut self) {
        if let Some((_, page)) = self.comparison.pair.as_mut().and_then(|p| p.detail.take()) {
            self.page_number = page;
        } else {
            self.go(Page::Summary(Tab::Overview));
        }
    }
}
