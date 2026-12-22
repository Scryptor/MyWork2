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
