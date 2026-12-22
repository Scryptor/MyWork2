use super::ReportError::{self, *};
use super::{
    MAX_EVENTS, MAX_HISTORY, MAX_ID_CHARS, MAX_SAMPLE_ROWS, MAX_WINDOW_MS, archive, fields,
};
use crate::{Device, Driver, Origin, Uuid, model::*};
use chrono::{DateTime, Datelike, TimeDelta, Utc};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::mem::discriminant;

type Devices<'a> = BTreeMap<&'a str, &'a Device>;

pub fn validate(report: &Report) -> Result<(), ReportError> {
    content(report)?;
    archive::write_report(std::io::sink(), report)?;
    archive::write_samples(std::io::sink(), &report.samples)
}

pub(super) fn content(report: &Report) -> Result<(), ReportError> {
    head(report)?;
    for (count, max, field) in [
        (report.devices.len(), MAX_DEVICES, "devices"),
        (report.checks.len(), MAX_CHECKS, "checks"),
        (report.events.len(), MAX_EVENTS, "events"),
        (report.history.len(), MAX_HISTORY, "history"),
        (report.channels.len(), MAX_CHANNELS, "channels"),
        (report.samples.len(), MAX_SAMPLE_ROWS, "samples.rows"),
        (report.note.chars().count(), MAX_NOTE_CHARS, "note"),
    ] {
        if count > max {
            return Err(Limit(field));
        }
    }
    collection(report)?;
    history(report)?;
    let devices = devices(report)?;
    let mut keys = BTreeSet::new();
    for entry in &report.inventory {
        let scope = if entry.scope == "system" {
            "system"
        } else {
            &devices
                .get(entry.scope.as_str())
                .ok_or(Invalid("inventory.scope"))?
                .kind
        };
        if !keys.insert((&entry.scope, &entry.key)) {
            return Err(Invalid("inventory.key"));
        }
        fields::inventory(entry, scope)?;
    }
    checks(report, &devices)?;
    let mut channels = BTreeSet::new();
    for channel in &report.channels {
        let device = devices
            .get(channel.device.as_str())
            .ok_or(Invalid("channels.device"))?;
        if device.origin != Origin::Detected {
            return Err(Invalid("channels.device"));
        }
        if !fields::local_id(&channel.id)
            || devices.contains_key(channel.id.as_str())
            || !channels.insert(channel.id.as_str())
        {
            return Err(Invalid("channels.id"));
        }
        fields::channel_metric(channel, &device.kind).ok_or(Invalid("channels.metric"))?;
    }
    for event in &report.events {
        if event.at_ms > report.elapsed_ms {
            return Err(Invalid("events.at_ms"));
        }
        let target = event.target.as_deref().unwrap_or_default();
        fields::event_fields(
            event,
            devices.contains_key(target),
            channels.contains(target),
        )?;
    }
    recording(report, &devices)
}

fn uuid_v4(id: Uuid) -> bool {
    id.get_variant() == uuid::Variant::RFC4122 && id.get_version_num() == 4
}

fn valid_year(date: &impl Datelike) -> bool {
    (0..=9999).contains(&date.year())
}

fn head(report: &Report) -> Result<(), ReportError> {
    if report.format_version != FORMAT_VERSION {
        return Err(UnknownVersion(report.format_version.into()));
    }
    if !fields::version(&report.app_version) {
        return Err(Invalid("app_version"));
    }
    if !uuid_v4(report.report_id) {
        return Err(Invalid("report_id"));
    }
    if !(1..=i32::MAX as u32).contains(&report.revision) {
        return Err(Invalid("revision"));
    }
    if report.baseline.is_some_and(|b| {
        b.report_id == report.report_id
            || !uuid_v4(b.report_id)
            || !(1..=i32::MAX as u32).contains(&b.revision)
    }) {
        return Err(Invalid("baseline"));
    }
    if report.order.as_ref().is_some_and(|o| !o.is_valid()) {
        return Err(Invalid("order"));
    }
    if !valid_year(&report.started_at) {
        return Err(Invalid("started_at"));
    }
    if !valid_year(&report.captured_at) {
        return Err(Invalid("captured_at"));
    }
    if (report.state == State::Interrupted) != report.stop_reason.is_some() {
        return Err(Invalid("stop_reason"));
    }
    if report
        .machine
        .model
        .as_ref()
        .is_some_and(|s| !fields::safe_text(s, MAX_NAME_CHARS))
    {
        return Err(Invalid("machine.model"));
    }
    if report
        .machine
        .serial
        .as_ref()
        .is_some_and(|s| !fields::safe_text(s, MAX_ID_CHARS))
    {
        return Err(Invalid("machine.serial"));
    }
    Ok(())
}

fn collection(report: &Report) -> Result<(), ReportError> {
    let Collection {
        mode,
        groups,
        auto_at_ms,
    } = &report.collection;
    let selected = *mode == CollectionMode::Selected;
    let waiting = groups.values().any(|s| s.waiting());
    if groups.len() != Group::ALL.len()
        || (!selected && groups.values().any(|s| *s == GroupState::NotRequested))
        || (waiting && report.state != State::Running)
    {
        return Err(Invalid("collection.groups"));
    }
    let early_close =
        report.state != State::Running && groups.values().any(|s| *s == GroupState::Interrupted);
    if auto_at_ms.is_some_and(|t| selected || t > report.elapsed_ms)
        || (!selected && !waiting && !early_close && auto_at_ms.is_none())
    {
        return Err(Invalid("collection.auto_at_ms"));
    }
    if selected
        && !report.checks.is_empty()
        && report.checks.iter().all(|c| c.id == CheckId::KeyboardKeys)
        && report.run.mode == RunMode::None
        && (report.machine != Machine::default()
            || !report.devices.is_empty()
            || !report.inventory.is_empty()
            || !report.history.is_empty()
            || groups.values().any(|s| *s != GroupState::NotRequested))
    {
        return Err(Invalid("collection.selected"));
    }
    Ok(())
}

fn history(report: &Report) -> Result<(), ReportError> {
    // У события нет монотонной отметки. При переводе часов назад оно могло
    // произойти и до перевода (до старта + длительность), и после него
    // (не раньше времени снимка минус длительность).
    let elapsed = TimeDelta::from_std(std::time::Duration::from_millis(report.elapsed_ms))
        .unwrap_or(TimeDelta::MAX);
    let earliest = report
        .captured_at
        .checked_sub_signed(elapsed)
        .unwrap_or(DateTime::<Utc>::MIN_UTC)
        .min(report.started_at);
    let latest = report
        .started_at
        .checked_add_signed(elapsed)
        .unwrap_or(DateTime::<Utc>::MAX_UTC)
        .max(report.captured_at);
    let mut keys = HashSet::new();
    for group in &report.history {
        if group.count == 0 {
            return Err(Invalid("history.count"));
        }
        if !keys.insert((
            discriminant(&group.period),
            discriminant(&group.kind),
            group.code,
        )) {
            return Err(Invalid("history"));
        }
        let delta = report.started_at - group.last_at;
        let inside = match group.period {
            Period::Prior => delta > TimeDelta::zero() && delta <= TimeDelta::days(7),
            Period::Current => (earliest..=latest).contains(&group.last_at),
        };
        if !valid_year(&group.last_at) || !inside {
            return Err(Invalid("history.last_at"));
        }
    }
    Ok(())
}

fn driver_fields(driver: &Driver) -> Result<(), ReportError> {
    if driver.version.as_ref().is_some_and(|s| !fields::version(s)) {
        return Err(Invalid("devices.driver.version"));
    }
    for s in [&driver.provider, &driver.signer].into_iter().flatten() {
        if !fields::safe_text(s, MAX_NAME_CHARS) {
            return Err(Invalid("devices.driver"));
        }
    }
    if driver.inf.as_ref().is_some_and(|inf| {
        !fields::safe_text(inf, MAX_ID_CHARS)
            || inf.contains(['/', ':'])
            || !inf.to_ascii_lowercase().ends_with(".inf")
    }) {
        return Err(Invalid("devices.driver.inf"));
    }
    if driver.date.is_some_and(|t| !valid_year(&t))
        || driver.installed_at.is_some_and(|t| !valid_year(&t))
    {
        return Err(Invalid("devices.driver.date"));
    }
    Ok(())
}

fn devices(report: &Report) -> Result<Devices<'_>, ReportError> {
    let mut devices = BTreeMap::new();
    for d in &report.devices {
        if !fields::local_id(d.id.as_str()) || devices.insert(d.id.as_str(), d).is_some() {
            return Err(Invalid("devices.id"));
        }
        if !fields::DEVICE_KINDS.contains(&d.kind.as_str()) {
            return Err(Invalid("devices.kind"));
        }
        if !fields::device_name(&d.name) {
            return Err(Invalid("devices.name"));
        }
        if d.origin == Origin::Manual
            && (d.present.is_some()
                || d.driver.is_some()
                || d.started.is_some()
                || d.problem_code.is_some()
                || !d.local_packages.is_empty()
                || !d.hardware_ids.is_empty()
                || !d.compatible_ids.is_empty())
        {
            return Err(Invalid("devices.origin"));
        }
        if d.hardware_ids
            .iter()
            .chain(&d.compatible_ids)
            .any(|s| !fields::hardware_id(s))
        {
            return Err(Invalid("devices.hardware_ids"));
        }
        for field in [&d.bus, &d.service].into_iter().flatten() {
            if !fields::safe_text(field, MAX_ID_CHARS) || field.contains('/') {
                return Err(Invalid("devices.service"));
            }
        }
        if d.location
            .as_ref()
            .is_some_and(|s| !fields::device_location(s))
        {
            return Err(Invalid("devices.location"));
        }
        for package in d.driver.iter().chain(&d.local_packages) {
            driver_fields(package)?;
        }
    }

    // Родители могут следовать за детьми. Итеративная проверка выдерживает цепочку из 2048 узлов.
    let mut checked = BTreeSet::new();
    for device in &report.devices {
        let mut path = BTreeSet::new();
        let mut node = device;
        while !checked.contains(node.id.as_str()) {
            if !path.insert(node.id.as_str()) {
                return Err(Invalid("devices.parent"));
            }
            let Some(parent) = &node.parent else {
                break;
            };
            node = devices
                .get(parent.as_str())
                .ok_or(Invalid("devices.parent"))?;
        }
        checked.extend(path);
    }
    Ok(devices)
}

fn checks(report: &Report, devices: &Devices<'_>) -> Result<(), ReportError> {
    let mut keys = HashSet::new();
    for check in &report.checks {
        if let Some(device) = &check.device {
            let device = devices
                .get(device.as_str())
                .ok_or(Invalid("checks.device"))?;
            if !fields::check_device(check.id, &device.kind) {
                return Err(Invalid("checks.device"));
            }
        } else if matches!(
            check.status,
            CheckStatus::Passed | CheckStatus::Failed | CheckStatus::Observed
        ) && !matches!(
            check.id,
            CheckId::KeyboardKeys
                | CheckId::PowerCharge
                | CheckId::PowerWake
                | CheckId::MemoryPattern
        ) {
            return Err(Invalid("checks.device"));
        }
        if check.attempt == 0
            || !keys.insert((discriminant(&check.id), &check.device, check.attempt))
        {
            return Err(Invalid("checks.attempt"));
        }
        if check.at_ms > report.elapsed_ms {
            return Err(Invalid("checks.at_ms"));
        }
        if report.state != State::Running
            && (check.status == CheckStatus::Running
                || (report.stop_reason == Some(InterruptReason::Crash)
                    && check.status == CheckStatus::Pending))
        {
            return Err(Invalid("checks.status"));
        }
        if check.note.chars().count() > MAX_NOTE_CHARS {
            return Err(Limit("checks.note"));
        }
        fields::check_fields(check)?;
    }
    Ok(())
}

fn recording(report: &Report, devices: &Devices<'_>) -> Result<(), ReportError> {
    use RunState::*;
    let run = &report.run;
    if run.mode == RunMode::None
        && (run.state != NotStarted
            || !run.phases.is_empty()
            || !report.channels.is_empty()
            || !report.samples.is_empty())
    {
        return Err(Invalid("run.mode"));
    }
    if run.state == Running && report.state != State::Running
        || run.mode != RunMode::None && run.state == NotStarted
    {
        return Err(Invalid("run.state"));
    }
    if (run.mode == RunMode::Stress) != run.profile.is_some() {
        return Err(Invalid("run.profile"));
    }
    if !matches!(
        (run.state, run.stop_reason),
        (NotStarted | Running | Completed, None)
            | (Stopped, Some(StopReason::Manual))
            | (Interrupted, Some(StopReason::Crash | StopReason::Manual))
            | (
                Protected,
                Some(
                    StopReason::Temperature
                        | StopReason::SensorLost
                        | StopReason::DeviceLost
                        | StopReason::WorkerLost
                        | StopReason::WindowTimeout
                        | StopReason::CalculationError
                        | StopReason::PowerChange
                        | StopReason::Sleep
                        | StopReason::Limit
                )
            )
    ) {
        return Err(Invalid("run.stop_reason"));
    }
    if run.stopped_at_ms.is_some() != run.stop_reason.is_some()
        || run.stopped_at_ms.is_some_and(|t| t > report.elapsed_ms)
    {
        return Err(Invalid("run.stopped_at_ms"));
    }
    if run.mode == RunMode::None {
        return Ok(());
    }

    let start = run.phases.first().ok_or(Invalid("run.phases"))?.start_ms;
    let mut end = start;
    let mut previous = None;
    for (i, p) in run.phases.iter().enumerate() {
        let last = i + 1 == run.phases.len();
        let open = last
            && report.state == State::Running
            && (run.state == Running
                || (p.phase == PhaseKind::Cooldown && matches!(run.state, Protected | Stopped)));
        let position = match p.phase {
            PhaseKind::Observe => 0,
            PhaseKind::Idle => 1,
            PhaseKind::Load => 2,
            PhaseKind::Cooldown => 3,
        };
        if (run.mode == RunMode::Monitor && p.phase != PhaseKind::Observe)
            || previous.is_some_and(|k| k >= position)
            || p.start_ms < end
            || (p.end_ms.is_none() && !open)
        {
            return Err(Invalid("run.phases"));
        }
        end = p.end_ms.unwrap_or(report.elapsed_ms);
        if p.start_ms > end || end > report.elapsed_ms {
            return Err(Invalid("run.phases"));
        }
        previous = Some(position);
    }
    if end - start > MAX_WINDOW_MS {
        return Err(Limit("run.window"));
    }
    if let Some(stop) = run.stopped_at_ms {
        let active_end = run
            .phases
            .iter()
            .rev()
            .find(|p| p.phase != PhaseKind::Cooldown)
            .and_then(|p| p.end_ms);
        let during_cooldown = run
            .phases
            .last()
            .is_some_and(|p| p.phase == PhaseKind::Cooldown && (p.start_ms..=end).contains(&stop));
        if active_end != Some(stop) && !during_cooldown {
            return Err(Invalid("run.stopped_at_ms"));
        }
    }
    if let Some(profile) = &run.profile {
        profile_fields(profile, report, devices, start)?;
    }
    let mut last_time = None;
    for sample in &report.samples {
        if !(start..=end).contains(&sample.t_ms)
            || !(sample.t_ms - start).is_multiple_of(1000)
            || last_time.is_some_and(|t| t >= sample.t_ms)
        {
            return Err(Invalid("samples.t_ms"));
        }
        if sample.values.len() != report.channels.len() || sample.values.is_empty() {
            return Err(Invalid("samples.values"));
        }
        for (value, channel) in sample.values.iter().zip(&report.channels) {
            let Some(value) = *value else {
                continue;
            };
            if !value.is_finite()
                || !match channel.unit {
                    Unit::Percent => (0.0..=100.0).contains(&value),
                    Unit::DegC => value >= -273.15,
                    _ => value >= 0.0,
                }
            {
                return Err(Invalid("samples.values"));
            }
        }
        last_time = Some(sample.t_ms);
    }
    Ok(())
}

fn profile_fields(
    profile: &Profile,
    report: &Report,
    devices: &Devices<'_>,
    start: u64,
) -> Result<(), ReportError> {
    if !fields::local_id(&profile.algorithm) {
        return Err(Invalid("run.profile.algorithm"));
    }
    let phases = &report.run.phases;
    let active = phases
        .iter()
        .find(|p| p.phase != PhaseKind::Observe)
        .ok_or(Invalid("run.phases"))?;
    let duration =
        u64::from(profile.idle_s) + u64::from(profile.load_s) + u64::from(profile.cooldown_s);
    if profile.load_s == 0 || duration * 1000 > MAX_WINDOW_MS - (active.start_ms - start) {
        return Err(Invalid("run.profile.duration"));
    }
    if phases.iter().any(|p| {
        (p.phase == PhaseKind::Idle && profile.idle_s == 0)
            || (p.phase == PhaseKind::Cooldown && profile.cooldown_s == 0)
    }) {
        return Err(Invalid("run.phases"));
    }
    let distinct = |items: &[Workload]| {
        items.len() <= 3
            && items
                .iter()
                .enumerate()
                .all(|(i, w)| !items[..i].contains(w))
    };
    if profile.requested.is_empty() || !distinct(&profile.requested) {
        return Err(Invalid("run.profile.requested"));
    }
    let load = phases.iter().find(|p| p.phase == PhaseKind::Load);
    let has_load_time = load.is_some_and(|p| p.end_ms.is_some_and(|end| end > p.start_ms));
    if !distinct(&profile.started)
        || profile
            .started
            .iter()
            .any(|w| !profile.requested.contains(w))
        || (!profile.started.is_empty() && load.is_none())
        || (report.run.state == RunState::Completed
            && (profile.started.is_empty() || !has_load_time))
    {
        return Err(Invalid("run.profile.started"));
    }
    let cpu = profile.requested.contains(&Workload::Cpu);
    let gpu = profile.requested.contains(&Workload::Gpu);
    let memory = profile.requested.contains(&Workload::Memory);
    let mut targets = BTreeSet::new();
    let mut required = BTreeSet::new();
    let mut cpus = 0;
    let mut gpus = 0;
    for id in &profile.targets {
        let device = devices
            .get(id.as_str())
            .ok_or(Invalid("run.profile.targets"))?;
        if device.origin != Origin::Detected || !targets.insert(id) {
            return Err(Invalid("run.profile.targets"));
        }
        match device.kind.as_str() {
            "cpu" if cpu || memory => cpus += 1,
            "gpu" if gpu => gpus += 1,
            "memory" | "memory_module" if memory => continue,
            _ => return Err(Invalid("run.profile.targets")),
        }
        required.insert(id);
    }
    if targets.is_empty() || (cpu && cpus == 0) || (gpu && gpus != 1) {
        return Err(Invalid("run.profile.targets"));
    }
    let mut controls = BTreeSet::new();
    let mut cpu_control = false;
    for limit in &profile.limits {
        let err = Invalid("run.profile.limits");
        let channel = report
            .channels
            .iter()
            .find(|c| c.id == limit.channel)
            .ok_or(err)?;
        let device = devices.get(channel.device.as_str()).ok_or(err)?;
        if !controls.insert(&limit.channel)
            || channel.unit != Unit::DegC
            || !limit.max_degc.is_finite()
            || limit.max_degc <= 0.0
            || !fields::local_id(&limit.rule)
            || (limit.source == LimitSource::Simulator) != (channel.source == "demo")
            || !(targets.contains(&channel.device) || memory && device.kind == "cpu")
        {
            return Err(err);
        }
        required.remove(&channel.device);
        cpu_control |= device.kind == "cpu";
    }
    if !required.is_empty() || (memory && !cpu_control) {
        return Err(Invalid("run.profile.limits"));
    }
    Ok(())
}
