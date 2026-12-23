//! Сверка повтора хранит только условия, которые видел мастер.
//! Показания, свидетельства и разрешение остаются у одноразовой проверки.
use super::{
    draw::{power, source},
    profile::Review,
    *,
};
use crate::{load::ApprovedRun, ui::scene::*};

#[derive(PartialEq)]
struct Local {
    profile: Profile,
    channels: Vec<Channel>,
    devices: Vec<Device>,
    adapter: Option<Adapter>,
    power: Power,
}

pub(super) struct Comparison {
    local: Local,
    pages: Vec<Vec<Row>>,
    page: usize,
    refreshed: bool,
    changed: bool,
}

struct Row {
    title: &'static str,
    before: String,
    now: String,
    different: bool,
}

fn controls<'a>(p: &Profile, channels: &'a [Channel]) -> Vec<&'a Channel> {
    channels
        .iter()
        .filter(|c| {
            p.limits.iter().any(|l| l.channel == c.id)
                || p.requested.contains(&Workload::Memory)
                    && Metric::from_channel(c) == Some(Metric::MemoryAvailable)
        })
        .collect()
}

fn info(r: &Report, p: &Profile, c: Option<&Channel>) -> [String; 5] {
    let Some(c) = c else {
        return std::array::from_fn(|_| "—".into());
    };
    let d = r.devices.iter().find(|d| d.id == c.device);
    let name = d
        .map(|d| {
            if let Some(position) = &d.location {
                format!("{position} · {}", d.name)
            } else {
                d.name.clone()
            }
        })
        .unwrap_or_else(|| "—".into());
    let metric = d
        .and_then(|d| report::fields::channel_metric(c, &d.kind))
        .map_or(c.metric.as_str(), |m| m.label());
    let (threshold, rule) = p
        .limits
        .iter()
        .find(|l| l.channel == c.id)
        .map(|l| {
            let origin = match l.source {
                LimitSource::ManufacturerSpec => "изготовитель",
                LimitSource::Device => "устройство",
                LimitSource::Simulator => "имитатор",
            };
            (
                format!("{} °C · {origin}", l.max_degc.to_string().replace('.', ",")),
                l.rule.clone(),
            )
        })
        .unwrap_or_else(|| ("—".into(), "—".into()));
    [
        name,
        metric.into(),
        source(&c.source).into(),
        threshold,
        rule,
    ]
}

fn rows(before: [String; 5], now: [String; 5]) -> Vec<Row> {
    let mut rows = vec![];
    for ((title, before), now) in ["Устройство", "Канал", "Источник", "Предел", "Правило"]
        .into_iter()
        .zip(before)
        .zip(now)
    {
        let different = before != now;
        // Технические строки из отчёта бывают длинными. Показываем в том
        // числе различие в конце идентификатора на самом узком экране.
        let width = if matches!(title, "Устройство" | "Правило") {
            22
        } else {
            30
        };
        let old = before.chars().collect::<Vec<_>>();
        let current = now.chars().collect::<Vec<_>>();
        let mut a = old.chunks(width);
        let mut b = current.chunks(width);
        for _ in 0..a.len().max(b.len()) {
            rows.push(Row {
                title,
                different,
                before: a.next().unwrap_or_default().iter().collect(),
                now: b.next().unwrap_or_default().iter().collect(),
            });
        }
    }
    rows
}

impl Comparison {
    /// Возврат None возможен лишь после отдельной команды запуска и
    /// второго полного допуска к тем же условиям.
    pub fn required<A>(
        prior: &Report,
        current: &Report,
        run: &ApprovedRun<A>,
        plan: &LoadPlan,
        review: Option<&Self>,
    ) -> Option<Self> {
        let local = Local {
            profile: run.profile().clone(),
            channels: run.required().to_vec(),
            devices: plan.devices.clone(),
            adapter: run.adapter(),
            power: run.power(),
        };
        if review.is_some_and(|seen| seen.last() && seen.local == local) {
            return None;
        }
        let p = prior
            .run
            .profile
            .as_ref()
            .expect("Для повтора нужен исходный профиль");
        let mapped = report::compare::mapped_request(prior, current).ok();
        let mut remaining = controls(&local.profile, &local.channels);
        let mut lines = vec![];
        for old in controls(p, &prior.channels) {
            let device = p
                .targets
                .iter()
                .position(|id| *id == old.device)
                .and_then(|i| mapped.as_ref()?.targets.get(i));
            let present = remaining
                .iter()
                .position(|c| Some(&c.device) == device)
                .map(|index| remaining.remove(index));
            lines.push(rows(
                info(prior, p, Some(old)),
                info(current, &local.profile, present),
            ));
        }
        for c in remaining {
            lines.push(rows(
                info(prior, p, None),
                info(current, &local.profile, Some(c)),
            ));
        }
        let changed = prior.run.power != local.power
            || mapped.as_ref() != Some(&plan.request)
            || lines.iter().flatten().any(|line| line.different);
        let mut pages = vec![];
        for mut lines in lines {
            while !lines.is_empty() {
                pages.push(lines.drain(..lines.len().min(5)).collect());
            }
        }
        Some(Self {
            local,
            pages,
            page: 0,
            changed,
            refreshed: review.is_some(),
        })
    }

    fn last(&self) -> bool {
        self.page + 1 == self.pages.len()
    }
    pub fn next(&mut self) -> bool {
        if self.last() {
            return false;
        }
        self.page += 1;
        true
    }
    pub fn previous(&mut self) -> bool {
        if self.page == 0 {
            return false;
        }
        self.page -= 1;
        true
    }

    pub fn draw(&self, s: &mut Scene, v: &ViewState, sub: Rect, pane: Rect, review: &Review) {
        let heading = if self.refreshed {
            "Условия изменились. Сверьте заново"
        } else if self.changed {
            "Есть отличия от отчёта"
        } else {
            "Условия повтора"
        };
        let label = format!(
            "{heading}    ·    {}    ·    {} из {}",
            power(self.local.power),
            self.page + 1,
            self.pages.len()
        );
        s.label(
            sub,
            label,
            if s.compact { 14 } else { 16 },
            if self.changed || self.refreshed {
                AMBER
            } else {
                AQUA
            },
            true,
            Align::Left,
        );
        let button_h = if s.compact { 32 } else { 42 };
        let h = ((pane.h - button_h - 3) / 7).min(35);
        let font = if s.compact { 13 } else { 16 };
        let columns = |r: Rect| r.part(108, r.w - 108);
        let line = columns(pane.row(0, h));
        s.label(
            line.column(0, 2, 8),
            "В отчёте",
            font,
            SOFT,
            true,
            Align::Left,
        );
        s.label(
            line.column(1, 2, 8),
            "На этом ПК",
            font,
            AQUA,
            true,
            Align::Left,
        );
        for (i, row) in self.pages[self.page].iter().enumerate() {
            let line = pane.row(h * (i as i32 + 1), h);
            s.label(
                line.part(0, 104),
                row.title,
                font,
                MUTED,
                false,
                Align::Left,
            );
            let line = columns(line);
            s.label(
                line.column(0, 2, 8),
                &row.before,
                font,
                SOFT,
                false,
                Align::Left,
            );
            s.label(
                line.column(1, 2, 8),
                &row.now,
                font,
                if row.different { AMBER } else { LIGHT },
                true,
                Align::Left,
            );
        }
        let saved = v.files.verified_export();
        let note = if saved {
            "Проверьте охлаждение. Перед запуском заново проверим допуск."
        } else {
            "Проверьте охлаждение. Без сохранения при сбое возможна потеря данных."
        };
        s.label(pane.row(6 * h, h), note, font, AMBER, true, Align::Left);
        let buttons = pane.row(7 * h + 3, button_h);
        let label = if review.pending() {
            "Проверяем допуск…"
        } else if !self.last() {
            "Далее"
        } else if saved {
            "Запустить нагрузку"
        } else {
            "Запустить без сохранения"
        };
        let confirm = Action::Chart(ChartAction::Confirm(review.token));
        s.button(
            buttons.part(0, 280),
            label,
            confirm,
            if review.pending() {
                Style::Disabled
            } else {
                Style::Primary
            },
        );
        if self.page > 0 {
            s.button(
                buttons.part(290, 126),
                "Назад",
                Action::Chart(ChartAction::PreviousCondition(review.token)),
                if review.pending() {
                    Style::Disabled
                } else {
                    Style::Normal
                },
            );
        }
        s.button(
            buttons.part(buttons.w - 250, 250),
            "Изменить выбор",
            Action::Chart(ChartAction::EditProfile),
            Style::Normal,
        );
    }
}
