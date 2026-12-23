//! Одна позиция клавиатуры принадлежит общей схеме независимо от
//! источника события. Смена раскладки не меняет идентификатор позиции.
use super::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};

type CheckKey<'a> = (std::mem::Discriminant<CheckId>, Option<&'a DeviceId>);
fn latest(r: &Report) -> HashMap<CheckKey<'_>, usize> {
    let mut results = HashMap::new();
    for (i, c) in r.checks.iter().enumerate() {
        let key = (std::mem::discriminant(&c.id), c.device.as_ref());
        let index = results.entry(key).or_insert(i);
        if r.checks[*index].attempt < c.attempt {
            *index = i;
        }
    }
    results
}

fn check_change(a: Option<&Check>, b: Option<&Check>, comparable: bool) -> CheckChange {
    use CheckStatus::*;
    match b.map(|c| c.status) {
        Some(Skipped | Interrupted) => CheckChange::Skipped,
        Some(Failed) if comparable && a.is_some_and(|c| c.status == Failed) => {
            CheckChange::Remaining
        }
        Some(Failed) if comparable && a.is_some_and(|c| c.status == Passed) => CheckChange::New,
        Some(Failed) => CheckChange::Failed,
        Some(Passed) if comparable && a.is_some_and(|c| c.status == Failed) => CheckChange::Fixed,
        Some(Passed) => CheckChange::Passed,
        _ => CheckChange::Unknown,
    }
}

fn positions(c: Option<&Check>) -> BTreeMap<&str, PositionStatus> {
    use PositionStatus::*;
    let mut parts = BTreeMap::new();
    let Some(c) = c else { return parts };
    let d = &c.details;
    for (list, status) in [
        (&d.passed, Passed),
        (&d.failed, Failed),
        (&d.stuck, Stuck),
        (&d.untested, Untested),
        (&d.excluded, Excluded),
    ] {
        for id in list.iter().flatten() {
            parts.insert(id.as_str(), status);
        }
    }
    for key in d.extra.iter().flatten() {
        let status = match key.result {
            ExtraKeyResult::Passed => Passed,
            ExtraKeyResult::Stuck => Stuck,
            ExtraKeyResult::Failed => Failed,
            ExtraKeyResult::Observed => Observed,
        };
        parts.insert(key.id.as_str(), status);
    }
    parts
}

fn evidence(r: &Report, i: Option<usize>) -> Option<&Check> {
    let c = &r.checks[i?];
    if matches!(c.status, CheckStatus::Skipped | CheckStatus::Interrupted) {
        r.last_confirmed(c.id, c.device.as_ref()).or(Some(c))
    } else {
        Some(c)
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
        Remaining | New if parts.iter().any(|p| p.change == Remaining) => Remaining,
        Remaining | New if parts.iter().any(|p| p.change == New) => New,
        Remaining | New => Failed,
        _ => change,
    }
}

fn append(a: &Report, b: &Report, i: Option<usize>, j: Option<usize>, result: &mut Comparison) {
    let before = i.map(|i| &a.checks[i]);
    let after = j.map(|j| &b.checks[j]);
    let id = before.or(after).unwrap().id;
    let comparable = !result.needs_confirmation;
    let mut change = check_change(before, after, comparable);
    if id == CheckId::KeyboardKeys || !report::fields::manual_features(id).is_empty() {
        let (left, right) = (positions(evidence(a, i)), positions(evidence(b, j)));
        let confirmed = |c: &Check| matches!(c.status, CheckStatus::Passed | CheckStatus::Failed);
        let same = comparable && before.is_some_and(confirmed) && after.is_some_and(confirmed);
        let first = result.positions.len();
        for key in left
            .keys()
            .chain(right.keys())
            .copied()
            .collect::<BTreeSet<_>>()
        {
            let (x, y) = (left.get(key).copied(), right.get(key).copied());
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
                before: x,
                after: y,
                change: if change == CheckChange::Skipped {
                    change
                } else {
                    position_change(x, y, same)
                },
            });
        }
        change = combined(change, &result.positions[first..]);
    }
    result.checks.push(CheckPair {
        before: i,
        after: j,
        change,
    });
}

pub(super) fn compare_checks(a: &Report, b: &Report, pairs: &Pairs, result: &mut Comparison) {
    let left = latest(a);
    let mut right = latest(b);
    for (i, c) in a.checks.iter().enumerate() {
        let kind = std::mem::discriminant(&c.id);
        if left.get(&(kind, c.device.as_ref())) != Some(&i) {
            continue;
        }
        let target = match c.device.as_ref() {
            None => Some(None),
            Some(id) => pairs.get(id).copied().map(Some),
        };
        let j = target.and_then(|target| {
            let key = (kind, target);
            let other = &b.checks[*right.get(&key)?];
            if c.details.location != other.details.location {
                return None;
            }
            right.remove(&key)
        });
        append(a, b, Some(i), j, result);
    }
    let mut remaining: Vec<_> = right.into_values().collect();
    remaining.sort_unstable();
    for j in remaining {
        append(a, b, None, Some(j), result);
    }
}
