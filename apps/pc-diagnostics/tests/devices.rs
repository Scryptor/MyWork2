use std::collections::BTreeSet;

use pcd::{inventory::*, *};
#[allow(dead_code)]
mod support;
use support::*;

fn scan(generation: u64, state: GroupState, devices: Vec<FoundDevice>) -> GroupScan {
    GroupScan {
        poll: Poll {
            report_id: ID,
            group: Group::Pnp,
            generation,
            started_ms: 0,
        },
        state,
        devices,
    }
}

fn camera(key: &str) -> FoundDevice {
    let mut device = FoundDevice::new(key, "camera", "Камера");
    device.device.hardware_ids = vec![r"USB\VID_0001&PID_0002".into()];
    device
}

#[test]
fn arbitrary_devices_without_presets() {
    let mut registry = DeviceRegistry::new(ID);
    assert!(reconcile_devices(&mut registry, scan(1, GroupState::Complete, vec![])).is_empty());
    assert_eq!(registry.devices().len(), 0);
    for expected in [1, 3, 4, 2, 0] {
        let mut rows = vec![camera("usb-1"), camera("usb-2")];
        for (kind, count) in [("cpu", 2), ("disk", 10), ("gpu", expected), ("unknown", 1)] {
            rows.extend(
                (0..count).map(|i| FoundDevice::new(&format!("{kind}-{i}"), kind, "Одна модель")),
            );
        }
        let generation = match expected {
            1 => 2,
            3 => 3,
            4 => 4,
            2 => 5,
            _ => 6,
        };
        reconcile_devices(&mut registry, scan(generation, GroupState::Complete, rows));
        assert_eq!(registry.gpus().count(), expected);
        let devices = registry.devices();
        assert_eq!(
            devices.iter().filter(|d| d.present == Some(true)).count(),
            15 + expected
        );
        assert_eq!(
            devices.iter().map(|d| &d.id).collect::<BTreeSet<_>>().len(),
            devices.len()
        );
    }
}

#[test]
fn arrival_during_enumeration_is_one_row() {
    let mut registry = DeviceRegistry::new(ID);
    let first = reconcile_devices(
        &mut registry,
        scan(1, GroupState::Complete, vec![camera("usb-1")]),
    );
    assert!(matches!(first.as_slice(), [DeviceChange::Added(_)]));
    let duplicate = reconcile_devices(
        &mut registry,
        scan(2, GroupState::Complete, vec![camera("USB-1")]),
    );
    assert!(duplicate.is_empty());
    assert_eq!(registry.devices().len(), 1);
}

#[test]
fn partial_rescan_does_not_remove_camera() {
    let mut registry = DeviceRegistry::new(ID);
    reconcile_devices(
        &mut registry,
        scan(1, GroupState::Complete, vec![camera("usb-1")]),
    );
    for (i, state) in [
        GroupState::Partial,
        GroupState::Denied,
        GroupState::Timeout,
        GroupState::Error,
    ]
    .into_iter()
    .enumerate()
    {
        let changes = reconcile_devices(&mut registry, scan(i as u64 + 2, state, vec![]));
        assert!(changes.is_empty());
        assert_eq!(registry.devices()[0].present, Some(true));
    }
    assert!(reconcile_devices(&mut registry, scan(3, GroupState::Complete, vec![])).is_empty());
    assert_eq!(registry.devices()[0].present, Some(true));
}

#[test]
fn composite_child_and_two_manual_ports_keep_separate_ids() {
    let mut session = Session::start(ID, at(0), CollectionMode::Selected);
    let left = session.register_port("USB слева").unwrap();
    let right = session.register_port("USB справа").unwrap();
    assert_ne!(left, right);
    let mut mic = FoundDevice::new("USB-1", "microphone", "Микрофон").function("input");
    mic.parent = Some(DeviceKey::new("usb-1"));
    let camera_id = session.register_instance(camera("USB-1")).unwrap();
    let mic_id = session.register_instance(mic).unwrap();
    assert_ne!(camera_id, mic_id);
    assert_eq!(
        session.register_instance(camera("usb-1")).unwrap(),
        camera_id
    );
    session
        .apply(check(CheckId::UsbData, Some(&left), CheckStatus::Passed))
        .unwrap();
    session
        .apply(check(
            CheckId::CameraPreview,
            Some(&camera_id),
            CheckStatus::Running,
        ))
        .unwrap();
    session.apply(Event::BeginFullInspection).unwrap();
    let ready = session.poll(Group::Pnp).unwrap();
    session
        .merge_probe(
            ready,
            ProbeResult::devices(Group::Pnp, GroupState::Complete, vec![camera("USB-1")]),
            |_| {},
        )
        .unwrap();
    let report = session.snapshot(at(100));
    assert_eq!(report.devices.len(), 4);
    assert_eq!(report.devices[0].origin, Origin::Manual);
    assert_eq!(report.devices[0].present, None);
    assert_eq!(report.devices[3].parent.as_ref(), Some(&camera_id));
    assert_eq!(report.devices[3].present, Some(true));
    assert_eq!(report.checks[1].device.as_ref(), Some(&camera_id));
    report::validate(&report).unwrap();
}

#[test]
fn confirmed_reconnection_only_reuses_proven_identity() {
    for confirmed in [false, true] {
        let mut registry = DeviceRegistry::new(ID);
        let mut found = camera("usb-1");
        if confirmed {
            found.witness = Some("model+serial".into());
        }
        reconcile_devices(
            &mut registry,
            scan(1, GroupState::Complete, vec![found.clone()]),
        );
        let first = registry.devices()[0].id.clone();
        let removed = reconcile_devices(&mut registry, scan(2, GroupState::Complete, vec![]));
        assert_eq!(removed, vec![DeviceChange::Removed(first.clone())]);
        let changes = reconcile_devices(&mut registry, scan(3, GroupState::Complete, vec![found]));
        let current = registry
            .devices()
            .iter()
            .find(|d| d.present == Some(true))
            .unwrap();
        assert_eq!(first == current.id, confirmed);
        assert_eq!(
            changes.contains(&DeviceChange::NeedsReview(current.id.clone())),
            !confirmed
        );
    }
}

#[test]
fn stale_and_unrelated_groups_do_not_erase_presence_or_driver_data() {
    let mut registry = DeviceRegistry::new(ID);
    let mut gpu = FoundDevice::new("pci-42", "gpu", "Графика");
    gpu.device.service = Some("DisplayDriver".into());
    gpu.device
        .hardware_ids
        .push(r"PCI\VEN_9999&DEV_0123".into());
    reconcile_devices(&mut registry, scan(3, GroupState::Complete, vec![gpu]));
    let mut foreign = scan(4, GroupState::Complete, vec![]);
    foreign.poll.report_id = Uuid::new_v4();
    assert!(reconcile_devices(&mut registry, foreign).is_empty());
    let mut other = scan(5, GroupState::Complete, vec![]);
    other.poll.group = Group::Storage;
    assert!(reconcile_devices(&mut registry, other).is_empty());
    reconcile_devices(
        &mut registry,
        scan(
            6,
            GroupState::Partial,
            vec![FoundDevice::new("pci-42", "gpu", "Графика")],
        ),
    );
    let current = registry.gpus().next().unwrap();
    assert_eq!(current.hardware_ids, [r"PCI\VEN_9999&DEV_0123"]);
    assert_eq!(current.service.as_deref(), Some("DisplayDriver"));
}

#[test]
fn notification_pair_is_optional_and_indivisible() {
    assert_eq!(notification_pair(Some(1), None::<i32>), None);
    assert_eq!(notification_pair(None::<i32>, Some(2)), None);
    assert_eq!(notification_pair(None::<i32>, None::<i32>), None);
    assert_eq!(notification_pair(Some(1), Some(2)), Some((1, 2)));
}

#[test]
fn only_verified_pci_and_monitor_interface_data_link_to_an_instance() {
    assert_eq!(
        pci_position("PCI", 5, (3 << 16) + 2).as_deref(),
        Some("pci:5:3:2")
    );
    assert!(pci_position("USB", 5, (3 << 16) + 2).is_none());
    assert!(pci_position("PCI", 5, 65535).is_none());
    assert_eq!(
        monitor_instance(r"\\?\DISPLAY#DEMO123#A&B&0#{1234}").as_deref(),
        Some(r"DISPLAY\DEMO123\A&B&0")
    );
    assert!(monitor_instance(r"\\?\DISPLAY#DEMO123").is_none());
    assert!(monitor_instance(r"\\?\HID#DEMO123#A&B&0#{1234}").is_none());
}

#[test]
fn conflicting_windows_driver_versions_are_not_called_signed() {
    let mut row = camera("usb-1");
    let mut old = empty_driver();
    old.provider = Some("Пример".into());
    old.inf = Some("oem31.inf".into());
    old.version = Some("2.0".into());
    row.device.driver = Some(old.clone());
    let mut stale = old.clone();
    stale.signature = Signature::Signed;
    stale.version = Some("1.0".into());
    let key = row.key.clone();
    attach_drivers(std::slice::from_mut(&mut row), vec![(key, stale)]);
    assert_eq!(row.device.driver.as_ref(), Some(&old));
    assert_eq!(
        inf_name(r"C:\Windows\INF\oem31.inf").as_deref(),
        Some("oem31.inf")
    );
    assert_eq!(inf_name("test_path.txt"), None);
    let mut local = old.clone();
    local.inf = Some("OEM31.INF".into());
    assert!(same_package(&old, &local));
}

#[test]
fn removal_of_a_composite_device_closes_only_its_own_functions() {
    let mut session = Session::start(ID, at(0), CollectionMode::Selected);
    let parent = session.register_instance(camera("USB-1")).unwrap();
    let mut mic = FoundDevice::new("USB-1", "microphone", "Микрофон").function("input");
    mic.parent = Some(DeviceKey::new("USB-1"));
    let child = session.register_instance(mic.clone()).unwrap();
    let other = session.register_instance(camera("USB-2")).unwrap();
    session.apply(Event::BeginFullInspection).unwrap();
    for group in Group::ALL {
        let rows = if group == Group::Pnp {
            vec![camera("usb-1"), camera("usb-2")]
        } else {
            vec![]
        };
        session
            .merge_probe(
                session.poll(group).unwrap(),
                ProbeResult::devices(group, GroupState::Complete, rows),
                |_| {},
            )
            .unwrap();
    }
    let mut lost = vec![];
    for rows in [
        vec![camera("usb-2")],
        vec![camera("usb-1"), camera("usb-2")],
    ] {
        session.apply(Event::Refresh(Group::Pnp)).unwrap();
        session
            .merge_probe(
                session.poll(Group::Pnp).unwrap(),
                ProbeResult::devices(Group::Pnp, GroupState::Complete, rows),
                |id| lost.push(id.clone()),
            )
            .unwrap();
    }
    assert_eq!(lost, [parent.clone(), child.clone()]);
    assert_ne!(session.device_id(&camera("usb-1").key).unwrap(), &parent);
    assert_eq!(session.device_id(&camera("usb-2").key), Some(&other));
    let current = session.register_instance(mic).unwrap();
    assert_ne!(child, current);
    let report = session.snapshot(at(100));
    let old_child = report.devices.iter().find(|row| row.id == child).unwrap();
    assert_eq!(old_child.present, Some(false));
    assert_eq!(old_child.parent.as_ref(), Some(&parent));
    report::validate(&report).unwrap();
}

#[test]
fn present_instance_wins_over_stale_disconnected_listing() {
    let mut registry = DeviceRegistry::new(ID);
    let mut known = camera("usb-1");
    known.device.present = Some(false);
    let changes = reconcile_devices(
        &mut registry,
        scan(1, GroupState::Complete, vec![known, camera("USB-1")]),
    );
    assert!(matches!(changes.as_slice(), [DeviceChange::Added(_)]));
    assert_eq!(registry.devices().len(), 1);
    assert_eq!(registry.devices()[0].present, Some(true));
}

#[test]
fn confirmed_pnp_class_refines_unknown_device_without_reusing_unrelated_attempts() {
    for prior in ["other", "unknown"] {
        for kind in [
            "gpu",
            "disk",
            "camera",
            "monitor",
            "battery",
            "keyboard",
            "input",
            "audio",
            "network",
            "controller",
            "usb",
        ] {
            let mut registry = DeviceRegistry::new(ID);
            let mut before = FoundDevice::new("root-unit", prior, "Первичный узел");
            before.device.problem_code = Some(28);
            reconcile_devices(&mut registry, scan(1, GroupState::Complete, vec![before]));
            let old = registry.devices()[0].clone();
            let mut next = FoundDevice::new("root-unit", kind, "Опознанное устройство");
            next.device.driver = Some(empty_driver());
            if kind == "gpu" {
                next.set("dedicated_memory", "dxgi", Ok(Scalar::Unsigned(512_000)));
            }
            reconcile_devices(&mut registry, scan(2, GroupState::Complete, vec![next]));
            let current = &registry.devices()[0];
            assert_eq!(registry.devices().len(), 1);
            assert_eq!(current.id, old.id);
            assert_eq!(current.kind, kind);
            assert_eq!(classify_device(&old), DeviceFinding::NoDriver);
            assert_eq!(classify_device(current), DeviceFinding::DriverBound);
            assert_eq!(registry.gpus().count(), usize::from(kind == "gpu"));
        }
    }
}

#[test]
fn an_empty_package_list_is_authoritative_only_after_a_successful_query() {
    let mut registry = DeviceRegistry::new(ID);
    let mut node = camera("usb-1");
    let mut driver = empty_driver();
    driver.inf = Some("old.inf".into());
    node.device.local_packages.push(driver.clone());
    node.device.driver = Some(empty_driver());
    reconcile_devices(&mut registry, scan(1, GroupState::Complete, vec![node]));
    let mut unavailable = camera("usb-1");
    unavailable.set(
        "local_packages_available",
        "setupapi",
        Err(MissingReason::Denied),
    );
    unavailable.set("driver_bound", "setupapi", Err(MissingReason::Denied));
    reconcile_devices(
        &mut registry,
        scan(2, GroupState::Partial, vec![unavailable]),
    );
    assert_eq!(registry.devices()[0].local_packages, [driver]);
    assert!(registry.devices()[0].driver.is_some());
    let mut empty = camera("usb-1");
    empty.set(
        "local_packages_available",
        "setupapi",
        Ok(Scalar::Flag(true)),
    );
    empty.set("driver_bound", "setupapi", Ok(Scalar::Flag(false)));
    reconcile_devices(&mut registry, scan(3, GroupState::Partial, vec![empty]));
    assert!(registry.devices()[0].local_packages.is_empty());
    assert!(registry.devices()[0].driver.is_none());
}

#[test]
fn an_unreadable_devnode_status_preserves_its_code_until_a_successful_query() {
    let mut registry = DeviceRegistry::new(ID);
    let mut before = camera("usb-1");
    before.device.started = Some(false);
    before.device.problem_code = Some(43);
    reconcile_devices(&mut registry, scan(1, GroupState::Complete, vec![before]));
    reconcile_devices(
        &mut registry,
        scan(2, GroupState::Partial, vec![camera("usb-1")]),
    );
    assert_eq!(registry.devices()[0].problem_code, Some(43));
    let mut fresh = camera("usb-1");
    fresh.device.started = Some(true);
    reconcile_devices(&mut registry, scan(3, GroupState::Partial, vec![fresh]));
    assert_eq!(registry.devices()[0].problem_code, None);
    assert_eq!(registry.devices()[0].started, Some(true));
}

#[test]
fn an_older_enumeration_cannot_remove_the_replacement_by_omission_or_explicit_status() {
    for omitted in [true, false] {
        let mut registry = DeviceRegistry::new(ID);
        let disk = FoundDevice::new("disk-bridge", "disk", "Учебный диск");
        let storage = |generation, serial: &str| {
            let mut item = disk.clone();
            item.witness = Some(serial.into());
            let mut probe = scan(generation, GroupState::Complete, vec![item]);
            probe.poll.group = Group::Storage;
            probe
        };
        reconcile_devices(
            &mut registry,
            scan(1, GroupState::Complete, vec![disk.clone()]),
        );
        reconcile_devices(&mut registry, storage(2, "Old"));
        reconcile_devices(&mut registry, storage(9, "New"));
        let current = registry.lookup(&disk.key).unwrap().clone();
        let mut gone = disk.clone();
        gone.device.problem_code = Some(45);
        let stale = scan(
            8,
            GroupState::Complete,
            if omitted { vec![] } else { vec![gone] },
        );
        assert!(reconcile_devices(&mut registry, stale).is_empty());
        assert_eq!(registry.devices()[1].present, Some(true));
        assert_eq!(
            reconcile_devices(&mut registry, scan(10, GroupState::Complete, vec![])),
            [DeviceChange::Removed(current)]
        );
    }
}

#[test]
fn a_new_status_for_an_already_absent_device_updates_it_without_another_removal() {
    let mut registry = DeviceRegistry::new(ID);
    let mut node = camera("historical");
    reconcile_devices(
        &mut registry,
        scan(1, GroupState::Complete, vec![node.clone()]),
    );
    let id = registry.lookup(&node.key).unwrap().clone();
    reconcile_devices(&mut registry, scan(2, GroupState::Complete, vec![]));
    node.device.problem_code = Some(45);
    let events = reconcile_devices(&mut registry, scan(3, GroupState::Complete, vec![node]));
    assert_eq!(events, [DeviceChange::Updated(id)]);
}

#[test]
fn skipping_a_stale_node_still_applies_other_omissions_only_for_complete_scans() {
    for state in [GroupState::Complete, GroupState::Partial] {
        let mut registry = DeviceRegistry::new(ID);
        let mut disk = FoundDevice::new("disk", "disk", "Накопитель");
        let preview = camera("preview");
        reconcile_devices(
            &mut registry,
            scan(1, GroupState::Complete, vec![disk.clone(), preview.clone()]),
        );
        let id = registry.lookup(&preview.key).unwrap().clone();
        let mut storage = scan(9, GroupState::Complete, vec![disk.clone()]);
        storage.poll.group = Group::Storage;
        reconcile_devices(&mut registry, storage);
        disk.device.problem_code = Some(45);
        let changes = reconcile_devices(&mut registry, scan(8, state, vec![disk]));
        assert_eq!(registry.devices()[0].present, Some(true));
        if state == GroupState::Complete {
            assert_eq!(changes, [DeviceChange::Removed(id)]);
            assert_eq!(registry.devices()[1].present, Some(false));
        } else {
            assert!(changes.is_empty());
            assert_eq!(registry.devices()[1].present, Some(true));
        }
    }
}
