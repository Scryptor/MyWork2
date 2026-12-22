mod support;

use pcd::*;
use std::sync::Arc;
use support::*;

#[test]
fn protection_survives_completed_inspection() {
    let mut session = Session::start(ID, at(0), CollectionMode::Full);
    let start = stress(&mut session);
    session.apply(start).unwrap();
    session.apply(Event::Tick(at(4_000))).unwrap();
    session
        .apply(Event::RunStopped(StopReason::SensorLost))
        .unwrap();
    let stopped = session.snapshot(at(4_000));
    assert_eq!(stopped.state, State::Running);
    assert_eq!(stopped.run.stopped_at_ms, Some(4_000));
    assert_eq!(stopped.run.phases[0].end_ms, Some(4_000));

    session.apply(Event::Tick(at(5_000))).unwrap();
    assert!(
        session
            .apply(Event::RunStopped(StopReason::Manual))
            .is_err()
    );
    let camera = session.register_device("camera", "Demo Camera").unwrap();
    session
        .apply(check(
            CheckId::CameraPreview,
            Some(&camera),
            CheckStatus::Passed,
        ))
        .unwrap();
    session.apply(Event::Complete).unwrap();
    let r = session.snapshot(at(6_000));
    assert_eq!(r.state, State::Completed);
    assert_eq!(r.stop_reason, None);
    assert_eq!(r.run.state, RunState::Protected);
    assert_eq!(r.run.stop_reason, Some(StopReason::SensorLost));
    assert_eq!(r.run.stopped_at_ms, Some(4_000));
    assert_eq!(r.checks[0].device.as_ref(), Some(&camera));
    assert_eq!(r.checks[0].status, CheckStatus::Passed);
    assert!(stopped.checks.is_empty());
    assert_eq!(r.revision, stopped.revision + 1);
    assert!(session.apply(Event::Complete).is_err());
    assert_eq!(session.take_milestone().unwrap().0, Milestone::RunEnded);
    let (kind, final_report) = session.take_milestone().unwrap();
    assert_eq!(kind, Milestone::InspectionCompleted);
    assert!(Arc::ptr_eq(&r, &final_report));
    assert!(session.take_milestone().is_none());
}

#[test]
fn partial_manual_then_auto_then_refresh() {
    let mut session = Session::start(ID, at(0), CollectionMode::Full);
    for group in [
        Group::System,
        Group::Pnp,
        Group::Power,
        Group::Events,
        Group::Sensors,
        Group::Network,
    ] {
        let poll = session.poll(group).unwrap();
        let state = if group == Group::Power {
            GroupState::Denied
        } else {
            GroupState::Complete
        };
        session.apply(Event::GroupFinished { poll, state }).unwrap();
    }
    let old = session.poll(Group::Storage).unwrap();
    let r = session.snapshot(at(1_000));
    assert_eq!(r.revision, 1);
    assert_eq!(r.stage, Stage::Before);
    assert_eq!(r.collection.auto_at_ms, None);
    assert_eq!(r.collection.groups[&Group::Storage], GroupState::Running);
    session.apply(Event::Tick(at(14_999))).unwrap();
    assert!(session.take_milestone().is_none());
    session.apply(Event::Tick(at(15_000))).unwrap();
    let (event, automatic) = session.take_milestone().unwrap();
    assert_eq!(event, Milestone::InventoryReady);
    let r = session.snapshot(at(15_000));
    assert!(Arc::ptr_eq(&r, &automatic));
    assert_eq!(r.revision, 2);
    assert_eq!(r.collection.auto_at_ms, Some(15000));
    assert_eq!(r.collection.groups[&Group::Storage], GroupState::Timeout);
    assert_eq!(r.collection.groups[&Group::Power], GroupState::Denied);

    session.apply(Event::Tick(at(45_000))).unwrap();
    session.apply(Event::Refresh(Group::Storage)).unwrap();
    let poll = session.poll(Group::Storage).unwrap();
    assert_ne!(old, poll);
    session
        .apply(Event::GroupFinished {
            poll: old,
            state: GroupState::Denied,
        })
        .unwrap();
    assert_eq!(session.poll(Group::Storage), Some(poll));
    session
        .apply(Event::GroupFinished {
            poll,
            state: GroupState::Complete,
        })
        .unwrap();
    let refreshed = session.snapshot(at(45_000));
    assert_eq!(refreshed.revision, 3);
    assert_eq!(refreshed.collection.auto_at_ms, Some(15000));
    assert_eq!(
        refreshed.collection.groups[&Group::Storage],
        GroupState::Complete
    );
    assert_eq!(
        automatic.collection.groups[&Group::Storage],
        GroupState::Timeout
    );
    assert!(session.take_milestone().is_none());
}

#[test]
fn early_finish_interrupts_pending_sources_without_inventory_ready() {
    let mut session = Session::start(ID, at(0), CollectionMode::Full);
    let poll = session.poll(Group::Pnp).unwrap();
    session.apply(Event::Tick(at(700))).unwrap();
    session.apply(Event::Complete).unwrap();
    assert!(
        session
            .apply(Event::GroupFinished {
                poll,
                state: GroupState::Complete
            })
            .is_err()
    );
    let r = session.snapshot(at(16_000));
    assert_eq!(r.collection.auto_at_ms, None);
    assert!(
        r.collection
            .groups
            .values()
            .all(|s| *s == GroupState::Interrupted)
    );
    assert_eq!(
        session.take_milestone().unwrap().0,
        Milestone::InspectionCompleted
    );
    assert!(session.take_milestone().is_none());
}

#[test]
fn selected_to_full_keeps_attempts() {
    let mut session = Session::start(ID, at(0), CollectionMode::Selected);
    session
        .apply(Event::SetOrder(Some(Order::Number("1050".into()))))
        .unwrap();
    session
        .apply(check(CheckId::KeyboardKeys, None, CheckStatus::Passed))
        .unwrap();
    let r = session.snapshot(at(18_000));
    assert_eq!(r.collection.mode, CollectionMode::Selected);
    assert_eq!(r.collection.auto_at_ms, None);
    assert_eq!(r.collection.groups.len(), 7);
    assert!(
        r.collection
            .groups
            .values()
            .all(|s| *s == GroupState::NotRequested)
    );
    assert_eq!(r.stage, Stage::Standalone);
    assert_eq!(r.checks.len(), 1);
    assert_eq!(r.checks[0].id, CheckId::KeyboardKeys);
    assert_eq!(r.checks[0].attempt, 1);
    assert!(r.devices.is_empty() && r.inventory.is_empty() && r.history.is_empty());
    assert_eq!(r.machine.model, None);
    assert_eq!(r.machine.serial, None);
    assert_eq!(r.run.mode, RunMode::None);
    assert!(r.channels.is_empty() && r.samples.is_empty());
    assert!(session.take_milestone().is_none());

    session.apply(Event::SetStage(Stage::After)).unwrap();
    session.apply(Event::BeginFullInspection).unwrap();
    let poll = session.poll(Group::System).unwrap();
    session.apply(Event::BeginFullInspection).unwrap();
    assert_eq!(session.poll(Group::System), Some(poll));
    let full = session.snapshot(at(18_100));
    assert_eq!(full.collection.mode, CollectionMode::Full);
    assert_eq!(full.stage, Stage::After);
    assert_eq!(full.report_id, ID);
    assert_eq!(full.order, Some(Order::Number("1050".into())));
    assert_eq!(full.checks, r.checks);
    assert_eq!(full.collection.auto_at_ms, None);
    assert!(
        full.collection
            .groups
            .values()
            .all(|s| *s == GroupState::Running)
    );
    assert_eq!(r.collection.mode, CollectionMode::Selected);
    session.apply(Event::Tick(at(33_000))).unwrap();
    assert_eq!(
        session.take_milestone().unwrap().0,
        Milestone::InventoryReady
    );
    assert!(session.take_milestone().is_none());
}

#[test]
fn two_actions_one_revision() {
    let mut session = Session::start(ID, at(0), CollectionMode::Selected);
    session
        .apply(check(CheckId::KeyboardKeys, None, CheckStatus::Failed))
        .unwrap();
    let saved = session.snapshot(at(100));
    session.apply(Event::SetStage(Stage::Standalone)).unwrap();
    session
        .apply(Event::SetDestination(Some(
            "192.0.2.1:8443".parse().unwrap(),
        )))
        .unwrap();
    let sent = session.snapshot(at(9_000));
    assert!(Arc::ptr_eq(&saved, &sent));
    assert_eq!(sent.revision, 1);
    assert_eq!(sent.captured_at, at(100).utc);
    assert_eq!(sent.elapsed_ms, 100);

    session
        .apply(check(CheckId::KeyboardKeys, None, CheckStatus::Skipped))
        .unwrap();
    let retry = session.snapshot(at(9_001));
    assert_eq!(retry.revision, 2);
    assert_eq!(retry.checks.len(), 2);
    assert_eq!(retry.checks[1].attempt, 2);
    assert_eq!(retry.checks[1].at_ms, 9000);
    assert_eq!(saved.checks.len(), 1);
    assert_eq!(
        retry
            .last_confirmed(CheckId::KeyboardKeys, None)
            .unwrap()
            .status,
        CheckStatus::Failed
    );
}

#[test]
fn new_machine_clears_destination() {
    let mut session = Session::start(ID, at(0), CollectionMode::Full);
    let address = "192.0.2.1:8443".parse().unwrap();
    session.apply(Event::SetDestination(Some(address))).unwrap();
    session
        .apply(Event::SetOrder(Some(Order::Number("1050".into()))))
        .unwrap();
    session
        .apply(Event::SetConsent(Some(Milestone::InspectionCompleted)))
        .unwrap();
    assert_eq!(session.destination(), Some(address));
    assert_eq!(session.consent(), Some(Milestone::InspectionCompleted));

    session = Session::start(
        uuid::uuid!("12ac347e-9fd9-45f1-b236-000000000002"),
        at(100),
        CollectionMode::Full,
    );
    assert_eq!(session.destination(), None);
    assert_eq!(session.consent(), None);
    let r = session.snapshot(at(100));
    assert_eq!(r.order, None);
    assert_eq!(r.elapsed_ms, 0);
    assert_eq!(r.revision, 1);
    assert_ne!(r.report_id, ID);
}

#[test]
fn consent_requires_a_future_event_and_the_same_order_stage_and_recipient() {
    let mut session = Session::start(ID, at(0), CollectionMode::Selected);
    let allow = || Event::SetConsent(Some(Milestone::InspectionCompleted));
    assert!(session.apply(allow()).is_err());
    session
        .apply(Event::SetDestination(Some(
            "192.0.2.1:8443".parse().unwrap(),
        )))
        .unwrap();
    assert!(session.apply(allow()).is_err());
    session
        .apply(Event::SetOrder(Some(Order::Barcode("00105\r\n".into()))))
        .unwrap();
    assert_eq!(
        session.snapshot(at(0)).order,
        Some(Order::Barcode("00105".into()))
    );
    assert!(
        session
            .apply(Event::SetConsent(Some(Milestone::InventoryReady)))
            .is_err()
    );
    for event in [
        Event::SetStage(Stage::Before),
        Event::SetOrder(Some(Order::Number("1050".into()))),
        Event::SetDestination(Some("192.0.2.2:8443".parse().unwrap())),
    ] {
        session.apply(allow()).unwrap();
        session.apply(event).unwrap();
        assert_eq!(session.consent(), None);
    }
    session.apply(Event::BeginFullInspection).unwrap();
    session
        .apply(Event::SetConsent(Some(Milestone::InventoryReady)))
        .unwrap();
    session.apply(Event::Tick(at(15_000))).unwrap();
    assert!(
        session
            .apply(Event::SetConsent(Some(Milestone::InventoryReady)))
            .is_err()
    );
}

#[test]
fn attempts_stay_with_their_device_and_open_attempts_close_in_place() {
    let mut session = Session::start(ID, at(0), CollectionMode::Selected);
    let first = session.register_device("camera", "Demo Camera").unwrap();
    let second = session.register_device("camera", "Demo Camera").unwrap();
    assert_ne!(first, second);
    let camera = |device, status| check(CheckId::CameraPreview, Some(device), status);
    session.apply(camera(&first, CheckStatus::Running)).unwrap();
    assert!(session.apply(camera(&first, CheckStatus::Running)).is_err());
    session
        .apply(Event::UpdateCheck {
            id: CheckId::CameraPreview,
            device: Some(first.clone()),
            attempt: 1,
            outcome: Outcome {
                status: CheckStatus::Failed,
                details: CheckDetails::default(),
                note: "Нет изображения".into(),
            },
        })
        .unwrap();
    session.apply(camera(&second, CheckStatus::Passed)).unwrap();
    session.apply(camera(&first, CheckStatus::Running)).unwrap();
    session
        .apply(check(CheckId::KeyboardKeys, None, CheckStatus::Pending))
        .unwrap();
    session.apply(Event::Complete).unwrap();
    let r = session.snapshot(at(0));
    assert_eq!(r.collection.groups[&Group::Pnp], GroupState::Partial);
    assert_eq!(r.collection.auto_at_ms, None);
    assert_eq!(
        r.checks.iter().map(|c| c.attempt).collect::<Vec<_>>(),
        [1, 1, 2, 1]
    );
    assert_eq!(r.checks[2].status, CheckStatus::Interrupted);
    assert_eq!(r.checks[3].status, CheckStatus::Pending);
    assert_eq!(
        r.last_confirmed(CheckId::CameraPreview, Some(&first))
            .unwrap()
            .status,
        CheckStatus::Failed
    );
    assert_eq!(
        r.last_confirmed(CheckId::CameraPreview, Some(&second))
            .unwrap()
            .status,
        CheckStatus::Passed
    );
    assert!(session.apply(camera(&second, CheckStatus::Failed)).is_err());
    assert!(Arc::ptr_eq(&r, &session.snapshot(at(5_000))));
}

#[test]
fn crash_interrupts_pending_and_running_attempts_only() {
    let mut session = Session::start(ID, at(0), CollectionMode::Selected);
    let camera = session.register_device("camera", "Demo Camera").unwrap();
    for status in [CheckStatus::Failed, CheckStatus::Running] {
        session
            .apply(check(CheckId::CameraPreview, Some(&camera), status))
            .unwrap();
    }
    session
        .apply(check(CheckId::KeyboardKeys, None, CheckStatus::Pending))
        .unwrap();
    session.apply(Event::Tick(at(3_200))).unwrap();
    session
        .apply(Event::Interrupt(InterruptReason::Crash))
        .unwrap();
    let r = session.snapshot(at(5_000));
    assert_eq!(r.stop_reason, Some(InterruptReason::Crash));
    assert_eq!(r.checks[0].status, CheckStatus::Failed);
    assert_eq!(r.checks[0].at_ms, 0);
    assert_eq!(r.checks[1].status, CheckStatus::Interrupted);
    assert_eq!(r.checks[1].at_ms, 3_200);
    assert_eq!(r.checks[2].status, CheckStatus::Interrupted);
    assert_eq!(r.checks[2].at_ms, 3_200);
}

#[test]
fn interruption_and_manual_stop_are_distinct_from_completion() {
    for (event, state, run_state, reason) in [
        (
            Event::Interrupt(InterruptReason::Crash),
            State::Interrupted,
            RunState::Interrupted,
            Some(StopReason::Crash),
        ),
        (
            Event::Interrupt(InterruptReason::Manual),
            State::Interrupted,
            RunState::Interrupted,
            Some(StopReason::Manual),
        ),
        (
            Event::Complete,
            State::Completed,
            RunState::Stopped,
            Some(StopReason::Manual),
        ),
        (
            Event::RunFinished,
            State::Running,
            RunState::Completed,
            None,
        ),
    ] {
        let mut session = Session::start(ID, at(0), CollectionMode::Full);
        let start = stress(&mut session);
        session.apply(start).unwrap();
        session.apply(Event::Tick(at(3_200))).unwrap();
        session.apply(event).unwrap();
        let r = session.snapshot(at(3_200));
        assert_eq!(r.state, state);
        assert_eq!(r.stop_reason.is_some(), state == State::Interrupted);
        assert_eq!(r.run.state, run_state);
        assert_eq!(r.run.stop_reason, reason);
        assert_eq!(r.run.stopped_at_ms, reason.map(|_| 3_200));
        assert_eq!(r.run.phases[0].end_ms, Some(3_200));
    }
}

#[test]
fn past_wall_clock_does_not_reverse_elapsed_time() {
    let mut session = Session::start(ID, at(1_000), CollectionMode::Selected);
    let now = Timestamp {
        utc: at(0).utc,
        ..at(8_000)
    };
    session.apply(Event::Tick(now)).unwrap();
    assert!(session.apply(Event::Tick(at(6_000))).is_err());
    session
        .apply(check(CheckId::KeyboardKeys, None, CheckStatus::Running))
        .unwrap();
    let r = session.snapshot(now);
    assert_eq!(r.elapsed_ms, 7_000);
    assert_eq!(r.checks[0].at_ms, 7_000);
    assert!(r.captured_at < r.started_at);
}

#[test]
fn invalid_inputs_leave_the_snapshot_unchanged() {
    let mut session = Session::start(ID, at(0), CollectionMode::Full);
    let mut another = Session::start(
        uuid::uuid!("12ac347e-9fd9-45f1-b236-000000000002"),
        at(0),
        CollectionMode::Full,
    );
    let foreign = another.register_device("camera", "Demo").unwrap();
    let r = session.snapshot(at(0));
    for order in [
        Order::Number("0006".into()),
        Order::Number("0".into()),
        Order::Number("+1".into()),
        Order::Number("9223372036854775808".into()),
        Order::Barcode("code\t".into()),
        Order::Barcode("".into()),
        Order::Barcode("1".repeat(129)),
    ] {
        assert!(session.apply(Event::SetOrder(Some(order))).is_err());
    }
    assert!(
        session
            .apply(check(
                CheckId::CameraPreview,
                Some(&foreign),
                CheckStatus::Passed
            ))
            .is_err()
    );
    assert!(session.apply(Event::RunFinished).is_err());
    assert!(
        session
            .apply(Event::GroupFinished {
                poll: session.poll(Group::Storage).unwrap(),
                state: GroupState::NotRequested,
            })
            .is_err()
    );
    session
        .apply(Event::GroupFinished {
            poll: another.poll(Group::Storage).unwrap(),
            state: GroupState::Complete,
        })
        .unwrap();
    assert!(Arc::ptr_eq(&r, &session.snapshot(at(200))));
}

#[test]
fn report_preserves_v1_names_and_excludes_session_and_sample_data() {
    let mut session = Session::start(ID, at(0), CollectionMode::Full);
    let start = stress(&mut session);
    session.apply(start).unwrap();
    session
        .apply(Event::SetDestination(Some(
            "192.0.2.1:8443".parse().unwrap(),
        )))
        .unwrap();
    session.apply(Event::SetNote("Проверка".into())).unwrap();
    let camera = session.register_device("camera", "Demo Camera").unwrap();
    let mut event = check(CheckId::CameraPreview, Some(&camera), CheckStatus::Passed);
    if let Event::RecordCheck { outcome, .. } = &mut event {
        outcome.details.moving_frames = Some(true);
    }
    session.apply(event).unwrap();
    let r = session.snapshot(at(30));
    let json = serde_json::to_value(&*r).unwrap();
    assert_eq!(json["format_version"], 1);
    assert_eq!(json["collection"]["groups"]["pnp"], "running");
    assert_eq!(json["checks"][0]["id"], "camera.preview");
    assert_eq!(
        json["checks"][0]["details"],
        serde_json::json!({"moving_frames":true})
    );
    assert_eq!(json["run"]["profile"]["limits"][0]["max_degC"], 99.0);
    assert_eq!(json["channels"][0]["unit"], "degC");
    assert_eq!(json["note"], "Проверка");
    assert!(json["started_at"].as_str().unwrap().ends_with('Z'));
    assert!(json.get("samples").is_none());
    assert!(!json.to_string().contains("192.0.2.1"));
    assert_eq!(serde_json::from_value::<Report>(json).unwrap(), *r);
}

#[test]
fn refresh_during_initial_collection_does_not_delay_inventory_ready() {
    let mut session = Session::start(ID, at(0), CollectionMode::Full);
    let first = session.poll(Group::Pnp).unwrap();
    session
        .apply(Event::GroupFinished {
            poll: first,
            state: GroupState::Complete,
        })
        .unwrap();
    session.apply(Event::Tick(at(1_000))).unwrap();
    session.apply(Event::Refresh(Group::Pnp)).unwrap();
    for group in [
        Group::System,
        Group::Storage,
        Group::Power,
        Group::Events,
        Group::Sensors,
        Group::Network,
    ] {
        let poll = session.poll(group).unwrap();
        session
            .apply(Event::GroupFinished {
                poll,
                state: GroupState::Unsupported,
            })
            .unwrap();
    }
    let (kind, initial) = session.take_milestone().unwrap();
    assert_eq!(kind, Milestone::InventoryReady);
    assert_eq!(initial.collection.auto_at_ms, Some(1_000));
    assert_eq!(initial.collection.groups[&Group::Pnp], GroupState::Complete);
    assert_ne!(session.poll(Group::Pnp).unwrap(), first);
    session.apply(Event::Tick(at(16_000))).unwrap();
    let r = session.snapshot(at(16_000));
    assert_eq!(r.collection.auto_at_ms, Some(1_000));
    assert_eq!(r.collection.groups[&Group::Pnp], GroupState::Timeout);
    assert!(session.take_milestone().is_none());
}

#[test]
fn same_position_in_another_session_is_not_the_same_device() {
    let mut first = Session::start(ID, at(0), CollectionMode::Selected);
    let camera = first.register_device("camera", "Demo").unwrap();
    let mut second = Session::start(
        uuid::uuid!("12ac347e-9fd9-45f1-b236-000000000002"),
        at(0),
        CollectionMode::Selected,
    );
    let other = second.register_device("camera", "Demo").unwrap();
    assert_ne!(camera, other);
    let stale = check(CheckId::CameraPreview, Some(&camera), CheckStatus::Passed);
    assert_eq!(second.apply(stale), Err(SessionError::UnknownDevice));
}

#[test]
fn run_channels_cannot_shadow_devices_system_or_each_other() {
    let mut session = Session::start(ID, at(0), CollectionMode::Selected);
    let cpu = session.register_device("cpu", "Demo CPU").unwrap();
    let channel = |id: &str| Channel {
        id: id.into(),
        device: cpu.clone(),
        metric: "package_temperature".into(),
        unit: Unit::DegC,
        source: "demo".into(),
    };
    let monitor = |channels| Event::RunStarted {
        profile: None,
        power: Power::Ac,
        channels,
    };
    for channels in [
        vec![channel(cpu.as_str())],
        vec![channel("system")],
        vec![channel("temp"), channel("temp")],
    ] {
        assert_eq!(
            session.apply(monitor(channels)),
            Err(SessionError::InvalidRun)
        );
    }
    session.apply(monitor(vec![channel("temp")])).unwrap();
    let r = session.snapshot(at(0));
    assert_eq!(r.run.mode, RunMode::Monitor);
    assert_eq!(r.run.phases[0].phase, PhaseKind::Observe);
    assert_eq!(r.collection.groups[&Group::Sensors], GroupState::Partial);
    session
        .apply(Event::RunStopped(StopReason::Manual))
        .unwrap();
    assert_eq!(
        session.apply(monitor(vec![channel("temp")])),
        Err(SessionError::InvalidTransition)
    );
    session.apply(Event::Complete).unwrap();
    let r = session.snapshot(at(0));
    assert_eq!(r.run.state, RunState::Stopped);
    assert_eq!(r.run.stop_reason, Some(StopReason::Manual));
    assert_eq!(r.run.stopped_at_ms, Some(0));
}

fn camera_at_port(witness: &str) -> FoundDevice {
    let mut camera = FoundDevice::new("USB-5", "camera", "Камера");
    camera.witness = Some(witness.into());
    camera
}

#[test]
fn reselecting_a_replaced_camera_interrupts_only_its_active_attempt() {
    let mut session = Session::start(ID, at(0), CollectionMode::Selected);
    let id = session.register_instance(camera_at_port("before")).unwrap();
    let other = session
        .register_instance(FoundDevice::new("USB-6", "camera", "Камера"))
        .unwrap();
    session
        .apply(check(
            CheckId::CameraPreview,
            Some(&id),
            CheckStatus::Failed,
        ))
        .unwrap();
    for device in [&id, &other] {
        session
            .apply(check(
                CheckId::CameraPreview,
                Some(device),
                CheckStatus::Running,
            ))
            .unwrap();
    }
    let old = session.snapshot(at(500));
    assert_eq!(
        session.register_instance(camera_at_port("before")).unwrap(),
        id
    );
    session.apply(Event::Tick(at(710))).unwrap();
    let next = session.register_instance(camera_at_port("after")).unwrap();
    let report = session.snapshot(at(720));
    assert_ne!(id, next);
    assert_eq!(report.checks[0].status, CheckStatus::Failed);
    assert_eq!(report.checks[1].status, CheckStatus::Interrupted);
    assert_eq!(
        report.checks[1].details.reason,
        Some(CheckReason::DeviceLost)
    );
    assert_eq!(report.checks[1].at_ms, 710);
    assert_eq!(report.checks[2].status, CheckStatus::Running);
    assert_eq!(old.checks[1].status, CheckStatus::Running);
    assert!(
        report
            .events
            .iter()
            .any(|e| e.kind == "device_removed" && e.target.as_deref() == Some(id.as_str()))
    );
    report::validate(&report).unwrap();
}

#[test]
fn explicit_selection_and_unplug_report_loss_once_while_a_probe_is_outstanding() {
    let mut session = Session::start(ID, at(0), CollectionMode::Selected);
    let first = session.register_instance(camera_at_port("one")).unwrap();
    let mut lost = vec![];
    session
        .apply(check(
            CheckId::CameraPreview,
            Some(&first),
            CheckStatus::Running,
        ))
        .unwrap();
    let second = session
        .register_instance_with_loss(camera_at_port("two"), |id| lost.push(id.clone()))
        .unwrap();
    assert_eq!(lost, std::slice::from_ref(&first));
    assert_ne!(first, second);
    session
        .apply(check(
            CheckId::CameraPreview,
            Some(&second),
            CheckStatus::Running,
        ))
        .unwrap();
    session.apply(Event::BeginFullInspection).unwrap();
    let stale = session.poll(Group::Pnp).unwrap();
    session.apply(Event::Tick(at(120))).unwrap();
    let changes = session
        .disconnect_instances([DeviceKey::new("USB-5"), DeviceKey::new("usb-5")], |id| {
            lost.push(id.clone())
        })
        .unwrap();
    assert_eq!(changes, [DeviceChange::Removed(second.clone())]);
    assert_eq!(lost, [first, second.clone()]);
    assert_eq!(session.view().checks[1].status, CheckStatus::Interrupted);
    assert_eq!(session.view().checks[1].at_ms, 120);
    let third = session.register_instance(camera_at_port("three")).unwrap();
    session.apply(Event::Tick(at(14_999))).unwrap();
    let mut stale_row = camera_at_port("two");
    stale_row.set("model", "setupapi", inventory::text("Устаревший ответ"));
    session
        .merge_probe(
            stale,
            inventory::ProbeResult::devices(Group::Pnp, GroupState::Complete, vec![stale_row]),
            |_| panic!(),
        )
        .unwrap();
    let snap = session.snapshot(at(14_999));
    assert_eq!(snap.collection.groups[&Group::Pnp], GroupState::Partial);
    assert_eq!(session.device_id(&DeviceKey::new("usb-5")), Some(&third));
    assert!(!snap.inventory.iter().any(|e| e.key == "model"));
    assert_eq!(snap.devices.len(), 3);
    report::validate(&snap).unwrap();
}

#[test]
fn selecting_a_historical_device_publishes_the_row_without_an_arrival_event() {
    let mut session = Session::start(ID, at(0), CollectionMode::Selected);
    let mut camera = camera_at_port("last");
    camera.device.problem_code = Some(45);
    let id = session.register_instance(camera).unwrap();
    let snapshot = session.snapshot(at(100));
    assert_eq!(snapshot.devices.len(), 1);
    assert_eq!(snapshot.devices[0].id, id);
    assert_eq!(snapshot.devices[0].present, Some(false));
    assert!(snapshot.events.is_empty());
    report::validate(&snapshot).unwrap();
}
