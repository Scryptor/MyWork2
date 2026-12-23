use super::*;

/// Нулём служит первая фаза выбранного профиля. Наблюдение до неё
/// остаётся в исходном отчёте. У чистого мониторинга своё начало.
pub fn interval(r: &Report) -> Option<(u64, u64)> {
    let start = r
        .run
        .phases
        .iter()
        .find(|p| r.run.mode == RunMode::Monitor || p.phase != PhaseKind::Observe)?
        .start_ms;
    Some((start, r.run.phases.last()?.end_ms.unwrap_or(r.elapsed_ms)))
}

fn offset(r: &Report, start: u64) -> u64 {
    let grid = r.run.phases[0].start_ms;
    (1000 - start.saturating_sub(grid) % 1000) % 1000
}

pub fn aligned_series(r: &Report, channel: usize) -> Series {
    let Some((start, end)) = interval(r) else {
        return Series::default();
    };
    let shift = offset(r, start);
    let first = start.saturating_add(shift);
    if first > end {
        return Series {
            start_ms: start,
            duration_ms: end.saturating_sub(start),
            ..Default::default()
        };
    }
    let mut line = load::series_between(&r.samples, channel, first, end);
    line.duration_ms = end - start;
    line.start_ms = start;
    if shift > 0 {
        for p in line.segments.iter_mut().flatten() {
            p.ms += shift;
        }
    }
    line
}

fn coverage(r: &Report, i: usize) -> Coverage {
    let s = aligned_series(r, i);
    Coverage {
        start_ms: s.start_ms,
        duration_ms: s.duration_ms,
        valid: s.valid,
        gaps: s.gaps,
        min: s.min,
        mean: s.mean,
        max: s.max,
    }
}

fn equal_work(a: &[Workload], b: &[Workload]) -> bool {
    a.len() == b.len() && a.iter().all(|w| b.contains(w))
}

fn complete(r: &Report, p: &Profile) -> bool {
    let mut phases = r
        .run
        .phases
        .iter()
        .filter(|p| p.phase != PhaseKind::Observe)
        .peekable();
    let Some(mut time) = phases.peek().map(|p| p.start_ms) else {
        return false;
    };
    for (kind, duration) in [
        (PhaseKind::Idle, p.idle_s),
        (PhaseKind::Load, p.load_s),
        (PhaseKind::Cooldown, p.cooldown_s),
    ] {
        if duration == 0 {
            continue;
        }
        let Some(phase) = phases.next() else {
            return false;
        };
        if phase.phase != kind || phase.start_ms != time {
            return false;
        }
        time = time.saturating_add(u64::from(duration) * 1000);
        if phase.end_ms != Some(time) {
            return false;
        }
    }
    phases.next().is_none() && p.load_s > 0
}

fn same_channel(x: &Channel, y: &Channel, pairs: &Pairs) -> bool {
    pairs.get(&x.device) == Some(&&y.device)
        && x.metric == y.metric
        && x.source == y.source
        && x.unit == y.unit
}

fn same_controls(a: &Report, b: &Report, x: &Profile, y: &Profile, pairs: &Pairs) -> bool {
    x.limits.len() == y.limits.len()
        && x.limits.iter().all(|l| {
            let Some(c) = a.channels.iter().find(|c| c.id == l.channel) else {
                return false;
            };
            distinct(a, c)
                && y.limits.iter().any(|r| {
                    l.source == r.source
                        && l.rule == r.rule
                        && l.max_degc == r.max_degc
                        && b.channels
                            .iter()
                            .find(|c| c.id == r.channel)
                            .is_some_and(|d| distinct(b, d) && same_channel(c, d, pairs))
                })
        })
}

// При нагрузке на ОЗУ одного совпадения общего объёма недостаточно.
// Если есть сведения о модулях, сверяем всю конфигурацию.
pub(super) fn same_modules(a: &Report, b: &Report, work: &[Workload], pairs: &Pairs) -> bool {
    if !work.contains(&Workload::Memory) {
        return true;
    }
    let modules = |d: &&Device| d.kind == "memory_module" && nodes::online(d);
    a.devices.iter().filter(modules).count() == b.devices.iter().filter(modules).count()
        && a.devices
            .iter()
            .filter(modules)
            .all(|d| pairs.contains_key(&d.id))
}

pub(super) fn conditions(a: &Report, b: &Report, pairs: &Pairs, issues: &mut Vec<Issue>) {
    let (l, r) = (&a.run, &b.run);
    if l.mode != r.mode {
        issues.push(Issue::Profile);
    }
    if l.mode == RunMode::None && r.mode == RunMode::None {
        return;
    }
    if l.state != RunState::Completed
        || r.state != RunState::Completed
        || l.stopped_at_ms.is_some()
        || r.stopped_at_ms.is_some()
    {
        issues.push(Issue::EarlyStop);
    }
    if l.power != r.power
        || l.power == Power::Unknown
        || [a, b].iter().any(|r| {
            interval(r).is_some_and(|(start, end)| {
                r.events
                    .iter()
                    .any(|e| e.kind == "power_change" && (start..=end).contains(&e.at_ms))
            })
        })
    {
        issues.push(Issue::Power);
    }
    if [a, b]
        .iter()
        .any(|r| r.events.iter().any(|e| e.kind == "stop_unconfirmed"))
    {
        issues.push(Issue::Unconfirmed);
    }
    if let (Some(x), Some(y)) = (&l.profile, &r.profile) {
        if x.algorithm != y.algorithm {
            issues.push(Issue::Algorithm);
        }
        if !equal_work(&x.requested, &y.requested)
            || !equal_work(&x.requested, &x.started)
            || !equal_work(&y.requested, &y.started)
            || x.memory_bytes != y.memory_bytes
            || x.threads != y.threads
        {
            issues.push(Issue::Profile);
        }
        if !complete(a, x)
            || !complete(b, y)
            || (x.idle_s, x.load_s, x.cooldown_s) != (y.idle_s, y.load_s, y.cooldown_s)
        {
            issues.push(Issue::Phases);
        }
        if x.targets.len() != y.targets.len()
            || !same_modules(a, b, &x.requested, pairs)
            || !x.targets.iter().all(|id| {
                pairs
                    .get(id)
                    .is_some_and(|target| y.targets.contains(target))
            })
        {
            issues.push(Issue::Targets);
        }
        if !same_controls(a, b, x, y, pairs) {
            issues.push(Issue::Controls);
        }
    }
    if let (Some((s1, e1)), Some((s2, e2))) = (interval(a), interval(b)) {
        if e1.saturating_sub(s1) != e2.saturating_sub(s2) || offset(a, s1) != offset(b, s2) {
            issues.push(Issue::TimeGrid);
        }
    } else {
        issues.push(Issue::Missing);
    }
}

fn distinct(r: &Report, c: &Channel) -> bool {
    r.channels
        .iter()
        .filter(|t| {
            t.device == c.device && t.metric == c.metric && t.unit == c.unit && t.source == c.source
        })
        .count()
        == 1
}

fn compare_metric(
    a: &Report,
    b: &Report,
    x: &Channel,
    y: &Channel,
    pairs: &Pairs,
) -> Result<(), Issue> {
    if pairs.get(&x.device) != Some(&&y.device) {
        return Err(Issue::Device);
    }
    if x.metric != y.metric {
        return Err(Issue::Metric);
    }
    if x.unit != y.unit {
        return Err(Issue::Unit);
    }
    if x.source != y.source {
        return Err(Issue::Source);
    }
    if !distinct(a, x) || !distinct(b, y) {
        return Err(Issue::Ambiguous);
    }
    Ok(())
}

pub(super) fn metrics(a: &Report, b: &Report, pairs: &Pairs, result: &mut Comparison) {
    let mut used = vec![false; b.channels.len()];
    let mut paired = vec![None; a.channels.len()];
    // Сначала строгие совпадения. Оставшиеся линии можно лишь показать
    // рядом, если выбора нет. Не разрешаем им вытеснить точную пару.
    for pass in 0..4 {
        for (i, x) in a
            .channels
            .iter()
            .enumerate()
            .filter(|(i, _)| paired[*i].is_none())
            .collect::<Vec<_>>()
        {
            let candidate = |x: &Channel, y: &Channel| match pass {
                0 => same_channel(x, y, pairs),
                1 => pairs.get(&x.device) == Some(&&y.device) && x.metric == y.metric,
                2 => pairs.get(&x.device) == Some(&&y.device),
                _ => x.metric == y.metric,
            };
            let mut candidates = b
                .channels
                .iter()
                .enumerate()
                .filter(|(j, y)| !used[*j] && candidate(x, y));
            let Some((j, y)) = candidates.next() else {
                continue;
            };
            if candidates.next().is_none()
                && !a
                    .channels
                    .iter()
                    .enumerate()
                    .any(|(k, other)| k != i && paired[k].is_none() && candidate(other, y))
            {
                paired[i] = Some(j);
                used[j] = true;
            }
        }
    }
    for (i, j) in paired.into_iter().enumerate() {
        let left = coverage(a, i);
        let right = j.map(|j| coverage(b, j));
        let change = (|| {
            let j = j.ok_or(Issue::Missing)?;
            compare_metric(a, b, &a.channels[i], &b.channels[j], pairs)?;
            if let Some(reason) = result.issues.first() {
                return Err(*reason);
            }
            let right = right.ok_or(Issue::Missing)?;
            if left.gaps > 0 || right.gaps > 0 || left.valid != right.valid {
                return Err(Issue::Gaps);
            }
            let d = right.max.ok_or(Issue::Unavailable)? - left.max.ok_or(Issue::Unavailable)?;
            d.is_finite().then_some(d).ok_or(Issue::Unavailable)
        })();
        result.metrics.push(MetricPair {
            before: Some(i),
            after: j,
            left: Some(left),
            right,
            delta: change.ok(),
            reason: change.err(),
        });
    }
    for (j, _) in used.iter().enumerate().filter(|(_, matched)| !**matched) {
        result.metrics.push(MetricPair {
            before: None,
            after: Some(j),
            left: None,
            right: Some(coverage(b, j)),
            delta: None,
            reason: Some(Issue::Missing),
        });
    }
}
