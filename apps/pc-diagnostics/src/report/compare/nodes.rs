//! Уникальность проверяем отдельно с обеих сторон. Номера экземпляров,
//! выданные в ходе опроса, никогда не переходят в ключ сопоставления.
use super::*;
use std::collections::{BTreeMap, HashMap, HashSet};

fn normalized(text: &str) -> Option<String> {
    inventory::firmware(text).ok()?;
    let value = text.trim().to_uppercase();
    let bare: String = value.chars().filter(char::is_ascii_alphanumeric).collect();
    (!matches!(
        bare.as_str(),
        "NULL"
            | "NOTAVAILABLE"
            | "SERIALNUMBER"
            | "DEFAULT"
            | "SYSTEMMANUFACTURER"
            | "BASEBOARDSERIALNUMBER"
            | "CHASSISSERIALNUMBER"
            | "OEMSERIALNUMBER"
            | "INVALID"
            | "NOTSET"
            | "1234567890"
    ))
    .then_some(value)
}

pub(super) fn online(d: &Device) -> bool {
    d.origin == Origin::Manual || d.present == Some(true) && d.problem_code != Some(45)
}

fn complete(r: &Report, kind: &str) -> bool {
    let groups: &[Group] = match kind {
        "cpu" | "memory" | "memory_module" | "motherboard" => &[Group::System],
        "disk" | "storage" => &[Group::Storage, Group::Pnp],
        "volume" => &[Group::Storage],
        "battery" | "power" => &[Group::Power],
        "network" | "wifi" | "ethernet" => &[Group::Network, Group::Pnp],
        _ => &[Group::Pnp],
    };
    r.collection.mode == CollectionMode::Full
        && groups
            .iter()
            .all(|g| r.collection.groups.get(g) == Some(&GroupState::Complete))
}

#[derive(Hash, PartialEq, Eq)]
enum Witness {
    Serial(String),
    Hardware(Vec<String>, Option<String>),
    Processor(String, String, u64, u64),
    Memory(u64),
    Position(String),
}

struct Node<'a> {
    device: &'a Device,
    witness: Option<Witness>,
    uncertain: bool,
    fields: BTreeMap<&'a str, &'a Scalar>,
}

fn text(fields: &BTreeMap<&str, &Scalar>, key: &str) -> Option<String> {
    let Scalar::Text(s) = fields.get(key)? else {
        return None;
    };
    normalized(s)
}

impl Node<'_> {
    fn witness(&self) -> Option<Witness> {
        let d = self.device;
        let f = &self.fields;
        let n = |key: &str| match f.get(key)? {
            Scalar::Unsigned(n) if *n > 0 => Some(*n),
            _ => None,
        };
        if d.origin == Origin::Manual {
            // У ручной позиции разъёма мастер задаёт место в name.
            // Это ключ позиции для проверки, не идентификатор устройства.
            return (d.kind == "port").then(|| Witness::Position(d.name.trim().to_uppercase()));
        }
        if d.kind != "gpu"
            && let Some(serial) = text(f, "serial")
        {
            return Some(Witness::Serial(serial));
        }
        match d.kind.as_str() {
            // Ни номер, ни модель, ни буква тома не удостоверяют носитель.
            "disk" | "storage" | "volume" | "memory_module" | "battery" => return None,
            "memory" => return Some(Witness::Memory(n("capacity")?)),
            "cpu" if d.hardware_ids.is_empty() => {
                return Some(Witness::Processor(
                    text(f, "model")?,
                    text(f, "manufacturer")?,
                    n("cores")?,
                    n("threads")?,
                ));
            }
            "gpu"
                if !d.location.as_deref().is_some_and(|s| {
                    s.starts_with("pci:") && report::fields::device_location(s)
                }) =>
            {
                return None;
            }
            _ => (),
        }
        if d.hardware_ids.is_empty() {
            return None;
        }
        let mut ids: Vec<_> = d
            .hardware_ids
            .iter()
            .map(|s| s.to_ascii_uppercase())
            .collect();
        ids.sort();
        ids.dedup();
        Some(Witness::Hardware(
            ids,
            d.location.as_ref().map(|s| s.trim().to_uppercase()),
        ))
    }

    fn consistent(&self, other: &Self) -> bool {
        if self.device.kind == "gpu"
            && text(&self.fields, "serial") != text(&other.fields, "serial")
        {
            return false;
        }
        [
            "model",
            "manufacturer",
            "capacity",
            "cores",
            "threads",
            "part_number",
            "memory_type",
            "dedicated_memory",
        ]
        .iter()
        .all(|key| match (self.fields.get(key), other.fields.get(key)) {
            (Some(Scalar::Text(x)), Some(Scalar::Text(y))) => {
                x.trim().eq_ignore_ascii_case(y.trim())
            }
            (Some(x), Some(y)) => x == y,
            _ => true,
        }) && !matches!((&self.device.bus,&other.device.bus), (Some(a),Some(b)) if !a.eq_ignore_ascii_case(b))
    }
}

struct Inventory<'a> {
    root: BTreeMap<&'a str, &'a Scalar>,
    nodes: Vec<Node<'a>>,
}

fn index(r: &Report) -> Inventory<'_> {
    let mut fields: HashMap<&str, BTreeMap<&str, &Scalar>> = HashMap::new();
    for e in &r.inventory {
        if let Some(value) = &e.value {
            fields.entry(&e.scope).or_default().insert(&e.key, value);
        }
    }
    let nodes = r
        .devices
        .iter()
        .map(|device| {
            let fields = fields.remove(device.id.as_str()).unwrap_or_default();
            let uncertain = matches!(fields.get("identity_uncertain"), Some(Scalar::Flag(true)))
                || device.origin == Origin::Detected && device.present.is_none();
            let mut node = Node {
                device,
                fields,
                uncertain,
                witness: None,
            };
            node.witness = node.witness();
            node
        })
        .collect();
    Inventory {
        root: fields.remove("system").unwrap_or_default(),
        nodes,
    }
}

fn board(r: &Inventory) -> Vec<(Vec<String>, Option<String>, Option<String>)> {
    let mut boards: Vec<_> = r
        .nodes
        .iter()
        .filter(|n| n.device.kind == "motherboard" && online(n.device))
        .map(|n| {
            let mut ids = n.device.hardware_ids.clone();
            ids.sort();
            let model = text(&n.fields, "model").or_else(|| normalized(&n.device.name));
            (ids, model, text(&n.fields, "serial"))
        })
        .collect();
    boards.sort();
    boards
}

fn machine_issues(
    a: &Report,
    b: &Report,
    left: &Inventory,
    right: &Inventory,
    issues: &mut Vec<Issue>,
) {
    if a.collection.mode == CollectionMode::Selected
        || b.collection.mode == CollectionMode::Selected
    {
        issues.push(Issue::Selected);
    } else if !complete(a, "cpu") || !complete(b, "cpu") {
        issues.push(Issue::Inventory);
    }
    for (x, y, k, reason) in [
        (&a.machine.model, &b.machine.model, "model", Issue::Model),
        (
            &a.machine.serial,
            &b.machine.serial,
            "serial",
            Issue::Serial,
        ),
    ] {
        let v = x.as_deref().and_then(normalized);
        let w = y.as_deref().and_then(normalized);
        if v.is_none()
            || v != w
            || text(&left.root, k).is_some_and(|s| Some(s) != v)
            || text(&right.root, k).is_some_and(|s| Some(s) != w)
        {
            issues.push(reason);
        }
    }
    if [
        "board_model",
        "board_manufacturer",
        "board_serial",
        "board_revision",
    ]
    .into_iter()
    .any(|k| text(&left.root, k) != text(&right.root, k))
        || board(left) != board(right)
    {
        issues.push(Issue::Board);
    }
}

// Противоположная сторона должна быть единственным кандидатом для этой
// записи, а эта запись — единственным кандидатом для противоположной.
type Key<'a> = (&'a str, &'a Witness);
fn unique<'a>(list: &'a [Node]) -> HashMap<Key<'a>, Option<usize>> {
    let mut result = HashMap::new();
    for (i, node) in list.iter().enumerate() {
        if online(node.device)
            && let Some(w) = &node.witness
        {
            result
                .entry((node.device.kind.as_str(), w))
                .and_modify(|p| *p = None)
                .or_insert(Some(i));
        }
    }
    result
}

fn driver(a: &Device, b: &Device) -> DriverChange {
    use DeviceFinding::{DriverBound, NoDriver, Unverified};
    use DriverChange::*;
    let (old, new) = (classify_device(a), classify_device(b));
    match (old, new) {
        (NoDriver, DriverBound) => Installed,
        (_, Unverified) => Unknown,
        _ if new.current_problem() && new == old => Remaining,
        _ if new.current_problem() => Problem,
        _ if a.driver != b.driver || old != new => Changed,
        _ => Unchanged,
    }
}

fn one_sided(
    node: &Node,
    other: &Inventory,
    a: &Report,
    b: &Report,
    blocked: Option<Issue>,
    missing: bool,
) -> (DeviceStatus, Option<Issue>) {
    use DeviceStatus::*;
    let d = node.device;
    let reason = if blocked.is_some() {
        blocked
    } else if !complete(a, &d.kind) || !complete(b, &d.kind) {
        Some(Issue::Inventory)
    } else if !online(d) || d.origin == Origin::Manual || node.uncertain {
        Some(Issue::Device)
    } else if other.nodes.iter().any(|n| {
        let other = n.device;
        if d.kind != other.kind
            || other.origin != Origin::Detected
            || other.present == Some(false)
            || other.problem_code == Some(45)
        {
            return false;
        }
        // При отсутствии надёжного признака другая строка может описывать тот же узел.
        n.uncertain
            || match (&node.witness, &n.witness) {
                (Some(Witness::Serial(x)), Some(Witness::Serial(y))) => x == y,
                (Some(Witness::Hardware(x, _)), Some(Witness::Hardware(y, _))) => x == y,
                _ => true,
            }
    }) {
        Some(Issue::Ambiguous)
    } else {
        None
    };
    if reason.is_some() {
        (Unknown, reason)
    } else if missing {
        (Missing, None)
    } else {
        (Added, None)
    }
}

pub(super) fn devices(a: &Report, b: &Report, result: &mut Comparison) {
    let (left, right) = (index(a), index(b));
    let prior = result.issues.len();
    machine_issues(a, b, &left, &right, &mut result.issues);
    let blocked = result.issues.get(prior).copied();
    let (old, new) = (unique(&left.nodes), unique(&right.nodes));
    let mut taken = HashSet::new();
    for (i, n) in left.nodes.iter().enumerate() {
        let d = n.device;
        let matched = n.witness.as_ref().and_then(|w| {
            let key = (d.kind.as_str(), w);
            let j = (*new.get(&key)?)?;
            let m = &right.nodes[j];
            (old.get(&key) == Some(&Some(i)) && !n.uncertain && !m.uncertain && n.consistent(m))
                .then_some(j)
        });
        let (status, reason, change) = if let Some(j) = matched {
            taken.insert(j);
            if let Some(reason) = blocked {
                (DeviceStatus::Unknown, Some(reason), DriverChange::Unknown)
            } else if !complete(a, &d.kind) || !complete(b, &d.kind) {
                (
                    DeviceStatus::Unknown,
                    Some(Issue::Inventory),
                    DriverChange::Unknown,
                )
            } else {
                (
                    DeviceStatus::Matched,
                    None,
                    driver(d, right.nodes[j].device),
                )
            }
        } else {
            let (s, r) = one_sided(n, &right, a, b, blocked, true);
            (s, r, DriverChange::Unknown)
        };
        result.devices.push(DevicePair {
            before: Some(i),
            after: matched,
            status,
            reason,
            driver: change,
        });
    }
    for (i, n) in right
        .nodes
        .iter()
        .enumerate()
        .filter(|(i, _)| !taken.contains(i))
    {
        let (status, reason) = one_sided(n, &left, a, b, blocked, false);
        result.devices.push(DevicePair {
            before: None,
            after: Some(i),
            status,
            reason,
            driver: DriverChange::Unknown,
        });
    }
}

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

pub(super) fn checks(a: &Report, b: &Report, pairs: &Pairs, result: &mut Comparison) {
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
        let j = target.and_then(|target| right.remove(&(kind, target)));
        let change = check_change(Some(c), j.map(|j| &b.checks[j]), !result.needs_confirmation);
        result.checks.push(CheckPair {
            before: Some(i),
            after: j,
            change,
        });
    }
    let mut remaining: Vec<_> = right.into_values().collect();
    remaining.sort_unstable();
    for j in remaining {
        result.checks.push(CheckPair {
            before: None,
            after: Some(j),
            change: check_change(None, Some(&b.checks[j]), false),
        });
    }
}

fn smart_entries(r: &Report) -> impl Iterator<Item = (usize, &InventoryEntry)> {
    let disks: HashSet<_> = r
        .devices
        .iter()
        .filter(|d| matches!(d.kind.as_str(), "disk" | "storage"))
        .map(|d| d.id.as_str())
        .collect();
    r.inventory.iter().enumerate().filter(move |(_, e)| {
        disks.contains(e.scope.as_str())
            && matches!(
                e.key.as_str(),
                "temperature"
                    | "power_on_hours"
                    | "wear_percent"
                    | "critical_flags"
                    | "media_errors"
                    | "unsafe_shutdowns"
                    | "bytes_written"
                    | "health"
            )
    })
}

fn smart_delta(a: &InventoryEntry, b: &InventoryEntry) -> Result<f64, Issue> {
    if a.source != b.source {
        return Err(Issue::Source);
    }
    if a.unit != b.unit {
        return Err(Issue::Unit);
    }
    if a.key == "critical_flags" || a.key == "health" {
        return Err(Issue::Metric);
    }
    let read = |v: &Scalar| match v {
        Scalar::Unsigned(n) => Some(*n as f64),
        Scalar::Signed(n) => Some(*n as f64),
        Scalar::Number(n) => Some(*n),
        _ => None,
    };
    let (Some(x), Some(y)) = (&a.value, &b.value) else {
        return Err(Issue::Unavailable);
    };
    if a.key == "wear_percent"
        && a.source == "nvme"
        && (read(x) == Some(255.) || read(y) == Some(255.))
    {
        return Err(Issue::Unavailable);
    }
    let delta = match (x, y) {
        (Scalar::Unsigned(l), Scalar::Unsigned(r)) => (i128::from(*r) - i128::from(*l)) as f64,
        _ => read(y).ok_or(Issue::Unavailable)? - read(x).ok_or(Issue::Unavailable)?,
    };
    delta.is_finite().then_some(delta).ok_or(Issue::Unavailable)
}

pub(super) fn smart(a: &Report, b: &Report, result: &mut Comparison) {
    // При неполном опросе оставляем исходные значения в одной строке,
    // если сам носитель однозначно узнаваем. Вычитание всё равно запрещено.
    let disks: HashMap<_, _> = result
        .devices
        .iter()
        .filter_map(|p| {
            Some((
                a.devices[p.before?].id.as_str(),
                (b.devices[p.after?].id.as_str(), p.reason),
            ))
        })
        .collect();
    let mut right: HashMap<_, _> = smart_entries(b)
        .map(|(i, e)| ((e.scope.as_str(), e.key.as_str()), i))
        .collect();
    for (i, e) in smart_entries(a) {
        let target = disks.get(e.scope.as_str());
        let j = target.and_then(|(scope, _)| right.remove(&(scope, e.key.as_str())));
        let change = if let Some((_, Some(reason))) = target {
            Err(*reason)
        } else if result.needs_confirmation || target.is_none() {
            Err(Issue::Device)
        } else {
            j.ok_or(Issue::Missing)
                .and_then(|j| smart_delta(e, &b.inventory[j]))
        };
        result.smart.push(SmartPair {
            before: Some(i),
            after: j,
            delta: change.ok(),
            reason: change.err(),
        });
    }
    let mut remaining: Vec<_> = right.into_values().collect();
    remaining.sort_unstable();
    for j in remaining {
        result.smart.push(SmartPair {
            before: None,
            after: Some(j),
            delta: None,
            reason: Some(Issue::Missing),
        });
    }
}
