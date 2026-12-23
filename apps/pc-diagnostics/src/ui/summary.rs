//! Сводка и просмотр используют одни и те же данные. Статус драйвера,
//! подтверждение мастера и полнота опроса отображаются независимо.
use super::{scene::*, *};
use crate::{
    Check, CheckId, CheckStatus, CollectionMode, Device, DeviceFinding, Driver, Group, GroupState,
    HistoryKind, InventoryEntry, Method, MissingReason, Order, Period, RunState, Scalar, Signature,
    StopReason, classify_device,
    report::{
        compare::{PositionStatus, attempts},
        fields,
    },
};
use std::collections::HashMap;

pub(super) fn order(r: &Report) -> String {
    match &r.order {
        Some(Order::Number(n)) => format!("Заказ № {n}"),
        Some(Order::Barcode(s)) => format!("Штрихкод {s}"),
        None => "Без заказа".to_owned(),
    }
}

pub(super) fn check_status(status: CheckStatus) -> (&'static str, Color) {
    use CheckStatus::*;
    match status {
        Passed => ("Работает", GREEN),
        Failed => ("Не работает", RED),
        Observed => ("Наблюдение", AQUA),
        NoDriver => ("Нет драйвера", AMBER),
        Disabled => ("Отключено", AMBER),
        NotDetected => ("Не обнаружено", MUTED),
        Denied => ("Нет доступа", AMBER),
        Busy => ("Занято", AMBER),
        Unavailable => ("Нет данных", MUTED),
        Pending => ("Не проверено", MUTED),
        Running => ("Проверяется", AQUA),
        Skipped => ("Пропущено", MUTED),
        NotApplicable => ("Не предусмотрено", MUTED),
        Error => ("Ошибка проверки", AMBER),
        Interrupted => ("Прервано", AMBER),
    }
}

pub(super) fn group(g: Group) -> &'static str {
    match g {
        Group::System => "Компьютер и Windows",
        Group::Pnp => "Устройства и драйверы",
        Group::Storage => "Накопители",
        Group::Power => "Питание",
        Group::Events => "События Windows",
        Group::Sensors => "Датчики",
        Group::Network => "Сеть",
    }
}

pub(super) fn group_status(g: GroupState) -> (&'static str, Color) {
    use GroupState::*;
    match g {
        NotRequested => ("Не запрашивалось", MUTED),
        Pending | Running => ("Идёт опрос", AQUA),
        Complete => ("Опрос завершён", GREEN),
        Partial => ("Неполные сведения", AMBER),
        Denied => ("Нет доступа", AMBER),
        Unsupported => ("Не поддерживается", MUTED),
        Timeout => ("Время ожидания истекло", AMBER),
        Error => ("Ошибка опроса", AMBER),
        Interrupted => ("Опрос прерван", AMBER),
    }
}

pub(super) fn run(r: &Report) -> &'static str {
    match r.run.state {
        RunState::NotStarted => "Не запускали",
        RunState::Running => "Продолжался на момент снимка",
        RunState::Completed => "Завершён",
        RunState::Stopped => "Остановлен мастером",
        RunState::Interrupted => "Прерван",
        RunState::Protected => match r.run.stop_reason {
            Some(StopReason::Temperature) => "Сработала защита · температура",
            Some(StopReason::SensorLost) => "Сработала защита · потеря датчика",
            Some(StopReason::DeviceLost) => "Сработала защита · потеря устройства",
            Some(StopReason::WorkerLost) => "Сработала защита · потеря исполнителя",
            Some(StopReason::WindowTimeout) => "Сработала защита · окно не отвечает",
            Some(StopReason::CalculationError) => "Сработала защита · ошибка вычислений",
            Some(StopReason::PowerChange) => "Сработала защита · смена питания",
            Some(StopReason::Sleep) => "Сработала защита · переход в сон",
            Some(StopReason::Limit) => "Сработала защита · достигнут предел",
            _ => "Сработала защита",
        },
    }
}

struct Row {
    label: String,
    value: String,
    color: Color,
    action: Option<Action>,
}

impl Row {
    fn new(label: impl Into<String>, value: impl Into<String>, color: Color) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            color,
            action: None,
        }
    }

    fn link(mut self, action: Action) -> Self {
        self.action = Some(action);
        self
    }
}

pub(super) fn device_status(r: &Report, d: &Device) -> (String, Color) {
    use DeviceFinding::*;
    let finding = classify_device(d);
    let status = match (finding, d.problem_code) {
        _ if d.origin == crate::Origin::Manual => "Добавлено мастером".into(),
        (_, Some(code)) if code != 0 => format!("{} · код {code}", finding.label()),
        (DriverBound, _) if d.kind == "bluetooth" => match r
            .last_confirmed(CheckId::BluetoothConnection, Some(&d.id))
            .map(|c| c.status)
        {
            Some(CheckStatus::Passed) => "Соединение подтверждено",
            Some(CheckStatus::Failed) => "Проверка соединения не пройдена",
            _ => "Драйвер установлен · соединение не проверено",
        }
        .into(),
        (DriverBound, _) => d
            .driver
            .as_ref()
            .and_then(|d| d.version.as_deref())
            .map(|v| format!("Драйвер {v}"))
            .unwrap_or_else(|| finding.label().into()),
        _ => finding.label().to_owned(),
    };
    let color = match finding {
        DriverBound => SOFT,
        Disconnected | Unverified => MUTED,
        StartFailed | ReportedFailure => RED,
        _ => AMBER,
    };
    (status, color)
}

fn device_row(r: &Report, d: &Device, index: usize) -> Row {
    let (status, color) = device_status(r, d);
    Row::new(device_label(index + 1, d), status, color).link(Action::Detail(Detail::Device(index)))
}

pub(super) fn device_label(number: usize, d: &Device) -> String {
    let mut label = format!("№{number}   {}", d.name);
    if let Some(place) = &d.location {
        label.push_str(&format!(" · {place}"));
    }
    label
}

// Номер — позиция в одном и том же списке устройств отчёта, а не порядковый
// номер камеры, проверки или строки на странице.
fn devices(r: &Report) -> HashMap<&str, (usize, &Device)> {
    r.devices
        .iter()
        .enumerate()
        .map(|(i, d)| (d.id.as_str(), (i + 1, d)))
        .collect()
}

fn target<'a>(r: &'a Report, c: &Check) -> Option<(usize, &'a Device)> {
    let id = c.device.as_ref()?;
    r.devices
        .iter()
        .enumerate()
        .find(|(_, d)| d.id == *id)
        .map(|(i, d)| (i + 1, d))
}

pub(super) fn check_name(id: CheckId) -> &'static str {
    match id {
        CheckId::AudioLeft => "Звук слева",
        CheckId::AudioRight => "Звук справа",
        _ => start::tool(id).0,
    }
}

fn attempt(c: &Check, device: Option<(usize, &Device)>) -> String {
    named_attempt(c, device, check_name(c.id))
}

fn named_attempt(c: &Check, device: Option<(usize, &Device)>, name: &str) -> String {
    let mut title = name.to_owned();
    if let Some((number, _)) = device {
        title.push_str(&format!(" №{number}"));
    }
    title.push_str(&format!(" · Попытка {}", c.attempt));
    if let Some(place) = c
        .details
        .location
        .as_ref()
        .or_else(|| device.and_then(|(_, d)| d.location.as_ref()))
        && !(place == name && device.is_some_and(|(_, d)| d.origin == crate::Origin::Manual))
    {
        title.push_str(&format!(" · {place}"));
    }
    title
}

pub(super) fn check_title(r: &Report, c: &Check) -> String {
    named_attempt(c, target(r, c), start::tool(c.id).0)
}

fn check_row(c: &Check, index: usize, devices: &HashMap<&str, (usize, &Device)>) -> Row {
    let (text, color) = check_status(c.status);
    let device = c
        .device
        .as_ref()
        .and_then(|id| devices.get(id.as_str()))
        .copied();
    Row::new(attempt(c, device), text, color).link(Action::Detail(Detail::Check(index)))
}

fn overview(view: &ViewState, r: &Report) -> Vec<Row> {
    let mut rows = vec![];
    if r.run.state == RunState::Protected || r.run.state == RunState::Interrupted {
        rows.push(Row::new("Прогон", run(r), AMBER).link(Action::Tab(Tab::File)));
    }
    let devices = devices(r);
    let mut other_checks = vec![];
    let mut groups: Vec<_> = attempts(r).into_values().collect();
    groups.sort_unstable_by_key(|group| std::cmp::Reverse(group.latest));
    for group in groups {
        let index = group.latest;
        let c = &r.checks[index];
        let mut row = check_row(c, index, &devices);
        // Частичный повтор относится только к проверенным в нём позициям.
        // Индексы остаются исходными, включая файлы с переставленными попытками.
        let mut unresolved = group
            .positions
            .into_iter()
            .filter(|(_, (i, state))| *i != index && state.defect())
            .peekable();
        if unresolved.peek().is_some() && row.color != RED {
            row.color = AMBER;
        }
        if let Some(i) = group.confirmed.filter(|&i| i != index) {
            let previous = &r.checks[i];
            row.value
                .push_str(&format!(" · Ранее «{}»", check_status(previous.status).0));
            if previous.status == CheckStatus::Failed {
                row.color = RED;
            }
        } else if c.status == CheckStatus::Passed && unresolved.peek().is_some() {
            row.value.push_str(" · Не всё перепроверено");
        } else if group
            .previous_confirmed
            .is_some_and(|i| r.checks[i].status != c.status)
        {
            row.value.push_str(" · Результат изменился");
        }
        if row.color == RED || row.color == AMBER {
            rows.push(row);
            for (id, (i, state)) in unresolved {
                let old = &r.checks[i];
                let (name, status) = if c.id == CheckId::KeyboardKeys {
                    (
                        key_name(id),
                        if state == PositionStatus::Stuck {
                            "Залипает"
                        } else {
                            "Нет отклика"
                        },
                    )
                } else {
                    (ports::feature_name(id), "Сбой")
                };
                rows.push(
                    Row::new(
                        named_attempt(old, target(r, old), name),
                        format!("{status} · Не перепроверено"),
                        RED,
                    )
                    .link(Action::Detail(Detail::Check(i))),
                );
            }
        } else {
            other_checks.push(row);
        }
    }
    for (index, d) in r.devices.iter().enumerate() {
        if classify_device(d).current_problem() {
            rows.push(device_row(r, d, index));
        }
    }
    if r.collection.mode == CollectionMode::Full {
        if view.notifications_missing {
            rows.push(Row::new(
                "Изменения устройств",
                "Обновляйте список вручную",
                AMBER,
            ));
        }
        for (index, d) in r.devices.iter().enumerate() {
            if matches!(
                classify_device(d),
                DeviceFinding::BasicDisplay
                    | DeviceFinding::Disabled
                    | DeviceFinding::RestartRequired
                    | DeviceFinding::UnknownCode(_)
            ) {
                rows.push(device_row(r, d, index));
            }
        }
        if let Some(session) = view.session()
            && !session.unmatched_gpu_temperatures().is_empty()
        {
            rows.push(Row::new(
                "Температура видеокарты",
                "Источник не сопоставлен",
                AMBER,
            ));
        }
        for (&g, &state) in &r.collection.groups {
            if state != GroupState::Complete {
                let (label, color) = group_status(state);
                rows.push(Row::new(group(g), label, color).link(Action::Tab(Tab::Groups)));
            }
        }
    }
    rows.extend(other_checks);
    if r.collection.mode == CollectionMode::Full {
        rows.push(
            Row::new(
                "Обнаруженные устройства",
                format!("В списке {}", r.devices.len()),
                AQUA,
            )
            .link(Action::Tab(Tab::Devices)),
        );
        for (index, d) in r.devices.iter().enumerate() {
            if matches!(
                d.kind.as_str(),
                "cpu" | "gpu" | "memory" | "memory_module" | "disk" | "battery"
            ) {
                rows.push(device_row(r, d, index));
            }
        }
        if r.collection.groups.get(&Group::Pnp) == Some(&GroupState::Complete)
            && !r
                .devices
                .iter()
                .any(|d| d.kind == "camera" && d.present == Some(true))
        {
            rows.push(Row::new(
                "Камера",
                "Не обнаружена при опросе Windows",
                MUTED,
            ));
        }
    }
    if !r.note.is_empty() {
        rows.push(Row::new("Заметка мастера", &r.note, SOFT).link(Action::Tab(Tab::File)));
    }
    rows
}

fn rows_for(view: &ViewState, r: &Report, tab: Tab) -> Vec<Row> {
    match tab {
        Tab::Overview => overview(view, r),
        Tab::Devices => r
            .devices
            .iter()
            .enumerate()
            .map(|(i, d)| device_row(r, d, i))
            .collect(),
        Tab::System => {
            let names: HashMap<_, _> = r
                .devices
                .iter()
                .enumerate()
                .map(|(i, d)| (d.id.as_str(), device_label(i + 1, d)))
                .collect();
            r.inventory
                .iter()
                .enumerate()
                .map(|(i, e)| {
                    let category = if e.scope == "system" {
                        "Система"
                    } else {
                        names
                            .get(e.scope.as_str())
                            .map(String::as_str)
                            .unwrap_or("Устройство")
                    };
                    Row::new(
                        format!("{category}   ·   {}", key(&e.key)),
                        value(r, e),
                        if e.reason.is_some() { AMBER } else { LIGHT },
                    )
                    .link(Action::Detail(Detail::Info(i)))
                })
                .collect()
        }
        Tab::Groups => r
            .collection
            .groups
            .iter()
            .filter(|(_, s)| **s != GroupState::NotRequested)
            .map(|(&g, &state)| {
                let (status, color) = group_status(state);
                Row::new(group(g), status, color)
            })
            .collect(),
        Tab::Checks => {
            let devices = devices(r);
            r.checks
                .iter()
                .enumerate()
                .rev()
                .map(|(i, c)| check_row(c, i, &devices))
                .collect()
        }
        Tab::History => r
            .history
            .iter()
            .map(|entry| {
                let label = match entry.kind {
                    HistoryKind::Whea => "WHEA",
                    HistoryKind::DisplayReset => "Перезапуск видеодрайвера",
                    HistoryKind::Disk => "Ошибка диска",
                    HistoryKind::UnexpectedRestart => "Нештатная перезагрузка",
                };
                Row::new(
                    format!("{label} · код {} · ×{}", entry.code, entry.count),
                    format!(
                        "{} · {}",
                        if entry.period == Period::Prior {
                            "До осмотра"
                        } else {
                            "Во время осмотра"
                        },
                        entry.last_at.format("%d.%m %H:%M UTC")
                    ),
                    SOFT,
                )
            })
            .collect(),
        Tab::File => file_rows(view, r),
    }
}

fn file_rows(view: &ViewState, r: &Report) -> Vec<Row> {
    let mut rows = vec![
        Row::new(
            "Осмотр",
            match r.state {
                State::Running => "Не завершён",
                State::Completed => "Завершён",
                State::Interrupted => "Прерван",
            },
            LIGHT,
        ),
        Row::new(
            "Начало",
            r.started_at.format("%d.%m.%Y %H:%M:%S UTC").to_string(),
            LIGHT,
        ),
        Row::new("Прогон", run(r), SOFT),
        Row::new(
            "Измерения",
            format!(
                "Точек {}   ·   Каналов {}",
                r.samples.len(),
                r.channels.len()
            ),
            SOFT,
        ),
        Row::new(
            "Серийный номер",
            r.machine.serial.as_deref().unwrap_or("Нет данных"),
            SOFT,
        ),
    ];
    push_text(
        &mut rows,
        "Модель",
        r.machine.model.as_deref().unwrap_or("Нет данных"),
    );
    push_text(&mut rows, "Заказ", &order(r));
    if let Some(saved) = view.saved() {
        push_text(&mut rows, "Файл", &saved.path.to_string_lossy());
    }
    push_text(&mut rows, "Осмотр", &r.report_id.to_string());
    if !r.note.is_empty() {
        push_text(&mut rows, "Заметка", &r.note);
    }
    rows
}

pub(super) fn summary(s: &mut Scene, view: &ViewState, tab: Tab) {
    let Some(r) = view.report() else { return };
    let b = s.body;
    let selected = r.collection.mode == CollectionMode::Selected;
    let title = if selected {
        "Отдельные проверки"
    } else {
        r.machine.model.as_deref().unwrap_or("Полный осмотр")
    };
    let line = if s.compact { 37 } else { 51 };
    let hint = if s.compact { 25 } else { 35 };
    let top = b.row(0, line);
    let mut right = b.w;
    if view.running() {
        for (label, action, w) in [
            ("Этап и заказ", Action::Settings, 142),
            ("Все проверки", Action::All, 151),
        ] {
            right -= w;
            s.button(
                top.part(right, w).inset(1),
                label,
                action,
                if action == Action::All {
                    Style::Selected
                } else {
                    Style::Normal
                },
            );
            right -= 6;
        }
    } else if view.opened.is_some() && view.mode == LaunchMode::Inspect {
        right -= 184;
        s.button(
            top.part(right, 184),
            "Другой отчёт",
            Action::Open,
            Style::Normal,
        );
    }
    if view.running() || !r.channels.is_empty() {
        right -= 128;
        s.button(
            top.part(right, 128).inset(1),
            "Графики",
            Action::Charts,
            Style::Selected,
        );
    }
    right -= 116;
    s.button(
        top.part(right, 116).inset(1),
        "Сравнить",
        Action::Compare,
        if view.comparing() {
            Style::Disabled
        } else {
            Style::Normal
        },
    );
    s.title(top.part(0, right - 8), title);
    let sub = b.row(line, hint);
    let pending = r.collection.groups.values().filter(|g| g.waiting()).count();
    let partial = r
        .collection
        .groups
        .values()
        .any(|&g| g != GroupState::Complete);
    let status = if selected {
        format!("Проверок {}", r.checks.len())
    } else if pending > 0 {
        format!("Опрос   {} из 7", 7 - pending)
    } else if partial {
        "Сводка неполная".into()
    } else {
        "Опрос завершён".into()
    };
    s.label(
        sub.part(0, b.w - 236),
        format!("{}   ·   {}", start::stage(r.stage), order(r)),
        15,
        SOFT,
        false,
        Align::Left,
    );
    s.label(
        sub.part(b.w - 230, 230),
        status,
        15,
        if !selected && partial { AMBER } else { AQUA },
        true,
        Align::Right,
    );
    let tabs = b.row(line + hint + 4, if s.compact { 32 } else { 40 });
    let names = [
        ("Сводка", Tab::Overview),
        ("Устройства", Tab::Devices),
        ("Сведения", Tab::System),
        ("Опрос", Tab::Groups),
        ("Проверки", Tab::Checks),
        ("События", Tab::History),
        ("Отчёт", Tab::File),
    ];
    for (i, (label, t)) in names.into_iter().enumerate() {
        s.button(
            tabs.column(i as i32, 7, 5),
            label,
            Action::Tab(t),
            if tab == t {
                Style::Selected
            } else {
                Style::Normal
            },
        );
    }
    let commands = b.row(
        b.h - if s.compact { 35 } else { 48 },
        if s.compact { 33 } else { 41 },
    );
    let mut actions = vec![];
    if view.running() {
        actions.push(if selected {
            ("Полный осмотр", Action::Full)
        } else {
            ("Обновить устройства", Action::Refresh)
        });
        actions.push(("Заметка", Action::Note));
    }
    if view.can_cleanup() {
        actions.push(("Удалить рабочую копию", Action::Cleanup));
    }
    if r.run.profile.is_some() && !view.running() {
        actions.push(("Повторить профиль", Action::RepeatProfile));
    }
    actions.push(("Папка для отчётов", Action::Folder));
    let count = actions.len() as i32;
    for (i, (label, action)) in actions.into_iter().enumerate() {
        s.button(
            commands.column(i as i32, count, 9),
            label,
            action,
            Style::Normal,
        );
    }
    let start = tabs.y + tabs.h + 6;
    let content = Rect::new(b.x, start, b.w, commands.y - start - 5);
    let rows = rows_for(view, r, tab);
    table(s, view, content, &rows);
}

fn table(s: &mut Scene, view: &ViewState, area: Rect, rows: &[Row]) {
    if rows.is_empty() {
        s.label(
            area,
            "Нет данных для этого раздела",
            16,
            MUTED,
            false,
            Align::Center,
        );
        return;
    }
    let navigation = if s.compact { 32 } else { 42 };
    let target = if s.compact { 29 } else { 42 };
    let size = ((area.h - navigation) / target).max(1) as usize;
    let last = (rows.len() - 1) / size;
    let page = if view.page_number > usize::MAX / 2 {
        last.saturating_sub(usize::MAX - view.page_number)
    } else {
        view.page_number.min(last)
    };
    s.page_number = page;
    let first = page * size;
    let end = (first + size).min(rows.len());
    let h = ((area.h - navigation) / size as i32).min(target + 8);
    let font = if s.compact { 14 } else { 16 };
    for (i, item) in rows[first..end].iter().enumerate() {
        let line = area.row(i as i32 * h, h);
        s.block(line, CARD, CARD, 0);
        s.block(line.row(h - 1, 1), BORDER, BORDER, 0);
        let split = (line.w * 47) / 100;
        let width = if item.value.is_empty() {
            line.w - 28
        } else {
            split - 20
        };
        s.label(
            line.part(12, width),
            &item.label,
            font,
            LIGHT,
            false,
            Align::Left,
        );
        s.label(
            line.part(split, line.w - split - 34),
            &item.value,
            font,
            item.color,
            false,
            Align::Right,
        );
        if let Some(action) = item.action {
            s.icon(
                Rect::new(line.x + line.w - 24, line.y + h / 2 - 7, 14, 14),
                Icon::Arrow,
                MUTED,
            );
            s.register(line, action, true);
        }
    }
    let footer = area.row(area.h - navigation + 2, navigation - 4);
    s.label(
        footer.part(6, footer.w - 410),
        format!("{}–{} из {}", first + 1, end, rows.len()),
        font,
        MUTED,
        false,
        Align::Left,
    );
    if last > 0 {
        for (i, (text, action, enabled)) in [
            ("В начало", Action::FirstPage, page != 0),
            ("Назад", Action::PreviousPage, page != 0),
            ("Далее", Action::NextPage, page != last),
            ("В конец", Action::LastPage, page != last),
        ]
        .into_iter()
        .enumerate()
        {
            s.button(
                footer.part(footer.w - 400, 400).column(i as i32, 4, 6),
                text,
                action,
                if enabled {
                    Style::Link
                } else {
                    Style::Disabled
                },
            );
        }
    }
}

fn push_text(rows: &mut Vec<Row>, label: &str, text: &str) {
    // Даже 512-символьный идентификатор или название без пробелов
    // можно прочитать постранично в минимальном размере окна.
    for (i, piece) in text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<Vec<_>>()
        .chunks(35)
        .enumerate()
    {
        let part: String = piece.iter().collect();
        if i == 0 {
            rows.push(Row::new(format!("{label}   ·   {part}"), "", SOFT));
        } else {
            rows.push(Row::new(part, "", SOFT));
        }
    }
}

fn push_device(rows: &mut Vec<Row>, number: usize, d: &Device) {
    push_text(rows, &format!("Устройство №{number}"), &d.name);
    if let Some(place) = &d.location {
        push_text(rows, "Расположение", place);
    }
}

fn driver(rows: &mut Vec<Row>, d: &Driver, label: &str) {
    let signature = match d.signature {
        Signature::Signed => "Подписан",
        Signature::Unsigned => "Без подписи",
        Signature::Invalid => "Недействительная подпись",
        Signature::Unknown => "Нет сведений о подписи",
    };
    rows.push(Row::new(
        label,
        signature,
        if matches!(d.signature, Signature::Unsigned | Signature::Invalid) {
            AMBER
        } else {
            SOFT
        },
    ));
    for (key, t) in [
        ("Поставщик", &d.provider),
        ("Версия", &d.version),
        ("Файл INF", &d.inf),
        ("Подписант", &d.signer),
    ] {
        if let Some(v) = t {
            push_text(rows, key, v);
        }
    }
    if let Some(date) = d.date {
        rows.push(Row::new("Дата пакета INF", date.to_string(), SOFT));
    }
    if let Some(date) = d.installed_at {
        rows.push(Row::new(
            "Установлен",
            date.format("%d.%m.%Y %H:%M UTC").to_string(),
            SOFT,
        ));
    }
}

fn property(rows: &mut Vec<Row>, r: &Report, e: &InventoryEntry) {
    let label = format!("{} · {}", key(&e.key), e.source);
    let data = value(r, e);
    if data.chars().count() > 23 {
        push_text(rows, &label, &data);
    } else {
        rows.push(Row::new(
            label,
            data,
            if e.reason.is_some() { AMBER } else { SOFT },
        ));
    }
}

fn key_name(id: &str) -> &'static str {
    crate::checks::key_catalog::position(id)
        .map_or("Неизвестная клавиша", |p| p.label)
}

fn keyboard_details(rows: &mut Vec<Row>, d: &crate::CheckDetails) {
    use crate::ExtraKeyResult as Extra;
    let Some(layout) = d.layout else {
        return;
    };
    let count = |ids: &Option<Vec<String>>| ids.as_ref().map_or(0, Vec::len);
    let total = fields::layout_ids(layout)
        .count()
        .saturating_sub(count(&d.excluded));
    rows.push(Row::new(
        "Проверено",
        format!("{} из {total}", count(&d.passed)),
        AQUA,
    ));
    if d.unknown_seen == Some(true) {
        rows.push(Row::new("Неизвестная клавиша", "Сигнал получен", AMBER));
    }
    for extra in d.extra.iter().flatten() {
        let (result, color) = match extra.result {
            Extra::Observed => ("Сигнал получен", AMBER),
            Extra::Passed => ("Проверена", GREEN),
            Extra::Stuck => ("Залипает", RED),
            Extra::Failed => ("Нет отклика", RED),
        };
        rows.push(Row::new(
            key_name(&extra.id),
            format!("Доп. · {result}"),
            color,
        ));
    }
    for (ids, status, color) in [
        (&d.stuck, "Залипает", RED),
        (&d.failed, "Нет отклика", RED),
        (&d.excluded, "Нет на клавиатуре", MUTED),
        (&d.passed, "Проверена", GREEN),
        (&d.untested, "Не проверена", MUTED),
    ] {
        for id in ids.iter().flatten() {
            rows.push(Row::new(key_name(id), status, color));
        }
    }
}

fn manual_details(rows: &mut Vec<Row>, c: &Check) {
    let d = &c.details;
    if crate::checks::manual::port(c.id) {
        let (label, value) = match c.id {
            CheckId::UsbData => ("Обмен данными", d.transfer_ok),
            CheckId::UsbPower => ("Питание", d.connected),
            _ => ("Изображение", d.connected),
        };
        if let Some(ok) = value {
            rows.push(Row::new(
                label,
                if ok { "Есть" } else { "Нет" },
                if ok { GREEN } else { RED },
            ));
        }
    }
    for &feature in fields::manual_features(c.id) {
        let contains = |ids: &Option<Vec<String>>| ids.iter().flatten().any(|id| id == feature);
        let (result, color) = if contains(&d.failed) {
            ("Сбой", RED)
        } else if contains(&d.passed) {
            ("Работает", GREEN)
        } else {
            ("Не проверено", MUTED)
        };
        rows.push(Row::new(ports::feature_name(feature), result, color));
    }
}

pub(super) fn detail(s: &mut Scene, view: &ViewState, detail: Detail) {
    let Some(r) = view.report() else { return };
    let mut rows = vec![];
    let mut test = None;
    let title = match detail {
        Detail::Device(i) => {
            let Some(d) = r.devices.get(i) else { return };
            let mut reason = device_row(r, d, i);
            reason.action = None;
            reason.label = "Состояние Windows".into();
            rows.push(reason);
            push_text(&mut rows, "Название", &d.name);
            if let Some(location) = &d.location {
                push_text(&mut rows, "Расположение", location);
            }
            if let Some(driver_data) = &d.driver {
                driver(&mut rows, driver_data, "Назначенный драйвер");
            } else {
                rows.push(Row::new(
                    "Назначенный драйвер",
                    if d.problem_code == Some(28) {
                        "Нет драйвера"
                    } else {
                        "Нет сведений"
                    },
                    MUTED,
                ));
            }
            for data in &d.local_packages {
                driver(&mut rows, data, "Другой локальный пакет");
            }
            for e in r.inventory.iter().filter(|e| e.scope == d.id.as_str()) {
                property(&mut rows, r, e);
            }
            if let Some(service) = &d.service {
                push_text(&mut rows, "Служба", service);
            }
            if let Some(bus) = &d.bus {
                push_text(&mut rows, "Шина", bus);
            }
            if let Some(parent) = &d.parent
                && let Some(device) = r.devices.iter().find(|other| other.id == *parent)
            {
                push_text(&mut rows, "Родитель", &device.name);
            }
            if let Some(started) = d.started {
                rows.push(Row::new(
                    "Запуск",
                    if started {
                        "Запущено"
                    } else {
                        "Не запущено"
                    },
                    SOFT,
                ));
            }
            for id in &d.hardware_ids {
                push_text(&mut rows, "ИД оборудования", id);
            }
            for id in &d.compatible_ids {
                push_text(&mut rows, "Совместимый ИД", id);
            }
            test = [
                CheckId::KeyboardKeys,
                CheckId::CameraPreview,
                CheckId::WifiConnection,
                CheckId::AudioLeft,
                CheckId::MicrophoneLevel,
                CheckId::BluetoothConnection,
                CheckId::EthernetLink,
                CheckId::TouchpadGestures,
                CheckId::PointerMotion,
                CheckId::UsbData,
                CheckId::DisplayColors,
                CheckId::PowerCharge,
                CheckId::StorageRead,
                CheckId::CpuCompute,
                CheckId::GpuCompute,
                CheckId::MemoryPattern,
            ]
            .into_iter()
            .find(|&id| {
                fields::check_device(id, &d.kind)
                    || (id == CheckId::KeyboardKeys && d.kind == "keyboard")
            });
            format!("Устройство №{}", i + 1)
        }
        Detail::Check(i) => {
            let Some(c) = r.checks.get(i) else { return };
            let (label, color) = check_status(c.status);
            rows.push(Row::new(format!("Попытка {}", c.attempt), label, color));
            rows.push(Row::new(
                "Способ",
                match c.method {
                    Method::Manual => "Мастер",
                    Method::Assisted => "Вместе с мастером",
                    Method::Automatic => "Автоматически",
                },
                SOFT,
            ));
            if let Some(at) = i64::try_from(c.at_ms)
                .ok()
                .and_then(chrono::TimeDelta::try_milliseconds)
                .and_then(|offset| r.started_at.checked_add_signed(offset))
            {
                rows.push(Row::new(
                    "Время проверки",
                    at.format("%d.%m.%Y %H:%M:%S UTC").to_string(),
                    SOFT,
                ));
            }
            rows.push(Row::new(
                "От начала осмотра",
                format!("{} с", c.at_ms / 1000),
                SOFT,
            ));
            let device = target(r, c);
            if checks::supported(c.id)
                || matches!(
                    c.id,
                    CheckId::StorageRead
                        | CheckId::CpuCompute
                        | CheckId::GpuCompute
                        | CheckId::MemoryPattern
                )
            {
                rows.push(Row::new("Наблюдение", checks::observation(c), SOFT));
            }
            if c.id == CheckId::KeyboardKeys {
                keyboard_details(&mut rows, &c.details);
            }
            if crate::checks::manual::supported(c.id) {
                manual_details(&mut rows, c);
            }
            if c.id == CheckId::WifiConnection && c.details.connected == Some(true) {
                rows.push(Row::new(
                    "Wi-Fi",
                    checks::wireless_metrics(&c.details, c.details.reason),
                    SOFT,
                ));
            }
            if let Some((number, d)) = device {
                push_device(&mut rows, number, d);
            }
            if !c.note.is_empty() {
                push_text(&mut rows, "Замечание", &c.note);
            }
            test = Some(c.id);
            attempt(c, device)
        }
        Detail::Info(_) => {
            let entry = view.property.as_ref().and_then(|(scope, field)| {
                r.inventory
                    .iter()
                    .find(|e| e.scope == *scope && e.key == *field)
            });
            if let Some(e) = entry {
                property(&mut rows, r, e);
                if let Some((i, d)) = r
                    .devices
                    .iter()
                    .enumerate()
                    .find(|(_, d)| d.id.as_str() == e.scope)
                {
                    push_device(&mut rows, i + 1, d);
                }
                key(&e.key).to_owned()
            } else {
                rows.push(Row::new("Свойство больше недоступно", "", AMBER));
                "Сведения обновлены".into()
            }
        }
    };
    let b = s.body;
    s.title(b.row(0, 44).part(0, b.w - 325), title);
    s.button(
        b.row(3, 36).part(b.w - 114, 114),
        "Назад",
        Action::Back,
        Style::Link,
    );
    if view.running()
        && let Some(id) = test
    {
        s.button(
            b.row(3, 36).part(b.w - 311, 190),
            "Открыть проверку",
            Action::Check(id),
            Style::Selected,
        );
    }
    table(s, view, b.row(52, b.h - 52), &rows);
}

pub(super) fn recovery(s: &mut Scene, view: &ViewState) {
    let b = s.body;
    s.title(b.row(0, 44), "Восстановление осмотра");
    s.button(
        b.row(3, 36).part(b.w - 114, 114),
        "Назад",
        Action::Back,
        Style::Link,
    );
    let mut rows = vec![];
    for (i, item) in view.recovery.iter().enumerate() {
        if let Some(point) = &item.working {
            let r = &point.report;
            rows.push(
                Row::new(
                    format!("Рабочая копия   ·   {}", order(r)),
                    format!(
                        "{}   ·   {} с{}",
                        r.started_at.format("%d.%m.%Y %H:%M"),
                        r.elapsed_ms / 1000,
                        if item.damaged_generation {
                            "   ·   Есть повреждения"
                        } else {
                            ""
                        }
                    ),
                    AMBER,
                )
                .link(Action::Restore(i)),
            );
        }
        if let Some(file) = &item.latest {
            rows.push(
                Row::new(
                    file.path.file_name().unwrap_or_default().to_string_lossy(),
                    format!("Редакция {}", file.key.revision),
                    SOFT,
                )
                .link(Action::ReadLatest(i)),
            );
        }
    }
    table(s, view, b.row(51, b.h - 51), &rows);
}

pub(super) fn key(k: &str) -> &str {
    match k {
        "os" => "Система",
        "os_edition" => "Выпуск Windows",
        "architecture" => "Архитектура",
        "form_factor" => "Тип корпуса",
        "board_manufacturer" => "Производитель платы",
        "board_model" => "Материнская плата",
        "board_revision" => "Ревизия платы",
        "board_serial" => "Серийный номер платы",
        "bios_vendor" => "Производитель BIOS",
        "firmware_type" => "Тип прошивки",
        "os_build" => "Сборка Windows",
        "bios_version" => "Версия BIOS",
        "bios_date" => "Дата BIOS",
        "firmware" => "Прошивка",
        "last_boot" => "Последний запуск",
        "cpu_temperature_available" => "Температура CPU доступна",
        "gpu_temperature_available" => "Температура GPU доступна",
        "memory_status_available" => "Сведения о памяти доступны",
        "capacity_anomaly" => "Аномалия ёмкости",
        "secure_boot" => "Безопасная загрузка",
        "tpm" => "Модуль TPM",
        "disk_protection" => "Защита диска",
        "power" => "Питание",
        "width" => "Ширина",
        "height" => "Высота",
        "refresh_rate" => "Частота обновления",
        "cores" => "Ядра",
        "threads" => "Потоки",
        "l1_cache" => "Кэш L1",
        "l2_cache" => "Кэш L2",
        "l3_cache" => "Кэш L3",
        "dedicated_memory" => "Выделенная память",
        "shared_memory" => "Общая память",
        "capacity" => "Объём",
        "available" => "Доступно",
        "free_space" => "Свободно",
        "bytes_written" => "Записано на диск",
        "frequency" => "Частота",
        "max_frequency" => "Наибольшая частота",
        "speed" => "Скорость",
        "slot" => "Слот",
        "memory_type" => "Тип памяти",
        "part_number" => "Артикул",
        "interface" => "Интерфейс",
        "health" => "Состояние",
        "power_on_hours" => "Наработка",
        "temperature" => "Температура",
        "media_errors" => "Ошибки носителя",
        "unsafe_shutdowns" => "Аварийные отключения",
        "critical_flags" => "Критические флаги",
        "cycles" => "Циклы",
        "wear_percent" => "Оценка износа",
        "charge_percent" => "Заряд",
        "design_capacity" => "Проектная ёмкость",
        "full_capacity" => "Полная ёмкость",
        "remaining_capacity" => "Остаток",
        "voltage" => "Напряжение",
        "direction" => "Состояние зарядки",
        "connected" => "Подключено",
        "model" => "Модель",
        "manufacturer" => "Производитель",
        "identity_uncertain" => "Требуется сверка устройства",
        "driver_bound" => "Драйвер назначен",
        "local_packages_available" => "Другие локальные пакеты",
        "class" => "Класс",
        "serial" => "Серийный номер",
        _ => k,
    }
}

pub(super) fn value(r: &Report, e: &InventoryEntry) -> String {
    if matches!(
        e.key.as_str(),
        "gpu_temperature_available" | "cpu_temperature_available" | "memory_status_available"
    ) && e.value.is_some()
    {
        let state = r.collection.groups[&Group::Sensors];
        if state.waiting() {
            return "Идёт опрос".into();
        }
        if !matches!(state, GroupState::Complete | GroupState::Partial) {
            return "Нет свежих данных".into();
        }
    }
    let v = match &e.value {
        None => {
            return match e.reason {
                Some(MissingReason::Denied) => "Нет доступа",
                Some(MissingReason::Unsupported) => "Не поддерживается",
                Some(MissingReason::Timeout) => "Истекло время ожидания",
                Some(MissingReason::Error) => "Ошибка чтения",
                _ => "Нет данных",
            }
            .into();
        }
        Some(Scalar::Flag(flag)) => if *flag { "Да" } else { "Нет" }.to_owned(),
        Some(Scalar::Text(t)) => match (e.scope.as_str(), e.key.as_str(), t.as_str()) {
            ("system", "power", "ac") => "От сети",
            ("system", "power", "battery") => "От батареи",
            ("system", "power", "unknown") => "Источник неизвестен",
            (_, "direction", direction)
                if r.devices
                    .iter()
                    .any(|d| d.id.as_str() == e.scope && d.kind == "battery") =>
            {
                match direction {
                    "charging" => "Зарядка",
                    "discharging" => "Разряд",
                    "idle" => "Нет зарядки",
                    _ => t,
                }
            }
            _ => t,
        }
        .to_owned(),
        Some(Scalar::Unsigned(255)) if e.source == "nvme" && e.key == "wear_percent" => {
            return "Больше 254 %".into();
        }
        Some(Scalar::Unsigned(n)) if e.source == "nvme" && e.key == "bytes_written" => {
            return format!("До {n} байт · оценка NVMe");
        }
        Some(Scalar::Unsigned(n)) => n.to_string(),
        Some(Scalar::Signed(n)) => n.to_string(),
        Some(Scalar::Number(n)) => n.to_string().replace('.', ","),
    };
    let unit = match e.unit.as_deref() {
        Some("bytes") => "байт",
        Some("MHz") => "МГц",
        Some("Hz") => "Гц",
        Some("degC") => "°C",
        Some("percent") => "%",
        Some("mWh") => "мВт·ч",
        Some("mV") => "мВ",
        Some("mW") => "мВт",
        Some("h") => "ч",
        Some("Mbps") => "Мбит/с",
        Some(s) => s,
        None => return v,
    };
    format!("{v} {unit}")
}
