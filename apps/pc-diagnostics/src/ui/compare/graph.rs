//! Общая шкала времени. Отдельные отметки фаз остаются и у несовпадающих
//! профилей. Для прореживания используем те же границы сегментов, что в записи.
use super::{
    draw::{BEFORE, pager},
    table::{Row, placement, precise_time, reason, signed},
    *,
};
use crate::{
    PhaseKind, RunState, Unit,
    load::Series,
    report::compare::{Coverage, MetricPair, aligned_series, interval},
    ui::{
        charts::draw::{
            bounds, clock, decimal, description, number, phase, source, throttle, unit,
        },
        scene::*,
    },
};

fn value(n: f64, u: Unit) -> String {
    let text = number(n, u);
    format!("{} {}", text.strip_suffix(",0").unwrap_or(&text), unit(u))
}

fn change(metric: &MetricPair, u: Unit) -> String {
    let Some(delta) = metric.delta else {
        return format!("—   {}", reason(metric.reason.unwrap_or(Issue::Missing)));
    };
    let x = if u == Unit::Bytes {
        delta / 1_073_741_824.
    } else {
        delta
    };
    let suffix = if u == Unit::Percent {
        "п. п."
    } else {
        unit(u)
    };
    format!("Разница пиков   {} {suffix}", signed(x))
}

fn reading(r: &Report, i: Option<usize>, stats: Option<Coverage>) -> String {
    let Some((i, stats)) = i.zip(stats) else {
        return "—".into();
    };
    let c = &r.channels[i];
    let (name, device) = description(r, i)
        .map(|(m, d)| (m.label(), d))
        .unwrap_or(("Показатель", "—".into()));
    let measurement = |n: Option<f64>| {
        n.map_or_else(
            || "—".into(),
            |x| {
                let suffix = if c.unit == Unit::Bytes {
                    "байт"
                } else {
                    unit(c.unit)
                };
                format!("{} {suffix}", x.to_string().replace('.', ","))
            },
        )
    };
    let mut parts = vec![
        name.into(),
        device,
        source(&c.source).into(),
        summary::run(r).into(),
        format!("Минимум {}", measurement(stats.min)),
        format!(
            "Среднее {}",
            stats.mean.map_or_else(
                || "—".into(),
                |n| {
                    if c.unit == Unit::Bytes {
                        format!("{} байт", decimal(n, 1).trim_end_matches(",0"))
                    } else {
                        value(n, c.unit)
                    }
                }
            )
        ),
        format!("Пик {}", measurement(stats.max)),
        format!("Период {}", precise_time(stats.duration_ms)),
        format!("Измерений {}", stats.valid),
        format!("Пропуски {}", stats.gaps),
    ];
    if let Some(d) = r.devices.iter().find(|d| d.id == c.device)
        && d.location.is_some()
    {
        parts.insert(2, placement(d));
    }
    if let Some(limit) = r
        .run
        .profile
        .as_ref()
        .and_then(|p| p.limits.iter().find(|l| l.channel == c.id))
    {
        parts.push(format!(
            "Предел в файле {}",
            measurement(Some(limit.max_degc))
        ));
        parts.push(format!("Правило {}", limit.rule));
    }
    if let Some((start, end)) = interval(r)
        && let Some(s) = throttle(r, c, start, end)
    {
        parts.push(s.replace(" · ", "\n"));
    }
    parts.join("\n")
}

pub(super) fn details(a: &Report, b: &Report, m: &MetricPair) -> Row {
    let u = m
        .before
        .map(|i| a.channels[i].unit)
        .or_else(|| m.after.map(|i| b.channels[i].unit))
        .unwrap();
    Row {
        title: "Измерения за время прогона".into(),
        before: reading(a, m.before, m.left),
        after: reading(b, m.after, m.right),
        note: change(m, u),
        tone: if m.delta.is_some() { LIGHT } else { AMBER },
    }
}

pub(super) fn draw(s: &mut Scene, v: &ViewState, area: Rect, pair: &ComparisonView) {
    let rows = &pair.result.metrics;
    let page = v.page_number.min(rows.len().saturating_sub(1));
    let Some(metric) = rows.get(page) else {
        s.label(
            area,
            "Измерения не записывали",
            16,
            MUTED,
            false,
            Align::Center,
        );
        return;
    };
    let h = if s.compact { 21 } else { 32 };
    let nav = if s.compact { 29 } else { 37 };
    let footer = area.row(area.h - nav, nav);
    pager(
        s,
        footer,
        page,
        rows.len(),
        &format!(
            "Показатель {} из {} · Нажмите на график",
            page + 1,
            rows.len()
        ),
    );
    let pane = area.row(0, area.h - nav - 3);
    s.block(pane, CARD, BORDER, 7);
    s.register(pane, Action::CompareDetail(page), true);
    let title = pane.row(1, h);
    let mut lines = vec![];
    for (n, (r, index, stats, color)) in [
        (&pair.before, metric.before, metric.left, BEFORE),
        (&pair.after, metric.after, metric.right, AQUA),
    ]
    .into_iter()
    .enumerate()
    {
        let caption = pane.row(h + 1, h).column(n as i32, 2, 4);
        let label = pane.row(2 * h + 1, h).column(n as i32, 2, 4);
        let Some((i, stats)) = index.zip(stats) else {
            s.label(label, "—", 15, MUTED, false, Align::Center);
            continue;
        };
        let channel = &r.channels[i];
        let unit = channel.unit;
        let (name, device) = description(r, i)
            .map(|(m, d)| (m.label(), d))
            .unwrap_or(("Показатель", "—".into()));
        let target = r
            .devices
            .iter()
            .find(|d| d.id == channel.device && d.location.is_some())
            .map(placement)
            .unwrap_or(device);
        let origin = source(&channel.source);
        let info = if metric.reason == Some(Issue::Metric) {
            format!("{name} · {origin} · {target}")
        } else {
            format!("{target} · {origin}")
        };
        s.label(
            caption.part(8, caption.w - 12),
            info,
            if s.compact { 13 } else { 15 },
            color,
            false,
            Align::Left,
        );
        let peak = stats.max.map_or_else(|| "—".into(), |x| value(x, unit));
        let stop = match r.run.state {
            RunState::Protected => "Защита · ",
            RunState::Interrupted => "Прерван · ",
            RunState::Stopped => "Остановлен · ",
            RunState::Running => "Продолжается · ",
            _ => "",
        };
        let info = format!(
            "{stop}Пик {peak}   ·   {}/{}   ·   {}",
            stats.valid,
            stats.valid + stats.gaps,
            precise_time(stats.duration_ms)
        );
        s.label(
            label.part(8, label.w - 12),
            info,
            if s.compact { 13 } else { 16 },
            color,
            true,
            Align::Left,
        );
        if lines.is_empty() {
            let change = change(metric, unit);
            let split = title.w * 55 / 100;
            s.label(
                title.part(8, split - 12),
                if metric.reason == Some(Issue::Metric) {
                    "Разные показатели"
                } else {
                    name
                },
                if s.compact { 15 } else { 19 },
                LIGHT,
                true,
                Align::Left,
            );
            s.label(
                title.part(split, title.w - split - 9),
                change,
                if s.compact { 13 } else { 17 },
                if metric.delta.is_some() { LIGHT } else { AMBER },
                true,
                Align::Right,
            );
        }
        lines.push((r.as_ref(), aligned_series(r, i), unit, color));
    }
    let plot = pane.row(3 * h + 2, pane.h - 3 * h - 5);
    if lines.len() == 2 && matches!(metric.reason, Some(Issue::Unit | Issue::Metric)) {
        for (i, line) in lines.iter().enumerate() {
            chart(s, plot.column(i as i32, 2, 12), std::slice::from_ref(line));
        }
    } else {
        chart(s, plot, &lines);
    }
}

fn chart(s: &mut Scene, area: Rect, lines: &[(&Report, Series, Unit, Color)]) {
    if lines.is_empty() || area.h < 35 {
        return;
    }
    let duration = lines
        .iter()
        .map(|(_, l, _, _)| l.duration_ms)
        .max()
        .unwrap_or(0)
        .max(1);
    let u = lines[0].2;
    let min = lines
        .iter()
        .filter_map(|(_, l, _, _)| l.min)
        .reduce(f64::min);
    let max = lines
        .iter()
        .filter_map(|(_, l, _, _)| l.max)
        .reduce(f64::max);
    let Some((min, max)) = min.zip(max) else {
        s.label(area, "Нет измерений", 14, AMBER, true, Align::Center);
        return;
    };
    let (lo, hi) = bounds(u, min, max);
    let panel = area.part(66, area.w - 93);
    let tall = area.h >= 105;
    let top = if tall { 19 } else { 6 };
    let graph = panel.row(top, panel.h - top - 21);
    if graph.h < 5 {
        return;
    }
    let x = |ms: u64| {
        graph.x + (u128::from(ms.min(duration)) * graph.w as u128 / u128::from(duration)) as i32
    };
    let y = |v: f64| {
        graph.y + graph.h
            - (((v - lo) / (hi - lo)).clamp(0., 1.) * f64::from(graph.h)).round() as i32
    };
    for (n, (r, _, _, color)) in lines.iter().enumerate() {
        let Some((start, end)) = interval(r) else {
            continue;
        };
        for p in &r.run.phases {
            if p.start_ms < start {
                continue;
            }
            let x1 = x(p.start_ms - start);
            let x2 = x(p.end_ms.unwrap_or(end).saturating_sub(start));
            if n == 0 && p.phase == PhaseKind::Load && x2 > x1 {
                s.block(
                    Rect::new(x1, graph.y, x2 - x1, graph.h),
                    0x302a24,
                    0x302a24,
                    0,
                );
            }
            if tall && n == 0 && x2 - x1 >= 43 {
                s.label(
                    Rect::new(x1, area.y, x2 - x1, 17),
                    phase(p.phase),
                    13,
                    SOFT,
                    false,
                    Align::Center,
                );
            }
            let height = graph.h / 2;
            let position = graph.y + n as i32 * height;
            for x in [x1, x2] {
                s.block(Rect::new(x, position, 1, height), *color, *color, 0);
            }
        }
    }
    let steps = if graph.h > 125 { 4 } else { 1 };
    for k in 0..=steps {
        let v = lo + (hi - lo) * (f64::from(k) / f64::from(steps));
        let yy = y(v);
        s.block(Rect::new(graph.x, yy, graph.w, 1), BORDER, BORDER, 0);
        s.label(
            Rect::new(graph.x - 63, yy - 8, 57, 16),
            number(v, u),
            12,
            MUTED,
            false,
            Align::Right,
        );
    }
    for i in 0..=4 {
        let t = i * duration / 4;
        s.label(
            Rect::new(x(t) - 31, graph.y + graph.h + 2, 62, 17),
            clock(t),
            12,
            MUTED,
            false,
            Align::Center,
        );
    }
    for (_, line, _, color) in lines {
        for segment in line.project(graph.w as usize) {
            let path = segment.into_iter().map(|p| (x(p.ms), y(p.value))).collect();
            s.shapes.push(Shape::Curve(path, *color));
        }
    }
}
