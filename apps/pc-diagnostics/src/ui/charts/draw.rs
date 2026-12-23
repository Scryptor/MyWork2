use super::*;
use crate::{
    load::{Series, series_between},
    ui::scene::*,
};

const CURVES: [Color; 3] = [0xff9f58, 0x83aaff, AQUA];

pub(in crate::ui) fn draw(s: &mut Scene, v: &ViewState) {
    let Some(r) = v.report() else { return };
    let charts = &v.charts;
    let live = charts.live_mode;
    let b = s.body;
    let h = if s.compact { 34 } else { 45 };
    let row = b.row(0, h);
    let mut right = b.w;
    let mut command = |label: &str, width: i32, action, style| {
        right -= width;
        s.button(row.part(right, width).inset(1), label, action, style);
        right -= 6;
    };
    command("К сводке", 105, Action::Back, Style::Normal);
    if v.running() {
        command(
            "Нагрузка",
            113,
            Action::Chart(ChartAction::Profile),
            if charts.profile {
                Style::Selected
            } else {
                Style::Normal
            },
        );
        if !r.channels.is_empty() {
            if live || charts.profile {
                command(
                    "График",
                    104,
                    Action::Chart(ChartAction::ShowGraph),
                    Style::Selected,
                );
            }
            if !live || charts.profile {
                command(
                    "Наблюдать",
                    121,
                    Action::Chart(ChartAction::ShowLive),
                    Style::Normal,
                );
            }
        } else if !charts.profile {
            command(
                "Начать запись",
                151,
                Action::Chart(ChartAction::Record),
                if charts.selected().is_empty() {
                    Style::Disabled
                } else {
                    Style::Primary
                },
            );
        } else {
            command(
                "Наблюдать",
                121,
                Action::Chart(ChartAction::ShowLive),
                Style::Normal,
            );
        }
    }
    s.title(
        row.part(0, right),
        if charts.profile {
            "Нагрузочный тест"
        } else if live {
            "Наблюдение"
        } else {
            "Графики"
        },
    );
    let sub = b.row(h, if s.compact { 25 } else { 38 });
    let pane = b.row(h + sub.h + 2, b.h - h - sub.h - 5);
    if charts.profile {
        return profile(s, v, sub, pane);
    }
    let split = if s.compact {
        (b.w / 3).clamp(210, 315)
    } else {
        (b.w / 3).clamp(305, 410)
    };
    let aside = pane.part(0, split);
    let main = pane.part(split + 10, pane.w - split - 10);
    s.block(main, CARD, BORDER, 8);
    if live {
        let c = &v.charts;
        let selected = c.selected();
        let count = c.live.len();
        let total = if !r.channels.is_empty() {
            format!(
                "Каналов в отчёте {}   ·   Состав записи зафиксирован",
                r.channels.len()
            )
        } else {
            format!(
                "В запись {} из {}   ·   Остальные {}   ·   1 замер в секунду",
                selected.len(),
                count,
                count - selected.len()
            )
        };
        s.label(
            sub.part(0, sub.w - 177),
            total,
            15,
            SOFT,
            false,
            Align::Left,
        );
        s.label(
            sub.part(sub.w - 172, 172),
            power(c.frame.as_ref().map_or(Power::Unknown, |f| f.power)),
            14,
            AQUA,
            true,
            Align::Right,
        );
        if count == 0 {
            s.label(
                main.inset(12),
                "Запрашиваем показания датчиков…",
                15,
                SOFT,
                false,
                Align::Center,
            );
            return;
        }
        let editable = r.channels.is_empty();
        let visible = pages(s, v, aside, count);
        for (i, area) in visible {
            let item = &c.live[i];
            let g = &c.frame.as_ref().unwrap().groups[item.group];
            let metric = item.key.metric;
            let caption = profile::caption(g);
            let name = if g.mapped {
                caption.as_str()
            } else {
                "Источник не сопоставлен"
            };
            let available = c.available(item);
            let area = if editable {
                let yes = selected.contains(&i);
                let check = area.part(0, 34).row((area.h - 32) / 2, 32);
                s.button(
                    check,
                    if yes {
                        ""
                    } else if available {
                        "+"
                    } else {
                        "—"
                    },
                    Action::Chart(ChartAction::Toggle(c.action_base + i)),
                    if !available {
                        Style::Disabled
                    } else if yes {
                        Style::Selected
                    } else {
                        Style::Normal
                    },
                );
                if yes {
                    s.icon(check.inset(7), Icon::Check, AQUA);
                }
                area.part(38, area.w - 38)
            } else {
                area
            };
            line(
                s,
                area,
                c.action_base + i,
                c.action_base + c.index,
                metric,
                name,
                item.observation.value,
            );
        }
        if let Some(item) = c.live.get(c.index) {
            let group = &c.frame.as_ref().unwrap().groups[item.group];
            show_live(s, main.inset(10), item, group, editable);
        }
    } else {
        let elapsed = v.session().map_or(r.elapsed_ms, Session::elapsed_ms);
        let start = r.run.phases.first().map_or(0, |p| p.start_ms);
        let end = r
            .run
            .phases
            .last()
            .and_then(|p| p.end_ms)
            .unwrap_or(elapsed)
            .max(start);
        let active = v.running() && r.run.state == RunState::Running;
        let status = if active && r.run.mode == RunMode::Monitor {
            "Идёт запись"
        } else if active {
            "Прогон"
        } else {
            summary::run(r)
        };
        let duration = end - start;
        let info = if active && duration >= report::MAX_WINDOW_MS - 60_000 {
            format!(
                "До конца записи {}   ·   Сохраните отчёт",
                clock(report::MAX_WINDOW_MS.saturating_sub(duration))
            )
        } else {
            format!(
                "{status}   ·   {}   ·   Каналов {}   ·   {}",
                clock(duration),
                r.channels.len(),
                if active {
                    power(charts.frame.as_ref().map_or(r.run.power, |f| f.power))
                } else if r.events.iter().any(|e| e.kind == "power_change") {
                    "Питание менялось"
                } else {
                    power(r.run.power)
                }
            )
        };
        s.label(
            sub,
            info,
            15,
            if r.run.state == RunState::Protected {
                AMBER
            } else {
                AQUA
            },
            true,
            Align::Left,
        );
        let selected = charts.index.min(r.channels.len().saturating_sub(1));
        for (i, area) in pages(s, v, aside, r.channels.len()) {
            let Some((metric, mut name)) = description(r, i) else {
                continue;
            };
            if let Some(tag) = channel_tag(r, i) {
                name = format!("{tag} · {name}");
            }
            let latest = r
                .samples
                .last()
                .filter(|row| row.t_ms == end - duration % 1000)
                .and_then(|row| row.values[i]);
            line(s, area, i, selected, metric, &name, latest);
        }
        plot(
            s,
            main.inset(if s.compact { 8 } else { 16 }),
            r,
            selected,
            start,
            end,
        );
    }
}

pub(in crate::ui) fn description(r: &Report, i: usize) -> Option<(Metric, String)> {
    let channel = r.channels.get(i)?;
    let (n, d) = r
        .devices
        .iter()
        .enumerate()
        .find(|(_, d)| d.id == channel.device)?;
    let metric = report::fields::channel_metric(channel, &d.kind)?;
    Some((metric, format!("№{} · {}", n + 1, d.name)))
}

fn same_scale(a: &Channel, b: &Channel) -> bool {
    a.unit == b.unit && (a.unit == Unit::DegC || a.metric == b.metric)
}

// Номер из отчёта сохраняется при выборе соседней линии. Он различает
// даже каналы с одной метрикой и источником на одном устройстве.
fn channel_tag(r: &Report, i: usize) -> Option<String> {
    let c = &r.channels[i];
    if !r
        .channels
        .iter()
        .enumerate()
        .any(|(j, other)| i != j && c.device == other.device && same_scale(c, other))
    {
        return None;
    }
    let origin = match c.source.as_str() {
        "demo" => "Пример",
        "lhm_0_9_6" => "LHM",
        "lhm_wmi" => "WMI",
        "d3dkmt" => "D3DKMT",
        "pdh" => "WDDM",
        key => source(key),
    };
    Some(format!("{}. {origin}", i + 1))
}

pub(in crate::ui) fn pages(
    s: &mut Scene,
    v: &ViewState,
    area: Rect,
    count: usize,
) -> Vec<(usize, Rect)> {
    let h = if s.compact && v.charts.profile {
        34
    } else if s.compact {
        39
    } else {
        55
    };
    let pager = count as i32 * h > area.h;
    let available = area.h - if pager { 36 } else { 0 };
    let per = (available / h).max(1) as usize;
    let pages = count.div_ceil(per);
    let current = v.page_number.min(pages.saturating_sub(1));
    s.page_number = current;
    if pager {
        let nav = area.row(available + 2, 32);
        for (index, (action, label, enabled)) in [
            (Action::FirstPage, "«", current > 0),
            (Action::PreviousPage, "‹", current > 0),
            (Action::NextPage, "›", current + 1 < pages),
            (Action::LastPage, "»", current + 1 < pages),
        ]
        .into_iter()
        .enumerate()
        {
            let x = if index < 2 {
                index as i32 * 36
            } else {
                area.w - 72 + (index - 2) as i32 * 36
            };
            s.button(
                nav.part(x, 34),
                label,
                action,
                if enabled {
                    Style::Normal
                } else {
                    Style::Disabled
                },
            );
        }
        s.label(
            nav.part(72, area.w - 144),
            format!("{} / {}", current + 1, pages),
            14,
            MUTED,
            false,
            Align::Center,
        );
    }
    (current * per..count.min((current + 1) * per))
        .enumerate()
        .map(|(row, index)| (index, area.row(row as i32 * h, h - 3)))
        .collect()
}

fn line(
    s: &mut Scene,
    area: Rect,
    index: usize,
    selected: usize,
    metric: Metric,
    device: &str,
    value: Option<f64>,
) {
    let active = index == selected;
    s.register(area, Action::Chart(ChartAction::Select(index)), true);
    s.block(
        area,
        if active { 0x15332f } else { CARD },
        if active { TEAL } else { BORDER },
        6,
    );
    let inner = area.part(7, area.w - 14);
    let h = inner.h / 2;
    s.label(
        inner.row(0, h + 1),
        metric.label(),
        if s.compact { 14 } else { 16 },
        if active { AQUA } else { LIGHT },
        true,
        Align::Left,
    );
    let sub = inner.row(h, h);
    let width = if s.compact { 82 } else { 107 };
    s.label(
        sub.part(0, sub.w - width),
        device,
        if s.compact { 12 } else { 14 },
        MUTED,
        false,
        Align::Left,
    );
    s.label(
        sub.part(sub.w - width, width),
        value_label(value, metric.unit()),
        if s.compact { 13 } else { 15 },
        SOFT,
        true,
        Align::Right,
    );
}

fn show_live(s: &mut Scene, area: Rect, item: &Live, g: &SensorGroup, editable: bool) {
    let metric = item.key.metric;
    let reading = item.observation;
    let name = profile::caption(g);
    let h = if s.compact { 23 } else { 37 };
    s.label(
        area.row(0, h),
        metric.label(),
        if s.compact { 17 } else { 24 },
        LIGHT,
        true,
        Align::Left,
    );
    s.label(
        area.row(h, 22),
        format!("{name}   ·   {}", source(metric.source())),
        15,
        SOFT,
        false,
        Align::Left,
    );
    let footer = if s.compact { 42 } else { 67 };
    let available = area.h - footer - h - 24;
    let size = (available - 7).clamp(19, 54);
    let value = value_label(reading.value, metric.unit());
    s.label(
        area.row(h + 24, available),
        value,
        size,
        AQUA,
        true,
        Align::Center,
    );
    if let Some(v) = reading.value
        && metric.unit() == Unit::Percent
        && !s.compact
    {
        let bar = area.row(area.h - footer - 9, 5);
        s.block(bar, BORDER, BORDER, 2);
        let used = (v * f64::from(bar.w) / 100.).round() as i32;
        if used > 0 {
            s.block(bar.part(0, used), TEAL, TEAL, 2);
        }
    }
    let status = if g.mapped {
        reading.status.label()
    } else {
        "Источник не сопоставлен · запись недоступна"
    };
    s.label(
        area.row(area.h - footer, footer / 2),
        status,
        14,
        if g.mapped && reading.value.is_some() {
            SOFT
        } else {
            AMBER
        },
        false,
        Align::Left,
    );
    let info = if !editable {
        "Для смены каналов сохраните отчёт и откройте новый осмотр."
    } else if g.mapped {
        "Для графика выберите линии и начните запись."
    } else {
        "Проверьте устройство и обновите список."
    };
    s.label(
        area.row(area.h - footer / 2, footer / 2),
        info,
        14,
        MUTED,
        false,
        Align::Left,
    );
}

fn duration(seconds: u32) -> String {
    if seconds.is_multiple_of(60) {
        format!("{} мин", seconds / 60)
    } else {
        format!("{seconds} с")
    }
}

fn profile(s: &mut Scene, v: &ViewState, sub: Rect, pane: Rect) {
    let Some(session) = v.session() else { return };
    let draft = &v.charts.draft;
    if let Some(reason) = v.charts.refusal {
        // Повторный щелчок на месте запуска не должен менять состав.
        let line = (pane.h / 5).clamp(23, 40);
        s.label(sub, "Нагрузка не запущена", 16, AMBER, true, Align::Left);
        s.label(
            pane.row(0, line),
            draft.names(),
            16,
            LIGHT,
            true,
            Align::Left,
        );
        let message = if reason == crate::load::Refusal::NewRecording {
            "Сохраните отчёт и откройте новый связанный осмотр. Текущая запись сохранена в памяти."
                .to_owned()
        } else {
            reason.to_string()
        };
        s.label(pane.row(line, line), message, 15, AMBER, true, Align::Left);
        let buttons = pane.row(2 * line, line);
        s.button(
            buttons.column(0, 2, 10),
            "Изменить выбор",
            Action::Chart(ChartAction::EditProfile),
            Style::Normal,
        );
        if reason != crate::load::Refusal::NewRecording {
            s.button(
                buttons.column(1, 2, 10),
                "Повторить проверку",
                Action::Chart(ChartAction::Review(v.charts.action_base)),
                Style::Selected,
            );
        }
        return;
    }
    if let Some(review) = &v.charts.review {
        if let Some(conditions) = &review.conditions {
            return conditions.draw(s, v, sub, pane, review);
        }
        let line = (pane.h / 5).clamp(23, 40);
        let [idle, load, cool] = draft.durations;
        s.label(
            sub,
            format!(
                "Покой {}   ·   Нагрузка {}   ·   Остывание {}   ·   {}",
                duration(idle),
                duration(load),
                duration(cool),
                power(review.power)
            ),
            15,
            SOFT,
            true,
            Align::Left,
        );
        s.label(
            pane.row(0, line),
            draft.names(),
            16,
            LIGHT,
            true,
            Align::Left,
        );
        s.label(
            pane.row(line, line),
            if draft
                .repeating
                .as_ref()
                .is_some_and(|r| r.run.power != review.power)
            {
                "Питание изменилось. Проверьте охлаждение. При опасности остановите тест."
            } else {
                "Проверьте охлаждение и питание. При опасных признаках сразу остановите тест."
            },
            15,
            SOFT,
            false,
            Align::Left,
        );
        s.label(
            pane.row(2 * line, line),
            if v.files.verified_export() {
                "Проверьте место и сохранение отчёта. При сбое записи возможна потеря данных."
            } else if v.files.folder.is_some() {
                "В этой папке сохранение не подтверждено. При сбое возможна потеря данных."
            } else {
                "Папка не выбрана. Без сохранения при сбое возможна потеря данных."
            },
            15,
            AMBER,
            true,
            Align::Left,
        );
        s.label(
            pane.row(3 * line, line),
            "Проверим все цели и датчики заново. Без подтверждения защиты запуск исключён.",
            14,
            SOFT,
            false,
            Align::Left,
        );
        let buttons = pane.row(4 * line, (pane.h - 4 * line).min(46));
        s.button(
            buttons.column(0, 2, 10),
            "Изменить выбор",
            Action::Chart(ChartAction::EditProfile),
            Style::Normal,
        );
        s.button(
            buttons.column(1, 2, 10),
            if review.pending() {
                "Проверяем допуск…"
            } else if draft.repeating.is_some() {
                "Сверить условия"
            } else if !v.files.verified_export() {
                "Запустить без сохранения"
            } else {
                "Запустить нагрузку"
            },
            Action::Chart(ChartAction::Confirm(review.token)),
            if review.pending() {
                Style::Disabled
            } else {
                Style::Primary
            },
        );
        return;
    }
    for (i, p) in [PhaseKind::Idle, PhaseKind::Load, PhaseKind::Cooldown]
        .into_iter()
        .enumerate()
    {
        let group = sub.column(i as i32, 3, 12).inset(1);
        let width = if s.compact { 32 } else { 40 };
        for (x, up, text) in [(0, false, "-"), (group.w - width, true, "+")] {
            let style = if draft.adjusted(p, up).is_some() {
                Style::Normal
            } else {
                Style::Disabled
            };
            s.button(
                group.part(x, width),
                text,
                Action::Chart(ChartAction::Duration(p, up)),
                style,
            );
        }
        s.label(
            group.part(width, group.w - 2 * width),
            format!("{} {}", phase(p), duration(draft.durations[i])),
            if s.compact { 14 } else { 16 },
            SOFT,
            true,
            Align::Center,
        );
    }
    let h = if s.compact { 28 } else { 43 };
    let targets = draft.targets(v.charts.frame.as_ref(), session);
    let needs = draft.needs_recording(session);
    let status = if needs {
        "Сохраните отчёт. Для другого состава нужен новый связанный осмотр.".into()
    } else if let Some(source) = draft.binding() {
        if source.collection.mode == crate::CollectionMode::Selected {
            "Для нового допуска выберите цели на этом ПК.".into()
        } else if source
            .run
            .profile
            .as_ref()
            .is_some_and(|p| p.algorithm != crate::load::ALGORITHM)
        {
            "Алгоритм отличается. Выберите местный профиль или наблюдение.".into()
        } else if draft.count() == 0 {
            "Цели не сопоставлены. Проверьте устройства или выберите их заново.".into()
        } else {
            format!(
                "Выбрано {} · Нужны свежие данные и проверенный предел",
                draft.count()
            )
        }
    } else if targets.is_empty() {
        "Проверяем доступность устройств".into()
    } else {
        format!(
            "Выбрано {}   ·   Нагрузка недоступна без проверки защиты",
            draft.count()
        )
    };
    let width = if needs { 0 } else { 183 };
    s.label(
        pane.row(0, h).part(0, pane.w - width),
        status,
        if s.compact { 14 } else { 16 },
        AMBER,
        true,
        Align::Left,
    );
    if !needs {
        s.button(
            pane.row(0, h).part(pane.w - width, width),
            "Проверить допуск",
            Action::Chart(ChartAction::Review(v.charts.action_base)),
            if draft.count() > 0
                && !v.charts.expired
                && draft.binding().is_none_or(|r| {
                    r.run
                        .profile
                        .as_ref()
                        .is_some_and(|p| p.algorithm == crate::load::ALGORITHM)
                })
            {
                Style::Primary
            } else {
                Style::Disabled
            },
        );
    }
    for (i, row) in pages(s, v, pane.row(h + 4, pane.h - h - 4), targets.len()) {
        let item = &targets[i];
        let selected = draft.selected(item);
        s.register(
            row,
            Action::Chart(ChartAction::Target(v.charts.action_base + i)),
            true,
        );
        s.block(
            row,
            if selected { 0x15332f } else { CARD },
            if selected { TEAL } else { BORDER },
            6,
        );
        let mark = Rect::new(row.x + 8, row.y + (row.h - 19) / 2, 19, 19);
        s.block(mark, RAISED, if selected { TEAL } else { MUTED }, 4);
        if selected {
            s.icon(mark.inset(1), Icon::Check, AQUA);
        }
        s.label(
            row.part(36, row.w / 3 - 41),
            &item.name,
            if s.compact { 14 } else { 15 },
            if selected { AQUA } else { LIGHT },
            true,
            Align::Left,
        );
        s.label(
            row.part(row.w / 3, row.w - row.w / 3 - 6),
            item.reason,
            if s.compact { 13 } else { 14 },
            SOFT,
            false,
            Align::Left,
        );
    }
}

pub(in crate::ui) fn clock(ms: u64) -> String {
    let total = ms / 1000;
    if total >= 3600 {
        format!("{}:{:02}:{:02}", total / 3600, total / 60 % 60, total % 60)
    } else {
        format!("{:02}:{:02}", total / 60, total % 60)
    }
}

pub(in crate::ui) fn power(power: Power) -> &'static str {
    match power {
        Power::Ac => "Питание от сети",
        Power::Battery => "От батареи",
        Power::Unknown => "Питание неизвестно",
    }
}

pub(in crate::ui) fn source(key: &str) -> &str {
    match key {
        "demo" => "Учебный пример",
        "lhm_wmi" => "WMI · LibreHardwareMonitor",
        "lhm_0_9_6" => "LibreHardwareMonitor",
        "processor_power" => "Windows · частоты",
        "memory_status" | "system_times" => "Windows",
        "d3dkmt" => "Драйвер · D3DKMT",
        "pdh" => "Счётчики Windows · WDDM",
        "storage" => "Накопитель · Windows",
        _ => key,
    }
}

pub(in crate::ui) fn phase(p: PhaseKind) -> &'static str {
    match p {
        PhaseKind::Idle => "Покой",
        PhaseKind::Load => "Нагрузка",
        PhaseKind::Cooldown => "Остывание",
        PhaseKind::Observe => "Наблюдение",
    }
}

pub(in crate::ui) fn unit(u: Unit) -> &'static str {
    match u {
        Unit::DegC => "°C",
        Unit::Percent => "%",
        Unit::Mhz => "МГц",
        Unit::Rpm => "об/мин",
        Unit::Volts => "В",
        Unit::Watts => "Вт",
        Unit::Bytes => "ГиБ",
        Unit::OpsPerS => "оп/с",
    }
}

pub(in crate::ui) fn number(v: f64, u: Unit) -> String {
    let n = if u == Unit::Bytes {
        v / 1_073_741_824.
    } else {
        v
    };
    let precision = match u {
        Unit::Rpm | Unit::Mhz => 0,
        Unit::Volts => 3,
        Unit::Bytes => 2,
        _ => 1,
    };
    if n.is_finite() && n.abs() >= 1e7 {
        return format!("{n:.2e}").replace('.', ",");
    }
    decimal(n, precision)
}

pub(in crate::ui) fn decimal(n: f64, precision: usize) -> String {
    let text = if !n.is_finite() {
        "—".to_string()
    } else if n != 0. && n.abs() < 0.001 {
        format!("{n:.2e}")
    } else {
        let fixed = format!("{n:.precision$}");
        // Ни одна ненулевая точка не должна выглядеть как измеренный ноль.
        if n != 0. && !fixed.bytes().any(|b| (b'1'..=b'9').contains(&b)) {
            format!("{n:.5}").trim_end_matches('0').into()
        } else {
            fixed
        }
    };
    text.replace('.', ",")
}

fn value_label(v: Option<f64>, u: Unit) -> String {
    v.map_or_else(|| "—".into(), |n| format!("{} {}", number(n, u), unit(u)))
}

fn plot(s: &mut Scene, area: Rect, r: &Report, index: usize, start: u64, end: u64) {
    let Some((metric, device)) = description(r, index) else {
        return;
    };
    let channel = &r.channels[index];
    let u = channel.unit;
    let mut lines = vec![(index, series_between(&r.samples, index, start, end))];
    for (i, other) in r.channels.iter().enumerate() {
        if i != index && same_scale(channel, other) {
            let line = series_between(&r.samples, i, start, end);
            if line.valid > 0 {
                lines.push((i, line));
            }
            if lines.len() == 3 {
                break;
            }
        }
    }
    let line = &lines[0].1;
    let compact = s.compact;
    let h = if compact { 22 } else { 33 };
    let title = area.row(0, h);
    let suffix = if compact { 105 } else { 157 };
    s.label(
        title.part(0, title.w - suffix),
        format!("{}, {}", metric.label(), unit(u)),
        if compact { 16 } else { 22 },
        LIGHT,
        true,
        Align::Left,
    );
    s.label(
        title.part(title.w - suffix, suffix),
        value_label(line.current, u),
        if compact { 16 } else { 23 },
        CURVES[0],
        true,
        Align::Right,
    );
    let info = area.row(h, if compact { 17 } else { 26 });
    s.label(
        info,
        format!("{device}   ·   {}", source(&channel.source)),
        if compact { 13 } else { 15 },
        SOFT,
        false,
        Align::Left,
    );
    let legend_h = if compact { 17 } else { 28 };
    let legend = area.row(h + info.h, legend_h);
    for (n, (i, _)) in lines.iter().enumerate() {
        let col = legend.column(n as i32, lines.len() as i32, 5);
        s.block(
            col.part(0, 12).row(legend.h / 2 - 1, 3),
            CURVES[n],
            CURVES[n],
            1,
        );
        let label = description(r, *i)
            .map(|(metric, name)| {
                let Some(tag) = channel_tag(r, *i) else {
                    return name;
                };
                let short = metric
                    .label()
                    .strip_prefix("Температура CPU ")
                    .or_else(|| metric.label().strip_prefix("Температура "))
                    .unwrap_or(&name);
                format!("{tag} · {short}")
            })
            .unwrap_or_default();
        s.label(
            col.part(18, col.w - 18),
            label,
            if compact { 12 } else { 14 },
            CURVES[n],
            false,
            Align::Left,
        );
    }
    let limits = intervals(r, channel, start, end);
    let detail = annotation(&limits, start).or_else(|| {
        if line.current.is_some() {
            return None;
        }
        let e = r.events.iter().rev().find(|e| {
            e.target.as_ref() == Some(&channel.id)
                && matches!(e.kind.as_str(), "sample_missing" | "sample_resumed")
        })?;
        if e.kind != "sample_missing" {
            return None;
        }
        let cause = match e.cause.as_deref() {
            Some("denied") => "нет доступа",
            Some("timeout") => "нет ответа",
            Some("unsupported") => "источник недоступен",
            Some("sensor_lost" | "absent") => "нет подтверждённого источника",
            Some("error") => "ошибка чтения",
            _ => "нет показания",
        };
        Some(format!(
            "Пропуск с {} · {cause}",
            clock(e.at_ms.saturating_sub(start))
        ))
    });
    let bottom = if compact { 18 } else { 27 };
    let foot = area.row(area.h - bottom, bottom);
    let stats = if detail.is_some() {
        area.row(area.h - 2 * bottom, bottom)
    } else {
        foot
    };
    let fmt = |v: Option<f64>| v.map_or_else(|| "—".into(), |n| number(n, u));
    s.label(
        stats,
        format!(
            "Мин. {}   ·   Среднее {}   ·   Пик {}   ·   Точки {}   ·   Пропуски {}",
            fmt(line.min),
            fmt(line.mean),
            fmt(line.max),
            line.valid,
            line.gaps
        ),
        if compact { 13 } else { 15 },
        SOFT,
        true,
        Align::Left,
    );
    if let Some(message) = detail {
        s.label(
            foot,
            message,
            if compact { 13 } else { 15 },
            AMBER,
            true,
            Align::Left,
        );
    }
    let y = legend.y + legend.h + if compact { 2 } else { 7 };
    let graph = Rect::new(
        area.x + 65,
        y,
        area.w - 83,
        stats.y - y - if compact { 18 } else { 25 },
    );
    draw_plot(s, graph, r, &lines, &limits, start, end);
}

fn draw_plot(
    s: &mut Scene,
    graph: Rect,
    r: &Report,
    lines: &[(usize, Series)],
    limits: &[Interval],
    start: u64,
    end: u64,
) {
    if graph.h <= 5 || graph.w <= 5 {
        return;
    }
    let u = r.channels[lines[0].0].unit;
    let duration = (end - start).max(1);
    let x = |ms: u64| {
        graph.x + (u128::from(ms.min(duration)) * graph.w as u128 / u128::from(duration)) as i32
    };
    let min = lines
        .iter()
        .filter_map(|(_, l)| l.min)
        .reduce(f64::min)
        .unwrap_or(0.);
    let max = lines
        .iter()
        .filter_map(|(_, l)| l.max)
        .reduce(f64::max)
        .unwrap_or(1.);
    let (low, high) = bounds(u, min, max);
    let span = high - low;
    let top = graph.y + if graph.h > 75 { 20 } else { 7 };
    let height = (graph.h - (top - graph.y) - 6).max(1);
    let y = |v: f64| top + height - (((v - low) / span) * f64::from(height)).round() as i32;
    for p in &r.run.phases {
        let a = x(p.start_ms.saturating_sub(start));
        let b = x(p.end_ms.unwrap_or(end).saturating_sub(start));
        if p.phase == PhaseKind::Load && b > a {
            s.block(Rect::new(a, graph.y, b - a, graph.h), 0x302a24, 0x302a24, 0);
        }
        if a > graph.x {
            s.block(Rect::new(a, graph.y, 1, graph.h), MUTED, MUTED, 0);
        }
        if graph.h > 75 && b - a > 48 {
            s.label(
                Rect::new(a, graph.y, b - a, 17),
                phase(p.phase),
                13,
                SOFT,
                false,
                Align::Center,
            );
        }
    }
    let steps = if height > 100 { 4 } else { 1 };
    for k in 0..=steps {
        let v = low + span * (f64::from(k) / f64::from(steps));
        let yy = y(v);
        s.block(Rect::new(graph.x, yy, graph.w, 1), BORDER, BORDER, 0);
        s.label(
            Rect::new(graph.x - 64, yy - 9, 58, 18),
            number(v, u),
            12,
            MUTED,
            false,
            Align::Right,
        );
    }
    // Для подтверждённого интервала рисуем отрезок, для одиночного
    // сигнала только отметку. Подпись объясняет причину и доступность конца.
    for limit in limits {
        let begin = x(limit.start - start);
        let width = limit.end.map_or(3, |at| (x(at - start) - begin).max(2));
        s.block(
            Rect::new(begin, graph.y + graph.h - 3, width, 3),
            AMBER,
            AMBER,
            1,
        );
    }
    let seconds = (end - start) / 1000;
    let ticks = seconds.clamp(1, 4);
    for i in 0..=ticks {
        let ms = (seconds * i / ticks) * 1000;
        let xx = x(ms);
        if i > 0 && ms == 0 {
            break;
        }
        let offset = if i == ticks { 44 } else { 30 };
        s.label(
            Rect::new(xx - offset, graph.y + graph.h, 60, 18),
            clock(ms),
            12,
            MUTED,
            false,
            Align::Center,
        );
    }
    for (i, (_, line)) in lines.iter().enumerate().rev() {
        for group in line.project(graph.w as usize) {
            let path = group
                .into_iter()
                .map(|point| (x(point.ms), y(point.value)))
                .collect();
            s.shapes.push(Shape::Curve(path, CURVES[i]));
        }
    }
    if lines[0].1.valid == 0 {
        s.label(graph, "Нет измерений", 15, AMBER, true, Align::Center);
    }
}

pub(in crate::ui) fn bounds(unit: Unit, min: f64, max: f64) -> (f64, f64) {
    // Малое изменение (например, на одну страницу памяти) не должно
    // превращаться в скачок на всю высоту при одинаковых подписях шкалы.
    let step = match unit {
        Unit::Percent => return (0., 100.),
        Unit::Bytes => 1_073_741_824. / 100.,
        Unit::Rpm | Unit::Mhz => 1.,
        Unit::Volts => 0.001,
        _ => 0.1,
    };
    let floor = if unit == Unit::DegC { -273.15 } else { 0. };
    let delta = if min == max {
        (min.abs() * 0.1).max(4. * step)
    } else {
        4. * step
    };
    if max - min < delta {
        ((min - delta).max(floor), (max + delta).min(f64::MAX))
    } else {
        (min, max)
    }
}

struct Interval {
    start: u64,
    end: Option<u64>,
    cause: &'static str,
}

fn intervals(r: &Report, channel: &Channel, start: u64, end: u64) -> Vec<Interval> {
    let mut events = r
        .events
        .iter()
        .filter(|e| {
            matches!(e.kind.as_str(), "throttle_start" | "throttle_end")
                && e.target
                    .as_deref()
                    .is_some_and(|t| t == channel.id || t == channel.device.as_str())
        })
        .collect::<Vec<_>>();
    events.sort_by_key(|e| e.at_ms);
    let mut found = Vec::new();
    let mut open = BTreeMap::new();
    for event in events {
        let key = (event.target.as_deref(), event.cause.as_deref());
        let cause = match key.1 {
            Some("power_limit") => Some("по мощности"),
            Some("thermal" | "temperature") => Some("по температуре"),
            Some("current_limit") => Some("по току"),
            _ => None,
        };
        if event.kind == "throttle_start" {
            if cause.is_some() {
                // Два начала подряд неоднозначны. Не присваиваем один
                // конец произвольному интервалу.
                open.entry(key)
                    .and_modify(|i| *i = None)
                    .or_insert(Some(found.len()));
            }
            found.push(Interval {
                start: event.at_ms,
                end: None,
                cause: cause.unwrap_or("причина неизвестна"),
            });
        } else if let Some(Some(i)) = open.remove(&key) {
            found[i].end = Some(event.at_ms);
        }
    }
    // Ограничение могло начаться ещё во время наблюдения. Сначала
    // сопоставляем события, затем обрезаем только подтверждённые отрезки.
    found.retain_mut(|limit| {
        if let Some(finish) = limit.end {
            limit.start = limit.start.max(start);
            limit.end = Some(finish.min(end));
            limit.start <= finish.min(end)
        } else {
            (start..=end).contains(&limit.start)
        }
    });
    found
}

pub(in crate::ui) fn throttle(
    r: &Report,
    channel: &Channel,
    start: u64,
    end: u64,
) -> Option<String> {
    annotation(&intervals(r, channel, start, end), start)
}

fn annotation(limits: &[Interval], start: u64) -> Option<String> {
    let first = limits.first()?;
    if limits.len() == 1 {
        let span = first.end.map_or_else(
            || "длительность неизвестна".into(),
            |end| format!("до {}", clock(end - start)),
        );
        return Some(format!(
            "Ограничение с {} {} · {}",
            clock(first.start - start),
            first.cause,
            span
        ));
    }
    let kinds = limits
        .iter()
        .map(|limit| limit.cause)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
        .join(", ");
    let status = if limits.iter().any(|limit| limit.end.is_none()) {
        " · есть неизвестная длительность"
    } else {
        ""
    };
    Some(format!("Ограничений {} · {kinds}{status}", limits.len()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn small_measurements_keep_their_sign_and_real_zeros_keep_the_unit_precision() {
        for (u, n, expected) in [
            (Unit::DegC, -0.02, "-0,02"),
            (Unit::DegC, 0.001, "0,001"),
            (Unit::Rpm, 0.5, "0,5"),
            (Unit::Mhz, 0., "0"),
            (Unit::Percent, 0., "0,0"),
            (Unit::Bytes, 0., "0,00"),
            (Unit::Volts, 0., "0,000"),
            (Unit::Volts, 0.0007, "7,00e-4"),
            (Unit::Bytes, 1., "9,31e-10"),
            (Unit::DegC, 54.847, "54,8"),
        ] {
            assert_eq!(number(n, u), expected, "{n:?} {u:?}");
        }
    }

    #[test]
    fn neighbouring_scale_labels_do_not_collapse_to_the_same_text() {
        for (u, min, max) in [
            (Unit::Bytes, 8_589_930_496., 8_589_934_592.),
            (Unit::Mhz, 1500., 1500.2),
            (Unit::DegC, 39.99, 40.01),
            (Unit::Volts, 1.034, 1.0341),
            (Unit::DegC, 9.8e307, 9.8e307),
        ] {
            let (lo, hi) = bounds(u, min, max);
            assert!(lo <= min && max <= hi && lo.is_finite() && hi.is_finite());
            let labels = (0..=4)
                .map(|i| number(lo + (hi - lo) * (f64::from(i) / 4.), u))
                .collect::<BTreeSet<_>>();
            assert_eq!(labels.len(), 5, "{labels:?}");
        }
    }
}
