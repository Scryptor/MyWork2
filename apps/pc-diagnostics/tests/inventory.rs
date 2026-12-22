use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use pcd::{inventory::*, *};
#[allow(dead_code)]
mod support;
use support::*;

fn machine() -> Session {
    Session::start(ID, at(0), CollectionMode::Full)
}
fn result(group: Group, rows: Vec<FoundDevice>) -> ProbeResult {
    ProbeResult::devices(group, GroupState::Complete, rows)
}
fn camera(instance: &str) -> FoundDevice {
    FoundDevice::new(instance, "camera", "Камера")
}
fn finish_others(session: &mut Session, last: Group) {
    for group in Group::ALL {
        if group != last
            && let Some(poll) = session.poll(group)
        {
            session
                .merge_probe(poll, result(group, vec![]), |_| {})
                .unwrap();
        }
    }
}

fn driver(inf: &str) -> Driver {
    Driver {
        inf: Some(inf.into()),
        provider: Some("Пример".into()),
        version: Some("1.2.3.4".into()),
        date: None,
        signer: None,
        installed_at: None,
        basic_display: None,
        signature: Signature::Signed,
    }
}

#[test]
fn device_without_bound_driver_remains_visible() {
    let mut old = camera("usb-old");
    old.device.problem_code = Some(45);
    let mut unknown = FoundDevice::new("unknown", "unknown", "Неизвестное устройство");
    unknown.device.problem_code = Some(28);
    unknown.device.local_packages.push(driver("demo.inf"));
    let mut rows = vec![old, unknown, camera("usb-new")];
    attach_drivers(
        &mut rows,
        vec![
            (DeviceKey::new("USB-new"), driver("running.inf")),
            (DeviceKey::new("USB-old"), driver("old.inf")),
        ],
    );
    let inventory = combine(vec![result(Group::Pnp, rows)]);
    assert_eq!(inventory.devices.len(), 3);
    assert_eq!(inventory.devices[0].present, Some(false));
    assert_eq!(
        classify_device(&inventory.devices[0]),
        DeviceFinding::Disconnected
    );
    assert_eq!(
        classify_device(&inventory.devices[1]),
        DeviceFinding::NoDriver
    );
    assert!(inventory.devices[1].driver.is_none());
    assert_eq!(inventory.devices[1].local_packages.len(), 1);
    assert_eq!(
        inventory.devices[2].driver.as_ref().unwrap().inf.as_deref(),
        Some("running.inf")
    );
    assert_eq!(
        inventory
            .devices
            .iter()
            .filter(|d| classify_device(d).current_problem())
            .count(),
        1
    );
}

#[test]
fn device_manager_codes_and_unreadable_driver_are_distinct() {
    use DeviceFinding::*;
    let mut data = camera("usb-1");
    assert_eq!(classify_device(&data.device), Unverified);
    for (code, finding) in [
        (10, StartFailed),
        (14, RestartRequired),
        (22, Disabled),
        (28, NoDriver),
        (43, ReportedFailure),
        (45, Disconnected),
        (52, SignatureUnverified),
        (1024, UnknownCode(1024)),
    ] {
        data.device.problem_code = Some(code);
        assert_eq!(classify_device(&data.device), finding);
    }
    data.device.problem_code = None;
    data.device.driver = Some(driver("keyboard.inf"));
    assert_eq!(classify_device(&data.device), DriverBound);
    data.device.kind = "gpu".into();
    data.device.driver.as_mut().unwrap().basic_display = Some(true);
    assert_eq!(classify_device(&data.device), BasicDisplay);
}

#[test]
fn complete_inspection_merges_fields_and_preserves_partial_snapshot() {
    let mut session = machine();
    let mut system = result(Group::System, vec![]);
    system
        .system
        .push(field("system", "model", "wmi", text("Орбита 7")));
    system.system.push(field(
        "system",
        "serial",
        "wmi",
        firmware("To Be Filled By O.E.M."),
    ));
    system.system.push(field(
        "system",
        "disk_protection",
        "wmi",
        Err(MissingReason::Denied),
    ));
    session
        .merge_probe(session.poll(Group::System).unwrap(), system, |_| {})
        .unwrap();
    let first = session.snapshot(at(500));
    assert_eq!(first.machine.model.as_deref(), Some("Орбита 7"));
    assert_eq!(first.machine.serial, None);
    assert_eq!(
        first
            .inventory
            .iter()
            .find(|e| e.key == "disk_protection")
            .unwrap()
            .reason,
        Some(MissingReason::Denied)
    );
    assert_eq!(first.collection.auto_at_ms, None);
    report::validate(&first).unwrap();
    let mut disk = FoundDevice::new(r"SCSI\DEMO\HIDDEN", "disk", "Диск");
    disk.set("capacity", "wmi", Ok(Scalar::Unsigned(512_000)));
    disk.set("temperature", "storage", Err(MissingReason::Unsupported));
    session
        .merge_probe(
            session.poll(Group::Storage).unwrap(),
            result(Group::Storage, vec![disk]),
            |_| {},
        )
        .unwrap();
    let mut disk_pnp = FoundDevice::new(r"SCSI\DEMO\HIDDEN", "disk", "Диск");
    disk_pnp.device.driver = Some(driver("disk.inf"));
    disk_pnp.device.hardware_ids = vec![
        r"SCSI\DEMO".into(),
        r"SCSI\DEMO\HIDDEN".into(),
        "02:00:00:00:00:01".into(),
    ];
    session
        .merge_probe(
            session.poll(Group::Pnp).unwrap(),
            result(Group::Pnp, vec![disk_pnp]),
            |_| {},
        )
        .unwrap();
    let late = session.poll(Group::Power).unwrap();
    finish_others(&mut session, Group::Power);
    let ready = session.snapshot(at(15_000));
    let (kind, auto) = session.take_milestone().unwrap();
    assert_eq!(kind, Milestone::InventoryReady);
    assert!(Arc::ptr_eq(&ready, &auto));
    assert_eq!(ready.collection.auto_at_ms, Some(15_000));
    assert_eq!(ready.collection.groups[&Group::Power], GroupState::Timeout);
    assert_eq!(ready.devices.len(), 1);
    assert_eq!(ready.devices[0].hardware_ids, [r"SCSI\DEMO"]);
    assert!(ready.devices[0].driver.is_some());
    let temp = ready
        .inventory
        .iter()
        .find(|e| e.key == "temperature")
        .unwrap();
    assert_eq!(temp.scope, ready.devices[0].id.as_str());
    assert_eq!(temp.value, None);
    assert_eq!(temp.reason, Some(MissingReason::Unsupported));
    assert!(!serde_json::to_string(&*ready).unwrap().contains("HIDDEN"));
    let bytes = report::encode(&ready).unwrap();
    assert_eq!(report::decode(std::io::Cursor::new(bytes)).unwrap(), *ready);
    assert!(first.devices.is_empty());
    session.apply(Event::Refresh(Group::Power)).unwrap();
    session
        .merge_probe(
            late,
            result(Group::Power, vec![camera("stale")]),
            |_| panic!(),
        )
        .unwrap();
    assert_eq!(session.view().devices.len(), 1);
    let repeat = session.poll(Group::Power).unwrap();
    session
        .merge_probe(repeat, result(Group::Power, vec![]), |_| {})
        .unwrap();
    assert!(session.take_milestone().is_none());
    let mut second = Session::start(Uuid::new_v4(), at(0), CollectionMode::Full);
    second
        .merge_probe(
            late,
            result(Group::Power, vec![camera("foreign")]),
            |_| panic!(),
        )
        .unwrap();
    assert!(second.view().devices.is_empty());
    second.apply(Event::Complete).unwrap();
    second
        .merge_probe(
            repeat,
            result(Group::Power, vec![camera("late")]),
            |_| panic!(),
        )
        .unwrap();
    assert!(second.view().devices.is_empty());
    assert_eq!(
        second.take_milestone().unwrap().0,
        Milestone::InspectionCompleted
    );
    assert!(second.take_milestone().is_none());
}

#[test]
fn camera_loss_interrupts_attempt_without_stopping_an_unrelated_load() {
    let mut session = machine();
    session
        .merge_probe(
            session.poll(Group::Pnp).unwrap(),
            result(Group::Pnp, vec![camera("first")]),
            |_| {},
        )
        .unwrap();
    finish_others(&mut session, Group::Pnp);
    let first = session.take_milestone().unwrap().1;
    let id = first.devices[0].id.clone();
    session
        .apply(check(
            CheckId::CameraPreview,
            Some(&id),
            CheckStatus::Failed,
        ))
        .unwrap();
    session
        .apply(check(
            CheckId::CameraPreview,
            Some(&id),
            CheckStatus::Running,
        ))
        .unwrap();
    let start = stress(&mut session);
    session.apply(start).unwrap();
    session.apply(Event::Tick(at(1200))).unwrap();
    session.apply(Event::Refresh(Group::Pnp)).unwrap();
    let mut removed = vec![];
    session
        .merge_probe(
            session.poll(Group::Pnp).unwrap(),
            result(Group::Pnp, vec![camera("other")]),
            |id| removed.push(id.clone()),
        )
        .unwrap();
    assert_eq!(removed, std::slice::from_ref(&id));
    let report = session.snapshot(at(1200));
    assert_eq!(report.checks[0].status, CheckStatus::Failed);
    assert_eq!(report.checks[1].status, CheckStatus::Interrupted);
    assert_eq!(
        report.checks[1].details.reason,
        Some(CheckReason::DeviceLost)
    );
    assert_eq!(report.checks[1].at_ms, 1200);
    assert_eq!(report.run.state, RunState::Running);
    assert_eq!(report.devices[0].present, Some(false));
    assert_eq!(
        report
            .events
            .iter()
            .filter(|e| e.kind == "device_removed")
            .count(),
        1
    );
    assert_eq!(
        report
            .events
            .iter()
            .filter(|e| e.kind == "device_added")
            .count(),
        1
    );
    assert!(first.events.is_empty());
    report::validate(&report).unwrap();
}

#[test]
fn loss_of_required_device_stops_the_whole_run_and_notifies_protection() {
    let mut session = machine();
    let cpu = FoundDevice::new("chip", "cpu", "Процессор");
    session
        .merge_probe(
            session.poll(Group::Pnp).unwrap(),
            result(Group::Pnp, vec![cpu]),
            |_| {},
        )
        .unwrap();
    finish_others(&mut session, Group::Pnp);
    let initial = session.take_milestone().unwrap().1;
    let id = initial.devices[0].id.clone();
    let mut profile = ProfileRequest {
        algorithm: "demo-1".into(),
        requested: vec![Workload::Cpu],
        targets: vec![id.clone()],
        idle_s: 0,
        load_s: 600,
        cooldown_s: 180,
    }
    .into_profile();
    profile.started.push(Workload::Cpu);
    profile.threads = 2;
    profile.limits.push(Limit {
        channel: "cpu_temp".into(),
        max_degc: 88.0,
        source: LimitSource::Simulator,
        rule: "demo-cpu-1".into(),
    });
    session
        .apply(Event::RunStarted {
            profile: Some(profile),
            power: Power::Ac,
            channels: vec![Channel {
                id: "cpu_temp".into(),
                device: id.clone(),
                metric: "package_temperature".into(),
                unit: Unit::DegC,
                source: "demo".into(),
            }],
        })
        .unwrap();
    session.apply(Event::Tick(at(1000))).unwrap();
    session.apply(Event::Refresh(Group::Pnp)).unwrap();
    let mut removed = vec![];
    session
        .merge_probe(
            session.poll(Group::Pnp).unwrap(),
            result(Group::Pnp, vec![]),
            |id| removed.push(id.clone()),
        )
        .unwrap();
    assert_eq!(removed, [id]);
    let (kind, report) = session.take_milestone().unwrap();
    assert_eq!(kind, Milestone::RunEnded);
    assert_eq!(report.run.stop_reason, Some(StopReason::DeviceLost));
    assert_eq!(report.run.stopped_at_ms, Some(1000));
    assert_eq!(report.state, State::Running);
    report::validate(&report).unwrap();
}

#[test]
fn pnp_notifications_during_an_active_rescan_queue_one_more_scan() {
    let mut session = machine();
    finish_others(&mut session, Group::Pnp);
    session
        .merge_probe(
            session.poll(Group::Pnp).unwrap(),
            result(Group::Pnp, vec![]),
            |_| {},
        )
        .unwrap();
    session.take_milestone().unwrap();
    session.apply(Event::Refresh(Group::Pnp)).unwrap();
    let current = session.poll(Group::Pnp).unwrap();
    for _ in 0..3 {
        session.apply(Event::Refresh(Group::Pnp)).unwrap();
    }
    session
        .merge_probe(current, result(Group::Pnp, vec![camera("usb-1")]), |_| {})
        .unwrap();
    let again = session.poll(Group::Pnp).unwrap();
    assert!(again.generation > current.generation);
    session
        .merge_probe(
            again,
            result(Group::Pnp, vec![camera("usb-1"), camera("usb-2")]),
            |_| {},
        )
        .unwrap();
    assert!(session.poll(Group::Pnp).is_none());
    assert_eq!(session.view().devices.len(), 2);
    assert!(session.take_milestone().is_none());
}

#[test]
fn seven_bounded_probes_run_concurrently_only_for_full_inspection() {
    let mut session = Session::start(ID, at(0), CollectionMode::Selected);
    let mut collector = Collector::default();
    let (tx, rx) = mpsc::channel();
    let gates: Vec<_> = Group::ALL
        .into_iter()
        .map(|group| {
            let (go, wait) = mpsc::channel();
            let wait = std::sync::Mutex::new(wait);
            let tx = tx.clone();
            collector.set(group, move |deadline: Instant| {
                tx.send((group, deadline.saturating_duration_since(Instant::now())))
                    .unwrap();
                let _ = wait.lock().unwrap().recv_timeout(Duration::from_secs(3));
                result(group, vec![])
            });
            go
        })
        .collect();
    collector.update(&mut session, at(0), |_| {}).unwrap();
    assert!(rx.try_recv().is_err());
    session.apply(Event::BeginFullInspection).unwrap();
    collector.update(&mut session, at(1), |_| {}).unwrap();
    let received: BTreeSet<_> = (0..7)
        .map(|_| {
            let (group, time) = rx.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(time > Duration::from_secs(10) && time <= Duration::from_secs(15));
            group
        })
        .collect();
    assert_eq!(received.len(), 7);
    for gate in gates {
        gate.send(()).unwrap();
    }
    let until = Instant::now() + Duration::from_secs(3);
    while session.view().collection.auto_at_ms.is_none() {
        collector.update(&mut session, at(2), |_| {}).unwrap();
        assert!(Instant::now() < until);
        std::thread::yield_now();
    }
    assert_eq!(
        session.take_milestone().unwrap().0,
        Milestone::InventoryReady
    );
    assert!(session.take_milestone().is_none());
}

use std::collections::BTreeSet;

#[test]
fn over_limit_devices_report_partial_and_keep_the_previous_row() {
    let mut session = machine();
    session
        .merge_probe(
            session.poll(Group::Pnp).unwrap(),
            result(Group::Pnp, vec![camera("first")]),
            |_| {},
        )
        .unwrap();
    finish_others(&mut session, Group::Pnp);
    let initial = session.take_milestone().unwrap().1;
    session.apply(Event::Refresh(Group::Pnp)).unwrap();
    let rows = (0..2050).map(|i| camera(&format!("new-{i}"))).collect();
    let changes = session
        .merge_probe(
            session.poll(Group::Pnp).unwrap(),
            result(Group::Pnp, rows),
            |_| panic!(),
        )
        .unwrap();
    assert!(changes.contains(&DeviceChange::Limit(InventoryLimit::Devices)));
    let data = session.snapshot(at(100));
    assert_eq!(data.collection.groups[&Group::Pnp], GroupState::Partial);
    assert_eq!(data.devices[0], initial.devices[0]);
    assert!(data.devices.len() <= 2048);
    report::validate(&data).unwrap();
}

#[test]
fn oversized_identifiers_do_not_break_export_or_simulate_removal() {
    let mut session = machine();
    let rows = (0..900)
        .map(|i| {
            let mut row = camera(&format!("camera-{i}"));
            row.device.hardware_ids = (0..15)
                .map(|n| format!("USB\\VID_0123&PID_4321&{}_{n}", "x".repeat(470)))
                .collect();
            row
        })
        .collect();
    let changes = session
        .merge_probe(
            session.poll(Group::Pnp).unwrap(),
            result(Group::Pnp, rows),
            |_| panic!(),
        )
        .unwrap();
    let data = session.snapshot(at(100));
    assert!(changes.contains(&DeviceChange::Limit(InventoryLimit::ReportBytes)));
    assert_eq!(data.collection.groups[&Group::Pnp], GroupState::Partial);
    assert!(!data.devices.is_empty());
    report::validate(&data).unwrap();
}

#[test]
fn no_paths_owner_names_network_addresses_or_free_form_errors_in_export() {
    let mut session = machine();
    let mut audio = FoundDevice::new(
        r"BTHENUM\DEV_F00000000001\private",
        "headphones",
        "Гарнитура владельца",
    );
    audio.device.hardware_ids = vec![r"BTHENUM\DEV_F00000000001".into(), r"BTHENUM\DEMO".into()];
    audio.device.service = Some("driver-192.0.2.1".into());
    audio.device.driver = Some(driver(r"Z:\folder\private.inf"));
    audio.set("model", "wmi", text("name/Users/demo"));
    session
        .merge_probe(
            session.poll(Group::Pnp).unwrap(),
            result(Group::Pnp, vec![audio]),
            |_| {},
        )
        .unwrap();
    let snapshot = session.snapshot(at(1));
    let json = serde_json::to_string(&*snapshot).unwrap();
    for prohibited in [
        "владельца",
        "F00000000001",
        "private",
        "192.0.2.1",
        "/Users",
    ] {
        assert!(!json.contains(prohibited), "{prohibited}");
    }
    report::validate(&snapshot).unwrap();
}

fn get<'a>(row: &'a FoundDevice, key: &str) -> &'a InventoryEntry {
    row.fields.iter().find(|f| f.key == key).unwrap()
}

#[test]
fn battery_wear_uses_comparable_capacity_and_preserves_anomalies() {
    for (design, full, relative, expected, anomaly) in [
        (60_000, 48_000, false, Ok(20.), false),
        (60, 48, true, Ok(20.), false),
        (u32::MAX, 48_000, false, Err(MissingReason::Absent), false),
        (0, 48_000, false, Err(MissingReason::Error), true),
        (60_000, 64_000, false, Err(MissingReason::Error), true),
    ] {
        let mut row = FoundDevice::new("battery1", "battery", "Батарея");
        battery_fields(
            &mut row,
            Ok(BatteryInfo {
                design,
                full,
                cycles: 22,
                relative,
            }),
            Ok(BatteryStatus {
                remaining: full / 2,
                voltage: 12100,
                rate: -4500,
                charging: false,
                discharging: true,
            }),
        );
        let wear = get(&row, "wear_percent");
        assert_eq!(
            wear.value
                .clone()
                .ok_or(wear.reason.unwrap_or(MissingReason::Error)),
            expected.map(Scalar::Number)
        );
        assert_eq!(
            get(&row, "capacity_anomaly").value,
            Some(Scalar::Flag(anomaly))
        );
        assert_eq!(get(&row, "charge_percent").value, Some(Scalar::Number(50.)));
        assert_eq!(
            get(&row, "direction").value,
            Some(Scalar::Text("discharging".into()))
        );
        if relative {
            assert_eq!(get(&row, "power").reason, Some(MissingReason::Unsupported));
            assert_eq!(get(&row, "full_capacity").value, None);
        } else {
            assert_eq!(get(&row, "power").value, Some(Scalar::Unsigned(4500)));
            assert_eq!(
                get(&row, "full_capacity").value,
                Some(Scalar::Unsigned(full.into()))
            );
        }
    }
}

#[test]
fn unavailable_battery_and_unreported_cycles_are_not_zero_measurements() {
    let mut row = FoundDevice::new("battery1", "battery", "Батарея");
    battery_fields(
        &mut row,
        Ok(BatteryInfo {
            design: 60000,
            full: 48000,
            cycles: 0,
            relative: false,
        }),
        Err(MissingReason::Denied),
    );
    assert_eq!(get(&row, "cycles").reason, Some(MissingReason::Absent));
    assert_eq!(get(&row, "voltage").reason, Some(MissingReason::Denied));
    assert_eq!(get(&row, "direction").reason, Some(MissingReason::Denied));
    assert_eq!(
        get(&row, "charge_percent").reason,
        Some(MissingReason::Denied)
    );
    assert_eq!(get(&row, "power").reason, Some(MissingReason::Denied));
}

#[test]
fn disk_health_validates_sentinels_and_smart_log_bounds() {
    let mut row = FoundDevice::new("disk1", "disk", "Накопитель");
    let mut log = [0u8; 512];
    log[0] = 4;
    log[1..3].copy_from_slice(&303u16.to_le_bytes());
    log[5] = 12;
    log[48] = 2;
    log[128] = 33;
    log[144] = 3;
    log[160] = 9;
    assert!(!nvme_fields(&mut row, &log[..200]));
    assert!(row.fields.is_empty());
    assert!(nvme_fields(&mut row, &log));
    assert_eq!(get(&row, "critical_flags").value, Some(Scalar::Unsigned(4)));
    assert_eq!(
        get(&row, "temperature").value,
        Some(Scalar::Number(303.0 - 273.15))
    );
    assert_eq!(get(&row, "wear_percent").value, Some(Scalar::Unsigned(12)));
    assert_eq!(
        get(&row, "bytes_written").value,
        Some(Scalar::Unsigned(1_024_000))
    );
    assert_eq!(
        get(&row, "power_on_hours").value,
        Some(Scalar::Unsigned(33))
    );
    assert_eq!(
        get(&row, "unsafe_shutdowns").value,
        Some(Scalar::Unsigned(3))
    );
    assert_eq!(get(&row, "media_errors").value, Some(Scalar::Unsigned(9)));
    assert_eq!(storage_temperature(i16::MIN), Err(MissingReason::Absent));
    assert_eq!(storage_temperature(0), Ok(Scalar::Unsigned(0)));
    row.fields.clear();
    log[1..3].fill(0);
    log[5] = 105;
    log[57] = 1;
    nvme_fields(&mut row, &log);
    assert_eq!(get(&row, "temperature").reason, Some(MissingReason::Absent));
    assert_eq!(
        get(&row, "bytes_written").reason,
        Some(MissingReason::Error)
    );
    assert_eq!(get(&row, "wear_percent").value, Some(Scalar::Unsigned(105)));
}

#[test]
fn stability_history_uses_exact_seven_day_window_and_no_raw_messages() {
    use chrono::TimeDelta;
    let start = at(0).utc;
    let mut events = vec![
        (
            "Microsoft-Windows-WHEA-Logger",
            18,
            start - TimeDelta::days(7),
        ),
        (
            "Microsoft-Windows-WHEA-Logger",
            18,
            start - TimeDelta::days(8),
        ),
        (
            "Microsoft-Windows-WHEA-Logger",
            18,
            start - TimeDelta::seconds(1),
        ),
        ("Microsoft-Windows-WHEA-Logger", 18, start),
        ("Microsoft-Windows-Kernel-Power", 41, at(10).utc),
        ("Display", 4101, at(50).utc),
        ("Disk", 7, at(100).utc),
        ("Disk", 7, at(101).utc),
        ("Unrelated", 41, at(1).utc),
    ];
    let mut session = machine();
    let data = stability_history(start, at(100).utc, events.drain(..));
    assert_eq!(data.history.len(), 5);
    let prior = data
        .history
        .iter()
        .find(|e| e.period == Period::Prior)
        .unwrap();
    assert_eq!(prior.count, 2);
    assert_eq!(prior.last_at, start - TimeDelta::seconds(1));
    assert_eq!(
        data.history
            .iter()
            .find(|e| e.kind == HistoryKind::Disk)
            .unwrap()
            .count,
        1
    );
    session.apply(Event::Tick(at(100))).unwrap();
    session
        .merge_probe(session.poll(Group::Events).unwrap(), data, |_| {})
        .unwrap();
    let snapshot = session.snapshot(at(100));
    assert_eq!(
        report::decode(std::io::Cursor::new(report::encode(&snapshot).unwrap())).unwrap(),
        *snapshot
    );
}

#[test]
fn windows_time_and_class_conversion_are_checked_before_publication() {
    assert_eq!(
        cim_datetime("20261222121500.000000+120")
            .unwrap()
            .to_rfc3339(),
        "2026-12-22T10:15:00+00:00"
    );
    assert!(cim_datetime("20261222121500.000000+***").is_none());
    assert!(cim_datetime("о20261222121500.000000+000").is_none());
    assert_eq!(file_time(116444736000000000).unwrap().timestamp(), 0);
    assert!(file_time(0).is_none());
    assert!(file_time(u64::MAX).is_none());
    assert_eq!(device_kind("Display"), "gpu");
    assert_eq!(device_kind("Image"), "other");
    assert_eq!(device_kind("Camera"), "camera");
    assert_eq!(device_kind("Unknown"), "unknown");
    assert_ne!(device_kind("Processor"), "cpu");
    assert_eq!(
        map_property::<u64>(Err(telemetry::ReadingStatus::Denied)),
        Err(MissingReason::Denied)
    );
    assert_eq!(map_property::<u64>(Ok(None)), Err(MissingReason::Absent));
    assert_eq!(map_property::<u64>(Ok(Some(0))), Ok(0));
}

#[test]
fn sensor_access_and_current_network_roundtrip_as_distinct_fields() {
    let mut session = machine();
    let mut sensors = result(Group::Sensors, vec![]);
    sensors.system_field(
        "cpu_temperature_available",
        "wmi",
        Err(MissingReason::Denied),
    );
    sensors.system_field(
        "gpu_temperature_available",
        "win32",
        Ok(Scalar::Flag(false)),
    );
    sensors.system_field("memory_status_available", "win32", Ok(Scalar::Flag(true)));
    session
        .merge_probe(session.poll(Group::Sensors).unwrap(), sensors, |_| {})
        .unwrap();
    let mut ethernet = FoundDevice::new("NET-1", "ethernet", "Ethernet");
    ethernet.set("connected", "wmi", Ok(Scalar::Flag(true)));
    ethernet.set("speed", "wmi", Ok(Scalar::Number(1000.)));
    let network = ProbeResult::devices(Group::Network, GroupState::Partial, vec![ethernet]);
    session
        .merge_probe(session.poll(Group::Network).unwrap(), network, |_| {})
        .unwrap();
    finish_others(&mut session, Group::Pnp);
    session
        .merge_probe(
            session.poll(Group::Pnp).unwrap(),
            result(
                Group::Pnp,
                vec![FoundDevice::new("NET-1", "network", "Адаптер")],
            ),
            |_| {},
        )
        .unwrap();
    let snapshot = session.snapshot(at(50));
    assert_eq!(snapshot.inventory.len(), 5);
    assert_eq!(snapshot.devices[0].kind, "ethernet");
    assert_eq!(
        snapshot.collection.groups[&Group::Network],
        GroupState::Partial
    );
    assert_eq!(
        report::decode(std::io::Cursor::new(report::encode(&snapshot).unwrap())).unwrap(),
        *snapshot
    );
}

#[test]
fn positive_storage_temperature_and_network_refinement_roundtrip() {
    let mut session = machine();
    session
        .merge_probe(
            session.poll(Group::Pnp).unwrap(),
            result(
                Group::Pnp,
                vec![FoundDevice::new("NET-2", "network", "Адаптер")],
            ),
            |_| {},
        )
        .unwrap();
    let mut wifi = FoundDevice::new("NET-2", "wifi", "Wi-Fi");
    wifi.set("connected", "wmi", Ok(Scalar::Flag(false)));
    session
        .merge_probe(
            session.poll(Group::Network).unwrap(),
            ProbeResult::devices(Group::Network, GroupState::Partial, vec![wifi]),
            |_| {},
        )
        .unwrap();
    let mut row = FoundDevice::new("d1", "disk", "Диск");
    row.set("temperature", "storage", storage_temperature(32));
    session
        .merge_probe(
            session.poll(Group::Storage).unwrap(),
            result(Group::Storage, vec![row]),
            |_| {},
        )
        .unwrap();
    let report = session.snapshot(at(100));
    let decoded = report::decode(std::io::Cursor::new(report::encode(&report).unwrap())).unwrap();
    assert_eq!(decoded.inventory, report.inventory);
    assert_eq!(decoded.devices[0].kind, "wifi");
}

#[test]
fn nvme_endurance_is_an_estimate_and_zero_unreported_writes_are_not_a_measurement() {
    for endurance in [0u8, 100, 101, 254, 255] {
        let mut row = FoundDevice::new("disk1", "disk", "Накопитель");
        let mut log = [0u8; 512];
        log[5] = endurance;
        nvme_fields(&mut row, &log);
        assert_eq!(
            get(&row, "wear_percent").value,
            Some(Scalar::Unsigned(endurance.into()))
        );
        assert_eq!(
            get(&row, "bytes_written").reason,
            Some(MissingReason::Absent)
        );
        assert_eq!(get(&row, "media_errors").value, Some(Scalar::Unsigned(0)));
        let mut session = machine();
        session
            .merge_probe(
                session.poll(Group::Storage).unwrap(),
                result(Group::Storage, vec![row]),
                |_| {},
            )
            .unwrap();
        let data = session.snapshot(at(100));
        assert_eq!(
            report::decode(std::io::Cursor::new(report::encode(&data).unwrap())).unwrap(),
            *data
        );
    }
    for (scope, source, number) in [
        ("disk", "nvme", 256),
        ("battery", "battery", 101),
        ("disk", "wmi", 101),
    ] {
        assert_eq!(
            field(scope, "wear_percent", source, Ok(Scalar::Unsigned(number))).reason,
            Some(MissingReason::Error)
        );
    }
}

#[test]
fn reliability_is_not_assigned_by_drive_number_or_model_only() {
    let identity = |number, serial: &str| DiskIdentity {
        number,
        serial: serial.into(),
        bytes: 512000,
    };
    let checked = identity(0, "Demo A");
    assert_eq!(unique_disk(&checked, &[identity(0, "Demo B")]), None);
    assert_eq!(unique_disk(&checked, &[identity(1, "Demo A")]), None);
    assert_eq!(
        unique_disk(&checked, &[identity(0, "Demo A"), identity(1, "Demo A")]),
        None
    );
    assert_eq!(unique_disk(&checked, &[identity(0, "Demo A")]), Some(0));
    assert_eq!(
        unique_disk(&identity(0, "unknown"), &[identity(0, "unknown")]),
        None
    );
}

#[test]
fn driver_metadata_cannot_move_a_disk_health_page_outside_the_buffer() {
    assert_eq!(nvme_bounds(560, 40, 512), Some(48..560));
    assert_eq!(nvme_bounds(560, 39, 512), None);
    assert_eq!(nvme_bounds(560, 40, 256), None);
    assert_eq!(nvme_bounds(559, 40, 512), None);
    assert_eq!(nvme_bounds(560, u32::MAX, 512), None);
}

#[test]
fn protected_read_accepts_only_the_expected_typed_page() {
    use pcd::telemetry::{
        ProbeError, ProtectedField, decode_inventory_page, encode_inventory_page,
    };
    use serde_json::json;
    let valid = json!({"version":1,"session":ID,"seq":4,"command":"read","page":2,"more":false,"key":"disk_protection","value":false,"status":"known"});
    let request = encode_inventory_page(ID, 4, ProtectedField::DiskProtection).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&request).unwrap(),
        json!({"version":1,"session":ID,"seq":4,"command":"read","page":2})
    );
    let read = |data: &serde_json::Value| {
        decode_inventory_page(
            &serde_json::to_vec(data).unwrap(),
            ID,
            4,
            ProtectedField::DiskProtection,
        )
    };
    assert_eq!(read(&valid).unwrap(), Ok(false));
    for (field, value) in [
        ("page", json!(0)),
        ("more", json!(true)),
        ("key", json!("tpm")),
        ("status", json!("absent")),
        ("path", json!("demo")),
        ("value", json!("false")),
        ("seq", json!(3)),
        ("session", json!(Uuid::new_v4())),
    ] {
        let mut malformed = valid.clone();
        malformed[field] = value;
        assert!(read(&malformed).is_err());
    }
    let mut missing = valid.clone();
    missing["value"] = json!(null);
    missing["status"] = json!("denied");
    assert_eq!(read(&missing).unwrap(), Err(MissingReason::Denied));
    assert_eq!(
        decode_inventory_page(&vec![0u8; 262145], ID, 4, ProtectedField::DiskProtection),
        Err(ProbeError::Invalid)
    );
}

#[test]
fn protected_page_failure_does_not_replace_a_known_native_setting() {
    let mut system = result(Group::System, vec![]);
    system.system_field("secure_boot", "registry", Ok(Scalar::Flag(true)));
    system.system_field("tpm", "wmi", Err(MissingReason::Denied));
    system.system_field("disk_protection", "wmi", Err(MissingReason::Denied));
    system.protected_pages([
        Err(MissingReason::Timeout),
        Ok(false),
        Err(MissingReason::Denied),
    ]);
    assert_eq!(system.system.len(), 3);
    assert_eq!(system.system[0].value, Some(Scalar::Flag(true)));
    assert_eq!(system.system[1].value, Some(Scalar::Flag(false)));
    assert_eq!(system.system[2].reason, Some(MissingReason::Denied));
    assert_eq!(system.state, GroupState::Partial);
}

#[test]
fn disk_protection_off_is_distinct_from_unknown_or_unreported() {
    assert_eq!(protection_status(0), Ok(Scalar::Flag(false)));
    assert_eq!(protection_status(1), Ok(Scalar::Flag(true)));
    assert_eq!(protection_status(2), Err(MissingReason::Absent));
    assert_eq!(protection_status(u64::MAX), Err(MissingReason::Error));
    let mut system = result(Group::System, vec![]);
    system.system_field("disk_protection", "wmi", Err(MissingReason::Denied));
    system.protected_pages([Ok(true), Ok(true), Ok(false)]);
    assert_eq!(system.system.len(), 3);
    assert_eq!(system.system[0].value, Some(Scalar::Flag(false)));
    assert_eq!(system.state, GroupState::Complete);
}

#[test]
fn pnp_and_disk_witnesses_are_separate_and_arrival_order_independent() {
    let mut disk = FoundDevice::new("disk-1", "disk", "Накопитель");
    disk.witness = Some("Demo serial".into());
    disk.set("capacity", "wmi", Ok(Scalar::Unsigned(512_000)));
    let mut pnp = FoundDevice::new("disk-1", "disk", "Диск");
    pnp.witness = Some("Demo instance".into());
    pnp.device.driver = Some(driver("disk.inf"));
    for first in [Group::Pnp, Group::Storage] {
        let mut session = machine();
        let other = if first == Group::Pnp {
            Group::Storage
        } else {
            Group::Pnp
        };
        for group in [first, other] {
            let item = if group == Group::Pnp {
                pnp.clone()
            } else {
                disk.clone()
            };
            session
                .merge_probe(
                    session.poll(group).unwrap(),
                    result(group, vec![item]),
                    |_| panic!(),
                )
                .unwrap();
        }
        let report = session.snapshot(at(100));
        assert_eq!(report.devices.len(), 1);
        assert!(report.devices[0].driver.is_some());
        assert_eq!(report.inventory.len(), 1);
        assert_eq!(report.inventory[0].value, Some(Scalar::Unsigned(512_000)));
    }
}

#[test]
fn ambiguous_supplement_does_not_attach_an_older_disk_to_the_replacement() {
    let mut session = machine();
    let mut pnp = FoundDevice::new("disk-1", "disk", "Диск");
    pnp.witness = Some("First".into());
    let mut disk = FoundDevice::new("disk-1", "disk", "Накопитель");
    disk.witness = Some("FirstSerial".into());
    disk.set("capacity", "wmi", Ok(Scalar::Unsigned(512_000)));
    session
        .merge_probe(
            session.poll(Group::Pnp).unwrap(),
            result(Group::Pnp, vec![pnp.clone()]),
            |_| {},
        )
        .unwrap();
    session
        .merge_probe(
            session.poll(Group::Storage).unwrap(),
            result(Group::Storage, vec![disk.clone()]),
            |_| {},
        )
        .unwrap();
    finish_others(&mut session, Group::Storage);
    let first = session.take_milestone().unwrap().1;
    session.apply(Event::Refresh(Group::Storage)).unwrap();
    let older = session.poll(Group::Storage).unwrap();
    session.apply(Event::Refresh(Group::Pnp)).unwrap();
    pnp.witness = Some("Second".into());
    session
        .merge_probe(
            session.poll(Group::Pnp).unwrap(),
            result(Group::Pnp, vec![pnp]),
            |_| {},
        )
        .unwrap();
    session
        .merge_probe(older, result(Group::Storage, vec![disk]), |_| {})
        .unwrap();
    let data = session.snapshot(at(120));
    assert_eq!(data.devices.len(), 2);
    assert_eq!(data.collection.groups[&Group::Storage], GroupState::Partial);
    assert_eq!(data.devices[0].present, Some(false));
    assert_eq!(
        data.inventory
            .iter()
            .filter(|e| e.key == "capacity")
            .count(),
        1
    );
    assert!(
        data.inventory
            .iter()
            .filter(|e| e.key == "capacity")
            .all(|e| e.scope == first.devices[0].id.as_str())
    );
}

#[test]
fn basic_display_is_recognized_from_the_assigned_inf_only() {
    let mut gpu = FoundDevice::new("pci-1", "gpu", "Графический адаптер");
    gpu.device.local_packages.push(driver("basicdisplay.inf"));
    assert_eq!(classify_device(&gpu.device), DeviceFinding::Unverified);
    let mut assigned = driver("BasicDisplay.INF");
    assigned.basic_display = None;
    let key = gpu.key.clone();
    attach_drivers(std::slice::from_mut(&mut gpu), vec![(key, assigned)]);
    let inventory = combine(vec![result(Group::Pnp, vec![gpu])]);
    let row = &inventory.devices[0];
    assert_eq!(classify_device(row), DeviceFinding::BasicDisplay);
    assert_eq!(row.driver.as_ref().unwrap().basic_display, Some(true));
    assert!(row.local_packages.is_empty());
}

#[test]
fn stability_updates_during_inspection_without_a_second_automatic_snapshot() {
    let mut session = machine();
    let mut collector = Collector::default();
    let (sent, received) = mpsc::channel();
    collector.set(Group::Events, move |_| {
        sent.send(()).unwrap();
        result(Group::Events, vec![])
    });
    let poll = |session: &mut Session, collector: &mut Collector, ms| {
        let until = Instant::now() + Duration::from_secs(3);
        loop {
            collector.update(session, at(ms), |_| {}).unwrap();
            if session.poll(Group::Events).is_none() {
                break;
            }
            assert!(Instant::now() < until);
            std::thread::yield_now();
        }
    };
    poll(&mut session, &mut collector, 0);
    assert_eq!(
        session.take_milestone().unwrap().0,
        Milestone::InventoryReady
    );
    assert_eq!(received.try_recv(), Ok(()));
    poll(&mut session, &mut collector, 59_999);
    assert!(received.try_recv().is_err());
    poll(&mut session, &mut collector, 60_000);
    assert_eq!(received.try_recv(), Ok(()));
    assert!(session.take_milestone().is_none());
}

const BRIDGE: &str = r"USBSTOR\DEMO\PRIVATE-INSTANCE-KEY";

fn disk_scan(group: Group, item: &str, stable: bool) -> ProbeResult {
    let mut disk = FoundDevice::new(BRIDGE, "disk", "Учебный накопитель");
    if group == Group::Storage {
        disk.witness = Some(item.into());
        disk.set("serial", "wmi", text(item));
        if item == "Old" {
            disk.set("temperature", "storage", storage_temperature(32));
        }
    } else {
        disk.device.driver = Some(driver("disk.inf"));
        disk.witness = stable.then(|| "PRIVATE-PNP-WITNESS".into());
    }
    result(group, vec![disk])
}

fn finished_disk(pnp_first: bool, stable: bool) -> Session {
    let mut session = machine();
    let mut groups = [Group::Pnp, Group::Storage];
    if !pnp_first {
        groups.reverse();
    }
    for group in groups {
        session
            .merge_probe(
                session.poll(group).unwrap(),
                disk_scan(group, "Old", stable),
                |_| panic!(),
            )
            .unwrap();
    }
    finish_others(&mut session, Group::Storage);
    session.take_milestone().unwrap();
    session
}

#[test]
fn changed_serial_on_the_same_usb_bridge_replaces_only_the_current_disk() {
    for stable in [true, false] {
        for initial_pnp_first in [true, false] {
            for pnp_first in [true, false] {
                let mut session = finished_disk(initial_pnp_first, stable);
                let mut groups = [Group::Pnp, Group::Storage];
                if !pnp_first {
                    groups.reverse();
                }
                let mut lost = vec![];
                let mut expected = vec![];
                for name in ["Next", "Third"] {
                    let previous = session.device_id(&DeviceKey::new(BRIDGE)).unwrap().clone();
                    session
                        .apply(check(
                            CheckId::StorageRead,
                            Some(&previous),
                            CheckStatus::Running,
                        ))
                        .unwrap();
                    let frozen = session.snapshot(at(100));
                    expected.push(previous.clone());
                    for group in groups {
                        session.apply(Event::Refresh(group)).unwrap();
                        session
                            .merge_probe(
                                session.poll(group).unwrap(),
                                disk_scan(group, name, stable),
                                |id| lost.push(id.clone()),
                            )
                            .unwrap();
                    }
                    let current = session.device_id(&DeviceKey::new(BRIDGE)).unwrap().clone();
                    assert_ne!(previous, current);
                    let report = session.snapshot(at(100));
                    assert_eq!(lost, expected);
                    assert_eq!(report.devices.len(), expected.len() + 1);
                    assert_eq!(
                        report
                            .devices
                            .iter()
                            .filter(|d| d.present == Some(true))
                            .count(),
                        1
                    );
                    assert_eq!(
                        report.checks.last().unwrap().device.as_ref(),
                        Some(&previous)
                    );
                    assert_eq!(
                        report.checks.last().unwrap().status,
                        CheckStatus::Interrupted
                    );
                    assert_eq!(frozen.checks.last().unwrap().status, CheckStatus::Running);
                    assert!(report.inventory.iter().any(|e| e.scope == current.as_str()
                        && e.key == "serial"
                        && e.value == Some(Scalar::Text(name.into()))));
                    assert!(
                        !report
                            .inventory
                            .iter()
                            .any(|e| e.scope == current.as_str() && e.key == "temperature")
                    );
                    let json = serde_json::to_string(&*report).unwrap();
                    assert!(!json.contains("PRIVATE-"));
                    let archive = report::encode(&report).unwrap();
                    assert_eq!(
                        report::decode(std::io::Cursor::new(archive)).unwrap(),
                        *report
                    );
                    assert!(session.take_milestone().is_none());
                }
            }
        }
    }
}

#[test]
fn partial_field_errors_do_not_remove_the_last_confirmed_value() {
    let mut session = machine();
    for (n, reason) in [
        None,
        Some(MissingReason::Denied),
        Some(MissingReason::Timeout),
        Some(MissingReason::Error),
        None,
    ]
    .into_iter()
    .enumerate()
    {
        let expected = if n == 4 {
            "Уточнено"
        } else {
            "Подтверждено"
        };
        let read = || reason.map_or_else(|| text(expected), Err);
        for group in Group::ALL {
            if n > 0 {
                session.apply(Event::Refresh(group)).unwrap();
            }
            let state = if reason.is_some() {
                GroupState::Partial
            } else {
                GroupState::Complete
            };
            let mut probe = ProbeResult::empty(group, state);
            match group {
                Group::System => probe.system_field("model", "wmi", read()),
                Group::Pnp => {
                    let mut row = camera("test-camera");
                    row.set("manufacturer", "setupapi", read());
                    probe.devices.push(row);
                }
                Group::Storage => {
                    let mut row = FoundDevice::new("disk-a", "disk", "Диск");
                    row.set("model", "wmi", read());
                    probe.devices.push(row);
                }
                _ => {}
            }
            session
                .merge_probe(session.poll(group).unwrap(), probe, |_| panic!())
                .unwrap();
        }
        let current = session.snapshot(at(100 + n as u64));
        assert_eq!(current.machine.model.as_deref(), Some(expected));
        assert_eq!(current.inventory.len(), 3);
        assert!(
            current
                .inventory
                .iter()
                .all(|e| e.value == Some(Scalar::Text(expected.into())) && e.reason.is_none())
        );
        report::validate(&current).unwrap();
    }
}

#[test]
fn removal_before_refresh_blocks_the_old_bridge_replies_in_both_orders() {
    for old_pnp_first in [true, false] {
        for new_pnp_first in [true, false] {
            let mut session = finished_disk(true, true);
            let mut groups = [Group::Pnp, Group::Storage];
            if !old_pnp_first {
                groups.reverse();
            }
            let previous = session.device_id(&DeviceKey::new(BRIDGE)).unwrap().clone();
            for group in groups {
                session.apply(Event::Refresh(group)).unwrap();
            }
            let mut lost = vec![];
            session.apply(Event::Tick(at(20))).unwrap();
            session
                .disconnect_instances([DeviceKey::new(BRIDGE)], |id| lost.push(id.clone()))
                .unwrap();
            for group in groups {
                session.apply(Event::Refresh(group)).unwrap();
                let poll = session.poll(group).unwrap();
                session
                    .merge_probe(poll, disk_scan(group, "Old", true), |_| panic!())
                    .unwrap();
            }
            assert_eq!(session.view().devices.len(), 1);
            assert_eq!(session.view().devices[0].present, Some(false));
            if old_pnp_first != new_pnp_first {
                groups.reverse();
            }
            for group in groups {
                let poll = session.poll(group).unwrap();
                session
                    .merge_probe(poll, disk_scan(group, "New", true), |id| {
                        lost.push(id.clone())
                    })
                    .unwrap();
            }
            assert_eq!(lost, std::slice::from_ref(&previous));
            let current = session.device_id(&DeviceKey::new(BRIDGE)).unwrap();
            assert_ne!(current, &previous);
            let report = session.view();
            assert_eq!(report.devices.len(), 2);
            assert!(report.inventory.iter().any(|e| e.scope == current.as_str()
                && e.key == "serial"
                && e.value == Some(Scalar::Text("New".into()))));
            assert_eq!(
                report
                    .events
                    .iter()
                    .filter(|e| e.kind == "device_removed")
                    .count(),
                1
            );
            report::validate(&session.snapshot(at(500))).unwrap();
        }
    }
}

fn gpu_pair(ambiguous: bool) -> (Vec<FoundDevice>, Vec<telemetry::Adapter>) {
    let mut rows = vec![];
    let mut adapters = vec![];
    for i in [1u32, 2] {
        let mut gpu = FoundDevice::new(&format!("pci-PRIVATE-{i}"), "gpu", "Графический адаптер");
        gpu.device
            .hardware_ids
            .push(r"PCI\VEN_1234&DEV_5999".into());
        let location = if ambiguous {
            None
        } else {
            telemetry::PciAddress::new(i, 0, 0)
        };
        gpu.device.location = location.map(|p| p.to_string());
        rows.push(gpu);
        adapters.push(telemetry::Adapter {
            luid: 984123000 + u64::from(i),
            vendor_id: 0x1234,
            device_id: 0x5999,
            subsystem_id: None,
            location,
        });
    }
    (rows, adapters)
}

#[test]
fn successful_and_denied_gpu_sources_are_independent_of_enumeration_and_poll_order() {
    for sensors_first in [false, true] {
        for reversed in [false, true] {
            let mut session = machine();
            let (rows, adapters) = gpu_pair(false);
            let mut readings = vec![
                (adapters[0], Err(MissingReason::Denied)),
                (adapters[1], Ok(())),
            ];
            if reversed {
                readings.reverse();
            }
            let mut sensors = result(Group::Sensors, vec![]);
            sensors.gpu_temperatures(readings);
            let mut probes = [result(Group::Pnp, rows), sensors];
            if sensors_first {
                probes.reverse();
            }
            for probe in probes {
                session
                    .merge_probe(session.poll(probe.group).unwrap(), probe, |_| panic!())
                    .unwrap();
            }
            finish_others(&mut session, Group::Pnp);
            let report = session.take_milestone().unwrap().1;
            assert_eq!(
                report.collection.groups[&Group::Sensors],
                GroupState::Partial
            );
            let by_scope = |scope: &str| {
                report
                    .inventory
                    .iter()
                    .find(|e| e.scope == scope && e.key == "gpu_temperature_available")
                    .unwrap()
            };
            assert_eq!(by_scope("system").value, Some(Scalar::Flag(true)));
            assert_eq!(
                by_scope(report.devices[0].id.as_str()).reason,
                Some(MissingReason::Denied)
            );
            assert_eq!(
                by_scope(report.devices[1].id.as_str()).value,
                Some(Scalar::Flag(true))
            );
            assert!(session.unmatched_gpu_temperatures().is_empty());
            assert_eq!(
                report::decode(std::io::Cursor::new(report::encode(&report).unwrap())).unwrap(),
                *report
            );
        }
    }
}

#[test]
fn unmapped_gpu_sources_remain_live_and_never_serialize_their_adapter_identity() {
    let mut session = machine();
    let (rows, adapters) = gpu_pair(true);
    session
        .merge_probe(
            session.poll(Group::Pnp).unwrap(),
            result(Group::Pnp, rows),
            |_| panic!(),
        )
        .unwrap();
    let readings = vec![
        (adapters[0], Ok(())),
        (adapters[1], Err(MissingReason::Unsupported)),
    ];
    let mut sensors = result(Group::Sensors, vec![]);
    sensors.gpu_temperatures(readings.clone());
    session
        .merge_probe(session.poll(Group::Sensors).unwrap(), sensors, |_| panic!())
        .unwrap();
    let report = session.snapshot(at(10));
    assert_eq!(session.unmatched_gpu_temperatures(), readings.as_slice());
    assert!(report.inventory.iter().all(|e| e.scope == "system"));
    let json = serde_json::to_string(&*report).unwrap();
    assert!(!json.contains("98412300"));
    assert!(!json.contains("PRIVATE"));
    report::validate(&report).unwrap();
}

#[test]
fn proven_replacement_closes_the_old_attempt_even_if_the_new_row_exceeds_the_limit() {
    let mut session = machine();
    let mut devices: Vec<_> = (0..MAX_DEVICES)
        .map(|i| camera(&format!("usb-{i}")))
        .collect();
    devices[0].witness = Some("previous".into());
    session
        .merge_probe(
            session.poll(Group::Pnp).unwrap(),
            result(Group::Pnp, devices),
            |_| panic!(),
        )
        .unwrap();
    finish_others(&mut session, Group::Pnp);
    let old = session.take_milestone().unwrap().1;
    let id = old.devices[0].id.clone();
    session
        .apply(check(
            CheckId::CameraPreview,
            Some(&id),
            CheckStatus::Running,
        ))
        .unwrap();
    let mut replacement = camera("usb-0");
    replacement.witness = Some("next".into());
    let mut lost = vec![];
    session.apply(Event::Refresh(Group::Pnp)).unwrap();
    let changes = session
        .merge_probe(
            session.poll(Group::Pnp).unwrap(),
            result(Group::Pnp, vec![replacement]),
            |id| lost.push(id.clone()),
        )
        .unwrap();
    assert_eq!(lost, [id]);
    assert!(changes.contains(&DeviceChange::Limit(InventoryLimit::Devices)));
    let report = session.snapshot(at(100));
    assert_eq!(report.checks[0].status, CheckStatus::Interrupted);
    assert_eq!(report.devices[0].present, Some(false));
    assert_eq!(report.devices[1].present, Some(true));
    report::validate(&report).unwrap();
}

#[test]
fn fresh_confirmed_disk_after_unplug_uses_its_id_but_never_resumes_the_check() {
    let mut session = finished_disk(true, true);
    let id = session.device_id(&DeviceKey::new(BRIDGE)).unwrap().clone();
    session
        .apply(check(CheckId::StorageRead, Some(&id), CheckStatus::Running))
        .unwrap();
    session
        .disconnect_instances([DeviceKey::new(BRIDGE)], |lost| assert_eq!(lost, &id))
        .unwrap();
    session.apply(Event::Refresh(Group::Storage)).unwrap();
    let changes = session
        .merge_probe(
            session.poll(Group::Storage).unwrap(),
            disk_scan(Group::Storage, "Old", true),
            |_| panic!(),
        )
        .unwrap();
    assert!(changes.contains(&DeviceChange::Added(id.clone())));
    let report = session.snapshot(at(100));
    assert_eq!(report.devices.len(), 1);
    assert_eq!(report.devices[0].present, Some(true));
    assert_eq!(report.checks[0].status, CheckStatus::Interrupted);
    report::validate(&report).unwrap();
}

const DISK_ORDERS: [[Group; 2]; 2] = [[Group::Pnp, Group::Storage], [Group::Storage, Group::Pnp]];

fn refresh(session: &mut Session, groups: impl IntoIterator<Item = Group>) {
    for group in groups {
        session.apply(Event::Refresh(group)).unwrap();
    }
}

fn reply(session: &mut Session, probe: ProbeResult) {
    let poll = session.poll(probe.group).unwrap();
    session
        .merge_probe(poll, probe, |_| panic!("unexpected removal"))
        .unwrap();
}

fn gpu_probe(adapter: telemetry::Adapter) -> ProbeResult {
    let mut probe = result(Group::Sensors, vec![]);
    probe.gpu_temperatures(vec![(adapter, Ok(()))]);
    probe
}

fn assert_one_arrival(report: &Report) {
    let mut arrivals = report.events.iter().filter(|e| e.kind == "device_added");
    assert_eq!(
        arrivals.next().unwrap().target.as_deref(),
        Some(report.devices.last().unwrap().id.as_str())
    );
    assert!(arrivals.next().is_none());
}

#[test]
fn a_stale_empty_pnp_reply_cannot_interrupt_a_new_disk_attempt() {
    let mut session = finished_disk(false, true);
    session.apply(Event::Refresh(Group::Pnp)).unwrap();
    let stale = session.poll(Group::Pnp).unwrap();
    session.apply(Event::Refresh(Group::Storage)).unwrap();
    session
        .merge_probe(
            session.poll(Group::Storage).unwrap(),
            disk_scan(Group::Storage, "New", true),
            |_| {},
        )
        .unwrap();
    let id = session.device_id(&DeviceKey::new(BRIDGE)).unwrap().clone();
    session
        .apply(check(CheckId::StorageRead, Some(&id), CheckStatus::Running))
        .unwrap();
    session
        .merge_probe(stale, result(Group::Pnp, vec![]), |_| {
            panic!("stale removal")
        })
        .unwrap();
    let report = session.snapshot(at(100));
    assert_eq!(report.checks[0].status, CheckStatus::Running);
    assert_eq!(report.devices[1].present, Some(true));
    assert_eq!(report.collection.groups[&Group::Pnp], GroupState::Partial);
    session.apply(Event::Refresh(Group::Pnp)).unwrap();
    let mut lost = vec![];
    session
        .merge_probe(
            session.poll(Group::Pnp).unwrap(),
            result(Group::Pnp, vec![]),
            |id| lost.push(id.clone()),
        )
        .unwrap();
    assert_eq!(lost, [id]);
    assert_eq!(session.view().checks[0].status, CheckStatus::Interrupted);
}

fn replug_disk(notified: bool) -> (Session, DeviceId) {
    let mut session = finished_disk(true, true);
    let id = session.device_id(&DeviceKey::new(BRIDGE)).unwrap().clone();
    session
        .apply(check(CheckId::StorageRead, Some(&id), CheckStatus::Running))
        .unwrap();
    if notified {
        session
            .disconnect_instances([DeviceKey::new(BRIDGE)], |lost| assert_eq!(lost, &id))
            .unwrap();
    } else {
        session.apply(Event::Refresh(Group::Pnp)).unwrap();
        session
            .merge_probe(
                session.poll(Group::Pnp).unwrap(),
                result(Group::Pnp, vec![]),
                |lost| assert_eq!(lost, &id),
            )
            .unwrap();
    }
    (session, id)
}

#[test]
fn replugged_disk_identity_waits_for_the_serial_in_either_request_and_reply_order() {
    for notified in [true, false] {
        for requests in DISK_ORDERS {
            for replies in DISK_ORDERS {
                for serial in ["Old", "New"] {
                    let (mut session, id) = replug_disk(notified);
                    refresh(&mut session, requests);
                    for group in replies {
                        reply(&mut session, disk_scan(group, serial, true));
                        let snapshot = session.snapshot(at(100));
                        report::validate(&snapshot).unwrap();
                        if session.poll(Group::Storage).is_some() {
                            assert_eq!(snapshot.devices.len(), 1);
                            assert_eq!(snapshot.devices[0].present, Some(false));
                        }
                    }
                    let snapshot = session.snapshot(at(101));
                    assert_eq!(snapshot.devices.len(), if serial == "Old" { 1 } else { 2 });
                    let current = snapshot.devices.last().unwrap();
                    assert_eq!(current.present, Some(true));
                    assert_eq!(current.id == id, serial == "Old");
                    assert_eq!(current.driver.as_ref(), Some(&driver("disk.inf")));
                    assert_eq!(snapshot.checks[0].status, CheckStatus::Interrupted);
                    assert_one_arrival(&snapshot);
                    assert!(
                        snapshot
                            .inventory
                            .iter()
                            .any(|e| e.scope == current.id.as_str()
                                && e.key == "serial"
                                && e.value == Some(Scalar::Text(serial.into())))
                    );
                    assert!(
                        !serde_json::to_string(&*snapshot)
                            .unwrap()
                            .contains("PRIVATE-")
                    );
                }
            }
        }
    }
}

#[test]
fn an_unreadable_serial_keeps_both_disks_for_review_even_if_storage_finishes_first() {
    for replies in DISK_ORDERS {
        for failure in [
            GroupState::Denied,
            GroupState::Timeout,
            GroupState::Complete,
            GroupState::Partial,
        ] {
            let (mut session, old) = replug_disk(true);
            refresh(&mut session, [Group::Pnp, Group::Storage]);
            for group in replies {
                let poll = session.poll(group).unwrap();
                if group == Group::Pnp {
                    session
                        .merge_probe(poll, disk_scan(group, "Old", true), |_| panic!())
                        .unwrap();
                } else if failure == GroupState::Timeout {
                    session
                        .apply(Event::GroupFinished {
                            poll,
                            state: failure,
                        })
                        .unwrap();
                } else {
                    let mut probe = ProbeResult::empty(group, failure);
                    if failure == GroupState::Partial {
                        let mut row = FoundDevice::new(BRIDGE, "disk", "Учебный накопитель");
                        row.set("serial", "wmi", Err(MissingReason::Denied));
                        row.set("capacity", "wmi", Ok(Scalar::Unsigned(512000)));
                        probe.devices.push(row);
                    }
                    session.merge_probe(poll, probe, |_| panic!()).unwrap();
                }
            }
            let snapshot = session.snapshot(at(100));
            assert_eq!(snapshot.devices.len(), 2);
            assert_eq!(snapshot.devices[0].present, Some(false));
            let new = &snapshot.devices[1];
            assert_ne!(new.id, old);
            assert_eq!(new.present, Some(true));
            assert!(new.driver.is_some());
            let has = |key| {
                snapshot
                    .inventory
                    .iter()
                    .any(|e| e.scope == new.id.as_str() && e.key == key && e.value.is_some())
            };
            assert!(has("identity_uncertain"));
            assert!(!has("serial") && !has("temperature"));
            if failure == GroupState::Partial {
                assert!(has("capacity"));
            }
            assert_eq!(snapshot.checks[0].status, CheckStatus::Interrupted);
            assert_one_arrival(&snapshot);
            report::validate(&snapshot).unwrap();
        }
    }
}

#[test]
fn a_pnp_only_return_requests_a_bounded_storage_confirmation_and_can_be_closed_early() {
    for close in [true, false] {
        let (mut session, _) = replug_disk(true);
        session.apply(Event::Refresh(Group::Pnp)).unwrap();
        reply(&mut session, disk_scan(Group::Pnp, "Old", false));
        let pending = session.poll(Group::Storage).unwrap();
        assert_eq!(session.view().devices.len(), 1);
        session
            .apply(if close {
                Event::Complete
            } else {
                Event::Tick(at(15_000))
            })
            .unwrap();
        assert!(session.poll(Group::Storage).is_none());
        let snapshot = session.snapshot(at(15_100));
        assert_eq!(snapshot.devices.len(), 2);
        assert_eq!(snapshot.devices[1].present, Some(true));
        assert!(
            snapshot.inventory.iter().any(
                |e| e.scope == snapshot.devices[1].id.as_str() && e.key == "identity_uncertain"
            )
        );
        assert_eq!(
            snapshot.collection.groups[&Group::Storage],
            if close {
                GroupState::Interrupted
            } else {
                GroupState::Timeout
            }
        );
        assert!(
            session
                .merge_probe(
                    pending,
                    disk_scan(Group::Storage, "Old", true),
                    |_| panic!()
                )
                .unwrap()
                .is_empty()
        );
        report::validate(&snapshot).unwrap();
    }
}

#[test]
fn another_disconnect_cancels_the_waiting_pnp_sighting_and_its_storage_reply() {
    let (mut session, _) = replug_disk(true);
    refresh(&mut session, [Group::Pnp, Group::Storage]);
    reply(&mut session, disk_scan(Group::Pnp, "Old", true));
    session
        .disconnect_instances([DeviceKey::new(BRIDGE)], |_| panic!())
        .unwrap();
    reply(&mut session, disk_scan(Group::Storage, "Old", true));
    let snapshot = session.snapshot(at(100));
    assert_eq!(snapshot.devices.len(), 1);
    assert_eq!(snapshot.devices[0].present, Some(false));
    assert!(session.poll(Group::Storage).is_none());
    report::validate(&snapshot).unwrap();
}

#[test]
fn a_retired_gpu_source_cannot_follow_a_pci_slot_or_a_unique_model_across_removal() {
    for notified in [true, false] {
        for location in [true, false] {
            let mut session = machine();
            let (mut rows, adapters) = gpu_pair(!location);
            let mut replacement = rows.remove(0);
            let sensors = || gpu_probe(adapters[0]);
            for probe in [result(Group::Pnp, vec![replacement.clone()]), sensors()] {
                reply(&mut session, probe);
            }
            finish_others(&mut session, Group::Pnp);
            let original = session.take_milestone().unwrap().1;
            let has = |report: &Report, id: &DeviceId| {
                report.inventory.iter().any(|e| {
                    e.key == "gpu_temperature_available"
                        && e.scope == id.as_str()
                        && e.value == Some(Scalar::Flag(true))
                })
            };
            let old = &original.devices[0].id;
            assert!(has(&original, old));
            session.apply(Event::Refresh(Group::Sensors)).unwrap();
            let late = session.poll(Group::Sensors).unwrap();
            if notified {
                session
                    .disconnect_instances([replacement.key.clone()], |id| assert_eq!(old, id))
                    .unwrap();
            } else {
                session.apply(Event::Refresh(Group::Pnp)).unwrap();
                session
                    .merge_probe(
                        session.poll(Group::Pnp).unwrap(),
                        result(Group::Pnp, vec![]),
                        |id| assert_eq!(old, id),
                    )
                    .unwrap();
            }
            replacement.key = DeviceKey::new("pci-PRIVATE-another");
            session.apply(Event::Refresh(Group::Pnp)).unwrap();
            reply(&mut session, result(Group::Pnp, vec![replacement]));
            let new = session.view().devices[1].id.clone();
            assert!(!has(session.view(), &new));
            session.merge_probe(late, sensors(), |_| panic!()).unwrap();
            assert!(!has(session.view(), &new));
            session.apply(Event::Refresh(Group::Sensors)).unwrap();
            session.apply(Event::Tick(at(15_000))).unwrap();
            assert!(!has(session.view(), &new));
            session.apply(Event::Refresh(Group::Sensors)).unwrap();
            reply(&mut session, sensors());
            let report = session.snapshot(at(15_100));
            assert!(has(&report, &new));
            assert!(has(&original, old));
            assert!(!serde_json::to_string(&*report).unwrap().contains("PRIVATE"));
            report::validate(&report).unwrap();
        }
    }
}

#[test]
fn an_ambiguous_source_stays_unassigned_when_one_matching_gpu_is_unplugged() {
    let mut session = machine();
    let (rows, adapters) = gpu_pair(true);
    let remaining = rows[0].clone();
    let readings = gpu_probe(adapters[0]);
    for probe in [result(Group::Pnp, rows), readings] {
        reply(&mut session, probe);
    }
    finish_others(&mut session, Group::Pnp);
    assert_eq!(session.unmatched_gpu_temperatures().len(), 1);
    session.apply(Event::Refresh(Group::Pnp)).unwrap();
    session
        .merge_probe(
            session.poll(Group::Pnp).unwrap(),
            result(Group::Pnp, vec![remaining]),
            |_| {},
        )
        .unwrap();
    assert!(session.view().inventory.iter().all(|e| e.scope == "system"));
    assert!(session.unmatched_gpu_temperatures().is_empty());
}

#[test]
fn a_new_storage_request_supersedes_an_earlier_failed_confirmation() {
    let (mut session, id) = replug_disk(true);
    session.apply(Event::Refresh(Group::Storage)).unwrap();
    session
        .apply(Event::GroupFinished {
            poll: session.poll(Group::Storage).unwrap(),
            state: GroupState::Denied,
        })
        .unwrap();
    refresh(&mut session, [Group::Pnp, Group::Storage]);
    for group in [Group::Pnp, Group::Storage] {
        reply(&mut session, disk_scan(group, "Old", true));
    }
    assert_eq!(session.view().devices.len(), 1);
    assert_eq!(session.view().devices[0].id, id);
    assert_eq!(session.view().devices[0].present, Some(true));
}

#[test]
fn older_absence_cannot_reverse_a_freshly_confirmed_return() {
    for serial in ["Old", "New"] {
        for explicit in [true, false] {
            let (mut session, _) = replug_disk(true);
            refresh(&mut session, [Group::Pnp, Group::Storage]);
            reply(&mut session, disk_scan(Group::Storage, serial, true));
            let mut absent = disk_scan(Group::Pnp, "Old", true);
            if explicit {
                absent.devices[0].device.problem_code = Some(45);
            } else {
                absent.devices.clear();
            }
            session
                .merge_probe(session.poll(Group::Pnp).unwrap(), absent, |_| {
                    panic!("old absence")
                })
                .unwrap();
            assert_eq!(session.view().devices.last().unwrap().present, Some(true));
            assert_eq!(
                session.view().collection.groups[&Group::Pnp],
                GroupState::Partial
            );
        }
    }
}

#[test]
fn another_pnp_loss_cancels_pending_serial_confirmation() {
    for explicit in [true, false] {
        let (mut session, _) = replug_disk(true);
        session.apply(Event::Refresh(Group::Pnp)).unwrap();
        reply(&mut session, disk_scan(Group::Pnp, "Old", true));
        let pending = session.poll(Group::Storage).unwrap();
        session.apply(Event::Refresh(Group::Pnp)).unwrap();
        let mut absent = disk_scan(Group::Pnp, "Old", true);
        if explicit {
            absent.devices[0].device.present = Some(false);
        } else {
            absent.devices.clear();
        }
        reply(&mut session, absent);
        session
            .merge_probe(
                pending,
                disk_scan(Group::Storage, "Old", true),
                |_| panic!(),
            )
            .unwrap();
        assert_eq!(session.view().devices.len(), 1);
        assert_eq!(session.view().devices[0].present, Some(false));
        assert!(session.poll(Group::Storage).is_none());
    }
}

#[test]
fn gpu_loss_retires_old_availability_but_preserves_the_other_adapter_and_memory_status() {
    let mut session = machine();
    let (rows, adapters) = gpu_pair(false);
    let mut sensors = result(Group::Sensors, vec![]);
    sensors.gpu_temperatures(vec![
        (adapters[0], Ok(())),
        (adapters[1], Err(MissingReason::Denied)),
    ]);
    for probe in [result(Group::Pnp, rows.clone()), sensors] {
        reply(&mut session, probe);
    }
    finish_others(&mut session, Group::Pnp);
    let other = session.view().devices[1].id.clone();
    session.apply(Event::Refresh(Group::Sensors)).unwrap();
    session
        .disconnect_instances([rows[0].key.clone()], |_| {})
        .unwrap();
    let mut stale = gpu_probe(adapters[0]);
    stale.system_field("memory_status_available", "win32", Ok(Scalar::Flag(true)));
    reply(&mut session, stale);
    let report = session.snapshot(at(100));
    assert_eq!(
        report.collection.groups[&Group::Sensors],
        GroupState::Partial
    );
    assert!(
        !report.inventory.iter().any(|e| e.scope == "system"
            && e.key == "gpu_temperature_available"
            && e.value.is_some())
    );
    assert!(report.inventory.iter().any(|e| e.scope == "system"
        && e.key == "memory_status_available"
        && e.value == Some(Scalar::Flag(true))));
    assert!(
        report
            .inventory
            .iter()
            .any(|e| e.scope == other.as_str() && e.reason == Some(MissingReason::Denied))
    );
    report::validate(&report).unwrap();
}

#[test]
fn an_unplug_before_the_first_pnp_reply_retires_unmatched_gpu_readings() {
    for late_sensor in [true, false] {
        let mut session = machine();
        let (mut rows, adapters) = gpu_pair(false);
        let mut replacement = rows.remove(0);
        let sensors = || gpu_probe(adapters[0]);
        if !late_sensor {
            reply(&mut session, sensors());
        }
        session
            .disconnect_instances([replacement.key.clone()], |_| panic!())
            .unwrap();
        assert!(
            session
                .view()
                .inventory
                .iter()
                .all(|e| e.key != "gpu_temperature_available")
        );
        if late_sensor {
            reply(&mut session, sensors());
        }
        session.apply(Event::Refresh(Group::Pnp)).unwrap();
        reply(&mut session, result(Group::Pnp, vec![replacement.clone()]));
        finish_others(&mut session, Group::Pnp);
        assert!(session.view().devices.is_empty());
        replacement.key = DeviceKey::new("pci-PRIVATE-another");
        reply(&mut session, result(Group::Pnp, vec![replacement]));
        assert!(
            session
                .view()
                .inventory
                .iter()
                .all(|e| e.key != "gpu_temperature_available")
        );
        assert!(session.unmatched_gpu_temperatures().is_empty());
    }
}

#[test]
fn a_stale_disk_row_does_not_mask_the_loss_of_an_active_camera() {
    for serial in ["Old", "New"] {
        for explicit in [true, false] {
            let mut session = machine();
            let mut pnp = disk_scan(Group::Pnp, "Old", true);
            pnp.devices.push(camera("preview"));
            reply(&mut session, pnp);
            reply(&mut session, disk_scan(Group::Storage, "Old", true));
            finish_others(&mut session, Group::Pnp);
            let id = session
                .device_id(&DeviceKey::new("preview"))
                .unwrap()
                .clone();
            session
                .apply(check(
                    CheckId::CameraPreview,
                    Some(&id),
                    CheckStatus::Running,
                ))
                .unwrap();
            refresh(&mut session, [Group::Pnp, Group::Storage]);
            let storage = session.poll(Group::Storage).unwrap();
            session
                .merge_probe(storage, disk_scan(Group::Storage, serial, true), |_| {})
                .unwrap();
            let active = session.device_id(&DeviceKey::new(BRIDGE)).unwrap().clone();
            let mut late = disk_scan(Group::Pnp, "Old", true);
            if explicit {
                late.devices[0].device.problem_code = Some(45);
            } else {
                late.devices[0].device.present = Some(false);
            }
            let mut lost = vec![];
            session
                .merge_probe(session.poll(Group::Pnp).unwrap(), late, |id| {
                    lost.push(id.clone())
                })
                .unwrap();
            let report = session.snapshot(at(100));
            assert_eq!(lost, [id]);
            assert_eq!(report.checks[0].status, CheckStatus::Interrupted);
            assert_eq!(
                report.checks[0].details.reason,
                Some(CheckReason::DeviceLost)
            );
            assert!(
                report
                    .devices
                    .iter()
                    .any(|d| d.id == active && d.present == Some(true))
            );
            assert_eq!(report.collection.groups[&Group::Pnp], GroupState::Partial);
            report::validate(&report).unwrap();
        }
    }
}

#[test]
fn a_storage_result_completed_before_the_return_scan_cannot_determine_the_disk_identity() {
    for earlier in [
        GroupState::Complete,
        GroupState::Denied,
        GroupState::Partial,
        GroupState::Error,
        GroupState::Timeout,
    ] {
        for wait_ms in [0, 30_000] {
            for serial in ["Old", "New"] {
                let (mut session, old) = replug_disk(true);
                refresh(&mut session, [Group::Storage]);
                if earlier == GroupState::Timeout {
                    session
                        .apply(Event::GroupFinished {
                            poll: session.poll(Group::Storage).unwrap(),
                            state: earlier,
                        })
                        .unwrap();
                } else {
                    reply(&mut session, ProbeResult::empty(Group::Storage, earlier));
                }
                session.apply(Event::Tick(at(wait_ms))).unwrap();
                refresh(&mut session, [Group::Pnp]);
                reply(&mut session, disk_scan(Group::Pnp, "Old", true));
                assert!(session.poll(Group::Storage).is_some());
                assert_eq!(session.view().devices.len(), 1);
                assert_eq!(session.view().devices[0].present, Some(false));
                reply(&mut session, disk_scan(Group::Storage, serial, true));
                let report = session.snapshot(at(wait_ms + 1));
                assert_eq!(report.devices.len(), if serial == "Old" { 1 } else { 2 });
                let current = report.devices.last().unwrap();
                assert_eq!(current.id == old, serial == "Old");
                assert_eq!(current.present, Some(true));
                assert_one_arrival(&report);
                report::validate(&report).unwrap();
            }
        }
    }
}

#[test]
fn gpu_removal_retires_sensor_polls_started_while_pnp_was_running() {
    for sensors_returned in [true, false] {
        for same_list in [true, false] {
            let mut session = machine();
            let (mut rows, adapters) = gpu_pair(false);
            let mut gpu = rows.remove(0);
            reply(&mut session, result(Group::Pnp, vec![gpu.clone()]));
            reply(&mut session, gpu_probe(adapters[0]));
            finish_others(&mut session, Group::Pnp);
            let old = session.view().devices[0].id.clone();
            refresh(&mut session, [Group::Pnp, Group::Events]);
            reply(&mut session, result(Group::Events, vec![]));
            refresh(&mut session, [Group::Sensors]);
            if sensors_returned {
                reply(&mut session, gpu_probe(adapters[0]));
            }
            gpu.key = DeviceKey::new("gpu-replacement");
            let list = if same_list { vec![gpu.clone()] } else { vec![] };
            let mut lost = vec![];
            session
                .merge_probe(
                    session.poll(Group::Pnp).unwrap(),
                    result(Group::Pnp, list),
                    |id| lost.push(id.clone()),
                )
                .unwrap();
            assert_eq!(lost, [old]);
            if !same_list {
                refresh(&mut session, [Group::Pnp]);
                reply(&mut session, result(Group::Pnp, vec![gpu]));
            }
            let id = session.view().devices[1].id.clone();
            let assigned = |report: &Report| {
                report
                    .inventory
                    .iter()
                    .any(|e| e.scope == id.as_str() && e.key == "gpu_temperature_available")
            };
            assert!(!assigned(session.view()));
            if !sensors_returned {
                reply(&mut session, gpu_probe(adapters[0]));
            }
            assert!(!assigned(session.view()));
            assert!(session.unmatched_gpu_temperatures().is_empty());
            refresh(&mut session, [Group::Sensors]);
            session.apply(Event::Tick(at(15_000))).unwrap();
            assert!(!assigned(session.view()));
            refresh(&mut session, [Group::Sensors]);
            reply(&mut session, gpu_probe(adapters[0]));
            assert!(assigned(session.view()));
            report::validate(&session.snapshot(at(15_001))).unwrap();
        }
    }
}

#[test]
fn a_storage_read_in_flight_at_confirmed_loss_cannot_reconnect_the_disk() {
    for late_serial in [None, Some("Old"), Some("Different")] {
        for explicit in [false, true] {
            for pnp_returned in [false, true] {
                let mut session = finished_disk(true, true);
                let id = session.device_id(&DeviceKey::new(BRIDGE)).unwrap().clone();
                refresh(&mut session, [Group::Pnp, Group::Storage]);
                let old = session.poll(Group::Storage).unwrap();
                let mut missing = disk_scan(Group::Pnp, "Old", true);
                if explicit {
                    missing.devices[0].device.problem_code = Some(45);
                } else {
                    missing.devices.clear();
                }
                session
                    .merge_probe(session.poll(Group::Pnp).unwrap(), missing, |lost| {
                        assert_eq!(&id, lost)
                    })
                    .unwrap();
                let return_disk = |session: &mut Session| {
                    refresh(session, [Group::Pnp]);
                    reply(session, disk_scan(Group::Pnp, "Old", true));
                };
                if pnp_returned {
                    return_disk(&mut session);
                }
                if let Some(serial) = late_serial {
                    session
                        .merge_probe(old, disk_scan(Group::Storage, serial, true), |_| panic!())
                        .unwrap();
                } else {
                    session
                        .apply(Event::GroupFinished {
                            poll: old,
                            state: GroupState::Timeout,
                        })
                        .unwrap();
                }
                assert_eq!(session.view().devices.len(), 1);
                assert_eq!(session.view().devices[0].present, Some(false));
                assert_eq!(
                    session.view().collection.groups[&Group::Storage],
                    if pnp_returned {
                        GroupState::Running
                    } else if late_serial.is_none() {
                        GroupState::Timeout
                    } else {
                        GroupState::Partial
                    }
                );
                if !pnp_returned {
                    return_disk(&mut session);
                }
                assert!(session.poll(Group::Storage).unwrap().generation > old.generation);
                reply(&mut session, disk_scan(Group::Storage, "Old", true));
                assert_eq!(session.view().devices.len(), 1);
                assert_eq!(session.view().devices[0].id, id);
                assert_eq!(session.view().devices[0].present, Some(true));
                assert_one_arrival(session.view());
            }
        }
    }
}

#[test]
fn losing_an_unclassified_node_does_not_complete_an_old_gpu_match() {
    for notified in [true, false] {
        for sensors_returned in [true, false] {
            let mut session = machine();
            let (mut rows, adapters) = gpu_pair(false);
            let unknown = FoundDevice::new("unknown-source", "unknown", "Неизвестный узел");
            reply(&mut session, result(Group::Pnp, vec![unknown]));
            finish_others(&mut session, Group::Pnp);
            refresh(&mut session, [Group::Pnp, Group::Sensors]);
            if sensors_returned {
                reply(&mut session, gpu_probe(adapters[0]));
                assert_eq!(session.unmatched_gpu_temperatures().len(), 1);
            }
            if notified {
                session
                    .disconnect_instances([DeviceKey::new("unknown-source")], |_| {})
                    .unwrap();
            }
            session
                .merge_probe(
                    session.poll(Group::Pnp).unwrap(),
                    result(Group::Pnp, vec![]),
                    |_| {},
                )
                .unwrap();
            if !sensors_returned {
                reply(&mut session, gpu_probe(adapters[0]));
            }
            refresh(&mut session, [Group::Pnp]);
            reply(&mut session, result(Group::Pnp, vec![rows.remove(0)]));
            assert!(
                session
                    .view()
                    .inventory
                    .iter()
                    .all(|e| e.key != "gpu_temperature_available")
            );
            assert!(session.unmatched_gpu_temperatures().is_empty());
        }
    }
}
