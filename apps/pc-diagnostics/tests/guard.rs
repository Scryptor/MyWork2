#[allow(dead_code)]
mod support;
use pcd::{
    load::*,
    telemetry::{Adapter, Metric, PciAddress},
    *,
};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, Instant};
use support::*;

// Свидетельство имеет другой тип, чем у физического источника.
// Даже успешный результат этого допуска нельзя отдать исполнителю Windows.
#[derive(Clone, Debug)]
struct Bench;

fn proof(channel: Channel) -> LimitEvidence<Bench> {
    LimitEvidence {
        authority: Bench,
        channel,
        generation: 7,
        source: Boundary::Device,
        metric: Metric::GpuTemperature,
        rule: "bench.gpu.1".into(),
        boundary_degc: 85.,
        margin_degc: 5.,
    }
}

fn rig() -> (Session, ProfileRequest, Capabilities<Bench>) {
    let mut session = Session::start(ID, at(0), CollectionMode::Selected);
    let gpu = session
        .register_device("gpu", "Неизвестная модель")
        .unwrap();
    session
        .register_device("gpu", "Неизвестная модель")
        .unwrap();
    session.register_device("camera", "Камера").unwrap();
    let mut devices = session.view().devices.clone();
    for (device, bus) in devices.iter_mut().zip([2, 4]) {
        device.hardware_ids = vec![r"PCI\VEN_1234&DEV_5678&SUBSYS_12345678&REV_01".into()];
        device.location = Some(format!("pci:{bus}:0:0"));
    }
    let adapters = [2, 4].map(|bus| Adapter {
        luid: bus.into(),
        vendor_id: 0x1234,
        device_id: 0x5678,
        subsystem_id: Some(0x12345678),
        location: PciAddress::new(bus, 0, 0),
    });
    let channel = Metric::GpuTemperature.channel(&gpu);
    let sample = ControlSample {
        channel: channel.clone(),
        generation: 7,
        sequence: 1,
        measured_ms: 0,
        value: 50.,
    };
    let request = ProfileRequest {
        algorithm: "bench1".into(),
        targets: vec![gpu],
        requested: vec![Workload::Gpu],
        idle_s: 0,
        load_s: 600,
        cooldown_s: 180,
    };
    let caps = Capabilities {
        now_ms: 0,
        generation: 7,
        power: Power::Ac,
        devices,
        adapters: adapters.into(),
        samples: vec![sample],
        evidence: vec![proof(channel)],
        recording: None,
    };
    (session, request, caps)
}

#[test]
fn unlisted_model_with_verified_device_limit() {
    let (_, mut request, mut caps) = rig();
    assert!(admit(&request, &caps).is_ok());
    let run = admit(&request, &caps).unwrap();
    assert_eq!(run.adapter().unwrap().luid, 2);
    assert_eq!(run.profile().limits[0].max_degc, 80.);
    assert_eq!(run.profile().limits[0].source, LimitSource::Device);
    assert_eq!(run.profile().limits[0].rule, "bench.gpu.1");
    caps.evidence[0].channel.metric = "gpu_memory_temperature".into();
    assert!(admit(&request, &caps).is_err());
    caps.evidence[0].channel = caps.samples[0].channel.clone();
    for source in [Boundary::EmergencyShutdown, Boundary::Report] {
        caps.evidence[0].source = source;
        assert!(admit(&request, &caps).is_err());
    }
    caps.evidence[0].source = Boundary::Device;
    caps.adapters[0].location = PciAddress::new(4, 0, 0);
    assert!(admit(&request, &caps).is_err());
    caps.adapters[0].location = PciAddress::new(2, 0, 0);
    caps.now_ms = 3001;
    assert!(admit(&request, &caps).is_err());
    caps.now_ms = 3000;
    assert!(admit(&request, &caps).is_ok());
    request.targets.push(caps.devices[1].id.clone());
    assert!(admit(&request, &caps).is_err());
    assert_eq!(request.targets.len(), 2);
}

#[test]
fn technical_data_must_match_exact_revision_and_the_strictest_rule_wins() {
    let (_, request, mut caps) = rig();
    let d = &caps.devices[0];
    let mut data = caps.evidence[0].clone();
    data.source = Boundary::Manufacturer {
        hardware_id: d.hardware_ids[0].replace("REV_01", "REV_02"),
    };
    data.margin_degc = 7.;
    assert!(resolve_limit(d, &[data.clone()]).is_err());
    data.source = Boundary::Manufacturer {
        hardware_id: d.hardware_ids[0].clone(),
    };
    caps.evidence.push(data);
    let run = admit(&request, &caps).unwrap();
    assert_eq!(run.profile().limits[0].max_degc, 78.);
    assert_eq!(
        run.profile().limits[0].source,
        LimitSource::ManufacturerSpec
    );
    caps.samples[0].value = 78.;
    assert!(admit(&request, &caps).is_err());
    caps.samples[0].value = f64::NAN;
    assert!(admit(&request, &caps).is_err());
}

fn pulse(guard: &mut Guard, at: u64) {
    assert_eq!(
        guard.tick(at, GuardEvent::Heartbeat(at)),
        Decision::Continue(PhaseKind::Load)
    );
}

#[test]
fn stale_sensor_stops_all_workers() {
    let (_, request, caps) = rig();
    for mode in 0..5 {
        let run = admit(&request, &caps).unwrap();
        let mut guard = Guard::new(&run);
        for now in [500, 1000, 1500, 2000, 2500, 3000] {
            pulse(&mut guard, now);
            let mut sample = caps.samples[0].clone();
            sample.measured_ms = now;
            sample.sequence += now;
            match mode {
                0 => sample.sequence = 1,
                1 => sample.channel.device = caps.devices[1].id.clone(),
                2 => sample.generation = 6,
                3 => sample.measured_ms = 0,
                4 => sample.value = f64::NAN,
                _ => unreachable!(),
            }
            assert_eq!(
                guard.tick(now, GuardEvent::Measurement(sample)),
                Decision::Continue(PhaseKind::Load)
            );
        }
        assert_eq!(
            guard.tick(3001, GuardEvent::Timer),
            Decision::Stop(StopReason::SensorLost)
        );
        assert_eq!(
            guard.tick(4000, GuardEvent::Heartbeat(4000)),
            Decision::Stop(StopReason::SensorLost)
        );
    }
}

#[test]
fn renewed_equal_measurement_is_fresh_and_at_threshold_stops_immediately() {
    let (_, request, caps) = rig();
    let mut guard = Guard::new(&admit(&request, &caps).unwrap());
    for now in [500, 1000, 1500, 2000, 2500, 3000] {
        pulse(&mut guard, now);
    }
    let mut sample = caps.samples[0].clone();
    sample.measured_ms = 3000;
    sample.sequence = 2;
    guard.tick(3000, GuardEvent::Measurement(sample.clone()));
    pulse(&mut guard, 3100);
    sample.measured_ms = 3101;
    sample.sequence = 3;
    sample.value = 80.;
    assert_eq!(
        guard.tick(3101, GuardEvent::Measurement(sample)),
        Decision::Stop(StopReason::Temperature)
    );
}

#[test]
fn stop_events_are_sticky_and_an_unrelated_device_does_not_interfere() {
    let (_, request, caps) = rig();
    for (event, reason) in [
        (GuardEvent::Power(Power::Battery), StopReason::PowerChange),
        (GuardEvent::Sleep, StopReason::Sleep),
        (GuardEvent::CalculationError, StopReason::CalculationError),
        (GuardEvent::WorkerLost, StopReason::WorkerLost),
        (GuardEvent::CollectorLost, StopReason::SensorLost),
        (GuardEvent::Manual, StopReason::Manual),
        (
            GuardEvent::DeviceLost(request.targets[0].clone()),
            StopReason::DeviceLost,
        ),
        (
            GuardEvent::BindingLost(request.targets[0].clone()),
            StopReason::DeviceLost,
        ),
    ] {
        let mut guard = Guard::new(&admit(&request, &caps).unwrap());
        assert_eq!(
            guard.tick(1, GuardEvent::DeviceLost(caps.devices[2].id.clone())),
            Decision::Continue(PhaseKind::Load)
        );
        assert_eq!(guard.tick(2, event), Decision::Stop(reason));
        assert_eq!(
            guard.tick(3, GuardEvent::Power(Power::Ac)),
            Decision::Stop(reason)
        );
    }
    let mut guard = Guard::new(&admit(&request, &caps).unwrap());
    assert_eq!(
        guard.tick(599, GuardEvent::Timer),
        Decision::Continue(PhaseKind::Load)
    );
    assert_eq!(
        guard.tick(600, GuardEvent::Heartbeat(600)),
        Decision::Stop(StopReason::WindowTimeout)
    );
}

#[test]
fn supervision_revokes_without_input_or_window_and_before_publication() {
    let (_, request, caps) = rig();
    let now = Arc::new(AtomicU64::new(0));
    let clock = now.clone();
    let run = admit(&request, &caps).unwrap();
    let supervisor = Supervisor::start(&run, move || clock.load(Ordering::Acquire)).unwrap();
    let cpu = supervisor.lease();
    let gpu = supervisor.lease();
    let until = Instant::now() + Duration::from_secs(1);
    while !cpu.permits(0) && Instant::now() < until {
        std::thread::yield_now();
    }
    assert!(gpu.permits(599));
    assert!(!gpu.permits(600));
    now.store(600, Ordering::Release);
    let until = Instant::now() + Duration::from_secs(1);
    while supervisor.outcome().is_none() && Instant::now() < until {
        std::thread::yield_now();
    }
    let stop = supervisor.outcome().unwrap();
    assert_eq!(stop.reason, Some(StopReason::WindowTimeout));
    assert_eq!(stop.at_ms, 600);
    assert!(!cpu.permits(1) && !gpu.permits(1));
}

#[test]
fn monitor_transition_preserves_prefix_and_rejects_missing_channels_and_overrun() {
    let (mut session, mut request, mut caps) = rig();
    let channel = caps.samples[0].channel.clone();
    session
        .apply(Event::RunStarted {
            power: Power::Ac,
            channels: vec![channel.clone()],
            profile: None,
        })
        .unwrap();
    session
        .record_sample(Sample {
            t_ms: 0,
            values: vec![Some(55.)],
        })
        .unwrap();
    session.apply(Event::Tick(at(1000))).unwrap();
    caps.now_ms = 1000;
    caps.recording = Some(Recording::from_report(session.view()).unwrap());
    let mut other = channel.clone();
    other.source = "other".into();
    caps.recording.as_mut().unwrap().channels = vec![other];
    assert!(matches!(admit(&request, &caps), Err(Refusal::NewRecording)));
    caps.recording.as_mut().unwrap().channels = vec![channel];
    request.load_s = 14_400;
    request.cooldown_s = 0;
    assert!(matches!(admit(&request, &caps), Err(Refusal::NewRecording)));
    request.idle_s = 1;
    request.load_s = 1;
    request.cooldown_s = 1;
    let run = admit(&request, &caps).unwrap();
    session.begin_profile(&run, &[]).unwrap();
    assert_eq!(session.view().samples[0].values[0], Some(55.));
    let mut guard = Guard::new(&run);
    for now in [1500, 2000, 2500, 3000, 3500, 4000] {
        session.apply(Event::Tick(at(now))).unwrap();
        let step = guard.tick(now, GuardEvent::Heartbeat(now));
        if now == 2000 {
            assert_eq!(step, Decision::Continue(PhaseKind::Load));
            session.profile_phase(PhaseKind::Load, now).unwrap();
            session.worker_started(Workload::Gpu, 0, 0).unwrap();
        } else if now == 3000 {
            assert_eq!(step, Decision::Continue(PhaseKind::Cooldown));
            session.profile_phase(PhaseKind::Cooldown, now).unwrap();
        } else if now == 4000 {
            assert_eq!(step, Decision::Complete);
            session.apply(Event::RunFinished).unwrap();
        }
    }
    let final_report = session.snapshot(at(4000));
    assert_eq!(final_report.run.phases.len(), 4);
    assert_eq!(final_report.run.phases[0].end_ms, Some(1000));
    assert_eq!(final_report.run.phases[3].end_ms, Some(4000));
    report::encode(&final_report).unwrap();
}

#[test]
fn a_delayed_protection_snapshot_keeps_its_instant_and_later_camera_attempt() {
    let (mut session, request, caps) = rig();
    let run = admit(&request, &caps).unwrap();
    session.begin_profile(&run, &[]).unwrap();
    session.worker_started(Workload::Gpu, 0, 0).unwrap();
    session
        .record_sample(Sample {
            t_ms: 0,
            values: vec![Some(50.)],
        })
        .unwrap();
    session.apply(Event::Tick(at(2500))).unwrap();
    session.protect_at(1940, StopReason::SensorLost).unwrap();
    let (event, partial) = session.take_milestone().unwrap();
    assert_eq!(event, Milestone::RunEnded);
    assert_eq!(partial.run.stopped_at_ms, Some(1940));
    assert_eq!(partial.samples.len(), 1);
    assert!(
        partial
            .events
            .iter()
            .any(|e| e.kind == "protection" && e.at_ms == 1940)
    );
    report::encode(&partial).unwrap();
    session.workers_stopped(true).unwrap();
    session
        .apply(check(
            CheckId::CameraPreview,
            None,
            CheckStatus::Interrupted,
        ))
        .unwrap();
    session.apply(Event::Complete).unwrap();
    let (_, closed) = session.take_milestone().unwrap();
    assert_eq!(closed.run.stop_reason, Some(StopReason::SensorLost));
    assert!(closed.events.iter().any(|e| e.kind == "workers_stopped"));
    assert_eq!(closed.checks[0].id, CheckId::CameraPreview);
    assert!(session.take_milestone().is_none());
    report::encode(&closed).unwrap();
}

#[test]
fn memory_requires_both_available_bytes_and_every_processor_temperature() {
    let (mut session, mut request, mut caps) = rig();
    let ram = session.register_device("memory", "Память").unwrap();
    let cpu = session.register_device("cpu", "Процессор").unwrap();
    caps.devices.extend_from_slice(&session.view().devices[3..]);
    request.targets = vec![ram.clone()];
    request.requested = vec![Workload::Memory];
    assert!(admit(&request, &caps).is_err());
    let channel = Metric::PackageTemperature.channel(&cpu);
    caps.evidence.push(LimitEvidence {
        metric: Metric::PackageTemperature,
        ..proof(channel.clone())
    });
    caps.samples.push(ControlSample {
        channel,
        generation: 7,
        sequence: 1,
        measured_ms: 0,
        value: 50.,
    });
    assert!(admit(&request, &caps).is_err());
    let available = Metric::MemoryAvailable.channel(&ram);
    caps.samples.push(ControlSample {
        channel: available.clone(),
        generation: 7,
        sequence: 1,
        measured_ms: 0,
        value: 6_442_450_944.,
    });
    let run = admit(&request, &caps).unwrap();
    assert_eq!(run.required().len(), 2);
    let mut guard = Guard::new(&run);
    for now in [500, 1000, 1500, 2000, 2500, 3000] {
        pulse(&mut guard, now);
        let mut sample = caps.samples[1].clone();
        sample.measured_ms = now;
        sample.sequence = now;
        guard.tick(now, GuardEvent::Measurement(sample));
    }
    assert_eq!(
        guard.tick(3001, GuardEvent::Timer),
        Decision::Stop(StopReason::SensorLost)
    );
    session.register_device("cpu", "Процессор 2").unwrap();
    caps.devices
        .push(session.view().devices.last().unwrap().clone());
    assert!(admit(&request, &caps).is_err());
}

#[test]
fn no_completed_stress_before_any_confirmed_work_of_positive_duration() {
    for mode in 0..3 {
        let (mut session, mut request, caps) = rig();
        if mode == 0 {
            request.idle_s = 120;
        }
        session
            .begin_profile(&admit(&request, &caps).unwrap(), &[])
            .unwrap();
        if mode == 2 {
            session.worker_started(Workload::Gpu, 0, 0).unwrap();
        }
        assert!(session.apply(Event::RunFinished).is_err());
        assert_eq!(session.view().run.state, RunState::Running);
        assert!(session.take_milestone().is_none());
        session
            .apply(Event::RunStopped(StopReason::Manual))
            .unwrap();
        let (_, file) = session.take_milestone().unwrap();
        report::encode(&file).unwrap();
    }
}

#[test]
fn faster_protection_wins_against_immediate_stop_save_finish_and_close() {
    use pcd::ui::*;
    for action in [Action::Stop, Action::Save, Action::Close, Action::Finish] {
        let mut v = ViewState::new(LaunchMode::Inspect, at(0));
        reduce(&mut v, UiEvent::Action(Action::Charts));
        let (_, mut request, mut caps) = rig();
        let s = v.session_mut().unwrap();
        let id = s.register_device("gpu", "Карта").unwrap();
        request.targets[0] = id.clone();
        caps.devices[0].id = id.clone();
        caps.samples[0].channel = Metric::GpuTemperature.channel(&id);
        caps.evidence[0].channel = caps.samples[0].channel.clone();
        let run = admit(&request, &caps).unwrap();
        s.begin_profile(&run, &[]).unwrap();
        s.worker_started(Workload::Gpu, 1, 0).unwrap();
        let supervisor = Supervisor::start(&run, || 104).unwrap();
        v.connect_supervisor(supervisor.signals());
        supervisor.signals().send(GuardEvent::Sleep);
        reduce(&mut v, UiEvent::Action(action));
        if v.panel == Some(Panel::EndRun) {
            reduce(&mut v, UiEvent::Action(Action::Apply));
        }
        let report = v.report().unwrap();
        assert_eq!(
            report.run.stop_reason,
            Some(StopReason::Sleep),
            "{action:?}"
        );
        assert_eq!(report.run.stopped_at_ms, Some(104));
        assert_eq!(report.run.state, RunState::Protected);
        assert!(supervisor.lease().revoked());
    }
}

#[test]
fn an_adapter_rebound_to_another_luid_immediately_revokes_the_whole_run() {
    use pcd::ui::*;
    fn showing_graph(v: &mut ViewState) -> bool {
        v.reflow(760, 360).text().contains("40,0 °C")
    }
    let mut v = ViewState::new(LaunchMode::Inspect, at(0));
    reduce(&mut v, UiEvent::Action(Action::Charts));
    let (_, mut request, mut caps) = rig();
    let s = v.session_mut().unwrap();
    let mut device = FoundDevice::new("gpu:one", "gpu", "Карта");
    device.device.hardware_ids = caps.devices[0].hardware_ids.clone();
    device.device.location = caps.devices[0].location.clone();
    let id = s.register_instance(device.clone()).unwrap();
    request.targets[0] = id.clone();
    caps.devices[0].id = id.clone();
    caps.samples[0].channel = Metric::GpuTemperature.channel(&id);
    caps.evidence[0].channel = caps.samples[0].channel.clone();
    let run = admit(&request, &caps).unwrap();
    s.begin_profile(&run, &[]).unwrap();
    let supervisor = Supervisor::start(&run, || 110).unwrap();
    v.connect_supervisor(supervisor.signals());
    let report_id = v.report().unwrap().report_id;
    for (at_ms, luid) in [(100, 2), (110, 8)] {
        let mut group = SensorGroup::new(device.clone(), vec![Metric::GpuTemperature.display(40.)]);
        group.adapter = Some(Adapter {
            luid,
            ..caps.adapters[0]
        });
        reduce(
            &mut v,
            UiEvent::Readings(ChartFrame {
                report_id,
                at_ms,
                power: Power::Ac,
                groups: vec![group],
            }),
        );
        assert_eq!(supervisor.lease().revoked(), luid != 2);
        if luid == 2 {
            reduce(&mut v, UiEvent::Tick(at(100)));
            assert_eq!(v.report().unwrap().samples.len(), 1);
            assert_eq!(v.report().unwrap().samples[0].values, [Some(40.)]);
            assert!(showing_graph(&mut v));
        }
    }
    assert_eq!(
        supervisor.outcome().unwrap().reason,
        Some(StopReason::DeviceLost)
    );
}

#[test]
fn leases_never_outlive_the_deadline_of_the_last_verified_temperature() {
    let (_, request, mut caps) = rig();
    caps.now_ms = 3000;
    let run = admit(&request, &caps).unwrap();
    let supervisor = Supervisor::start(&run, || 3000).unwrap();
    let lease = supervisor.lease();
    let until = Instant::now() + Duration::from_secs(1);
    while !lease.permits(3000) && Instant::now() < until {
        std::thread::yield_now();
    }
    assert!(lease.permits(3000));
    assert!(!lease.permits(3001));
}

#[test]
fn a_delayed_supervisor_cannot_turn_an_expired_lease_into_success() {
    let (_, mut request, mut caps) = rig();
    request.load_s = 1;
    request.cooldown_s = 1;
    let run = admit(&request, &caps).unwrap();
    for now in [1100, 2500] {
        assert_eq!(
            Guard::new(&run).tick(now, GuardEvent::Timer),
            Decision::Stop(StopReason::WindowTimeout)
        );
    }
    caps.now_ms = 2700;
    let run = admit(&request, &caps).unwrap();
    let mut guard = Guard::new(&run);
    guard.tick(3000, GuardEvent::Heartbeat(3000));
    assert_eq!(
        guard.tick(4000, GuardEvent::Timer),
        Decision::Stop(StopReason::SensorLost)
    );
}

#[test]
fn the_window_records_phase_boundaries_and_checkpoints_even_on_late_ticks() {
    use pcd::ui::*;
    let mut v = ViewState::new(LaunchMode::Inspect, at(0));
    reduce(&mut v, UiEvent::Action(Action::Charts));
    let temp = tempfile::tempdir().unwrap();
    reduce(&mut v, UiEvent::Action(Action::Folder));
    v.input = temp.path().to_string_lossy().to_string();
    let mut files = Files::default();
    for effect in reduce(&mut v, UiEvent::Action(Action::Apply)) {
        if let Effect::File(job) = effect {
            reduce(&mut v, files.execute(job));
        }
    }
    let (_, mut request, mut caps) = rig();
    request.idle_s = 1;
    request.load_s = 1;
    request.cooldown_s = 1;
    let s = v.session_mut().unwrap();
    let id = s.register_device("gpu", "Карта").unwrap();
    request.targets[0] = id.clone();
    caps.devices[0].id = id.clone();
    caps.samples[0].channel = Metric::GpuTemperature.channel(&id);
    caps.evidence[0].channel = caps.samples[0].channel.clone();
    let run = admit(&request, &caps).unwrap();
    s.begin_profile(&run, &[]).unwrap();
    // Отдельно проверяем время окна. Для его тактов сигналы не подменяют
    // измерения и не продлевают разрешение в потоке надзора.
    let supervisor = Supervisor::start(&run, || 0).unwrap();
    v.connect_supervisor(supervisor.signals());
    for (tick, bound, phase) in [
        (0, 0, PhaseKind::Idle),
        (1070, 1000, PhaseKind::Load),
        (2090, 2000, PhaseKind::Cooldown),
    ] {
        let jobs = reduce(&mut v, UiEvent::Tick(at(tick)));
        let r = v.report().unwrap();
        assert_eq!(r.run.phases.last().unwrap().phase, phase);
        assert_eq!(r.run.phases.last().unwrap().start_ms, bound);
        assert!(
            r.events
                .iter()
                .any(|e| e.kind == "phase_change" && e.at_ms == bound)
        );
        assert!(
            jobs.iter()
                .any(|job| matches!(job, Effect::File(FileOp::Checkpoint(..))))
        );
        for job in jobs {
            if let Effect::File(op) = job {
                reduce(&mut v, files.execute(op));
            }
        }
        if phase == PhaseKind::Load {
            v.session_mut()
                .unwrap()
                .worker_started(Workload::Gpu, 1, 0)
                .unwrap();
        }
    }
    assert!(v.error.is_none(), "{:?}", v.error);
    let s = v.session_mut().unwrap();
    s.apply(Event::Tick(at(3000))).unwrap();
    s.apply(Event::RunFinished).unwrap();
    report::encode(&s.snapshot(at(3050))).unwrap();
    files.finish().unwrap();
}
