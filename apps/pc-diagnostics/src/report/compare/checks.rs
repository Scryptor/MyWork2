//! Одна позиция клавиатуры принадлежит общей схеме независимо от
//! источника события. Смена раскладки не меняет идентификатор позиции.
use super::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};

type CheckKey<'a> = (
    std::mem::Discriminant<CheckId>,
    Option<&'a DeviceId>,
    Option<&'a str>,
);

pub(crate) struct Attempts<'a> {
    pub(crate) latest: usize,
    pub(crate) confirmed: Option<usize>,
    pub(crate) previous_confirmed: Option<usize>,
    pub(crate) positions: BTreeMap<&'a str, (usize, PositionStatus)>,
}

impl<'a> Attempts<'a> {
    fn status(&self, r: &Report) -> CheckStatus {
        let latest = r.checks[self.latest].status;
        if latest == CheckStatus::Passed && self.positions.values().any(|(_, s)| s.defect()) {
            CheckStatus::Failed
        } else {
            latest
        }
    }

    fn record(&mut self, r: &'a Report, i: usize) {
        use PositionStatus::*;
        let c = &r.checks[i];
        if r.checks[self.latest].attempt < c.attempt {
            self.latest = i;
        }
        if matches!(c.status, CheckStatus::Passed | CheckStatus::Failed) {
            if self
                .confirmed
                .is_none_or(|j| r.checks[j].attempt < c.attempt)
            {
                self.previous_confirmed = self.confirmed.replace(i);
            } else if self
                .previous_confirmed
                .is_none_or(|j| r.checks[j].attempt < c.attempt)
            {
                self.previous_confirmed = Some(i);
            }
        } else if c.status != CheckStatus::Observed {
            return;
        }
        // Непроверенная позиция, смена схемы и одиночный сигнал не
        // отменяют последний подтверждённый итог именно этой позиции.
        let priority = |(index, state): (usize, PositionStatus)| {
            let rank = match state {
                Passed | Failed | Stuck => 2,
                Observed => 1,
                Untested | Excluded => 0,
            };
            (rank, r.checks[index].attempt)
        };
        let mut record = |id: &'a str, mut state| {
            if c.status == CheckStatus::Observed && matches!(state, Passed | Failed | Stuck) {
                state = Observed;
            }
            let candidate = (i, state);
            let previous = self.positions.entry(id).or_insert(candidate);
            if priority(candidate) > priority(*previous) {
                *previous = candidate;
            }
        };
        let d = &c.details;
        for (list, status) in [
            (&d.passed, Passed),
            (&d.failed, Failed),
            (&d.stuck, Stuck),
            (&d.untested, Untested),
            (&d.excluded, Excluded),
        ] {
            for id in list.iter().flatten() {
                record(id, status);
            }
        }
        for key in d.extra.iter().flatten() {
            record(
                &key.id,
                match key.result {
                    ExtraKeyResult::Passed => Passed,
                    ExtraKeyResult::Stuck => Stuck,
                    ExtraKeyResult::Failed => Failed,
                    ExtraKeyResult::Observed => Observed,
                },
            );
        }
    }
}

pub(crate) fn attempts(r: &Report) -> HashMap<CheckKey<'_>, Attempts<'_>> {
    let mut results = HashMap::new();
    for (i, c) in r.checks.iter().enumerate() {
        let key = (
            std::mem::discriminant(&c.id),
            c.device.as_ref(),
            c.details.location.as_deref(),
        );
        results
            .entry(key)
            .or_insert_with(|| Attempts {
                latest: i,
                confirmed: None,
                previous_confirmed: None,
                positions: BTreeMap::new(),
            })
            .record(r, i);
    }
    results
}

fn check_change(a: Option<CheckStatus>, b: Option<CheckStatus>, comparable: bool) -> CheckChange {
    use CheckStatus::*;
    match b {
        Some(Skipped | Interrupted) => CheckChange::Skipped,
        Some(Failed) if comparable && a == Some(Failed) => CheckChange::Remaining,
        Some(Failed) if comparable && a == Some(Passed) => CheckChange::New,
        Some(Failed) => CheckChange::Failed,
        Some(Passed) if comparable && a == Some(Failed) => CheckChange::Fixed,
        Some(Passed) => CheckChange::Passed,
        _ => CheckChange::Unknown,
    }
}

fn position_change(
    x: Option<PositionStatus>,
    y: Option<PositionStatus>,
    comparable: bool,
) -> CheckChange {
    use PositionStatus::*;
    let defective = x.is_some_and(PositionStatus::defect);
    match y {
        Some(Passed) if comparable && defective => CheckChange::Fixed,
        Some(Passed) => CheckChange::Passed,
        Some(Failed | Stuck) if comparable && defective => CheckChange::Remaining,
        Some(Failed | Stuck) if comparable && x == Some(Passed) => CheckChange::New,
        Some(Failed | Stuck) => CheckChange::Failed,
        _ => CheckChange::Unknown,
    }
}

fn combined(change: CheckChange, parts: &[PositionPair]) -> CheckChange {
    use CheckChange::*;
    let mut old = parts
        .iter()
        .filter(|p| p.before.is_some_and(PositionStatus::defect))
        .peekable();
    match change {
        Fixed
            if old.peek().is_some()
                && old.all(|p| p.change == Fixed)
                && !parts
                    .iter()
                    .any(|p| p.after.is_some_and(PositionStatus::defect)) =>
        {
            Fixed
        }
        Fixed => Unknown,
        Passed if old.any(|p| p.after != Some(PositionStatus::Passed)) => Unknown,
        Remaining | New if parts.iter().any(|p| p.change == Remaining) => Remaining,
        Remaining | New if parts.iter().any(|p| p.change == New) => New,
        Remaining | New => Failed,
        _ => change,
    }
}

fn append(
    a: &Report,
    b: &Report,
    left: Option<Attempts>,
    right: Option<Attempts>,
    result: &mut Comparison,
) {
    let i = left.as_ref().map(|x| x.latest);
    let j = right.as_ref().map(|x| x.latest);
    let before_confirmed = left.as_ref().and_then(|x| x.confirmed);
    let after_confirmed = right.as_ref().and_then(|x| x.confirmed);
    let before = left.as_ref().map(|x| x.status(a));
    let after = right.as_ref().map(|x| x.status(b));
    let id = i
        .map(|i| a.checks[i].id)
        .unwrap_or_else(|| b.checks[j.unwrap()].id);
    let comparable = !result.needs_confirmation;
    let mut change = check_change(before, after, comparable);
    if id == CheckId::KeyboardKeys || !report::fields::manual_features(id).is_empty() {
        let left = left.map(|x| x.positions).unwrap_or_default();
        let right = right.map(|x| x.positions).unwrap_or_default();
        let confirmed = |s| matches!(s, CheckStatus::Passed | CheckStatus::Failed);
        let same = comparable && before.is_some_and(confirmed) && after.is_some_and(confirmed);
        let first = result.positions.len();
        for key in left
            .keys()
            .chain(right.keys())
            .copied()
            .collect::<BTreeSet<_>>()
        {
            let x = left.get(key).map(|p| p.1);
            let y = right.get(key).map(|p| p.1);
            if [x, y]
                .into_iter()
                .flatten()
                .all(|v| matches!(v, PositionStatus::Untested | PositionStatus::Excluded))
            {
                continue;
            }
            result.positions.push(PositionPair {
                check: result.checks.len(),
                id: key.into(),
                before_check: left.get(key).map(|p| p.0),
                after_check: right.get(key).map(|p| p.0),
                before: x,
                after: y,
                change: if after.is_some_and(confirmed) {
                    position_change(x, y, same)
                } else {
                    change
                },
            });
        }
        change = combined(change, &result.positions[first..]);
    }
    result.checks.push(CheckPair {
        before: i,
        after: j,
        before_confirmed,
        after_confirmed,
        change,
    });
}

pub(super) fn compare_checks(a: &Report, b: &Report, pairs: &Pairs, result: &mut Comparison) {
    let mut left: Vec<_> = attempts(a).into_values().collect();
    let mut right = attempts(b);
    left.sort_unstable_by_key(|x| x.latest);
    for group in left {
        let c = &a.checks[group.latest];
        let target = match c.device.as_ref() {
            None => Some(None),
            Some(id) => pairs.get(id).copied().map(Some),
        };
        let other = target.and_then(|target| {
            right.remove(&(
                std::mem::discriminant(&c.id),
                target,
                c.details.location.as_deref(),
            ))
        });
        append(a, b, Some(group), other, result);
    }
    let mut remaining: Vec<_> = right.into_values().collect();
    remaining.sort_unstable_by_key(|x| x.latest);
    for group in remaining {
        append(a, b, None, Some(group), result);
    }
}
