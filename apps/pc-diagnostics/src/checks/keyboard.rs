//! Состояния отдельных позиций. Нет журнала, текста и идентификатора источника.
use super::key_catalog::{
    KeyCode, KeyMatch, KeySignal, catalog, layout_ids, position, resolve_key,
};
use crate::{CheckDetails, ExtraKey, ExtraKeyResult as Extra, Layout};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyEvent {
    Down(KeySignal),
    Repeat(KeySignal),
    Up(KeySignal),
    Command(u16),
    Blur,
}

impl KeyEvent {
    pub fn from_key(vk: u8, lp: u32, down: bool) -> Self {
        let mut scan = ((lp >> 16) & 0xff) as u16;
        if scan != 0 && lp & (1 << 24) != 0 {
            scan |= 0xe000;
        }
        let key = KeySignal::new(scan, vk);
        if !down {
            Self::Up(key)
        } else if lp & (1 << 30) != 0 {
            Self::Repeat(key)
        } else {
            Self::Down(key)
        }
    }

    pub fn from_command(lp: u32) -> Option<Self> {
        let code = (lp >> 16) as u16;
        // FAPPCOMMAND_KEY = 0. Не отмечаем команды мыши как клавиши.
        (code & 0xf000 == 0).then_some(Self::Command(code))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mark {
    Retry,
    Skipped,
    Failed,
    Stuck,
    Excluded,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
pub enum KeyState {
    #[default]
    Untested,
    Skipped,
    Signal,
    Passed,
    Failed,
    Stuck,
    Excluded,
}

pub struct KeyMap {
    pub held: BTreeSet<&'static str>,
    pub selected: Option<KeyMatch>,
    layout: Layout,
    states: BTreeMap<&'static str, KeyState>,
    excluded_signals: BTreeSet<&'static str>,
    unknown: BTreeMap<KeyCode, KeyMatch>,
}

impl Default for KeyMap {
    fn default() -> Self {
        Self {
            held: BTreeSet::new(),
            selected: None,
            layout: Layout::Full104,
            states: BTreeMap::new(),
            excluded_signals: BTreeSet::new(),
            unknown: BTreeMap::new(),
        }
    }
}

impl KeyMap {
    pub fn layout(&self) -> Layout {
        self.layout
    }

    pub fn set_layout(&mut self, layout: Layout) {
        self.layout = layout;
        if let Some(KeyMatch::Known(id)) = self.selected
            && self.extra(id).is_none()
            && !position(id).is_some_and(|p| p.in_layout(layout))
        {
            self.selected = None;
        }
    }

    pub fn state(&self, id: &str) -> KeyState {
        self.states.get(id).copied().unwrap_or_default()
    }

    fn extra(&self, id: &str) -> Option<Extra> {
        match self.state(id) {
            KeyState::Passed => Some(Extra::Passed),
            KeyState::Signal => Some(Extra::Observed),
            // Вне схемы v1 хранит только сам сигнал. На схеме остаётся отметка мастера.
            KeyState::Excluded if self.excluded_signals.contains(id) => Some(Extra::Observed),
            KeyState::Failed => Some(Extra::Failed),
            KeyState::Stuck => Some(Extra::Stuck),
            _ => None,
        }
    }

    pub fn mark(&mut self, id: &str, mark: Mark) {
        let Some(p) = position(id) else {
            return;
        };
        let on_board = p.in_layout(self.layout);
        if !on_board && (self.extra(id).is_none() || matches!(mark, Mark::Skipped | Mark::Excluded))
        {
            return;
        }
        self.held.remove(p.id);
        self.excluded_signals.remove(p.id);
        self.states.insert(
            p.id,
            match mark {
                Mark::Retry if on_board => KeyState::Untested,
                Mark::Retry => KeyState::Signal,
                Mark::Skipped => KeyState::Skipped,
                Mark::Stuck => KeyState::Stuck,
                Mark::Failed => KeyState::Failed,
                Mark::Excluded => KeyState::Excluded,
            },
        );
    }

    pub fn handle(&mut self, input: KeyEvent) {
        use KeyEvent::*;
        let signal = match input {
            Blur => {
                self.held.clear();
                return;
            }
            Repeat(_) => return,
            Command(n) => KeySignal::Command(n),
            Down(s) | Up(s) => s,
        };
        let key = resolve_key(signal);
        match key {
            KeyMatch::Ignored => return,
            KeyMatch::Unknown(code) | KeyMatch::Ambiguous(code) => {
                self.unknown.insert(code, key);
            }
            KeyMatch::Known(id) => {
                let state = self.states.entry(id).or_default();
                if matches!(*state, KeyState::Untested | KeyState::Skipped) {
                    *state = KeyState::Signal;
                } else if *state == KeyState::Excluded {
                    self.excluded_signals.insert(id);
                }
                // Отметки мастера снимаются только явным повтором.
                match input {
                    Down(KeySignal::Physical { .. }) => {
                        self.held.insert(id);
                    }
                    Up(KeySignal::Physical { .. })
                        if self.held.remove(id) && *state == KeyState::Signal =>
                    {
                        *state = KeyState::Passed;
                    }
                    _ => (),
                }
            }
        }
        self.selected = Some(key);
    }

    pub fn tiles(&self) -> Vec<KeyMatch> {
        catalog()
            .iter()
            .filter(|p| !p.in_layout(self.layout) && self.extra(p.id).is_some())
            .map(|p| KeyMatch::Known(p.id))
            .chain(self.unknown.values().copied())
            .collect()
    }

    pub fn result(&self) -> KeySummary {
        let mut result = KeySummary {
            layout: self.layout,
            passed: vec![],
            stuck: vec![],
            failed: vec![],
            untested: vec![],
            excluded: vec![],
            extra: vec![],
            unknown_seen: !self.unknown.is_empty(),
        };
        for id in layout_ids(self.layout) {
            let group = match self.state(id) {
                KeyState::Passed => &mut result.passed,
                KeyState::Stuck => &mut result.stuck,
                KeyState::Failed => &mut result.failed,
                KeyState::Excluded => &mut result.excluded,
                _ => &mut result.untested,
            };
            group.push(id.to_owned());
        }
        for &id in self.states.keys() {
            if !position(id).unwrap().in_layout(self.layout)
                && let Some(outcome) = self.extra(id)
            {
                result.extra.push(ExtraKey {
                    id: id.into(),
                    result: outcome,
                });
            }
        }
        result
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KeySummary {
    pub layout: Layout,
    pub passed: Vec<String>,
    pub stuck: Vec<String>,
    pub failed: Vec<String>,
    pub untested: Vec<String>,
    pub excluded: Vec<String>,
    pub extra: Vec<ExtraKey>,
    pub unknown_seen: bool,
}

impl KeySummary {
    pub fn denominator(&self) -> usize {
        self.passed.len() + self.stuck.len() + self.failed.len() + self.untested.len()
    }
    pub fn details(&self) -> CheckDetails {
        CheckDetails {
            layout: Some(self.layout),
            passed: Some(self.passed.clone()),
            failed: Some(self.failed.clone()),
            stuck: Some(self.stuck.clone()),
            untested: Some(self.untested.clone()),
            excluded: Some(self.excluded.clone()),
            extra: Some(self.extra.clone()),
            unknown_seen: Some(self.unknown_seen),
            ..Default::default()
        }
    }
}
