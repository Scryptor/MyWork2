//! Физические позиции сохраняют место независимо от раскладки Windows.
//! Выбор и итог — действия мышью, клавиши принадлежат только схеме.
use super::{scene::*, *};
use crate::{
    CheckDetails, CheckStatus, ExtraKeyResult, Layout,
    checks::{
        key_catalog::{KeyCode, KeyMatch, Position, catalog, position},
        keyboard::{KeyEvent, KeyMap, KeyState, Mark},
    },
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyboardAction {
    Select(KeyMatch),
    Layout(Layout),
    Mark(Mark),
    Finish,
    Verdict(CheckStatus),
}

impl ViewState {
    pub(super) fn signal_active(&self) -> bool {
        self.now.monotonic_ms < self.signal_until
    }

    pub(super) fn key_input(
        &mut self,
        input: KeyEvent,
        effects: &mut Vec<Effect>,
    ) -> Result<(), String> {
        if self.test_owns_keys() && !matches!(input, KeyEvent::Repeat(_)) {
            self.keys.handle(input);
            self.follow_key = true;
            self.signal_until = if matches!(input, KeyEvent::Command(_))
                || matches!(input, KeyEvent::Up(_))
                    && !matches!(self.keys.selected,Some(KeyMatch::Known(id)) if self.keys.state(id)!=KeyState::Signal)
            {
                self.now.monotonic_ms.saturating_add(260)
            } else {
                0
            };
            self.manual_progress(self.keys.result().details(), effects)?;
        }
        Ok(())
    }

    pub(super) fn keyboard_action(
        &mut self,
        action: KeyboardAction,
        effects: &mut Vec<Effect>,
    ) -> Result<(), String> {
        use KeyboardAction::*;
        if self.page != Page::Test(CheckId::KeyboardKeys) {
            return Ok(());
        }
        let Some(i) = self.active_check else {
            return Ok(());
        };
        if let Verdict(status) = action {
            if self.panel == Some(Panel::Verdict) && allowed(&self.keys, status) {
                self.set_outcome(i, status, self.keys.result().details())?;
                self.panel = None;
                self.check_finished(i, effects);
            }
            return Ok(());
        }
        if !self.test_owns_keys() {
            return Ok(());
        }
        self.signal_until = 0;
        match action {
            Layout(layout) => {
                self.keys.set_layout(layout);
                self.page_number = 0;
            }
            Select(key) => {
                if matches!(key,KeyMatch::Known(id) if position(id).is_some_and(|p|p.in_layout(self.keys.layout())))
                    || self.keys.tiles().contains(&key)
                {
                    self.keys.selected = Some(key);
                }
                return Ok(());
            }
            Mark(mark) => {
                if let Some(KeyMatch::Known(id)) = self.keys.selected {
                    self.keys.mark(id, mark);
                }
            }
            Finish => {
                self.panel = Some(Panel::Verdict);
                return Ok(());
            }
            Verdict(_) => unreachable!(),
        }
        self.manual_progress(self.keys.result().details(), effects)
    }
}

fn allowed(keys: &KeyMap, status: CheckStatus) -> bool {
    match status {
        CheckStatus::Observed | CheckStatus::Failed => true,
        CheckStatus::Passed => {
            let r = keys.result();
            (!r.passed.is_empty() || r.extra.iter().any(|e| e.result == ExtraKeyResult::Passed))
                && r.failed.is_empty()
                && r.stuck.is_empty()
                && !r
                    .extra
                    .iter()
                    .any(|e| matches!(e.result, ExtraKeyResult::Stuck | ExtraKeyResult::Failed))
        }
        _ => false,
    }
}

fn observation(d: &CheckDetails) -> String {
    let count = |ids: &Option<Vec<String>>| ids.as_ref().map_or(0, Vec::len);
    let additional = |status| {
        d.extra
            .iter()
            .flatten()
            .filter(|key| key.result == status)
            .count()
    };
    let total = count(&d.passed) + count(&d.failed) + count(&d.stuck) + count(&d.untested);
    format!(
        "Проверено {} из {}   ·   Залипает {}   ·   Нет отклика {}",
        count(&d.passed),
        total,
        count(&d.stuck) + additional(ExtraKeyResult::Stuck),
        count(&d.failed) + additional(ExtraKeyResult::Failed)
    )
}

fn extra_info(d: &CheckDetails) -> String {
    let count = d.extra.as_ref().map_or(0, Vec::len);
    let unknown = if d.unknown_seen == Some(true) {
        "   ·   Есть неизвестные"
    } else {
        ""
    };
    format!("Дополнительные клавиши   ·   известных {count}{unknown}")
}

pub(super) fn result(s: &mut Scene, c: &crate::Check, b: Rect) {
    let top = (b.h - 112) / 2;
    let (label, color) = summary::check_status(c.status);
    s.label(b.row(top, 29), label, 20, color, true, Align::Left);
    s.label(
        b.row(top + 31, 26),
        observation(&c.details),
        16,
        LIGHT,
        true,
        Align::Left,
    );
    s.label(
        b.row(top + 57, 26),
        extra_info(&c.details),
        15,
        SOFT,
        false,
        Align::Left,
    );
    s.label(b.row(top + 83, 26), &c.note, 15, MUTED, false, Align::Left);
}

pub(super) fn verdict(s: &mut Scene, v: &ViewState, b: Rect) {
    let d = v.keys.result().details();
    s.label(
        b.row(0, 29),
        observation(&d),
        if s.compact { 15 } else { 18 },
        AQUA,
        true,
        Align::Left,
    );
    s.label(b.row(30, 27), extra_info(&d), 15, LIGHT, false, Align::Left);
    s.label(
        b.row(65, 28),
        "Оцените только проверенные клавиши. Остальные останутся непроверенными.",
        15,
        SOFT,
        false,
        Align::Left,
    );
    s.label(
        b.row(94, 28),
        "Если для вывода мало данных, сохраните наблюдение.",
        15,
        MUTED,
        false,
        Align::Left,
    );
    for (i, (status, label, style)) in [
        (CheckStatus::Passed, "Работают", Style::Primary),
        (CheckStatus::Failed, "Есть дефект", Style::Danger),
        (CheckStatus::Observed, "Сохранить наблюдение", Style::Normal),
    ]
    .into_iter()
    .enumerate()
    {
        s.button(
            b.row(b.h - 55, 45).column(i as i32, 3, 10),
            label,
            Action::Keyboard(KeyboardAction::Verdict(status)),
            if allowed(&v.keys, status) {
                style
            } else {
                Style::Disabled
            },
        );
    }
}

// Координаты в четвертях ширины клавиши. Ряды и блоки следуют порядку CSV.
fn units(i: i32) -> (i32, i32, i32, i32) {
    match i {
        0 => (0, 0, 4, 1),
        1..=12 => (8 + 4 * (i - 1) + 2 * ((i - 1) / 4), 0, 4, 1),
        13..=15 => (62 + 4 * (i - 13), 0, 4, 1),
        16..=28 => (4 * (i - 16), 1, 4, 1),
        29 => (52, 1, 8, 1),
        30 => (0, 2, 6, 1),
        31..=42 => (6 + 4 * (i - 31), 2, 4, 1),
        43 => (54, 2, 6, 1),
        44 => (0, 3, 7, 1),
        45..=55 => (7 + 4 * (i - 45), 3, 4, 1),
        56 => (51, 3, 9, 1),
        57 => (0, 4, 9, 1),
        58..=67 => (9 + 4 * (i - 58), 4, 4, 1),
        68 => (49, 4, 11, 1),
        69..=71 => (5 * (i - 69), 5, 5, 1),
        72 => (15, 5, 25, 1),
        73..=76 => (40 + 5 * (i - 73), 5, 5, 1),
        77..=82 => (62 + 4 * ((i - 77) % 3), 1 + (i - 77) / 3, 4, 1),
        83 => (66, 4, 4, 1),
        84..=86 => (62 + 4 * (i - 84), 5, 4, 1),
        87..=90 => (76 + 4 * (i - 87), 1, 4, 1),
        91 => (88, 2, 4, 2),
        92 => (88, 4, 4, 2),
        93..=101 => (76 + 4 * ((i - 93) % 3), 4 - (i - 93) / 3, 4, 1),
        102 => (76, 5, 8, 1),
        103 => (84, 5, 4, 1),
        _ => unreachable!(),
    }
}

fn legend(p: &Position) -> String {
    match p.id {
        "Backquote" => "Ё `",
        "Minus" => "-",
        "Equal" => "=",
        "Backspace" => "Back",
        "BracketLeft" => "[ Х",
        "BracketRight" => "] Ъ",
        "Backslash" => "\\",
        "CapsLock" => "Caps",
        "Semicolon" => "; Ж",
        "Quote" => "' Э",
        "Comma" => ", Б",
        "Period" => ". Ю",
        "Slash" => "/ .",
        "PrintScreen" => "Prt",
        "ScrollLock" => "Scr",
        "Pause" => "Pau",
        "ControlLeft" | "ControlRight" => "Ctrl",
        "MetaLeft" | "MetaRight" => "Win",
        "ShiftLeft" | "ShiftRight" => "Shift",
        "AltLeft" | "AltRight" => "Alt",
        "ContextMenu" => "Мен",
        "Insert" => "Ins",
        "Delete" => "Del",
        "PageUp" => "Pg↑",
        "PageDown" => "Pg↓",
        "Home" => "Hm",
        "ArrowUp" => "↑",
        "ArrowDown" => "↓",
        "ArrowLeft" => "←",
        "ArrowRight" => "→",
        "NumLock" => "Num",
        "NumpadAdd" => "+",
        "NumpadSubtract" => "-",
        "NumpadMultiply" => "*",
        "NumpadDivide" => "/",
        "NumpadDecimal" => ".",
        "NumpadEnter" => "Ent",
        id if id.starts_with("Numpad") => &id[6..],
        _ => return p.label.replace(" / ", " "),
    }
    .into()
}

fn label(key: KeyMatch) -> String {
    let (kind, code) = match key {
        KeyMatch::Known(id) => return position(id).unwrap().label.to_owned(),
        KeyMatch::Unknown(code) => ("Неизвестная клавиша", code),
        KeyMatch::Ambiguous(code) => ("Клавиша не определена", code),
        KeyMatch::Ignored => return String::new(),
    };
    match code {
        KeyCode::Scan(scan) => format!("{kind} 0x{scan:04X}"),
        KeyCode::Virtual(vk) => format!("{kind} VK 0x{vk:02X}"),
        KeyCode::Missing => "Сигнал без кода".into(),
    }
}

fn state(keys: &KeyMap, key: KeyMatch) -> (&'static str, Color, Color) {
    let KeyMatch::Known(id) = key else {
        return ("Сигнал получен", 0x372b1c, AMBER);
    };
    if keys.held.contains(id) {
        return ("Удерживается", AMBER, INK);
    }
    match keys.state(id) {
        KeyState::Untested => ("Не проверена", RAISED, LIGHT),
        KeyState::Signal => ("Сигнал получен", 0x382d1a, AMBER),
        KeyState::Passed => ("Проверена", 0x12443a, GREEN),
        KeyState::Failed => ("Нет отклика", 0x592923, RED),
        KeyState::Stuck => ("Залипает", 0x572d19, AMBER),
        KeyState::Skipped => ("Пропущена", 0x34312e, SOFT),
        KeyState::Excluded if !position(id).unwrap().in_layout(keys.layout()) => {
            ("Сигнал · исключена", BACK, AMBER)
        }
        KeyState::Excluded => ("Нет на клавиатуре", BACK, MUTED),
    }
}

fn draw_key(s: &mut Scene, v: &ViewState, r: Rect, key: KeyMatch, caption: String, extra: bool) {
    let (status, fill, fg) = state(&v.keys, key);
    let selected = v.keys.selected == Some(key);
    let (fill, fg) = if selected && v.signal_active() {
        (TEAL, INK)
    } else {
        (fill, fg)
    };
    s.block(
        r,
        fill,
        if selected { AQUA } else { BORDER },
        if r.h < 27 { 3 } else { 6 },
    );
    s.register(r, Action::Keyboard(KeyboardAction::Select(key)), true);
    if extra && r.h >= 42 {
        s.label(r.row(1, r.h / 2), caption, 14, fg, true, Align::Center);
        s.label(
            r.row(r.h / 2, r.h / 2 - 1),
            status,
            13,
            fg,
            false,
            Align::Center,
        );
    } else {
        let text = if extra && matches!(key, KeyMatch::Known(_)) {
            format!("{caption} · {status}")
        } else {
            caption
        };
        let size = if extra {
            13
        } else if r.h < 20 || r.w < 31 {
            11
        } else if r.w < 39 || r.h < 26 {
            13
        } else {
            15
        };
        s.label(r, text, size, fg, true, Align::Center);
    }
}

fn board(s: &mut Scene, v: &ViewState, r: Rect) {
    let keys = &v.keys;
    let gap = if r.h < 145 {
        2
    } else if r.h < 235 {
        3
    } else {
        5
    };
    let full = keys.layout() == Layout::Full104;
    let x = |n| r.x + (r.w + gap) * n / if full { 92 } else { 74 };
    let y = |n| r.y + (r.h + gap) * n / 6;
    for (i, p) in catalog()
        .iter()
        .enumerate()
        .filter(|(_, p)| p.in_layout(keys.layout()))
    {
        let (left, top, w, h) = units(i as i32);
        let rect = Rect::new(
            x(left),
            y(top),
            x(left + w) - x(left) - gap,
            y(top + h) - y(top) - gap,
        );
        draw_key(s, v, rect, KeyMatch::Known(p.id), legend(p), false);
    }
}

fn extras(s: &mut Scene, v: &ViewState, r: Rect, tiles: &[KeyMatch]) {
    let keys = &v.keys;
    let cap = if r.h >= 86 { 2 } else { 1 };
    let cols = ((r.w - 88) / 202).clamp(2, 5);
    let page_size = (cols * cap) as usize;
    let pages = tiles.len().div_ceil(page_size);
    let follow = v
        .follow_key
        .then(|| tiles.iter().position(|k| Some(*k) == keys.selected))
        .flatten();
    let page = follow.map_or(v.page_number.min(pages - 1), |i| i / page_size);
    s.page_number = page;
    let content = if pages > 1 {
        s.button(
            r.part(0, 36),
            "‹",
            Action::PreviousPage,
            if page > 0 {
                Style::Normal
            } else {
                Style::Disabled
            },
        );
        s.button(
            r.part(r.w - 36, 36),
            "›",
            Action::NextPage,
            if page + 1 < pages {
                Style::Normal
            } else {
                Style::Disabled
            },
        );
        r.part(44, r.w - 88)
    } else {
        r
    };
    let height = (r.h + 4) / cap;
    for (i, &key) in tiles
        .iter()
        .skip(page * page_size)
        .take(page_size)
        .enumerate()
    {
        let i = i as i32;
        let tile = content
            .row(i / cols * height, height - 4)
            .column(i % cols, cols, 6);
        let caption = match key {
            KeyMatch::Known("IntlBackslash") => "ISO у левого Shift".into(),
            KeyMatch::Known("NumpadEnter") => "Цифр. Enter".into(),
            KeyMatch::Known("NumpadDecimal") => "Цифр. точка".into(),
            KeyMatch::Known("MediaPlayPause") => "Пуск / пауза".into(),
            KeyMatch::Known("MediaStop") => "Стоп".into(),
            _ => label(key),
        };
        draw_key(s, v, tile, key, caption, true);
    }
}

pub(super) fn draw(s: &mut Scene, v: &ViewState) {
    let b = s.body;
    let keys = &v.keys;
    let r = keys.result();
    let full = r.layout == Layout::Full104;
    let tight = b.h < 320;
    let heading = if tight {
        31
    } else if s.compact {
        38
    } else {
        46
    };
    let h = if tight {
        28
    } else if s.compact {
        34
    } else {
        40
    };
    let half = if s.compact { 4 } else { 9 };
    let row = b.row(b.h - h, h);
    s.label(
        b.row(0, heading).part(0, if s.compact { 140 } else { 190 }),
        "Клавиатура",
        if s.compact { 21 } else { 28 },
        LIGHT,
        true,
        Align::Left,
    );
    let right = if s.compact { 110 } else { 150 };
    let toggle = if s.compact { 191 } else { 231 };
    let bar = b.row(0, heading - 2);
    s.button(
        bar.part(b.w - right, right),
        "Этап и заказ",
        Action::Settings,
        Style::Normal,
    );
    s.button(
        bar.part(b.w - right - toggle - 7, toggle),
        if full {
            "Скрыть цифровой блок"
        } else {
            "Показать цифровой блок"
        },
        Action::Keyboard(KeyboardAction::Layout(if full {
            Layout::Compact87
        } else {
            Layout::Full104
        })),
        Style::Selected,
    );
    let size = if s.compact { 13 } else { 16 };
    let left = if s.compact { 140 } else { 190 };
    let remaining = r
        .untested
        .iter()
        .filter(|id| !keys.held.contains(id.as_str()))
        .count();
    let held = keys.held.len();
    let available = b.w - left - right - toggle - 10;
    let count = if available < size * 27 {
        format!(
            "{} из {}  ·  Нажато {held}  ·  Осталось {remaining}",
            r.passed.len(),
            r.denominator()
        )
    } else {
        format!(
            "Проверено {} из {}   ·   Нажато {held}   ·   Осталось {remaining}",
            r.passed.len(),
            r.denominator()
        )
    };
    s.label(
        bar.part(left, available),
        count,
        if available < 340 { 13 } else { size },
        AQUA,
        true,
        Align::Left,
    );
    let tiles = keys.tiles();
    let extra = if tiles.is_empty() {
        0
    } else if tight {
        28
    } else if s.compact {
        35
    } else if b.h >= 555 && tiles.len() > ((b.w - 88) / 202).min(5) as usize {
        101
    } else {
        54
    };
    let controls = b.row(b.h - 2 * h - half, h);
    let key_area = b.row(
        heading + half,
        controls.y - b.y - heading - half * 2 - extra,
    );
    board(s, v, key_area);
    if extra != 0 {
        extras(s, v, b.row(controls.y - b.y - extra, extra - half), &tiles);
    } else {
        s.page_number = 0;
    }
    let selected = keys.selected;
    let known = if let Some(KeyMatch::Known(id)) = selected {
        position(id)
    } else {
        None
    };
    if let Some(key) = selected {
        let (status, _, fg) = state(keys, key);
        let on_board = known.is_some_and(|p| p.in_layout(r.layout));
        let left = if on_board {
            (b.w * 31 / 100).min(430)
        } else if known.is_some() {
            b.w / 2
        } else {
            b.w
        };
        let caption = label(key);
        let text = format!("{caption} · {status}");
        let rect = controls.part(0, left - 4);
        let color = if fg == INK { AMBER } else { fg };
        if text.chars().count() as i32 * size * 3 / 5 > rect.w {
            let line_size = if h <= 28 { 12 } else { 14 };
            s.label(
                rect.row(0, h / 2),
                caption,
                line_size,
                LIGHT,
                true,
                Align::Left,
            );
            s.label(
                rect.row(h / 2, h / 2),
                status,
                line_size,
                color,
                true,
                Align::Left,
            );
        } else {
            s.label(rect, text, size, color, true, Align::Left);
        }
        if known.is_some() {
            let area = controls.part(left, b.w - left);
            for (i, (mark, title)) in [
                (Mark::Retry, "Повторить"),
                (Mark::Failed, "Нет отклика"),
                (Mark::Stuck, "Залипает"),
                (Mark::Skipped, "Пропустить"),
                (Mark::Excluded, "Нет клавиши"),
            ]
            .into_iter()
            .take(if on_board { 5 } else { 3 })
            .enumerate()
            {
                let rect = area.column(i as i32, if on_board { 5 } else { 3 }, 4);
                s.button(
                    rect,
                    title,
                    Action::Keyboard(KeyboardAction::Mark(mark)),
                    Style::Normal,
                );
            }
        }
    } else {
        s.label(
            controls,
            "Нажмите и отпустите клавишу. Для ручной отметки щёлкните её на схеме.",
            size,
            SOFT,
            false,
            Align::Left,
        );
    }
    let bottom = |i| row.column(i, 4, 6);
    s.button(
        bottom(0),
        "Замечание · Fn",
        Action::CheckNote,
        Style::Normal,
    );
    s.button(bottom(1), "Пропустить тест", Action::Skip, Style::Normal);
    s.label(
        bottom(2),
        format!("Дополнительно  {}", tiles.len()),
        size,
        MUTED,
        false,
        Align::Center,
    );
    s.button(
        bottom(3),
        "Завершить проверку",
        Action::Keyboard(KeyboardAction::Finish),
        Style::Primary,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    fn start() -> ViewState {
        let mut v = ViewState::new(
            LaunchMode::Inspect,
            Timestamp {
                utc: UNIX_EPOCH.into(),
                monotonic_ms: 0,
            },
        );
        reduce(
            &mut v,
            UiEvent::Action(Action::Check(CheckId::KeyboardKeys)),
        );
        v
    }

    #[test]
    fn command_flashes_same_tile_without_erasing_result_or_recording_time() {
        let mut v = start();
        let tile = |v: &mut ViewState| {
            let scene = v.reflow(860, 430);
            let area = scene
                .find(Action::Keyboard(KeyboardAction::Select(KeyMatch::Known(
                    "AudioVolumeUp",
                ))))
                .unwrap();
            scene
                .shapes
                .iter()
                .find_map(|s| match s {
                    Shape::Box(r, bg, ..) if *r == area => Some(*bg),
                    _ => None,
                })
                .unwrap()
        };
        reduce(&mut v, UiEvent::Key(KeyEvent::Command(10)));
        let first = tile(&mut v);
        let before = v.report().unwrap().checks[0].clone();
        reduce(
            &mut v,
            UiEvent::Tick(Timestamp {
                utc: UNIX_EPOCH.into(),
                monotonic_ms: 600,
            }),
        );
        assert_ne!(first, tile(&mut v));
        reduce(&mut v, UiEvent::Key(KeyEvent::Command(10)));
        assert_eq!(first, tile(&mut v));
        assert_eq!(v.report().unwrap().checks, [before]);
    }
}
