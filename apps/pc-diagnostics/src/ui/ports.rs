//! Мастер привязывает проверку к выбранному узлу или к позиции на корпусе.
//! У ручной позиции нет ни системного драйвера, ни подтверждения присутствия.
use super::{scene::*, *};
use crate::{
    Check, CheckDetails,
    CheckId::*,
    CheckStatus as Status, Origin, RunState,
    checks::manual::{mark, port, result, supported},
    report::fields::{check_device, manual_features},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ManualAction {
    Select(usize),
    Add,
    Feature(&'static str, Option<bool>),
    Port(Status),
    Fill(Fill),
    EndFill,
    Pad,
    Done,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PointerButton {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PointerEvent {
    Move(i32, i32),
    Button(PointerButton, bool),
    Wheel(i16),
    Leave,
}

#[derive(Default)]
pub(super) struct ManualState {
    pub(super) fill: Option<Fill>,
    pointer: Option<(i32, i32)>,
    left_down: bool,
    last: Option<&'static str>,
    drag: bool,
    wheel: i32,
}

fn kind(id: CheckId) -> Option<&'static str> {
    match id {
        DisplayColors => Some("display"),
        PointerMotion => Some("mouse"),
        TouchpadGestures => Some("touchpad"),
        UsbData | UsbPower | UsbVideo => Some("port"),
        _ => None,
    }
}

pub(super) fn location(d: &crate::Device) -> Option<String> {
    if d.origin == Origin::Manual {
        Some(d.name.clone())
    } else {
        d.location.clone()
    }
}

fn candidates(r: &Report, id: CheckId) -> impl Iterator<Item = (usize, &crate::Device)> {
    r.devices.iter().enumerate().filter(move |(_, d)| {
        check_device(id, &d.kind) && (d.present == Some(true) || d.origin == Origin::Manual)
    })
}

fn choosing(r: &Report, c: &Check) -> bool {
    c.device.is_none()
        && (port(c.id) || kind(c.id).is_some() && candidates(r, c.id).next().is_some())
}

fn blocked(r: &Report, id: CheckId) -> bool {
    matches!(id, PowerCharge | PowerWake) && r.run.state == RunState::Running
}

impl ViewState {
    pub(super) fn sync_manual(&mut self) {
        if !self.test_owns_keys() {
            self.signal_until = 0;
            if self.page == Page::Test(KeyboardKeys) {
                self.keys.handle(crate::checks::keyboard::KeyEvent::Blur);
            } else {
                self.keys = Default::default();
                self.follow_key = false;
            }
        }
        if !self.may_fill() {
            self.manual.fill = None;
        }
        if self.panel.is_some()
            || !self.active
            || !matches!(
                self.page,
                Page::Test(PointerMotion | TouchpadGestures | DisplayColors)
            )
        {
            self.manual = Default::default();
        }
    }

    pub(super) fn pointer_input(&mut self, event: PointerEvent) {
        if !self.active
            || self.panel.is_some()
            || !matches!(self.page, Page::Test(PointerMotion | TouchpadGestures))
        {
            return;
        }
        let m = &mut self.manual;
        match event {
            PointerEvent::Leave => {
                m.pointer = None;
                m.left_down = false;
            }
            PointerEvent::Move(x, y) => {
                m.drag |= m.left_down && m.pointer != Some((x, y));
                m.pointer = Some((x, y));
            }
            PointerEvent::Button(button, down) => {
                if button == PointerButton::Left {
                    m.left_down = down;
                }
                if down {
                    m.last = Some(match button {
                        PointerButton::Left => "Левая",
                        PointerButton::Right => "Правая",
                        PointerButton::Middle => "Средняя",
                    });
                }
            }
            PointerEvent::Wheel(delta) => m.wheel = m.wheel.saturating_add(i32::from(delta)),
        }
    }

    pub(super) fn manual_progress(
        &mut self,
        details: CheckDetails,
        effects: &mut Vec<Effect>,
    ) -> Result<(), String> {
        if self
            .current_check()
            .is_some_and(|c| c.status.unfinished() && c.details != details)
        {
            self.progress(details)?;
            self.checkpoint(crate::report::CheckpointTrigger::Change, effects);
        }
        Ok(())
    }

    fn bind_position(&mut self, target: crate::DeviceId) -> Result<(), String> {
        let i = self.active_check.ok_or("Нет активной проверки.")?;
        let session = self.live.as_mut().unwrap();
        session
            .bind_check(i, target.clone())
            .map_err(|e| e.to_string())?;
        let d = session
            .view()
            .devices
            .iter()
            .find(|d| d.id == target)
            .unwrap();
        let location = location(d);
        self.page_number = 0;
        self.progress(CheckDetails {
            location,
            ..Default::default()
        })
    }

    fn new_position(&mut self, name: &str) -> Result<(), String> {
        let kind = self
            .current_check()
            .and_then(|c| kind(c.id))
            .ok_or("Нет подходящей проверки.")?;
        let id = self
            .live
            .as_mut()
            .unwrap()
            .register_manual(kind, name)
            .map_err(|e| e.to_string())?;
        self.bind_position(id)
    }

    pub(super) fn add_position(&mut self) -> Result<(), String> {
        let Some(c) = self.current_check() else {
            return Ok(());
        };
        if c.device.is_some() || kind(c.id).is_none() {
            return Ok(());
        }
        let name = self.input.trim().to_owned();
        if !crate::report::fields::device_name(&name) {
            return Err("Введите расположение без адресов и путей, до 256 символов.".into());
        }
        self.new_position(&name)?;
        self.panel = None;
        Ok(())
    }

    pub(super) fn manual_action(
        &mut self,
        action: ManualAction,
        effects: &mut Vec<Effect>,
    ) -> Result<(), String> {
        use ManualAction::*;
        let Some(c) = self.current_check() else {
            return Ok(());
        };
        let id = c.id;
        let r = self.report().unwrap();
        if !supported(id) || !c.status.unfinished() || blocked(r, id) {
            return Ok(());
        }
        let i = self.active_check.unwrap();
        let mut details = c.details.clone();
        let status = match action {
            EndFill => {
                self.manual.fill = None;
                return Ok(());
            }
            _ if self.fill().is_some() => return Ok(()),
            Add if c.device.is_none() && kind(id).is_some() => {
                self.input.clear();
                self.panel = Some(Panel::Location);
                return Ok(());
            }
            Select(n) if c.device.is_none() && kind(id).is_some() => {
                let Some((_, d)) = candidates(r, id).find(|(j, _)| *j == n) else {
                    return Ok(());
                };
                self.bind_position(d.id.clone())?;
                self.checkpoint(crate::report::CheckpointTrigger::Change, effects);
                return Ok(());
            }
            _ if choosing(r, c) => return Ok(()),
            Fill(fill) if self.may_fill() => {
                self.manual.fill = Some(fill);
                return Ok(());
            }
            Feature(name, value) if manual_features(id).contains(&name) => {
                if c.device.is_none() && kind(id).is_some() {
                    if value.is_none() {
                        return Ok(());
                    }
                    self.new_position(start::tool(id).0)?;
                    details = self.current_check().unwrap().details.clone();
                }
                mark(&mut details, id, name, value);
                return self.manual_progress(details, effects);
            }
            Done => match result(&details) {
                Some(status) => status,
                None => return Ok(()),
            },
            Port(status) if port(id) && c.device.is_some() => {
                match status {
                    Status::Passed | Status::Failed => {
                        let yes = Some(status == Status::Passed);
                        if id == UsbData {
                            details.transfer_ok = yes;
                        } else {
                            details.connected = yes;
                        }
                    }
                    Status::NotApplicable | Status::Observed => (),
                    _ => return Ok(()),
                }
                status
            }
            _ => return Ok(()),
        };
        self.set_outcome(i, status, details)?;
        self.check_finished(i, effects);
        Ok(())
    }
}

pub(super) fn feature_name(name: &str) -> &str {
    match name {
        "white" => "Белый",
        "black" => "Чёрный",
        "red" => "Красный",
        "green" => "Зелёный",
        "blue" => "Синий",
        "pixels" => "Пиксели",
        "flicker" => "Без мерцания",
        "tilt" => "Наклон крышки",
        "external" => "Внешний экран",
        "motion" => "Движение",
        "left" => "Левая кнопка",
        "right" => "Правая кнопка",
        "middle" => "Средняя кнопка",
        "tap" => "Касание",
        "drag" => "Перетаскивание",
        "scroll" => "Прокрутка",
        "double_click" => "Двойной щелчок",
        "zoom" => "Масштаб",
        "swipe" => "Смахивание",
        "dead_zones" => "Вся поверхность",
        "ac" => "От сети",
        "battery" => "От батареи",
        "charging" => "Зарядка",
        "discharging" => "Разряд",
        "usb_c" => "Зарядка USB-C",
        "sleep" => "Засыпание",
        "wake" => "Пробуждение",
        _ => name,
    }
}

pub(super) fn observation(c: &Check) -> String {
    if port(c.id) {
        return c.details.location.clone().unwrap_or_default();
    }
    let count = |v: &Option<Vec<String>>| v.as_ref().map_or(0, Vec::len);
    let ok = count(&c.details.passed);
    let failed = count(&c.details.failed);
    format!(
        "Работает  {ok}   ·   Сбой  {failed}   ·   Не проверено  {}",
        manual_features(c.id).len().saturating_sub(ok + failed)
    )
}

fn choices(s: &mut Scene, v: &ViewState, r: Rect, id: CheckId) {
    let list: Vec<_> = candidates(v.report().unwrap(), id).collect();
    if list.is_empty() {
        s.label(
            r.row(r.h / 2 - 36, 34),
            "Подпишите разъём на корпусе",
            20,
            LIGHT,
            true,
            Align::Center,
        );
        s.label(
            r.row(r.h / 2, 36),
            "Одну позицию можно выбрать повторно для данных, питания и видео.",
            15,
            MUTED,
            false,
            Align::Center,
        );
        return;
    }
    let per_page = ((r.h - 35) / 37).max(1) as usize;
    let pages = list.len().div_ceil(per_page);
    let page = v.page_number.min(pages - 1);
    s.page_number = page;
    let top = r.row(0, 30);
    s.label(
        top,
        "Выберите позицию или добавьте новую",
        16,
        SOFT,
        false,
        Align::Left,
    );
    if pages > 1 {
        s.button(
            top.part(r.w - 240, 68),
            "Назад",
            Action::PreviousPage,
            if page > 0 {
                Style::Normal
            } else {
                Style::Disabled
            },
        );
        s.label(
            top.part(r.w - 170, 99),
            format!("{} / {}", page + 1, pages),
            14,
            AQUA,
            false,
            Align::Center,
        );
        s.button(
            top.part(r.w - 70, 70),
            "Далее",
            Action::NextPage,
            if page + 1 < pages {
                Style::Normal
            } else {
                Style::Disabled
            },
        );
    }
    for (j, &(index, d)) in list.iter().skip(page * per_page).take(per_page).enumerate() {
        let place = d
            .location
            .as_deref()
            .map_or(String::new(), |p| format!(" · {p}"));
        let source = if d.origin == Origin::Manual {
            "Мастер"
        } else {
            "Windows"
        };
        s.button(
            r.row(34 + j as i32 * 37, 34),
            format!("№{} · {}{} · {source}", index + 1, d.name, place),
            Action::Manual(ManualAction::Select(index)),
            Style::Normal,
        );
    }
}

fn port_answers(s: &mut Scene, r: Rect, id: CheckId) {
    let (purpose, good, bad) = match id {
        UsbData => (
            "Проверьте обмен с исправным устройством.",
            "Есть обмен",
            "Нет обмена",
        ),
        UsbPower => (
            "Проверьте питание исправным устройством.",
            "Есть питание",
            "Нет питания",
        ),
        _ => (
            "Проверьте вывод на исправный внешний монитор.",
            "Есть изображение",
            "Нет изображения",
        ),
    };
    s.label(
        r.row(0, 32),
        purpose,
        if s.compact { 17 } else { 20 },
        LIGHT,
        true,
        Align::Left,
    );
    s.label(
        r.row(34, 30),
        "Для другой функции выберите тот же разъём в «Все проверки».",
        15,
        MUTED,
        false,
        Align::Left,
    );
    let row = r.row(r.h - 49, 42);
    for (i, (status, caption, style)) in [
        (Status::Passed, good, Style::Primary),
        (Status::Failed, bad, Style::Danger),
        (Status::Observed, "Наблюдение", Style::Normal),
        (Status::NotApplicable, "Не предусмотрено", Style::Normal),
    ]
    .into_iter()
    .enumerate()
    {
        s.button(
            row.column(i as i32, 4, 8),
            caption,
            Action::Manual(ManualAction::Port(status)),
            style,
        );
    }
}

fn pad(s: &mut Scene, v: &ViewState, r: Rect) {
    let m = &v.manual;
    s.register(r, Action::Manual(ManualAction::Pad), true);
    s.block(r, CARD, if m.left_down { AQUA } else { BORDER }, 6);
    let text = if m.pointer.is_none() && m.last.is_none() && m.wheel == 0 {
        "Проведите здесь указателем, нажмите кнопки, протяните и прокрутите.".into()
    } else {
        format!(
            "{}   ·   {}   ·   Прокрутка {}",
            m.last.unwrap_or("Движение"),
            if m.drag {
                "Перетаскивание"
            } else {
                "Потяните с нажатой кнопкой"
            },
            m.wheel
        )
    };
    s.label(
        r,
        text,
        if s.compact { 13 } else { 16 },
        SOFT,
        false,
        Align::Center,
    );
    if let Some((x, y)) = m.pointer
        && r.contains(x, y)
    {
        s.block(
            Rect::new(
                x.clamp(r.x + 5, r.x + r.w - 5) - 5,
                y.clamp(r.y + 5, r.y + r.h - 5) - 5,
                10,
                10,
            ),
            if m.left_down { AMBER } else { AQUA },
            INK,
            4,
        );
    }
}

fn features(s: &mut Scene, r: Rect, c: &Check) {
    let names = manual_features(c.id);
    let cols = 3.min(names.len() as i32);
    let rows = names.len().div_ceil(cols as usize) as i32;
    let gap = if s.compact { 4 } else { 10 };
    let height = ((r.h + gap) / rows).min(82);
    for (i, &name) in names.iter().enumerate() {
        let i = i as i32;
        let tile = r
            .row(i / cols * height, height - gap)
            .column(i % cols, cols, gap);
        let width = (tile.w / 5).clamp(39, 70);
        let yes = c
            .details
            .passed
            .as_ref()
            .is_some_and(|a| a.iter().any(|id| id == name));
        let no = c
            .details
            .failed
            .as_ref()
            .is_some_and(|a| a.iter().any(|id| id == name));
        let label = tile.part(0, tile.w - 2 * width - 6);
        s.block(label, CARD, BORDER, 5);
        s.label(
            label,
            feature_name(name),
            if s.compact { 13 } else { 15 },
            LIGHT,
            true,
            Align::Center,
        );
        s.register(
            label,
            Action::Manual(ManualAction::Feature(name, None)),
            yes || no,
        );
        for (n, title, style) in [
            (0, "Да", if yes { Style::Selected } else { Style::Normal }),
            (1, "Нет", if no { Style::Danger } else { Style::Normal }),
        ] {
            let at = tile.part(tile.w - (2 - n) * width - 3 * (1 - n), width);
            s.button(
                at,
                title,
                Action::Manual(ManualAction::Feature(name, Some(n == 0))),
                style,
            );
        }
    }
}

pub(super) fn draw(s: &mut Scene, v: &ViewState, id: CheckId) {
    let Some(c) = v.current_check() else {
        return;
    };
    let report = v.report().unwrap();
    let b = s.body;
    let row = b.row(b.h - 40, 38);
    let bottom = |i| row.column(i, 4, 8);
    s.button(
        bottom(0),
        "Замечание мастера",
        Action::CheckNote,
        Style::Normal,
    );
    s.button(bottom(2), "Пропустить", Action::Skip, Style::Normal);
    if c.device.is_none() && kind(id).is_some() {
        s.button(
            bottom(1),
            if port(id) {
                "Добавить разъём"
            } else {
                "Добавить позицию"
            },
            Action::Manual(ManualAction::Add),
            Style::Normal,
        );
    }
    let r = b.row(46, b.h - 94);
    if blocked(report, id) {
        s.label(
            r,
            "Сначала остановите нагрузку, затем проверьте питание и сон.",
            17,
            AMBER,
            true,
            Align::Center,
        );
        return;
    }
    if choosing(report, c) {
        return choices(s, v, r, id);
    }
    if port(id) {
        return port_answers(s, r, id);
    }
    s.button(
        bottom(3),
        "Завершить проверку",
        Action::Manual(ManualAction::Done),
        if result(&c.details).is_some() {
            Style::Primary
        } else {
            Style::Disabled
        },
    );
    let small = r.h < 200;
    let hint = match id {
        PowerWake => "Усыпите и разбудите ПК вручную. Утилита сама не переводит ПК в сон.",
        PowerCharge => {
            "Проверьте работу от сети и батареи. Кабель подключайте и отключайте вручную."
        }
        DisplayColors if !v.may_fill() => "Для полноэкранной заливки сначала остановите нагрузку.",
        DisplayColors => {
            "Откройте цвет. Esc или щелчок вернёт к оценке. Отметьте, где изображение в норме."
        }
        _ => "Проверьте движение и нажатия. Отметьте только подтверждённые функции.",
    };
    let top = if small { 21 } else { 32 };
    s.label(
        r.row(0, top),
        hint,
        if s.compact { 13 } else { 16 },
        SOFT,
        false,
        Align::Left,
    );
    let gap = if small { 4 } else { 9 };
    let palette = matches!(id, DisplayColors | PointerMotion | TouchpadGestures);
    let h = if !palette {
        0
    } else if small {
        27
    } else if s.compact {
        42
    } else {
        60
    };
    let area = r.row(top + gap, h);
    match id {
        DisplayColors => display::palette(s, v, area),
        PointerMotion | TouchpadGestures => pad(s, v, area),
        _ => (),
    }
    let offset = top + gap * 2 + h;
    let help = if r.h >= 200 { 30 } else { 0 };
    features(s, r.row(offset, r.h - offset - help), c);
    if help != 0 {
        s.label(
            r.row(r.h - help, help),
            "Да — работает. Нет — есть дефект. Щёлкните название, чтобы убрать отметку.",
            14,
            MUTED,
            false,
            Align::Left,
        );
    }
}
