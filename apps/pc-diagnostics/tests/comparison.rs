use pcd::{
    report::{self, compare, compare::*, repeat_profile},
    *,
};
use std::fs;

fn id(name: &str) -> DeviceId {
    serde_json::from_value(serde_json::json!(name)).unwrap()
}

fn key(r: &Report) -> Baseline {
    Baseline {
        report_id: r.report_id,
        revision: r.revision,
    }
}

fn example(start: u64, peak: f64) -> Report {
    let mut r: Report = serde_json::from_str(include_str!("fixtures/v1/report.json")).unwrap();
    r.state = State::Completed;
    r.elapsed_ms = start + 25_000;
    r.captured_at = r.started_at + chrono::TimeDelta::milliseconds(r.elapsed_ms as i64);
    r.collection
        .groups
        .values_mut()
        .for_each(|g| *g = GroupState::Complete);
    r.devices[0].hardware_ids.push("DEMO-CPU-7".into());
    r.events.clear();
    r.run.mode = RunMode::Stress;
    r.run.state = RunState::Completed;
    r.run.profile = Some(Profile {
        algorithm: "demo-1".into(),
        requested: vec![Workload::Cpu],
        started: vec![Workload::Cpu],
        targets: vec![id("cpu0")],
        idle_s: 2,
        load_s: 4,
        cooldown_s: 2,
        threads: 4,
        memory_bytes: 0,
        limits: vec![Limit {
            channel: "cpu_temp".into(),
            max_degc: 99.,
            source: LimitSource::Simulator,
            rule: "demo-cpu-1".into(),
        }],
    });
    r.run.phases = [
        (PhaseKind::Idle, 0, 2),
        (PhaseKind::Load, 2, 6),
        (PhaseKind::Cooldown, 6, 8),
    ]
    .into_iter()
    .map(|(phase, from, to)| Phase {
        phase,
        start_ms: start + from * 1000,
        end_ms: Some(start + to * 1000),
    })
    .collect();
    r.samples = [40., 42., 50., 60., peak, 65., 55., 43., 42.]
        .into_iter()
        .enumerate()
        .map(|(i, v)| Sample {
            t_ms: start + i as u64 * 1000,
            values: vec![Some(v)],
        })
        .collect();
    report::validate(&r).unwrap();
    r
}

fn pair() -> (Report, Report) {
    let before = example(15_000, 96.);
    let mut after = example(25_000, 74.);
    after.report_id = Uuid::new_v4();
    after.stage = Stage::After;
    after.baseline = Some(key(&before));
    (before, after)
}

fn without_camera(r: &mut Report) {
    r.devices.retain(|d| d.kind != "camera");
    r.checks.retain(|c| c.id != CheckId::CameraPreview);
}

fn status(result: &Comparison, index: usize) -> DeviceStatus {
    result
        .devices
        .iter()
        .find(|p| p.before == Some(index))
        .unwrap()
        .status
}

#[test]
fn missing_camera_is_not_a_fix() {
    let (a, mut b) = pair();
    b.devices[1].driver = a.devices[2].driver.clone();
    b.devices[1].problem_code = None;
    b.checks.clear();
    without_camera(&mut b);
    report::validate(&b).unwrap();
    let result = compare(&a, &b);
    assert_eq!(status(&result, 2), DeviceStatus::Missing);
    assert_eq!(status(&result, 1), DeviceStatus::Unknown);
    assert_eq!(result.devices[1].reason, Some(Issue::Ambiguous));
    assert_eq!(result.devices[1].driver, DriverChange::Installed);
    assert!(result.checks.iter().all(|c| c.change != CheckChange::Fixed));
    let delta = result.metrics[0].delta;
    assert_eq!(delta, Some(-22.0));
    b.channels[0].metric = "cpu_temperature".into();
    let delta = compare(&a, &b).metrics[0].delta;
    assert!(delta.is_none());
}

#[test]
fn partial_inventory_does_not_claim_disappearance() {
    let (mut a, mut b) = pair();
    without_camera(&mut b);
    for failure in [
        GroupState::Timeout,
        GroupState::Partial,
        GroupState::Denied,
        GroupState::Error,
    ] {
        b.collection.groups.insert(Group::Pnp, failure);
        assert_eq!(status(&compare(&a, &b), 2), DeviceStatus::Unknown);
        b.collection.groups.insert(Group::Pnp, GroupState::Complete);
        a.collection.groups.insert(Group::Pnp, failure);
        assert_eq!(status(&compare(&a, &b), 2), DeviceStatus::Unknown);
        a.collection.groups.insert(Group::Pnp, GroupState::Complete);
    }
    assert_eq!(status(&compare(&a, &b), 2), DeviceStatus::Missing);
    b.collection.mode = CollectionMode::Selected;
    b.collection.auto_at_ms = None;
    assert_eq!(status(&compare(&a, &b), 2), DeviceStatus::Unknown);
    assert!(
        compare(&b, &a)
            .devices
            .iter()
            .all(|p| p.status != DeviceStatus::Added)
    );
}

#[test]
fn unavailable_tpm_does_not_hide_a_missing_camera_after_complete_pnp() {
    let (mut a, mut b) = pair();
    without_camera(&mut b);
    disk(&mut a, "SSD-A", 10);
    disk(&mut b, "SSD-A", 11);
    for before in [true, false] {
        let (mut left, mut right) = (a.clone(), b.clone());
        let partial = if before { &mut left } else { &mut right };
        partial
            .collection
            .groups
            .insert(Group::System, GroupState::Partial);
        let mut field = inventory::field("system", "tpm", "wmi", Err(MissingReason::Denied));
        field.scope = "system".into();
        partial.inventory.push(field);
        report::validate(partial).unwrap();
        let change = compare(&left, &right);
        assert_eq!(status(&change, 2), DeviceStatus::Missing);
        assert_eq!(status(&change, 0), DeviceStatus::Unknown);
        assert_eq!(change.smart[0].delta, Some(1.));
        assert!(!change.needs_confirmation);
        right.machine.serial = None;
        let uncertain = compare(&left, &right);
        assert!(uncertain.needs_confirmation);
        assert_eq!(status(&uncertain, 2), DeviceStatus::Unknown);
    }
}

fn field(r: &mut Report, scope: &str, key: &str, value: Scalar) {
    let kind = r
        .devices
        .iter()
        .find(|d| d.id.as_str() == scope)
        .map_or("system", |d| &d.kind);
    let mut entry = inventory::field(kind, key, "wmi", Ok(value));
    assert!(entry.value.is_some());
    entry.scope = scope.into();
    r.inventory.retain(|e| e.scope != scope || e.key != key);
    r.inventory.push(entry);
}

fn disk(r: &mut Report, serial: &str, errors: u64) {
    let mut d = r.devices[0].clone();
    d.kind = "disk".into();
    d.name = "Demo Drive".into();
    d.hardware_ids = vec!["DEMO-SSD".into()];
    d.id = id("disk_a");
    r.devices.push(d);
    field(r, "disk_a", "serial", Scalar::Text(serial.into()));
    field(r, "disk_a", "media_errors", Scalar::Unsigned(errors));
    r.inventory.last_mut().unwrap().source = "nvme".into();
    report::validate(r).unwrap();
}

#[test]
fn reused_id_is_not_the_same_device() {
    let (mut a, mut b) = pair();
    disk(&mut a, "SSD-A", 11);
    disk(&mut b, "SSD-B", 2);
    let result = compare(&a, &b);
    assert_ne!(status(&result, 3), DeviceStatus::Matched);
    assert!(result.smart.iter().all(|s| s.delta.is_none()));
    assert!(result.smart.iter().any(|s| s.before.is_some()));
    assert!(result.smart.iter().any(|s| s.after.is_some()));
}

#[test]
fn smart_uses_the_physical_serial_and_exact_counter_difference() {
    let (mut a, mut b) = pair();
    disk(&mut a, "SSD-A", 9_007_199_254_740_992);
    disk(&mut b, "SSD-A", 9_007_199_254_740_993);
    b.devices[3].id = id("elsewhere");
    for e in &mut b.inventory[1..] {
        e.scope = "elsewhere".into();
    }
    let result = compare(&a, &b);
    assert_eq!(status(&result, 3), DeviceStatus::Matched);
    assert_eq!(result.smart[0].delta, Some(1.));
    b.inventory[2].source = "smart".into();
    assert_eq!(compare(&a, &b).smart[0].delta, None);
    b.inventory[2].source = "nvme".into();
    b.collection
        .groups
        .insert(Group::Storage, GroupState::Partial);
    let incomplete = compare(&a, &b);
    assert_eq!(incomplete.smart[0].delta, None);
    assert_eq!(incomplete.smart[0].reason, Some(Issue::Inventory));
    assert!(incomplete.smart[0].after.is_some());
    b.collection
        .groups
        .insert(Group::Storage, GroupState::Complete);
    let mut duplicate = b.devices[3].clone();
    duplicate.id = id("duplicate");
    b.devices.push(duplicate);
    field(&mut b, "duplicate", "serial", Scalar::Text("SSD-A".into()));
    assert!(compare(&a, &b).smart.iter().all(|s| s.delta.is_none()));
}

#[test]
fn board_replacement_and_serial_placeholders_require_confirmation() {
    let (mut a, mut b) = pair();
    field(
        &mut a,
        "system",
        "board_serial",
        Scalar::Text("BOARD-A".into()),
    );
    field(
        &mut b,
        "system",
        "board_serial",
        Scalar::Text("BOARD-B".into()),
    );
    let result = compare(&a, &b);
    assert!(result.issues.contains(&Issue::Board));
    assert!(result.needs_confirmation);
    assert!(result.metrics.iter().all(|c| c.delta.is_none()));
    let (mut a, mut b) = pair();
    for unknown in [
        "To be filled by O.E.M.",
        "Default string",
        "System Serial Number",
        "0-0-0-0",
        "FFFFFFFF",
        "0123456789",
        "Not Available",
    ] {
        a.machine.serial = Some(unknown.into());
        b.machine.serial = a.machine.serial.clone();
        let result = compare(&a, &b);
        assert!(result.needs_confirmation, "{unknown}");
        assert!(result.metrics.iter().all(|c| c.delta.is_none()));
    }
}

fn add_cards(r: &mut Report, first: &str, second: &str) {
    for (name, slot, temp) in [(first, "pci:1:0:0", 80.), (second, "pci:2:0:0", 50.)] {
        let mut d = r.devices[0].clone();
        d.kind = "gpu".into();
        d.name = "Одинаковые".into();
        d.hardware_ids = vec!["DEMO-GPU-8".into()];
        d.id = id(name);
        d.location = Some(slot.into());
        r.devices.push(d);
        r.channels.push(Channel {
            id: format!("temp_{name}"),
            device: id(name),
            metric: "gpu_temperature".into(),
            unit: Unit::DegC,
            source: "demo".into(),
        });
        for row in &mut r.samples {
            row.values.push(Some(temp));
        }
    }
    let profile = r.run.profile.as_mut().unwrap();
    profile.requested.push(Workload::Gpu);
    profile.started.push(Workload::Gpu);
    profile.targets.push(id(first));
    profile.limits.push(Limit {
        channel: format!("temp_{first}"),
        max_degc: 92.,
        source: LimitSource::Simulator,
        rule: "demo-gpu".into(),
    });
    report::validate(r).unwrap();
}

#[test]
fn reordered_cards_and_channels_keep_their_own_values() {
    let (mut a, mut b) = pair();
    add_cards(&mut a, "gpu0", "gpu1");
    add_cards(&mut b, "gpu1", "gpu0");
    b.devices.swap(3, 4);
    b.channels.swap(1, 2);
    for row in &mut b.samples {
        row.values.swap(1, 2);
    }
    b.samples[3].values[2] = Some(83.);
    b.run.profile.as_mut().unwrap().targets.reverse();
    b.run.profile.as_mut().unwrap().started.reverse();
    let result = compare(&a, &b);
    assert_eq!(result.metrics[1].after, Some(2));
    assert_eq!(result.metrics[1].delta, Some(3.));
    assert_eq!(result.metrics[2].delta, Some(0.));
    assert_eq!(result.metrics[0].delta, Some(-22.));
    let profile = b.run.profile.as_mut().unwrap();
    profile.targets[0] = id("gpu0");
    profile.limits[1].channel = "temp_gpu0".into();
    report::validate(&b).unwrap();
    let changed = compare(&a, &b);
    assert!(changed.issues.contains(&Issue::Targets));
    assert!(changed.metrics.iter().all(|c| c.delta.is_none()));
    for d in &mut a.devices[3..] {
        d.location = None;
    }
    for d in &mut b.devices[3..] {
        d.location = None;
    }
    let ambiguous = compare(&a, &b);
    assert_eq!(status(&ambiguous, 3), DeviceStatus::Unknown);
    assert!(ambiguous.metrics.iter().all(|c| c.delta.is_none()));
}

#[test]
fn profile_time_excludes_wait_and_keeps_raw_values_and_gaps() {
    let (a, mut b) = pair();
    b.run.phases.insert(
        0,
        Phase {
            phase: PhaseKind::Observe,
            start_ms: 23_000,
            end_ms: Some(25_000),
        },
    );
    b.samples.insert(
        0,
        Sample {
            t_ms: 23_000,
            values: vec![Some(110.)],
        },
    );
    b.samples[5].values[0] = Some(74.125);
    let result = compare(&a, &b);
    assert_eq!(result.metrics[0].delta, Some(-21.875));
    assert_eq!(aligned_series(&b, 0).segments[0][4].ms, 4_000);
    b.samples.remove(3);
    b.samples[5].values[0] = None;
    let result = compare(&a, &b);
    assert_eq!(result.metrics[0].delta, None);
    let line = aligned_series(&b, 0);
    assert_eq!(
        (line.valid, line.gaps, line.max, line.segments.len()),
        (7, 2, Some(74.125), 3)
    );
    b.run.phases[0].start_ms = 22_250;
    for row in &mut b.samples {
        row.t_ms -= 750;
    }
    report::validate(&b).unwrap();
    let line = aligned_series(&b, 0);
    assert_eq!((line.segments[0][0].ms, line.valid, line.gaps), (250, 6, 2));
    assert_eq!(line.max, Some(74.125));
}

#[test]
fn incompatible_conditions_and_incomplete_phases_keep_both_originals() {
    let (a, b) = pair();
    for change in [
        |r: &mut Report| r.run.power = Power::Battery,
        |r: &mut Report| r.run.power = Power::Unknown,
        |r: &mut Report| r.machine.model = Some("Другой ПК".into()),
        |r: &mut Report| r.run.profile.as_mut().unwrap().algorithm = "v2".into(),
        |r: &mut Report| r.run.profile.as_mut().unwrap().threads = 3,
        |r: &mut Report| r.run.profile.as_mut().unwrap().idle_s = 3,
        |r: &mut Report| r.run.phases[0].end_ms = Some(26_000),
        |r: &mut Report| r.run.state = RunState::Protected,
        |r: &mut Report| r.channels[0].source = "lhm_wmi".into(),
        |r: &mut Report| r.channels[0].unit = Unit::Percent,
        |r: &mut Report| {
            r.samples.pop();
        },
        |r: &mut Report| {
            r.samples.remove(0);
        },
    ] {
        let mut other = b.clone();
        change(&mut other);
        let result = compare(&a, &other);
        let p = &result.metrics[0];
        assert_eq!(p.delta, None);
        assert!(p.reason.is_some());
        assert_eq!(p.left.as_ref().unwrap().max, Some(96.));
        assert_eq!(p.right.as_ref().unwrap().max, Some(74.));
    }
}

#[test]
fn distinct_order_kinds_and_baseline_revisions_are_visible_and_cycles_are_refused() {
    let (mut a, mut b) = pair();
    b.order = Some(Order::Barcode("00001050".into()));
    let mixed = compare(&a, &b);
    assert!(mixed.issues.contains(&Issue::Order));
    assert!(mixed.needs_confirmation);
    a.order = b.order.clone();
    b.baseline.as_mut().unwrap().revision += 1;
    assert!(compare(&a, &b).issues.contains(&Issue::Baseline));
    b.baseline = Some(key(&a));
    a.baseline = Some(key(&b));
    let cycle = compare(&a, &b);
    assert_eq!(cycle.refusal, Some(Refusal::Cycle));
    assert!(cycle.metrics.is_empty());
    a.baseline = None;
    b.baseline = None;
    b.report_id = a.report_id;
    b.revision = a.revision + 1;
    let revision = compare(&a, &b);
    assert!(revision.issues.contains(&Issue::SameInspection));
    assert!(!revision.issues.contains(&Issue::Order));
    assert!(revision.metrics.iter().all(|p| p.delta.is_none()));
}

#[test]
fn renamed_file_is_the_same_comparison() {
    let (a, b) = pair();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("второй.mwdiag");
    let renamed = dir.path().join("первый.mwdiag");
    fs::write(&path, report::encode(&b).unwrap()).unwrap();
    let (_, r) = report::SavedRevision::open_report(&path).unwrap();
    fs::rename(&path, &renamed).unwrap();
    let (_, s) = report::SavedRevision::open_report(&renamed).unwrap();
    let original = compare(&a, &r);
    assert!(original.metrics.iter().any(|m| m.delta == Some(-22.)));
    assert_eq!(original, compare(&a, &s));
}

#[test]
fn repeat_needs_local_targets_and_a_new_admission() {
    let (a, b) = pair();
    let request = repeat_profile(&a);
    assert_eq!(request.requested, vec![Workload::Cpu]);
    assert!(request.targets.is_empty());
    assert_eq!(request.load_s, 4);
    assert!(request.into_profile().limits.is_empty());
    let bound = mapped_request(&a, &b).unwrap();
    let caps = load::Capabilities::<load::Hardware> {
        now_ms: 0,
        generation: 1,
        power: Power::Ac,
        devices: b.devices.clone(),
        adapters: vec![],
        samples: vec![],
        evidence: vec![],
        recording: None,
    };
    assert!(load::admit(&bound, &caps).is_err());
    let mut changed = b;
    changed.devices[0].hardware_ids = vec!["OTHER-CPU".into()];
    assert!(mapped_request(&a, &changed).is_err());
    changed.run = Run::default();
    assert!(repeat_profile(&changed).requested.is_empty());
}

#[test]
fn same_name_alone_does_not_transfer_a_diagnosis_or_hide_a_skipped_attempt() {
    let (mut a, mut b) = pair();
    a.checks[0].status = CheckStatus::Failed;
    let weak = compare(&a, &b);
    assert_eq!(status(&weak, 2), DeviceStatus::Unknown);
    assert!(weak.checks.iter().all(|c| c.change != CheckChange::Fixed));
    assert!(
        compare(&b, &a)
            .checks
            .iter()
            .all(|c| c.change != CheckChange::New)
    );
    for r in [&mut a, &mut b] {
        r.devices[2].hardware_ids.push("DEMO-CAM".into());
        r.devices[2].location = Some("camera-left".into());
    }
    assert!(
        compare(&a, &b)
            .checks
            .iter()
            .any(|c| c.change == CheckChange::Fixed)
    );
    let mut skipped = b.checks[0].clone();
    skipped.attempt = 2;
    skipped.status = CheckStatus::Skipped;
    b.checks.insert(0, skipped);
    let result = compare(&a, &b);
    assert!(
        result
            .checks
            .iter()
            .any(|c| c.change == CheckChange::Skipped)
    );
    assert!(result.checks.iter().all(|c| c.change != CheckChange::Fixed));
    b.checks[0].status = CheckStatus::Failed;
    assert!(
        compare(&a, &b)
            .checks
            .iter()
            .any(|c| c.change == CheckChange::Remaining)
    );
    a.checks[0].status = CheckStatus::Passed;
    assert!(
        compare(&a, &b)
            .checks
            .iter()
            .any(|c| c.change == CheckChange::New)
    );
    b.devices[2].present = Some(false);
    assert_eq!(status(&compare(&a, &b), 2), DeviceStatus::Missing);
}

#[test]
fn the_same_usb_model_is_not_proof_of_the_same_camera() {
    let (mut a, mut b) = pair();
    for r in [&mut a, &mut b] {
        r.devices[2].bus = Some("USB".into());
        r.devices[2]
            .hardware_ids
            .push(r"USB\VID_1234&PID_5678".into());
        assert_eq!(r.devices[2].location, None);
    }
    a.checks[0].status = CheckStatus::Failed;
    a.checks[0].details.moving_frames = Some(false);
    report::validate(&a).unwrap();
    report::validate(&b).unwrap();
    let result = compare(&a, &b);
    assert!(!result.checks.iter().any(|c| c.change == CheckChange::Fixed));
    assert_eq!(status(&result, 2), DeviceStatus::Unknown);
    assert_eq!(result.devices[2].reason, Some(Issue::Ambiguous));
    assert_eq!(result.devices[2].after, Some(2));
    assert_eq!(result.devices[2].driver, DriverChange::Unchanged);
    b.checks[0].status = CheckStatus::Failed;
    let result = compare(&a, &b);
    assert!(
        !result
            .checks
            .iter()
            .any(|c| c.change == CheckChange::Remaining)
    );
    assert!(
        result
            .checks
            .iter()
            .any(|c| c.before == Some(0) && c.after.is_none())
    );
    assert!(
        result
            .checks
            .iter()
            .any(|c| c.after == Some(0) && c.before.is_none())
    );
}

#[test]
fn ambiguous_channels_and_missing_control_values_do_not_produce_an_improvement() {
    let (a, mut b) = pair();
    let mut c = b.channels[0].clone();
    c.id = "second".into();
    b.channels.push(c);
    for s in &mut b.samples {
        s.values.push(Some(40.));
    }
    assert_eq!(compare(&a, &b).metrics[0].delta, None);
    b.channels.pop();
    for s in &mut b.samples {
        s.values.pop();
    }
    b.run.profile.as_mut().unwrap().started.clear();
    assert_eq!(compare(&a, &b).metrics[0].delta, None);
}

#[test]
fn old_power_or_unconfirmed_worker_shutdown_cannot_describe_the_whole_profile() {
    let (a, b) = pair();
    for kind in ["stop_unconfirmed", "power_change"] {
        let mut r = b.clone();
        r.events.push(ReportEvent {
            at_ms: 27_000,
            kind: kind.into(),
            target: None,
            cause: None,
            code: None,
            value: None,
        });
        assert_eq!(compare(&a, &r).metrics[0].delta, None);
    }
}

#[test]
fn a_monitor_uses_its_own_start_and_does_not_turn_into_a_stress_profile() {
    let (mut a, mut b) = pair();
    for r in [&mut a, &mut b] {
        r.run.profile = None;
        r.run.mode = RunMode::Monitor;
        r.run.phases = vec![Phase {
            phase: PhaseKind::Observe,
            start_ms: r.samples[0].t_ms,
            end_ms: Some(r.samples[8].t_ms),
        }];
        report::validate(r).unwrap();
    }
    assert_eq!(aligned_series(&b, 0).segments[0][0].ms, 0);
    assert_eq!(compare(&a, &b).metrics[0].delta, Some(-22.));
    assert!(mapped_request(&a, &b).is_err());
    let c = example(35_000, 80.);
    assert_eq!(compare(&c, &b).metrics[0].delta, None);
}

#[test]
fn same_port_requires_unique_manual_placement_and_the_same_probe() {
    let (mut a, mut b) = pair();
    for r in [&mut a, &mut b] {
        let now = Timestamp {
            utc: r.started_at,
            monotonic_ms: 0,
        };
        let mut session = Session::start(Uuid::new_v4(), now, CollectionMode::Full);
        let placement = "USB-A слева у петель";
        let port = session.register_port(placement).unwrap();
        r.devices.extend(session.view().devices.clone());
        r.checks.push(Check {
            id: CheckId::UsbData,
            device: Some(port),
            attempt: 1,
            method: Method::Manual,
            status: CheckStatus::Failed,
            at_ms: 500,
            details: CheckDetails {
                location: Some(placement.into()),
                ..Default::default()
            },
            note: String::new(),
        });
        report::validate(r).unwrap();
    }
    let changes = |r: &Report| {
        compare(&a, r)
            .checks
            .into_iter()
            .find(|c| c.before == Some(2))
            .unwrap()
            .change
    };
    assert_eq!(changes(&b), CheckChange::Remaining);
    b.checks[2].id = CheckId::UsbPower;
    assert_eq!(changes(&b), CheckChange::Unknown);
    b.checks[2].id = CheckId::UsbData;
    let mut second = b.devices.last().unwrap().clone();
    second.id = id("another_port");
    b.devices.push(second);
    assert_eq!(changes(&b), CheckChange::Unknown);
}

#[test]
fn incompatible_hardware_ids_overrule_a_repeated_gpu_serial() {
    let (mut a, mut b) = pair();
    for r in [&mut a, &mut b] {
        add_cards(r, "gpu0", "gpu1");
        field(r, "gpu0", "serial", Scalar::Text("ALPHA-83".into()));
        report::validate(r).unwrap();
    }
    b.devices[3].hardware_ids = vec!["OTHER-GPU".into()];
    assert_eq!(status(&compare(&a, &b), 3), DeviceStatus::Unknown);
    assert!(mapped_request(&a, &b).is_err());
    b.devices[3].hardware_ids = a.devices[3].hardware_ids.clone();
    b.devices[3].location = None;
    assert!(mapped_request(&a, &b).is_err());
}

#[test]
fn a_new_memory_module_changes_the_workload_even_at_the_same_capacity() {
    let (mut a, mut b) = pair();
    for r in [&mut a, &mut b] {
        let mut memory = r.devices[0].clone();
        memory.id = id("ram");
        memory.kind = "memory".into();
        memory.hardware_ids.clear();
        r.devices.push(memory.clone());
        memory.id = id("stick");
        memory.kind = "memory_module".into();
        r.devices.push(memory);
        field(r, "ram", "capacity", Scalar::Unsigned(1 << 32));
        field(r, "stick", "serial", Scalar::Text("DIMM-A".into()));
        let p = r.run.profile.as_mut().unwrap();
        p.requested.push(Workload::Memory);
        p.started.push(Workload::Memory);
        p.targets.push(id("ram"));
        p.memory_bytes = 1 << 30;
        report::validate(r).unwrap();
    }
    assert_eq!(compare(&a, &b).metrics[0].delta, Some(-22.));
    field(&mut b, "stick", "serial", Scalar::Text("DIMM-B".into()));
    let result = compare(&a, &b);
    assert!(result.issues.contains(&Issue::Targets));
    assert_eq!(result.metrics[0].delta, None);
    assert!(mapped_request(&a, &b).is_err());
}

fn keyboard_attempt(layout: Layout, pass: &[&str], fail: &[&str], stuck: &[&str]) -> Check {
    use pcd::checks::{
        key_catalog::{KeySignal, position},
        keyboard::{KeyEvent, KeyMap, Mark},
    };
    let mut keys = KeyMap::default();
    keys.set_layout(layout);
    for id in pass.iter().chain(fail).chain(stuck) {
        let p = position(id).unwrap();
        let signal = KeySignal::new(p.scan, p.vk_hint.unwrap_or(0));
        keys.handle(KeyEvent::Down(signal));
        keys.handle(KeyEvent::Up(signal));
    }
    for key in fail {
        keys.mark(key, Mark::Failed);
    }
    for key in stuck {
        keys.mark(key, Mark::Stuck);
    }
    let status = if fail.is_empty() && stuck.is_empty() {
        CheckStatus::Passed
    } else {
        CheckStatus::Failed
    };
    Check {
        id: CheckId::KeyboardKeys,
        device: None,
        method: Method::Manual,
        status,
        attempt: 1,
        at_ms: 500,
        details: keys.result().details(),
        note: String::new(),
    }
}

fn attempts(r: &mut Report, checks: &[Check]) {
    // Порядок в массиве не определяет, какая попытка была позже.
    r.checks = checks
        .iter()
        .cloned()
        .enumerate()
        .rev()
        .map(|(i, mut c)| {
            c.attempt = i as u32 + 1;
            c
        })
        .collect();
    report::validate(r).unwrap();
}

fn keyboard_check(r: &mut Report, layout: Layout, pass: &[&str], fail: &[&str], stuck: &[&str]) {
    attempts(r, &[keyboard_attempt(layout, pass, fail, stuck)]);
}

fn position_in<'a>(comparison: &'a Comparison, id: &str) -> &'a PositionPair {
    comparison
        .positions
        .iter()
        .find(|p| p.id == id)
        .unwrap_or_else(|| panic!("Пропала позиция {id}"))
}

#[test]
fn separate_attempts_keep_unresolved_positions_on_both_sides_of_the_repair() {
    let (mut a, mut b) = pair();
    for key in ["Space", "NumpadAdd", "F13"] {
        let old = keyboard_attempt(Layout::Full104, &[], &[key], &[]);
        let other = keyboard_attempt(Layout::Compact87, &[], &["Enter"], &[]);
        let enter = keyboard_attempt(Layout::Compact87, &["Enter"], &[], &[]);
        let fixed = keyboard_attempt(Layout::Full104, &[key], &[], &[]);
        attempts(&mut a, &[old.clone(), other.clone()]);
        attempts(&mut b, std::slice::from_ref(&enter));
        let partial = compare(&a, &b);
        assert_eq!(partial.checks[0].change, CheckChange::Unknown, "{key}");
        assert_eq!(
            position_in(&partial, key).before,
            Some(PositionStatus::Failed)
        );
        assert_eq!(position_in(&partial, key).change, CheckChange::Unknown);
        assert_eq!(position_in(&partial, "Enter").change, CheckChange::Fixed);

        attempts(&mut b, &[old.clone(), enter.clone()]);
        let still = compare(&a, &b);
        assert_eq!(still.checks[0].change, CheckChange::Remaining, "{key}");
        assert_eq!(position_in(&still, key).change, CheckChange::Remaining);

        attempts(&mut a, &[fixed.clone(), other.clone()]);
        let new = compare(&a, &b);
        assert_eq!(new.checks[0].change, CheckChange::New, "{key}");
        assert_eq!(position_in(&new, key).change, CheckChange::New);

        attempts(&mut a, &[old.clone(), enter.clone()]);
        attempts(&mut b, &[old, fixed, enter]);
        let complete = compare(&a, &b);
        assert_eq!(complete.checks[0].change, CheckChange::Fixed, "{key}");
        assert_eq!(position_in(&complete, key).change, CheckChange::Fixed);
    }
}

#[test]
fn unconfirmed_attempts_neither_repair_nor_erase_an_earlier_defect() {
    let (mut a, mut b) = pair();
    let fail = keyboard_attempt(Layout::Full104, &[], &[], &["Space"]);
    let pass = keyboard_attempt(Layout::Full104, &["Space"], &[], &[]);
    attempts(&mut a, std::slice::from_ref(&fail));
    for status in [
        CheckStatus::Skipped,
        CheckStatus::Interrupted,
        CheckStatus::Pending,
        CheckStatus::Running,
        CheckStatus::Observed,
    ] {
        b.state = State::Running;
        let mut unfinished = pass.clone();
        unfinished.status = status;
        attempts(&mut b, &[fail.clone(), unfinished]);
        let c = compare(&a, &b);
        assert_eq!(b.checks[c.checks[0].after.unwrap()].status, status);
        let expected = if matches!(status, CheckStatus::Skipped | CheckStatus::Interrupted) {
            CheckChange::Skipped
        } else {
            CheckChange::Unknown
        };
        assert_eq!(c.checks[0].change, expected);
        let space = position_in(&c, "Space");
        assert_eq!(space.after, Some(PositionStatus::Stuck), "{status:?}");
        assert_eq!(space.change, expected, "{status:?}");

        let (mut pre, mut post) = pair();
        pre.state = State::Running;
        pre.checks = b.checks.clone();
        report::validate(&pre).unwrap();
        keyboard_check(&mut post, Layout::Full104, &["Enter"], &[], &[]);
        let c = compare(&pre, &post);
        assert_eq!(position_in(&c, "Space").before, Some(PositionStatus::Stuck));
        assert_eq!(c.checks[0].change, CheckChange::Unknown, "{status:?}");
    }
}

#[test]
fn an_observation_or_exclusion_is_not_a_confirmed_position_retest() {
    let (mut a, mut b) = pair();
    let fail = keyboard_attempt(Layout::Full104, &[], &["Space", "F13"], &[]);
    let mut observation = keyboard_attempt(Layout::Compact87, &["Enter", "F13"], &[], &[]);
    let d = &mut observation.details;
    d.extra.as_mut().unwrap()[0].result = ExtraKeyResult::Observed;
    d.untested.as_mut().unwrap().retain(|p| p != "Space");
    d.excluded.as_mut().unwrap().push("Space".into());
    attempts(&mut a, std::slice::from_ref(&fail));
    attempts(&mut b, std::slice::from_ref(&observation));
    let observed = compare(&a, &b);
    assert_eq!(
        position_in(&observed, "F13").after,
        Some(PositionStatus::Observed)
    );
    assert_eq!(
        position_in(&observed, "Space").after,
        Some(PositionStatus::Excluded)
    );
    assert_eq!(observed.checks[0].change, CheckChange::Unknown);

    attempts(&mut b, &[fail, observation.clone()]);
    let retained = compare(&a, &b);
    assert_eq!(retained.checks[0].change, CheckChange::Remaining);
    for id in ["F13", "Space"] {
        assert_eq!(
            position_in(&retained, id).after,
            Some(PositionStatus::Failed)
        );
    }
    let retest = keyboard_attempt(Layout::Full104, &["Space", "F13"], &[], &[]);
    attempts(&mut b, &[retest, observation]);
    assert_eq!(compare(&a, &b).checks[0].change, CheckChange::Fixed);
}

#[test]
fn an_unchecked_key_is_not_a_repair_or_a_continuing_failure_of_a_different_key() {
    for old in ["Space", "F13", "NumpadAdd"] {
        for layout in [Layout::Full104, Layout::Compact87] {
            let (mut a, mut b) = pair();
            keyboard_check(&mut a, Layout::Full104, &["Enter"], &[old], &[]);
            keyboard_check(&mut b, layout, &["Enter"], &[], &[]);
            let changes = compare(&a, &b);
            assert_eq!(
                changes.checks[0].change,
                CheckChange::Unknown,
                "{old} {layout:?}"
            );
            keyboard_check(&mut b, layout, &[], &["Enter"], &[]);
            assert_ne!(compare(&a, &b).checks[0].change, CheckChange::Remaining);
            keyboard_check(&mut b, layout, &[], &[], &[old]);
            assert_eq!(compare(&a, &b).checks[0].change, CheckChange::Remaining);
            keyboard_check(&mut b, layout, &[old], &[], &[]);
            assert_eq!(compare(&a, &b).checks[0].change, CheckChange::Fixed);
            // Отдельная пара без ссылки на более позднюю редакцию.
            b.baseline = None;
            assert_eq!(compare(&b, &a).checks[0].change, CheckChange::New);
        }
    }
}

#[test]
fn every_failed_position_requires_a_confirmed_retest() {
    let (mut a, mut b) = pair();
    keyboard_check(
        &mut a,
        Layout::Full104,
        &[],
        &["Space", "F13"],
        &["NumpadAdd"],
    );
    keyboard_check(&mut b, Layout::Compact87, &["Space", "NumpadAdd"], &[], &[]);
    assert_eq!(compare(&a, &b).checks[0].change, CheckChange::Unknown);
    keyboard_check(
        &mut b,
        Layout::Compact87,
        &["Space", "NumpadAdd", "F13"],
        &[],
        &[],
    );
    assert_eq!(compare(&a, &b).checks[0].change, CheckChange::Fixed);
    b.checks[0].details.extra.as_mut().unwrap()[0].result = ExtraKeyResult::Observed;
    assert_eq!(compare(&a, &b).checks[0].change, CheckChange::Unknown);
    b.checks[0].status = CheckStatus::Skipped;
    assert_eq!(compare(&a, &b).checks[0].change, CheckChange::Skipped);
}

#[test]
fn passing_a_different_manual_feature_is_not_a_fix() {
    let (mut a, mut b) = pair();
    let observation = |feature: &str, ok| {
        let mut details = CheckDetails::default();
        checks::manual::mark(&mut details, CheckId::PowerCharge, feature, Some(ok));
        Check {
            id: CheckId::PowerCharge,
            device: None,
            attempt: 1,
            at_ms: 5,
            method: Method::Manual,
            status: checks::manual::result(&details).unwrap(),
            details,
            note: String::new(),
        }
    };
    attempts(
        &mut a,
        &[observation("charging", false), observation("ac", false)],
    );
    attempts(&mut b, &[observation("ac", true)]);
    let partial = compare(&a, &b);
    assert_eq!(partial.checks[0].change, CheckChange::Unknown);
    assert_eq!(
        position_in(&partial, "charging").before,
        Some(PositionStatus::Failed)
    );
    let mut other_port = observation("charging", true);
    other_port.details.location = Some("Справа".into());
    attempts(&mut b, &[other_port, observation("ac", true)]);
    assert_eq!(compare(&a, &b).checks[0].change, CheckChange::Unknown);
    attempts(
        &mut b,
        &[observation("charging", true), observation("ac", true)],
    );
    assert_eq!(compare(&a, &b).checks[0].change, CheckChange::Fixed);

    a.checks = vec![observation("charging", false)];
    b.checks = vec![observation("ac", true)];
    report::validate(&a).unwrap();
    report::validate(&b).unwrap();
    assert_eq!(compare(&a, &b).checks[0].change, CheckChange::Unknown);
    b.checks = vec![observation("ac", false)];
    assert_ne!(compare(&a, &b).checks[0].change, CheckChange::Remaining);
    b.checks = vec![observation("charging", true)];
    assert_eq!(compare(&a, &b).checks[0].change, CheckChange::Fixed);
    a.checks[0].details.location = Some("USB-C слева".into());
    b.checks[0].details.location = Some("USB-C справа".into());
    let other = compare(&a, &b);
    assert!(other.checks.iter().all(|c| c.change != CheckChange::Fixed));
    assert!(
        other
            .positions
            .iter()
            .all(|p| p.change != CheckChange::Fixed)
    );
}

mod window {
    use super::*;
    use pcd::ui::*;
    use std::{path::Path, sync::Arc};

    fn now() -> Timestamp {
        Timestamp {
            utc: chrono::DateTime::from_timestamp(1_798_366_500, 0).unwrap(),
            monotonic_ms: 0,
        }
    }

    fn act(view: &mut ViewState, a: Action) -> Vec<Effect> {
        reduce(view, UiEvent::Action(a))
    }

    fn opened(r: &Report) -> ViewState {
        let mut v = ViewState::new(LaunchMode::View(None), now());
        let file = report::SavedRevision {
            key: key(r),
            path: "выбранный.mwdiag".into(),
            sha256: [0; 32],
        };
        assert!(
            reduce(
                &mut v,
                UiEvent::Opened(Ok(Opened {
                    report: Arc::new(r.clone()),
                    file: Some(file)
                }))
            )
            .is_empty()
        );
        v
    }

    fn load(v: &mut ViewState, folder: &Path, report: &Report) {
        let path = folder.join("образец.mwdiag");
        let bytes = report::encode(report).unwrap();
        fs::write(&path, &bytes).unwrap();
        let action = if v.page == Page::Comparison {
            Action::ChooseOther
        } else {
            Action::Compare
        };
        assert!(matches!(
            act(v, action).as_slice(),
            [Effect::Choose(Picker::Compare)]
        ));
        let mut effects = reduce(v, UiEvent::Chosen(Picker::Compare, Some(path.clone())));
        assert_eq!(effects.len(), 1);
        let Some(Effect::Compare(job)) = effects.pop() else {
            panic!("Нет сравнения");
        };
        assert!(reduce(v, job.execute()).is_empty());
        assert_eq!(fs::read(path).unwrap(), bytes);
    }

    fn text(v: &mut ViewState) -> String {
        let mut text = String::new();
        act(v, Action::FirstPage);
        loop {
            let scene = v.reflow(1140, 700);
            text.push_str(&scene.text());
            if !scene
                .buttons
                .iter()
                .any(|b| b.enabled && b.action == Action::NextPage)
            {
                break;
            }
            act(v, Action::NextPage);
        }
        text
    }

    fn geometry(v: &mut ViewState) {
        for (w, h) in [(760, 360), (890, 422), (960, 590), (1366, 700), (1600, 970)] {
            let scene = v.reflow(w, h);
            for (i, b) in scene.buttons.iter().enumerate() {
                assert!(b.bounds.inside(w, h), "{w} {h} {b:?}");
                assert!(
                    scene.buttons[..i]
                        .iter()
                        .all(|other| !other.bounds.overlaps(b.bounds)),
                    "{w} {h} {b:?}"
                );
                if b.enabled {
                    let t = b.bounds;
                    assert_eq!(scene.hit(t.x + t.w / 2, t.y + t.h / 2), Some(b.action));
                }
            }
        }
    }

    #[test]
    fn viewer_chooses_direction_from_reference_and_keeps_good_reports_on_failure() {
        let dir = tempfile::tempdir().unwrap();
        let (a, mut b) = pair();
        without_camera(&mut b);
        b.devices[1].problem_code = None;
        b.devices[1].driver = a.devices[2].driver.clone();
        b.checks.clear();
        let mut v = opened(&b);
        assert!(v.reflow(760, 360).find(Action::Compare).is_some());
        load(&mut v, dir.path(), &a);
        assert_eq!(v.page, Page::Comparison);
        assert_eq!(v.report(), Some(&b));
        assert!(v.session().is_none());
        let graph = text(&mut v);
        for label in ["−22 °C", "96 °C", "74 °C", "9/9", "Нагрузка"] {
            assert!(graph.contains(label), "{graph}");
        }
        geometry(&mut v);
        for tab in [
            CompareTab::Devices,
            CompareTab::Checks,
            CompareTab::Smart,
            CompareTab::Conditions,
        ] {
            act(&mut v, Action::CompareTab(tab));
            geometry(&mut v);
            let section = text(&mut v);
            if tab == CompareTab::Devices {
                assert!(section.contains("Перестало определяться"), "{section}");
                assert!(section.contains("Экземпляр не подтверждён"), "{section}");
                assert!(
                    section.contains("Драйвер установлен · соединение не проверено"),
                    "{section}"
                );
            }
            if tab == CompareTab::Conditions {
                for label in [&a.report_id.to_string(), &b.report_id.to_string(), "1050"] {
                    assert!(section.contains(label), "{section}");
                }
            }
        }
        act(&mut v, Action::CompareTab(CompareTab::Graph));
        act(&mut v, Action::ChooseOther);
        reduce(&mut v, UiEvent::Chosen(Picker::Compare, None));
        let path = dir.path().join("повреждён.mwdiag");
        fs::write(&path, b"broken").unwrap();
        v.input = path.to_string_lossy().to_string();
        let Some(Effect::Compare(job)) = act(&mut v, Action::Apply).pop() else {
            panic!()
        };
        assert!(reduce(&mut v, job.execute()).is_empty());
        assert!(v.error.is_some());
        assert_eq!(v.report(), Some(&b));
        assert!(v.reflow(990, 590).text().contains("−22 °C"));
        let mut cyclic = a.clone();
        cyclic.baseline = Some(key(&b));
        load(&mut v, dir.path(), &cyclic);
        assert!(v.error.is_some());
        assert!(v.reflow(990, 590).text().contains("−22 °C"));
    }

    #[test]
    fn mixed_keyboard_changes_keep_each_position_and_its_own_verdict_visible() {
        let (mut a, mut b) = pair();
        keyboard_check(
            &mut a,
            Layout::Compact87,
            &["Enter"],
            &["Space", "F13"],
            &["NumpadAdd"],
        );
        keyboard_check(
            &mut b,
            Layout::Full104,
            &["F13"],
            &["Enter"],
            &["NumpadAdd"],
        );
        let mut v = opened(&a);
        load(&mut v, tempfile::tempdir().unwrap().path(), &b);
        act(&mut v, Action::CompareTab(CompareTab::Checks));
        geometry(&mut v);
        let info = text(&mut v);
        for (position, verdict) in [
            ("Пробел", "Не перепроверено"),
            ("F13", "Исправлено"),
            ("Enter", "Новый дефект"),
            ("Сложение", "Дефект остался"),
        ] {
            let row = info
                .lines()
                .skip_while(|line| !line.starts_with(position))
                .take(4)
                .collect::<Vec<_>>();
            assert_eq!(row.last().copied(), Some(verdict), "{position} → {info}");
        }
    }

    #[test]
    fn unresolved_key_is_shown_before_the_list_of_passes_on_a_small_screen() {
        let (mut a, mut b) = pair();
        keyboard_check(&mut a, Layout::Full104, &[], &["Space"], &[]);
        keyboard_check(
            &mut b,
            Layout::Full104,
            &["Enter", "KeyA", "KeyB", "KeyC", "KeyD", "KeyE"],
            &[],
            &[],
        );
        let mut v = opened(&a);
        load(&mut v, tempfile::tempdir().unwrap().path(), &b);
        act(&mut v, Action::CompareTab(CompareTab::Checks));
        let info = v.reflow(760, 360).text();
        assert!(
            info.contains("Пробел") && info.contains("Не перепроверено"),
            "{info}"
        );
    }

    #[test]
    fn overview_links_partial_success_and_each_unchecked_failure_in_either_file_order() {
        let failed = keyboard_attempt(Layout::Full104, &[], &["Space"], &["F13"]);
        let partial = keyboard_attempt(Layout::Compact87, &["Enter"], &[], &[]);
        let passed = keyboard_attempt(Layout::Compact87, &["Space", "F13"], &[], &[]);
        for ordered in [true, false] {
            let (mut r, _) = pair();
            attempts(&mut r, &[failed.clone(), partial.clone()]);
            if ordered {
                r.checks.reverse();
            }
            let mut v = opened(&r);
            let scene = v.reflow(760, 360);
            let first = scene.text();
            assert!(
                first.contains("Попытка 2") && first.contains("Не всё перепроверено"),
                "{first}"
            );
            assert!(first.contains("Не перепроверено"), "{first}");
            let info = text(&mut v);
            for expected in ["Попытка 2", "Пробел", "Нет отклика", "F13", "Залипает"]
            {
                assert!(info.contains(expected), "{expected} → {info}");
            }
            assert_eq!(info.matches("Не перепроверено").count(), 2, "{info}");
            for (index, c) in r.checks.iter().enumerate() {
                let action = Action::Detail(Detail::Check(index));
                assert!(scene.find(action).is_some());
                assert!(act(&mut v, action).is_empty());
                let detail = text(&mut v);
                assert!(
                    detail.contains(&format!("Попытка {}", c.attempt)),
                    "{detail}"
                );
                act(&mut v, Action::Back);
            }
            assert_eq!(v.report(), Some(&r));

            attempts(&mut r, &[failed.clone(), passed.clone()]);
            if ordered {
                r.checks.reverse();
            }
            let info = text(&mut opened(&r));
            assert!(
                info.contains("Попытка 2") && info.contains("Работает · Результат изменился"),
                "{info}"
            );
            assert!(
                !info.contains("Не перепроверено") && !info.contains("Попытка 1"),
                "{info}"
            );
        }
    }

    #[test]
    fn overview_keeps_confirmed_positions_through_interruption_skip_or_observation() {
        let (mut r, _) = pair();
        let failed = keyboard_attempt(Layout::Full104, &[], &["Space"], &[]);
        let partial = keyboard_attempt(Layout::Full104, &["Enter"], &[], &[]);
        for (status, label) in [
            (CheckStatus::Interrupted, "Прервано"),
            (CheckStatus::Skipped, "Пропущено"),
            (CheckStatus::Observed, "Наблюдение"),
        ] {
            let mut retry = keyboard_attempt(Layout::Full104, &["Space"], &[], &[]);
            retry.status = status;
            attempts(&mut r, &[failed.clone(), partial.clone(), retry]);
            let info = text(&mut opened(&r));
            assert!(
                info.contains("Попытка 3") && info.contains(&format!("{label} · Ранее «Работает»")),
                "{info}"
            );
            assert!(
                info.contains("Пробел") && info.contains("Не перепроверено"),
                "{info}"
            );
        }
    }

    #[test]
    fn an_earlier_failure_stays_visible_after_a_successful_partial_check() {
        let (mut a, mut b) = pair();
        let other = keyboard_attempt(Layout::Compact87, &["Enter"], &[], &[]);
        let defect = keyboard_attempt(Layout::Full104, &[], &["Space"], &[]);
        attempts(&mut a, &[defect, other.clone()]);
        attempts(&mut b, &[other]);
        let mut v = opened(&a);
        load(&mut v, tempfile::tempdir().unwrap().path(), &b);
        act(&mut v, Action::CompareTab(CompareTab::Checks));
        let info = text(&mut v);
        assert!(
            info.contains("Пробел") && info.contains("Ранее · Нет отклика"),
            "{info}"
        );
        assert!(
            info.contains("Не перепроверено") && !info.contains("Исправлено"),
            "{info}"
        );
    }

    #[test]
    fn a_skipped_manual_retest_shows_earlier_evidence_only_from_its_own_location() {
        let (mut a, mut b) = pair();
        let check = |location: &str, status: CheckStatus| {
            let mut details = CheckDetails {
                location: Some(location.into()),
                ..Default::default()
            };
            if status != CheckStatus::Skipped {
                checks::manual::mark(
                    &mut details,
                    CheckId::PowerCharge,
                    "charging",
                    Some(status == CheckStatus::Passed),
                );
            }
            Check {
                id: CheckId::PowerCharge,
                device: None,
                attempt: 1,
                at_ms: 500,
                method: Method::Manual,
                status,
                details,
                note: String::new(),
            }
        };
        let left = check("Слева", CheckStatus::Failed);
        attempts(&mut a, std::slice::from_ref(&left));
        attempts(
            &mut b,
            &[
                left,
                check("Справа", CheckStatus::Passed),
                check("Слева", CheckStatus::Skipped),
            ],
        );
        let mut v = opened(&a);
        let overview = text(&mut opened(&b));
        assert!(
            overview.contains("Пропущено · Ранее «Не работает»"),
            "{overview}"
        );
        assert!(
            overview.contains("Справа") && overview.contains("Зарядка"),
            "{overview}"
        );
        load(&mut v, tempfile::tempdir().unwrap().path(), &b);
        act(&mut v, Action::CompareTab(CompareTab::Checks));
        let info = text(&mut v);
        assert!(info.contains("Пропущено · ранее «Не работает»"), "{info}");
        assert!(!info.contains("Исправлено"), "{info}");
    }

    #[test]
    fn skipped_repetition_keeps_the_last_confirmed_defective_key_visible() {
        let (mut a, mut b) = pair();
        keyboard_check(&mut a, Layout::Full104, &[], &["Space"], &[]);
        keyboard_check(&mut b, Layout::Full104, &["Enter"], &[], &[]);
        let mut skipped = a.checks[0].clone();
        skipped.attempt = 2;
        skipped.status = CheckStatus::Skipped;
        skipped.details = Default::default();
        a.checks.push(skipped);
        let mut v = opened(&a);
        load(&mut v, tempfile::tempdir().unwrap().path(), &b);
        act(&mut v, Action::CompareTab(CompareTab::Checks));
        let info = text(&mut v);
        assert!(
            info.contains("Пробел") && info.contains("Не перепроверено"),
            "{info}"
        );
        assert!(!info.contains("Исправлено"), "{info}");
    }

    #[test]
    fn mismatch_requires_explicit_review_and_keeps_raw_values_only() {
        let (a, mut b) = pair();
        b.machine.serial = Some("ANOTHER-1".into());
        let mut v = opened(&a);
        load(&mut v, tempfile::tempdir().unwrap().path(), &b);
        geometry(&mut v);
        assert!(v.reflow(890, 422).find(Action::ConfirmComparison).is_some());
        act(&mut v, Action::CompareTab(CompareTab::Graph));
        assert!(!v.reflow(890, 422).text().contains("96 °C"));
        assert!(act(&mut v, Action::ConfirmComparison).is_empty());
        act(&mut v, Action::CompareTab(CompareTab::Graph));
        let graph = text(&mut v);
        assert!(
            graph.contains("96 °C") && graph.contains("74 °C") && !graph.contains("−22"),
            "{graph}"
        );
    }

    #[test]
    fn separate_check_comparison_does_not_consume_a_revision_or_infer_disappearance() {
        let mut v = ViewState::new(LaunchMode::Inspect, now());
        act(&mut v, Action::Check(CheckId::KeyboardKeys));
        act(&mut v, Action::Skip);
        act(&mut v, Action::Tab(Tab::Overview));
        let original = v.report().unwrap().clone();
        let (a, _) = pair();
        load(&mut v, tempfile::tempdir().unwrap().path(), &a);
        assert_eq!(v.report(), Some(&original));
        act(&mut v, Action::ConfirmComparison);
        act(&mut v, Action::CompareTab(CompareTab::Devices));
        assert!(!text(&mut v).contains("Перестало определяться"));
        act(&mut v, Action::CompareTab(CompareTab::Checks));
        assert!(text(&mut v).contains("Клавиатура"));
        act(&mut v, Action::Back);
        assert_eq!(v.report(), Some(&original));
        act(&mut v, Action::Finish);
        assert!(v.reflow(760, 360).find(Action::Compare).is_some());
        assert_eq!(v.report().unwrap().revision, 1);
    }

    #[test]
    fn a_single_read_only_report_can_start_a_separate_linked_review_only_after_consent() {
        let (a, _) = pair();
        let mut v = opened(&a);
        assert!(v.reflow(890, 422).find(Action::RepeatProfile).is_some());
        assert!(act(&mut v, Action::RepeatProfile).is_empty());
        assert!(v.session().is_none());
        geometry(&mut v);
        let proposal = v.reflow(1080, 695).text();
        for hint in [
            "прав",
            "только в подписанной сборке",
            "полный опрос",
            "поиск мастерских",
            "предел",
            "нагрузк",
        ] {
            assert!(proposal.contains(hint), "{proposal}");
        }
        assert!(act(&mut v, Action::Back).is_empty());
        assert_eq!(v.report(), Some(&a));
        act(&mut v, Action::RepeatProfile);
        let effects = act(&mut v, Action::Apply);
        assert!(effects.iter().any(|e| matches!(e, Effect::RequestAccess)));
        assert!(effects.iter().any(|e| matches!(e, Effect::StartInventory)));
        assert!(
            !effects
                .iter()
                .any(|e| matches!(e, Effect::Launch(_) | Effect::CheckLoad(_)))
        );
        let r = v.report().unwrap();
        assert_ne!(r.report_id, a.report_id);
        assert_eq!(r.stage, Stage::After);
        assert_eq!(r.baseline, Some(key(&a)));
        assert!(r.order.is_none() && r.run.profile.is_none() && r.devices.is_empty());
        assert_eq!(v.page, Page::Charts);
        let scene = v.reflow(890, 422);
        assert!(scene.text().contains("4 с"), "{}", scene.text());
        assert!(scene.find(Action::Chart(ChartAction::ShowLive)).is_some());
        assert!(v.requested_profile(load::ALGORITHM).is_err());
    }
    #[test]
    fn selected_profile_asks_for_a_full_inspection_and_manual_rebinding() {
        let (mut a, b) = pair();
        a.run.profile.as_mut().unwrap().algorithm = load::ALGORITHM.into();
        a.collection.mode = CollectionMode::Selected;
        a.collection.auto_at_ms = None;
        a.collection
            .groups
            .values_mut()
            .for_each(|g| *g = GroupState::Partial);
        report::validate(&a).unwrap();
        let mut v = opened(&a);
        assert!(act(&mut v, Action::RepeatProfile).is_empty());
        let prompt = v.reflow(1140, 700).text();
        assert!(prompt.contains("отдельные проверки"), "{prompt}");
        let effects = act(&mut v, Action::Apply);
        assert!(effects.iter().any(|e| matches!(e, Effect::StartInventory)));
        assert!(
            !effects
                .iter()
                .any(|e| matches!(e, Effect::Launch(_) | Effect::CheckLoad(_)))
        );
        assert_eq!(v.report().unwrap().collection.mode, CollectionMode::Full);
        assert_eq!(v.report().unwrap().baseline, Some(key(&a)));
        assert!(mapped_request(&a, &b).is_err());
        assert!(v.requested_profile(load::ALGORITHM).is_err());
        assert!(v.reflow(1140, 700).text().contains("выберите"));
    }

    #[test]
    fn equal_placeholder_values_must_not_look_like_a_confirmed_serial() {
        let (mut a, mut b) = pair();
        a.machine.serial = Some("Default String".into());
        b.machine.serial = a.machine.serial.clone();
        let mut v = opened(&a);
        load(&mut v, tempfile::tempdir().unwrap().path(), &b);
        let review = text(&mut v);
        let (_, note) = review
            .split_once("Серийный номер\nDefault String\nDefault String\n")
            .unwrap();
        assert!(note.starts_with("Не подтверждён"), "{review}");
    }

    #[test]
    fn graph_details_round_the_mean_but_preserve_the_measured_peak() {
        let (mut a, b) = pair();
        a.samples[4].values[0] = Some(96.125);
        let mut v = opened(&a);
        load(&mut v, tempfile::tempdir().unwrap().path(), &b);
        act(&mut v, Action::CompareDetail(0));
        let detail = text(&mut v);
        for expected in ["Среднее 54,8 °C", "Среднее 52,3 °C", "Пик 96,125 °C"]
        {
            assert!(detail.contains(expected), "{expected} → {detail}");
        }
        assert_eq!(v.report(), Some(&a));
    }

    #[test]
    fn small_peaks_and_means_stay_distinct_from_zero_in_charts_and_details() {
        use telemetry::Metric::*;
        for (metric, left, right, current, peak, mean, delta) in [
            (
                GpuDedicatedUsed,
                2_097_152.,
                3_145_728.,
                "0,00195 ГиБ",
                "0,00293 ГиБ",
                "2097152 байт",
                "+9,766e-4 ГиБ",
            ),
            (
                GpuSharedUsed,
                0.,
                0.,
                "0,00 ГиБ",
                "0,00 ГиБ",
                "0 байт",
                "0 ГиБ",
            ),
            (
                GpuPower,
                0.02,
                0.033,
                "0,02 %",
                "0,033 %",
                "0,02 %",
                "+0,013 п. п.",
            ),
            (
                GpuMemoryFrequency,
                0.3,
                0.4,
                "0,3 МГц",
                "0,4 МГц",
                "0,3 МГц",
                "+0,1 МГц",
            ),
            (
                GpuFan,
                0.17,
                0.18,
                "0,17 об/мин",
                "0,18 об/мин",
                "0,17 об/мин",
                "+0,01 об/мин",
            ),
        ] {
            let (mut a, mut b) = pair();
            for (r, n) in [(&mut a, left), (&mut b, right)] {
                add_cards(r, "gpu0", "gpu1");
                r.channels.push(metric.channel(&id("gpu0")));
                for sample in &mut r.samples {
                    sample.values.push(Some(n));
                }
                report::validate(r).unwrap();
            }
            let mut v = opened(&a);
            act(&mut v, Action::Charts);
            act(&mut v, Action::Chart(ChartAction::Select(3)));
            let graph = v.reflow(760, 360).text();
            let (value, unit) = current.split_once(' ').unwrap();
            assert!(
                graph.contains(current) && graph.contains(&format!(", {unit}")),
                "{graph}"
            );
            for field in ["Мин.", "Среднее", "Пик"] {
                assert!(graph.contains(&format!("{field} {value}")), "{graph}");
            }

            act(&mut v, Action::Back);
            load(&mut v, tempfile::tempdir().unwrap().path(), &b);
            act(&mut v, Action::LastPage);
            let graph = v.reflow(760, 360).text();
            for expected in [
                format!("Пик {current}"),
                format!("Пик {peak}"),
                format!("Разница пиков   {delta}"),
            ] {
                assert!(graph.contains(&expected), "{expected} → {graph}");
            }
            act(&mut v, Action::CompareDetail(3));
            let detail = text(&mut v);
            assert!(detail.contains(&format!("Среднее {mean}")), "{detail}");
            if metric == GpuDedicatedUsed {
                for value in [
                    "Минимум 2097152 байт",
                    "Пик 3145728 байт",
                    "Среднее 3145728 байт",
                ] {
                    assert!(detail.contains(value), "{detail}");
                }
            }
            assert_eq!(v.report(), Some(&a));
        }
    }

    #[test]
    fn memory_details_round_only_the_fractional_part_of_the_mean_in_bytes() {
        let (mut a, mut b) = pair();
        for r in [&mut a, &mut b] {
            add_cards(r, "gpu0", "gpu1");
            r.channels
                .push(telemetry::Metric::GpuSharedUsed.channel(&id("gpu0")));
            for sample in &mut r.samples {
                sample.values.push(Some(8_589_934_592.));
            }
        }
        a.samples[2].values[3] = Some(8_589_934_593.);
        let mut v = opened(&a);
        load(&mut v, tempfile::tempdir().unwrap().path(), &b);
        act(&mut v, Action::CompareDetail(3));
        let detail = text(&mut v);
        for expected in [
            "Среднее 8589934592,1 байт",
            "Среднее 8589934592 байт",
            "Пик 8589934593 байт",
        ] {
            assert!(detail.contains(expected), "{detail}");
        }
        assert_eq!(v.report(), Some(&a));
    }

    #[test]
    fn comparison_clips_confirmed_throttling_to_the_profile_after_matching_events() {
        let (mut a, b) = pair();
        a.run.phases.insert(
            0,
            Phase {
                phase: PhaseKind::Observe,
                start_ms: 12_000,
                end_ms: Some(15_000),
            },
        );
        let event = |at_ms, kind: &str, target: &str, cause: Option<&str>| ReportEvent {
            at_ms,
            kind: kind.into(),
            target: Some(target.into()),
            cause: cause.map(Into::into),
            code: None,
            value: None,
        };
        let start = event(14_000, "throttle_start", "cpu_temp", Some("power_limit"));
        let end = event(17_000, "throttle_end", "cpu_temp", Some("power_limit"));
        let details = |events| {
            let mut r = a.clone();
            r.events = events;
            report::validate(&r).unwrap();
            let mut v = opened(&r);
            load(&mut v, tempfile::tempdir().unwrap().path(), &b);
            act(&mut v, Action::CompareDetail(0));
            let result = text(&mut v);
            assert_eq!(v.report(), Some(&r));
            result
        };
        for events in [
            vec![start.clone(), end.clone()],
            vec![end.clone(), start.clone()],
        ] {
            let text = details(events);
            assert!(
                text.contains("Ограничение с 00:00 по мощности") && text.contains("до 00:02"),
                "{text}"
            );
        }
        let late = ReportEvent {
            at_ms: 24_000,
            ..end.clone()
        };
        let text = details(vec![start.clone(), late]);
        assert!(text.contains("до 00:08"), "{text}");
        for unmatched in [
            vec![start.clone()],
            vec![
                start.clone(),
                ReportEvent {
                    at_ms: 14_500,
                    ..end.clone()
                },
            ],
            vec![
                start.clone(),
                event(17_000, "throttle_end", "cpu0", Some("power_limit")),
            ],
            vec![
                start.clone(),
                event(17_000, "throttle_end", "cpu_temp", Some("thermal")),
            ],
            vec![
                event(14_000, "throttle_start", "cpu_temp", None),
                event(17_000, "throttle_end", "cpu_temp", None),
            ],
        ] {
            let text = details(unmatched);
            assert!(!text.contains("Ограничение с"), "{text}");
        }
        let second = ReportEvent {
            at_ms: 16_000,
            ..start.clone()
        };
        let ambiguous = details(vec![start, second, end]);
        assert!(
            ambiguous.contains("длительность неизвестна") && !ambiguous.contains("до 00:02"),
            "{ambiguous}"
        );
    }

    #[test]
    fn charts_name_both_sources_and_locations_and_explain_early_stops() {
        let (mut a, mut b) = pair();
        add_cards(&mut a, "gpu0", "gpu1");
        add_cards(&mut b, "gpu0", "gpu1");
        b.channels[0].source = "lhm_wmi".into();
        b.run.profile.as_mut().unwrap().limits[0].source = LimitSource::Device;
        b.run.state = RunState::Protected;
        b.run.stop_reason = Some(StopReason::Temperature);
        b.run.stopped_at_ms = Some(31_000);
        let mut v = opened(&a);
        load(&mut v, tempfile::tempdir().unwrap().path(), &b);
        let graph = text(&mut v);
        for hint in [
            "WMI · LibreHardwareMonitor",
            "Учебный пример",
            "PCI 1:0:0",
            "PCI 2:0:0",
            "Защита",
        ] {
            assert!(graph.contains(hint), "{hint} → {graph}");
        }
        assert!(!graph.contains("−22"));
        act(&mut v, Action::FirstPage);
        let section = v.reflow(1140, 700);
        assert!(section.find(Action::CompareDetail(0)).is_some());
        act(&mut v, Action::CompareDetail(0));
        geometry(&mut v);
        let detail = text(&mut v);
        for hint in ["Минимум", "Среднее", "Пропуски", "99 °C"] {
            assert!(detail.contains(hint), "{hint} → {detail}");
        }
    }

    #[test]
    fn sensor_availability_belongs_to_the_individual_card() {
        let (mut a, mut b) = pair();
        add_cards(&mut a, "gpu0", "gpu1");
        add_cards(&mut b, "gpu1", "gpu0");
        field(
            &mut a,
            "gpu0",
            "gpu_temperature_available",
            Scalar::Flag(true),
        );
        field(
            &mut b,
            "gpu1",
            "gpu_temperature_available",
            Scalar::Flag(false),
        );
        let mut v = opened(&a);
        load(&mut v, tempfile::tempdir().unwrap().path(), &b);
        act(&mut v, Action::CompareTab(CompareTab::Devices));
        let info = text(&mut v);
        assert!(info.contains("Температура · PCI 1:0:0\nДа\nНет"), "{info}");
    }

    #[test]
    fn unpaired_and_verified_throttling_events_are_distinct() {
        let (mut a, mut b) = pair();
        let event = |at_ms, kind: &str| ReportEvent {
            at_ms,
            kind: kind.into(),
            target: Some("cpu_temp".into()),
            cause: Some("thermal".into()),
            code: None,
            value: None,
        };
        a.events.push(event(18_000, "throttle_start"));
        b.events.push(event(27_000, "throttle_start"));
        b.events.push(event(28_000, "throttle_end"));
        let mut v = opened(&a);
        load(&mut v, tempfile::tempdir().unwrap().path(), &b);
        act(&mut v, Action::CompareDetail(0));
        let text = text(&mut v);
        assert!(
            text.contains("длительность неизвестна") && text.contains("до 00:03"),
            "{text}"
        );
    }

    #[test]
    fn after_settings_on_a_finished_probe_open_the_actual_comparison() {
        let mut v = ViewState::new(LaunchMode::Inspect, now());
        act(&mut v, Action::Check(CheckId::KeyboardKeys));
        act(&mut v, Action::Skip);
        assert!(matches!(v.page, Page::Result(_)));
        act(&mut v, Action::Settings);
        act(&mut v, Action::Stage(Stage::After));
        act(&mut v, Action::Barcode(true));
        v.input = "001050".into();
        assert!(v.reflow(760, 360).find(Action::Compare).is_some());
        geometry(&mut v);
        load(&mut v, tempfile::tempdir().unwrap().path(), &pair().0);
        assert_eq!(v.page, Page::Comparison);
        assert_eq!(v.report().unwrap().stage, Stage::After);
        assert_eq!(
            v.report().unwrap().order,
            Some(Order::Barcode("001050".into()))
        );
        assert!(text(&mut v).contains("001050"));
    }

    fn active_repeat(dual: bool) -> (ViewState, Vec<DeviceId>) {
        let (mut a, _) = pair();
        a.run.power = Power::Battery;
        a.run.profile.as_mut().unwrap().algorithm = load::ALGORITHM.into();
        let mut ram = FoundDevice::new("memory:main", "memory", "ОЗУ");
        ram.set("capacity", "win32", Ok(Scalar::Unsigned(1 << 32)));
        if dual {
            let mut d = ram.device.clone();
            d.id = id("ram");
            a.devices.push(d);
            field(&mut a, "ram", "capacity", Scalar::Unsigned(1 << 32));
            let p = a.run.profile.as_mut().unwrap();
            p.requested.insert(0, Workload::Memory);
            p.started.push(Workload::Memory);
            p.targets.push(id("ram"));
            p.memory_bytes = 1 << 30;
        }
        let mut v = ViewState::new(LaunchMode::Inspect, now());
        act(&mut v, Action::Full);
        let mut cpu = FoundDevice::new("cpu:CPU0", "cpu", "Demo CPU");
        cpu.device.hardware_ids = a.devices[0].hardware_ids.clone();
        let s = v.session_mut().unwrap();
        let report_id = s.view().report_id;
        let mut system =
            inventory::ProbeResult::devices(Group::System, GroupState::Complete, vec![cpu.clone()]);
        if dual {
            system.devices.push(ram.clone());
        }
        system.system_field("serial", "wmi", inventory::text("DEMO-015"));
        system.system_field("model", "wmi", inventory::text("Orion N15"));
        s.merge_probe(s.poll(Group::System).unwrap(), system, |_| {})
            .unwrap();
        let mut targets = vec![s.device_id(&cpu.key).unwrap().clone()];
        if dual {
            targets.push(s.device_id(&ram.key).unwrap().clone());
        }
        load(&mut v, tempfile::tempdir().unwrap().path(), &a);
        act(&mut v, Action::ConfirmComparison);
        assert!(act(&mut v, Action::RepeatProfile).is_empty());
        assert_eq!(v.panel, Some(Panel::RepeatProfile));
        assert!(act(&mut v, Action::Apply).is_empty());
        assert_eq!(v.report().unwrap().report_id, report_id);
        assert_eq!(v.report().unwrap().baseline, Some(key(&a)));
        let mut frame = ChartFrame {
            report_id,
            at_ms: 0,
            power: Power::Ac,
            groups: vec![SensorGroup::new(
                cpu,
                vec![telemetry::Metric::CpuUsage.display(30.)],
            )],
        };
        if dual {
            frame.groups.push(SensorGroup::new(
                ram,
                vec![telemetry::Metric::MemoryUsage.display(50.)],
            ));
        }
        assert!(reduce(&mut v, UiEvent::Readings(frame)).is_empty());
        (v, targets)
    }

    #[test]
    fn a_reordered_workload_uses_every_current_target() {
        let (v, targets) = active_repeat(true);
        let request = v.requested_profile(load::ALGORITHM).unwrap();
        assert_eq!(request.targets, targets);
        assert_eq!(request.requested, vec![Workload::Memory, Workload::Cpu]);
    }

    #[test]
    fn repeat_in_an_active_inspection_uses_current_targets_and_rechecks_local_admission() {
        let (mut v, targets) = active_repeat(false);
        let request = v.requested_profile(load::ALGORITHM).unwrap();
        assert_eq!(request.targets, targets);
        assert_eq!(request.load_s, 4);
        let scene = v.reflow(1366, 700);
        let review = scene
            .buttons
            .iter()
            .find(|b| b.enabled && matches!(b.action, Action::Chart(ChartAction::Review(_))))
            .unwrap();
        assert!(act(&mut v, review.action).is_empty());
        let scene = v.reflow(1366, 700);
        assert!(scene.text().contains("Нагрузка 4 с"), "{}", scene.text());
        assert!(scene.text().contains("Сверить условия"), "{}", scene.text());
        assert!(!scene.text().contains("Запустить"), "{}", scene.text());
        assert!(
            scene.text().contains("Питание изменилось"),
            "{}",
            scene.text()
        );
        let confirm = scene
            .buttons
            .iter()
            .find(|b| b.enabled && matches!(b.action, Action::Chart(ChartAction::Confirm(_))))
            .unwrap();
        let Some(Effect::CheckLoad(plan)) = act(&mut v, confirm.action).pop() else {
            panic!()
        };
        assert_eq!(plan.request, request);
        let empty = CheckedLoad {
            generation: 0,
            power: Power::Ac,
            adapters: vec![],
            samples: vec![],
            evidence: vec![],
            controls: None,
        };
        assert!(reduce(&mut v, UiEvent::LoadChecked(plan.token, Ok(empty))).is_empty());
        assert!(v.error.is_some());
        assert_eq!(v.report().unwrap().run.mode, RunMode::None);
    }
}

#[test]
fn no_order_does_not_make_previous_target_ids_valid_or_prevent_local_rebinding() {
    let (a, mut b) = pair();
    b.order = None;
    let new_id = id("new_cpu");
    b.devices[0].id = new_id.clone();
    b.channels[0].device = new_id.clone();
    b.run.profile.as_mut().unwrap().targets = vec![new_id.clone()];
    let request = mapped_request(&a, &b).unwrap();
    assert_eq!(request.targets, vec![new_id]);
    b.order = Some(Order::Number("999".into()));
    assert!(mapped_request(&a, &b).is_err());
    b.order = a.order.clone();
    b.collection.mode = CollectionMode::Selected;
    assert!(mapped_request(&a, &b).is_err());
}
