//! Раскладка в логических пикселях. Рисование и попадания используют общие границы.
use super::*;

pub(super) type Color = u32;
pub(super) const BACK: Color = 0x151311;
pub(super) const CARD: Color = 0x1f1c19;
pub(super) const RAISED: Color = 0x27231f;
pub(super) const BORDER: Color = 0x413b35;
pub(super) const LIGHT: Color = 0xf3f0eb;
pub(super) const SOFT: Color = 0xcac3b9;
pub(super) const MUTED: Color = 0xaaa297;
pub(super) const TEAL: Color = 0x34bfad;
pub(super) const AQUA: Color = 0x59d8c6;
pub(super) const INK: Color = 0x062923;
pub(super) const GREEN: Color = 0x50dca1;
pub(super) const AMBER: Color = 0xffb452;
pub(super) const RED: Color = 0xff8677;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    pub fn inside(self, w: i32, h: i32) -> bool {
        self.x >= 0
            && self.y >= 0
            && self.w > 0
            && self.h > 0
            && self.x + self.w <= w
            && self.y + self.h <= h
    }
    pub fn overlaps(self, other: Self) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }
    pub fn contains(self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
    pub(super) fn inset(self, n: i32) -> Self {
        Self::new(self.x + n, self.y + n, self.w - 2 * n, self.h - 2 * n)
    }
    pub(super) fn row(self, offset: i32, h: i32) -> Self {
        Self::new(self.x, self.y + offset, self.w, h)
    }
    pub(super) fn part(self, start: i32, w: i32) -> Self {
        Self::new(self.x + start, self.y, w, self.h)
    }
    pub(super) fn column(self, index: i32, count: i32, gap: i32) -> Self {
        let start = (self.w + gap) * index / count;
        self.part(start, (self.w + gap) * (index + 1) / count - start - gap)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Icon {
    Scan,
    Folder,
    Keyboard,
    Camera,
    Sound,
    Mic,
    Wifi,
    Display,
    Pointer,
    Grid,
    Network,
    Bluetooth,
    Usb,
    Power,
    Save,
    Send,
    Stop,
    Check,
    Arrow,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Style {
    Primary,
    Normal,
    Selected,
    Link,
    Danger,
    Disabled,
}

#[derive(Clone, Debug)]
pub struct Button {
    pub bounds: Rect,
    pub action: Action,
    pub enabled: bool,
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(super) enum Shape {
    Curve(Vec<(i32, i32)>, Color),
    // В том числе при сворачивании окна кэш не продлевает жизнь кадра.
    Preview(Rect, std::sync::Weak<crate::checks::media::Preview>),
    Box(Rect, Color, Color, i32),
    Text(Rect, String, i32, Color, bool, Align),
    Icon(Rect, Icon, Color),
}

pub struct Scene {
    pub buttons: Vec<Button>,
    pub page_number: usize,
    pub(super) shapes: Vec<Shape>,
    pub(super) body: Rect,
    pub(super) compact: bool,
    pub(super) edit: Option<Rect>,
}

impl Scene {
    pub fn find(&self, action: Action) -> Option<Rect> {
        self.buttons
            .iter()
            .find(|b| b.action == action)
            .map(|b| b.bounds)
    }

    pub fn hit(&self, x: i32, y: i32) -> Option<Action> {
        self.buttons
            .iter()
            .find(|b| b.enabled && b.bounds.contains(x, y))
            .map(|b| b.action)
    }

    pub fn text(&self) -> String {
        self.shapes
            .iter()
            .filter_map(|s| match s {
                Shape::Text(_, text, ..) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub(super) fn block(&mut self, r: Rect, fill: Color, border: Color, radius: i32) {
        self.shapes.push(Shape::Box(r, fill, border, radius));
    }

    pub(super) fn label(
        &mut self,
        r: Rect,
        text: impl Into<String>,
        size: i32,
        color: Color,
        bold: bool,
        align: Align,
    ) {
        let text = text.into();
        let text = if text.chars().any(char::is_control) {
            text.replace(char::is_control, " ")
        } else {
            text
        };
        self.shapes
            .push(Shape::Text(r, text, size, color, bold, align));
    }

    pub(super) fn icon(&mut self, r: Rect, icon: Icon, color: Color) {
        self.shapes.push(Shape::Icon(r, icon, color));
    }

    pub(super) fn register(&mut self, bounds: Rect, action: Action, enabled: bool) {
        self.buttons.push(Button {
            bounds,
            action,
            enabled,
        });
    }

    pub(super) fn button(
        &mut self,
        r: Rect,
        text: impl Into<String>,
        action: Action,
        style: Style,
    ) {
        self.command(r, text, action, style, None);
    }

    pub(super) fn command(
        &mut self,
        r: Rect,
        text: impl Into<String>,
        action: Action,
        style: Style,
        icon: Option<Icon>,
    ) {
        use Style::*;
        let (bg, stroke, fg) = match style {
            Primary => (TEAL, TEAL, INK),
            Normal => (RAISED, BORDER, LIGHT),
            Selected => (0x15332f, 0x275048, AQUA),
            Link => (BACK, BACK, AQUA),
            Danger => (0x33231f, 0x75463a, RED),
            Disabled => (CARD, 0x38332e, MUTED),
        };
        self.register(r, action, style != Disabled);
        self.block(r, bg, stroke, 7);
        let text_rect = if let Some(icon) = icon {
            self.icon(Rect::new(r.x + 12, r.y + (r.h - 18) / 2, 18, 18), icon, fg);
            r.part(29, r.w - 35)
        } else {
            r.inset(2)
        };
        let size = if self.compact || r.w < 110 { 14 } else { 16 };
        self.label(text_rect, text, size, fg, true, Align::Center);
    }

    pub(super) fn title(&mut self, r: Rect, text: impl Into<String>) {
        self.label(
            r,
            text,
            if self.compact { 23 } else { 31 },
            LIGHT,
            true,
            Align::Left,
        );
    }

    pub(super) fn field(&mut self, r: Rect) {
        self.block(r, RAISED, BORDER, 7);
        let area = r.inset(8);
        self.edit = Some(area);
        self.register(area, Action::Edit, true);
    }
}

pub fn compose(view: &ViewState, width: i32, height: i32) -> Scene {
    let compact = height < 590 || width < 960;
    let margin = if compact { 16 } else { 34 };
    let has_file = view.report().is_some();
    let top = if compact { 42 } else { 62 };
    let bottom = if has_file {
        if compact { 79 } else { 102 }
    } else {
        margin
    };
    let body = Rect::new(margin, top, width - 2 * margin, height - top - bottom);
    let mut scene = Scene {
        body,
        compact,
        shapes: Vec::new(),
        buttons: Vec::new(),
        page_number: view.page_number,
        edit: None,
    };
    scene.block(Rect::new(0, 0, width, height), BACK, BACK, 0);
    let bar = Rect::new(margin, 0, body.w, top);
    scene.block(Rect::new(margin, top / 2 - 5, 10, 10), TEAL, TEAL, 3);
    scene.label(
        bar.part(19, 255),
        "MyWork  /  Диагностика ПК",
        if compact { 15 } else { 17 },
        MUTED,
        true,
        Align::Left,
    );
    let read_only = view.opened.is_some() || matches!(view.mode, LaunchMode::View(_));
    let limited = !read_only && view.access.limited();
    let show_retry = !read_only && has_file && view.access.can_retry();
    let status = if read_only {
        "Просмотр отчёта"
    } else if show_retry || limited && !has_file {
        "Ограниченный режим"
    } else {
        view.access.reason()
    };
    if show_retry {
        let retry = bar.part(bar.w - 160, 160).row((top - 32) / 2, 32);
        scene.button(
            retry,
            "Повторить запрос",
            Action::RetryAccess,
            if view.disk_busy() {
                Style::Disabled
            } else {
                Style::Link
            },
        );
    }
    scene.label(
        bar.part(278, bar.w - 278 - if show_retry { 168 } else { 0 }),
        status,
        15,
        if limited { AMBER } else { MUTED },
        false,
        Align::Right,
    );

    if let Some(panel) = view.panel {
        start::panel(&mut scene, view, panel);
    } else {
        match view.page {
            Page::Comparison => compare::draw(&mut scene, view),
            Page::Charts => charts::draw(&mut scene, view),
            Page::Start => start::home(&mut scene, view),
            Page::All => start::all(&mut scene, view),
            Page::Test(id) => start::test(&mut scene, view, id),
            Page::Result(index) => start::result(&mut scene, view, index),
            Page::Summary(tab) => summary::summary(&mut scene, view, tab),
            Page::Detail(detail) => summary::detail(&mut scene, view, detail),
            Page::Recovery => summary::recovery(&mut scene, view),
        }
    }
    if has_file {
        let foot = body.row(body.h, bottom);
        let line = foot.row(1, if compact { 26 } else { 36 });
        let (text, color) = status_line(view);
        scene.label(
            line,
            text,
            if compact { 14 } else { 15 },
            color,
            false,
            Align::Left,
        );
        let row = foot.row(line.h + 3, if compact { 38 } else { 46 });
        let gap = if compact { 7 } else { 12 };
        let icon = |i| (row.w >= 895).then_some(i);
        let block = |n| row.column(n, 4, gap);
        scene.command(
            block(0),
            "Сохранить отчёт",
            Action::Save,
            Style::Normal,
            icon(Icon::Save),
        );
        scene.command(
            block(1),
            "Отправить в MyWork",
            Action::Send,
            Style::Normal,
            icon(Icon::Send),
        );
        let active = view.running() && view.report().unwrap().run.state == crate::RunState::Running;
        scene.command(
            block(2),
            if view.disk.reading() {
                "Остановить чтение"
            } else if active && view.report().unwrap().run.mode == crate::RunMode::Monitor {
                "Остановить запись"
            } else {
                "Остановить нагрузку"
            },
            Action::Stop,
            if active || view.disk.reading() {
                Style::Danger
            } else {
                Style::Disabled
            },
            icon(Icon::Stop),
        );
        if view.running() {
            scene.command(
                block(3),
                "Завершить осмотр",
                Action::Finish,
                Style::Primary,
                icon(Icon::Check),
            );
        } else if view.current_saved() && !view.saving() {
            scene.button(
                block(3),
                if matches!(view.mode, LaunchMode::View(_)) {
                    "Открыть отчёт"
                } else {
                    "Новый осмотр"
                },
                if matches!(view.mode, LaunchMode::View(_)) {
                    Action::Open
                } else {
                    Action::New
                },
                if view.disk_busy() {
                    Style::Disabled
                } else {
                    Style::Primary
                },
            );
        } else {
            scene.button(block(3), "Закрыть", Action::Close, Style::Normal);
        }
    }
    scene
}

fn status_line(view: &ViewState) -> (String, Color) {
    let saved_at = view
        .files
        .saved_at
        .map(|t| format!("Предыдущая копия {}   ·   ", t.format("%H:%M:%S UTC")))
        .unwrap_or_default();
    if let Some(error) = &view.error {
        return (format!("{saved_at}{error}"), RED);
    }
    if view.disk.unconfirmed.is_some() {
        return (crate::checks::disk::DiskError::Unconfirmed.to_string(), RED);
    }
    if let Some((text, RED)) = view.delivery.status() {
        return (text, RED);
    }
    if let Some((text, color)) = stress_line(view) {
        let saved = if view.saving() {
            "Идёт запись…"
        } else if view.current_saved() {
            "Копия сохранена"
        } else if view.saved().is_some() {
            "Есть изменения"
        } else {
            "Нет сохранённой копии"
        };
        return (format!("{text}   ·   {saved}"), color);
    }
    if view.comparing() {
        return ("Сравниваем отчёты…".into(), MUTED);
    }
    if let Some(notice) = &view.notice {
        return (notice.clone(), AQUA);
    }
    if view.reading {
        return ("Читаем отчёт…".into(), MUTED);
    }
    if view.saving() {
        let time = view
            .files
            .point_ms
            .map(|n| format!("   ·   Рабочая копия на {} с", n / 1000))
            .unwrap_or_default();
        return (format!("{saved_at}Идёт запись…{time}"), AMBER);
    }
    if view.current_saved()
        && view.delivery.current(view.saved())
        && let Some(status) = view.delivery.status()
    {
        return status;
    }
    if let Some(saved) = view.saved() {
        let name = if !view.current_saved() {
            "Есть изменения"
        } else if view.opened.is_some() {
            "Файл"
        } else {
            "Сохранено"
        };
        (
            format!(
                "{name}   ·   Редакция {}   ·   {}",
                saved.key.revision,
                saved.path.display()
            ),
            if view.current_saved() { SOFT } else { AMBER },
        )
    } else {
        (
            if view.files.folder.is_some() {
                "Нет сохранённой копии   ·   Папка выбрана"
            } else {
                "Нет сохранённой копии   ·   Выберите папку для отчётов"
            }
            .into(),
            AMBER,
        )
    }
}

fn stress_line(view: &ViewState) -> Option<(String, Color)> {
    use crate::{PhaseKind, RunMode, RunState, load::WorkerPhase};
    let report = view.report()?;
    let run = &report.run;
    if view.opened.is_some() || run.mode != RunMode::Stress {
        return None;
    }
    let progress = view.charts.signals.as_ref()?.worker_progress()?;
    let stopping = match progress.phase {
        WorkerPhase::Stopped => "Остановка подтверждена",
        WorkerPhase::Unconfirmed => "Остановка не подтверждена",
        _ => "Ждём подтверждения остановки",
    };
    if run.state != RunState::Running {
        return Some((
            format!("{} · {stopping}", summary::run(report)),
            if progress.phase == WorkerPhase::Stopped {
                SOFT
            } else {
                AMBER
            },
        ));
    }
    if matches!(
        progress.phase,
        WorkerPhase::Stopping | WorkerPhase::Unconfirmed
    ) {
        return Some((stopping.into(), AMBER));
    }
    let profile = run.profile.as_ref()?;
    let phase = run.phases.last()?;
    let (label, total) = match phase.phase {
        PhaseKind::Idle => ("Покой", profile.idle_s),
        PhaseKind::Load => ("Нагрузка", profile.load_s),
        PhaseKind::Cooldown => ("Остывание", profile.cooldown_s),
        PhaseKind::Observe => return None,
    };
    let elapsed =
        (view.session()?.elapsed_ms().saturating_sub(phase.start_ms) / 1000).min(u64::from(total));
    let extra = if progress.phase == WorkerPhase::Stopped {
        " · Остановка подтверждена"
    } else {
        ""
    };
    Some((
        format!(
            "{label}  {:02}:{:02} / {:02}:{:02}{extra}",
            elapsed / 60,
            elapsed % 60,
            total / 60,
            total % 60
        ),
        AQUA,
    ))
}
