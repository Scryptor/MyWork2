use super::table::{reason, revision};
use super::*;
use crate::{report::compare::DeviceStatus, ui::scene::*};

pub(super) const BEFORE: Color = 0xffa45d;

pub(in crate::ui) fn draw(s: &mut Scene, v: &ViewState) {
    let Some(pair) = v.comparison.pair.as_ref() else {
        return;
    };
    let (a, b) = (&pair.before, &pair.after);
    let area = s.body;
    let h = if s.compact { 32 } else { 43 };
    let sub = if s.compact { 22 } else { 31 };
    let top = area.row(0, h);
    let mut right = top.w;
    let mut command = |label: &str, action, w, style| {
        right -= w;
        s.button(top.part(right, w).inset(1), label, action, style);
        right -= 5;
    };
    command(
        if pair.detail.is_none() {
            "К сводке"
        } else {
            "К списку"
        },
        Action::Back,
        98,
        Style::Normal,
    );
    if pair.detail.is_none() {
        command("Другой файл", Action::ChooseOther, 125, Style::Normal);
        if v.opened.is_some() {
            command("Поменять", Action::Swap, 105, Style::Normal);
        }
        if pair.confirmed && pair.repeat_source().is_some() {
            command(
                "Повторить профиль",
                Action::RepeatProfile,
                183,
                Style::Selected,
            );
        }
    }
    let title = if !pair.confirmed {
        "Сверьте компьютер"
    } else if a.report_id == b.report_id {
        "Редакции"
    } else if s.compact {
        "Сравнение"
    } else {
        "До и после ремонта"
    };
    s.title(top.part(0, right), title);
    let line = area.row(h, sub);
    for (i, (r, name, color)) in [(a, "До", BEFORE), (b, "После", AQUA)]
        .into_iter()
        .enumerate()
    {
        s.label(
            line.column(i as i32, 2, 12),
            format!(
                "{name} · {} · {} · {}",
                summary::order(r),
                revision(r),
                r.captured_at.format("%d.%m %H:%M")
            ),
            if s.compact { 13 } else { 15 },
            color,
            true,
            Align::Left,
        );
    }
    let tabs = area.row(h + sub + 1, h - 2);
    let y = 2 * h + sub + 4;
    let pane = area.row(y, area.h - y);
    if let Some((i, _)) = pair.detail
        && let Some(row) = pair.tables.rows(pair.tab).get(i)
    {
        s.label(tabs, &row.title, 16, LIGHT, true, Align::Left);
        return detail(s, v, pane, row);
    }
    if !pair.confirmed {
        let issue = pair
            .result
            .issues
            .iter()
            .find(|i| **i != Issue::SameInspection)
            .copied()
            .unwrap_or(Issue::Device);
        s.label(
            tabs.part(0, tabs.w - 245),
            format!("{} · сравнение без оценки", reason(issue)),
            if s.compact { 14 } else { 16 },
            AMBER,
            true,
            Align::Left,
        );
        s.button(
            tabs.part(tabs.w - 240, 240),
            "Подтверждаю просмотр",
            Action::ConfirmComparison,
            Style::Selected,
        );
    } else {
        let missing = pair
            .result
            .devices
            .iter()
            .filter(|d| d.status == DeviceStatus::Missing)
            .count();
        let devices = if missing > 0 {
            format!("Пропало · {missing}")
        } else {
            "Устройства".into()
        };
        let conditions = if pair.result.issues.is_empty() {
            "Условия"
        } else {
            "Условия · !"
        };
        for (i, (tab, title)) in [
            (CompareTab::Graph, "Графики"),
            (CompareTab::Devices, &devices),
            (CompareTab::Checks, "Проверки"),
            (CompareTab::Smart, "SMART"),
            (CompareTab::Conditions, conditions),
        ]
        .into_iter()
        .enumerate()
        {
            s.button(
                tabs.column(i as i32, 5, 6),
                title,
                Action::CompareTab(tab),
                if pair.tab == tab {
                    Style::Selected
                } else {
                    Style::Normal
                },
            );
        }
    }
    if pair.tab == CompareTab::Graph {
        return super::graph::draw(s, v, pane, pair);
    }
    let rows = pair.tables.rows(pair.tab);
    if rows.is_empty() {
        s.label(
            pane,
            "Нет данных для этого раздела",
            15,
            MUTED,
            false,
            Align::Center,
        );
        return;
    }
    let entry_h = if s.compact { 32 } else { 47 };
    let nav = if s.compact { 30 } else { 39 };
    let capacity = ((pane.h - nav) / entry_h).max(1) as usize;
    let pages = rows.len().div_ceil(capacity);
    let page = v.page_number.min(pages - 1);
    let first = page * capacity;
    let end = (first + capacity).min(rows.len());
    pager(
        s,
        pane.row(pane.h - nav, nav),
        page,
        pages,
        &format!(
            "{}–{} из {}   ·   Выберите строку",
            first + 1,
            end,
            rows.len()
        ),
    );
    for (offset, row) in rows[first..end].iter().enumerate() {
        let line = pane.row(offset as i32 * entry_h, entry_h - 2);
        s.block(line, CARD, CARD, 3);
        s.register(line, Action::CompareDetail(first + offset), true);
        let width = (line.w * 24 / 100).max(176);
        let title_width = line.w * 22 / 100;
        let middle = line.part(title_width, line.w - title_width - width);
        let size = if s.compact { 13 } else { 15 };
        s.label(
            line.part(6, title_width - 11),
            &row.title,
            size,
            LIGHT,
            true,
            Align::Left,
        );
        for (i, (val, color)) in [(&row.before, BEFORE), (&row.after, AQUA)]
            .into_iter()
            .enumerate()
        {
            s.label(
                middle.column(i as i32, 2, 10),
                val,
                size,
                color,
                false,
                Align::Left,
            );
        }
        let note = line.part(line.w - width + 4, width - 10);
        s.label(note, &row.note, size, row.tone, true, Align::Right);
    }
}

fn detail(s: &mut Scene, v: &ViewState, area: Rect, r: &table::Row) {
    let h = if s.compact { 23 } else { 32 };
    let per = ((area.h - 36) / h).max(1) as usize;
    let mut lines = vec![];
    for (name, value, color) in [
        ("До", &r.before, BEFORE),
        ("После", &r.after, AQUA),
        ("Итог", &r.note, r.tone),
        ("Строка", &r.title, SOFT),
    ] {
        let mut label = name;
        for line in value.lines() {
            for chunk in line.chars().collect::<Vec<_>>().chunks(35) {
                lines.push((label, chunk.iter().collect::<String>(), color));
                label = "";
            }
        }
    }
    let pages = lines.len().div_ceil(per).max(1);
    let page = v.page_number.min(pages - 1);
    for (offset, (name, text, color)) in lines.iter().skip(page * per).take(per).enumerate() {
        let line = area.row(offset as i32 * h, h);
        s.label(line.part(0, 93), *name, 15, *color, true, Align::Left);
        s.label(
            line.part(96, line.w - 96),
            text,
            15,
            LIGHT,
            false,
            Align::Left,
        );
    }
    pager(
        s,
        area.row(area.h - 34, 34),
        page,
        pages,
        &format!("Страница {} из {pages}", page + 1),
    );
}

pub(super) fn pager(s: &mut Scene, footer: Rect, page: usize, pages: usize, title: &str) {
    s.page_number = page;
    s.label(
        footer.part(6, footer.w - 410),
        title,
        if s.compact { 13 } else { 15 },
        MUTED,
        false,
        Align::Left,
    );
    if pages > 1 {
        for (i, (action, label, enabled)) in [
            (Action::FirstPage, "В начало", page > 0),
            (Action::PreviousPage, "Назад", page > 0),
            (Action::NextPage, "Далее", page + 1 < pages),
            (Action::LastPage, "В конец", page + 1 < pages),
        ]
        .into_iter()
        .enumerate()
        {
            s.button(
                footer.part(footer.w - 400, 400).column(i as i32, 4, 5),
                label,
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
