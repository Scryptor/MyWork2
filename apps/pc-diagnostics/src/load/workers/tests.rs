use super::*;
use crate::{load::*, telemetry::*, ui::*, *};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::thread::sleep;
use std::time::{Duration, Instant};

fn at(monotonic_ms: u64) -> Timestamp {
    Timestamp {
        monotonic_ms,
        utc: chrono::DateTime::from_timestamp_millis(monotonic_ms as i64 + 1_790_000_000_000)
            .unwrap(),
    }
}

#[track_caller]
fn wait(mut condition: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(3);
    while !condition() {
        assert!(Instant::now() < end);
        sleep(Duration::from_millis(2));
    }
}

fn approved(monitor: bool, omit: bool) -> Result<(ViewState, ApprovedRun<()>), Refusal> {
    let mut v = ViewState::new(LaunchMode::Inspect, at(0));
    let action = |v: &mut ViewState, a| reduce(v, UiEvent::Action(Action::Chart(a)));
    reduce(&mut v, UiEvent::Action(Action::Charts));
    let report_id = v.report().unwrap().report_id;
    reduce(
        &mut v,
        UiEvent::Readings(ChartFrame {
            report_id,
            at_ms: 0,
            power: Power::Ac,
            groups: vec![
                SensorGroup::new(
                    FoundDevice::new("cpu:CPU0", "cpu", "CPU"),
                    vec![
                        Metric::CpuUsage.display(1.),
                        Metric::PackageTemperature.display(40.),
                    ],
                ),
                SensorGroup::new(
                    FoundDevice::new("memory:physical", "memory", "ОЗУ"),
                    vec![Metric::MemoryAvailable.display(8589934592.)],
                ),
            ],
        }),
    );
    if monitor {
        if omit {
            action(&mut v, ChartAction::Toggle(1));
        }
        action(&mut v, ChartAction::Record);
    }
    action(&mut v, ChartAction::Profile);
    action(&mut v, ChartAction::Target(0));
    action(&mut v, ChartAction::Target(1));
    action(&mut v, ChartAction::Review(0));
    let confirm = v
        .reflow(896, 420)
        .buttons
        .into_iter()
        .find(|b| matches!(b.action, Action::Chart(ChartAction::Confirm(_))))
        .unwrap();
    let effects = reduce(&mut v, UiEvent::Action(confirm.action));
    let [Effect::CheckLoad(plan)] = effects.as_slice() else {
        panic!("{:?}", v.error)
    };
    let cpu = Metric::PackageTemperature.channel(&plan.request.targets[0]);
    let memory = Metric::MemoryAvailable.channel(&plan.request.targets[1]);
    let checked = CheckedLoad {
        controls: None,
        power: Power::Ac,
        generation: 1,
        adapters: vec![],
        samples: vec![
            ControlSample {
                channel: cpu.clone(),
                generation: 1,
                sequence: 1,
                measured_ms: 0,
                value: 40.,
            },
            ControlSample {
                channel: memory,
                generation: 1,
                sequence: 1,
                measured_ms: 0,
                value: 8589934592.,
            },
        ],
        evidence: vec![LimitEvidence {
            authority: (),
            channel: cpu,
            generation: 1,
            source: Boundary::Device,
            metric: Metric::PackageTemperature,
            rule: "test.1".into(),
            boundary_degc: 90.,
            margin_degc: 10.,
        }],
    };
    let run = v.checked_load(plan.token, Ok(checked))?.unwrap();
    Ok((v, run))
}

#[derive(Clone, Default)]
struct Idle {
    issued: Arc<AtomicU64>,
    lost: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    stuck: Arc<AtomicBool>,
}
impl Fleet for Idle {
    fn poll(&mut self, now: u64, stats: &mut [WorkerStats]) -> Result<bool, LaunchError> {
        if self.lost.load(SeqCst) {
            return Err(LaunchError::Device);
        }
        if self.issued.load(SeqCst) > now {
            for s in stats {
                s.started_ms.get_or_insert(now);
                s.threads = 1;
                s.verified += 1;
                if s.work == Workload::Memory {
                    s.allocated = 8192;
                    s.tested = 4096;
                }
            }
        }
        Ok(true)
    }
    fn issue(&mut self, deadline: u64) {
        self.issued.store(deadline, SeqCst);
    }
    fn cancel(&mut self) {
        self.stopped.store(true, SeqCst);
        self.issued.store(0, SeqCst);
    }
    fn reap(&mut self, _force: bool) -> bool {
        !self.stuck.load(SeqCst)
    }
}

#[test]
fn the_actual_gate_refuses_a_different_recording_before_workers_exist() {
    assert!(matches!(approved(true, true), Err(Refusal::NewRecording)));
}

#[test]
fn controlled_profile_records_actual_workers_and_partial_memory_after_device_loss() {
    let (mut v, run) = approved(true, false).unwrap();
    // Время виртуальное, начальные две минуты покоя проходят с обновлением защиты.
    let clock = Arc::new(AtomicU64::new(0));
    let task_clock = clock.clone();
    let fake = Idle::default();
    let fleet = fake.clone();
    let samples = run.samples().to_vec();
    let workers =
        Workers::launch_with(run, move || task_clock.load(SeqCst), move || Ok(fleet)).unwrap();
    let signals = workers.signals();
    v.connect_supervisor(signals.clone());
    wait(|| workers.progress().phase == WorkerPhase::Ready);
    assert_eq!(fake.issued.load(SeqCst), 0);
    for i in 1..=480 {
        let now = i * 250;
        clock.store(now, SeqCst);
        for mut sample in samples.clone() {
            sample.sequence = i + 1;
            sample.measured_ms = now;
            signals.send(GuardEvent::Measurement(sample));
        }
        signals.heartbeat();
        // Первая проверка в этом такте может относиться к измерению.
        // Переводим часы только после обработки последнего события такта.
        wait(|| signals.confirmed_heartbeat_ms() == now);
    }
    wait(|| workers.progress().stats.iter().all(|s| s.verified > 0));
    reduce(&mut v, UiEvent::Tick(at(120000)));
    assert_eq!(
        v.report().unwrap().run.profile.as_ref().unwrap().started,
        [Workload::Cpu, Workload::Memory]
    );
    fake.stuck.store(true, SeqCst);
    fake.lost.store(true, SeqCst);
    wait(|| fake.stopped.load(SeqCst));
    assert_ne!(workers.progress().phase, WorkerPhase::Stopped);
    reduce(&mut v, UiEvent::Tick(at(120001)));
    assert_eq!(
        v.report().unwrap().run.stop_reason,
        Some(StopReason::DeviceLost)
    );
    assert!(
        !v.report()
            .unwrap()
            .events
            .iter()
            .any(|e| e.kind == "workers_stopped")
    );
    fake.stuck.store(false, SeqCst);
    wait(|| workers.progress().phase == WorkerPhase::Stopped);
    reduce(&mut v, UiEvent::Tick(at(120050)));
    let report = v.session_mut().unwrap().snapshot(at(120050));
    assert!(report.events.iter().any(|e| e.kind == "workers_stopped"));
    assert_eq!(report.run.profile.as_ref().unwrap().threads, 2);
    assert_eq!(report.run.profile.as_ref().unwrap().memory_bytes, 8192);
    let ram = report
        .checks
        .iter()
        .find(|c| c.id == CheckId::MemoryPattern)
        .unwrap();
    assert_eq!(ram.details.tested_bytes, Some(4096));
    assert_eq!(ram.status, CheckStatus::Interrupted);
    report::encode(&report).unwrap();
}

#[test]
fn a_kernel_chunk_is_cancellable_before_further_pages_and_verifies_wraparound() {
    for start in [0u32, 1, 700_000, u32::MAX - 3] {
        assert_eq!(crate::load::cpu::check_sum(start), BlockResult::Verified);
    }
    let mut buffer = [0u64; 8192];
    let mut calls = 0;
    let first = crate::load::memory::fill_page(&mut buffer, 0, 0x55, || {
        calls += 1;
        calls < 2
    });
    assert_eq!(first, Err(LaunchError::Revoked));
    assert_ne!(buffer[0], 0);
    assert_eq!(buffer[8191], 0);
    assert_eq!(
        crate::load::memory::fill_page(&mut buffer, 200, 0x1234, || true),
        Ok(())
    );
    assert_eq!(buffer[8191], 0x1234 ^ (200 + 8191));
}

#[test]
fn worker_does_not_accept_a_report_or_an_explicit_cli_request() {
    for args in [vec![], vec!["--cpu"], vec!["--view", "fake.mwdiag"]] {
        assert!(crate::load::worker_entry(args.into_iter().map(std::ffi::OsString::from)).is_err());
    }
}

struct LastBlock {
    issued: bool,
    cancelled: bool,
    wait_reap: bool,
    reaped: bool,
    fault: LaunchError,
}
impl Fleet for LastBlock {
    fn poll(&mut self, now: u64, stats: &mut [WorkerStats]) -> Result<bool, LaunchError> {
        if self.issued && !self.cancelled {
            stats[0].started_ms.get_or_insert(now);
            stats[0].threads = 1;
            stats[0].verified += 1;
        }
        if self.cancelled && (!self.wait_reap || self.reaped) {
            stats[0].error = Some(self.fault);
            return Err(self.fault);
        }
        Ok(true)
    }
    fn issue(&mut self, _: u64) {
        self.issued = true;
    }
    fn cancel(&mut self) {
        self.cancelled = true;
    }
    fn reap(&mut self, _force: bool) -> bool {
        self.reaped = true;
        true
    }
}

fn short(cooldown_s: u32) -> (Session, ApprovedRun<()>) {
    let mut session = Session::start(Uuid::new_v4(), at(0), CollectionMode::Selected);
    let id = session.register_device("cpu", "CPU").unwrap();
    let channel = Metric::PackageTemperature.channel(&id);
    let request = ProfileRequest {
        algorithm: ALGORITHM.into(),
        targets: vec![id],
        requested: vec![Workload::Cpu],
        idle_s: 0,
        load_s: 1,
        cooldown_s,
    };
    let caps = Capabilities {
        now_ms: 0,
        generation: 1,
        power: Power::Ac,
        devices: session.view().devices.clone(),
        adapters: vec![],
        recording: None,
        samples: vec![ControlSample {
            channel: channel.clone(),
            generation: 1,
            sequence: 1,
            measured_ms: 0,
            value: 40.,
        }],
        evidence: vec![LimitEvidence {
            authority: (),
            channel,
            generation: 1,
            source: Boundary::Device,
            metric: Metric::PackageTemperature,
            rule: "test.1".into(),
            boundary_degc: 90.,
            margin_degc: 10.,
        }],
    };
    let run = admit(&request, &caps).unwrap();
    session.begin_profile(&run, &[]).unwrap();
    (session, run)
}

#[test]
fn the_last_block_fault_survives_cancel_and_process_exit_even_without_cooldown() {
    for cooldown in [1, 0] {
        for wait_reap in [false, true] {
            for (fault, reason) in [
                (LaunchError::Calculation, Some(StopReason::CalculationError)),
                (LaunchError::Device, Some(StopReason::DeviceLost)),
                (LaunchError::Memory, Some(StopReason::Limit)),
                (LaunchError::Revoked, None),
            ] {
                let (mut session, run) = short(cooldown);
                let clock = Arc::new(AtomicU64::new(0));
                let worker_clock = clock.clone();
                let workers = Workers::launch_with(
                    run,
                    move || worker_clock.load(SeqCst),
                    move || {
                        Ok(LastBlock {
                            issued: false,
                            cancelled: false,
                            wait_reap,
                            reaped: false,
                            fault,
                        })
                    },
                )
                .unwrap();
                let signals = workers.signals();
                session.attach_supervisor(signals.clone());
                wait(|| workers.progress().stats[0].verified > 0);
                for ms in [200, 400, 600, 800] {
                    let before = workers.progress().stats[0].verified;
                    clock.store(ms, SeqCst);
                    signals.heartbeat();
                    wait(|| {
                        signals.confirmed_ms() >= ms
                            && workers.progress().stats[0].verified > before
                    });
                }
                let earlier = session.snapshot(at(800));
                clock.store(1000, SeqCst);
                signals.heartbeat();
                wait(|| workers.progress().phase == WorkerPhase::Stopped);
                clock.store(2000, SeqCst);
                signals.heartbeat();
                wait(|| signals.outcome().is_some());
                let final_report = session.snapshot(at(2000));
                assert_eq!(
                    final_report.run.stop_reason, reason,
                    "{cooldown}/{wait_reap}/{fault:?}"
                );
                assert_eq!(workers.progress().error, reason.map(|_| fault));
                assert_eq!(earlier.run.state, RunState::Running);
                report::encode(&final_report).unwrap();
            }
        }
    }
}

#[test]
fn guarded_lease_expiry_keeps_its_own_cause_while_the_process_exits() {
    for _ in 0..5 {
        let (mut session, run) = short(0);
        let clock = Arc::new(AtomicU64::new(0));
        let t = clock.clone();
        let fleet = Idle::default();
        let stopped = fleet.stopped.clone();
        let workers = Workers::launch_with(run, move || t.load(SeqCst), move || Ok(fleet)).unwrap();
        let signals = workers.signals();
        session.attach_supervisor(signals.clone());
        wait(|| workers.progress().stats[0].verified > 0);
        clock.store(625, SeqCst);
        wait(|| signals.outcome().is_some() && stopped.load(SeqCst));
        let report = session.snapshot(at(625));
        assert_eq!(report.run.stop_reason, Some(StopReason::WindowTimeout));
        assert_eq!(report.run.stopped_at_ms, Some(600));
    }
}

#[test]
fn independent_control_stops_on_a_fresh_high_measurement_or_disconnection() {
    for reason in [StopReason::SensorLost, StopReason::Temperature] {
        let (_, mut run) = short(0);
        let (tx, rx) = std::sync::mpsc::channel();
        run.controls = Some(rx);
        let mut sample = run.samples()[0].clone();
        sample.value = 83.;
        let workers = Workers::launch_with(run, || 0, || Ok(Idle::default())).unwrap();
        let signals = workers.signals();
        wait(|| workers.progress().stats[0].verified > 0);
        tx.send(sample.clone()).unwrap();
        if reason == StopReason::SensorLost {
            drop(tx);
        } else {
            sample.sequence += 1;
            tx.send(sample).unwrap();
        }
        wait(|| signals.outcome().is_some() && workers.progress().phase == WorkerPhase::Stopped);
        assert_eq!(signals.outcome().unwrap().reason, Some(reason));
        signals.send(GuardEvent::Manual);
        assert_eq!(signals.outcome().unwrap().reason, Some(reason));
    }
}

#[test]
fn an_active_or_unconfirmed_worker_blocks_disk_but_leaves_the_report_and_stop_available() {
    let (mut v, run) = approved(false, false).unwrap();
    let fleet = Idle::default();
    let stuck = fleet.stuck.clone();
    stuck.store(true, SeqCst);
    let workers = Workers::launch_with(run, || 0, move || Ok(fleet)).unwrap();
    v.connect_supervisor(workers.signals());
    wait(|| workers.progress().phase == WorkerPhase::Ready);
    for a in [
        Action::Back,
        Action::All,
        Action::Check(CheckId::StorageRead),
    ] {
        assert!(reduce(&mut v, UiEvent::Action(a)).is_empty());
    }
    assert!(v.report().unwrap().checks.is_empty());
    v.error = None;
    let scene = v.reflow(760, 360);
    assert!(
        scene.text().contains("Покой") && scene.text().contains("00:00 / 02:00"),
        "{}",
        scene.text()
    );
    for a in [Action::Save, Action::Send, Action::Stop] {
        assert!(scene.buttons.iter().any(|b| b.action == a && b.enabled));
    }
    reduce(&mut v, UiEvent::Action(Action::Stop));
    wait(|| workers.progress().phase == WorkerPhase::Stopping);
    assert!(v.reflow(760, 360).text().contains("подтверждения"));
    reduce(&mut v, UiEvent::Action(Action::Check(CheckId::StorageRead)));
    assert!(v.report().unwrap().checks.is_empty());
    stuck.store(false, SeqCst);
    wait(|| workers.progress().phase == WorkerPhase::Stopped);
    reduce(&mut v, UiEvent::Tick(at(10)));
    v.error = None;
    assert!(v.reflow(760, 360).text().contains("Остановка подтверждена"));
    reduce(&mut v, UiEvent::Action(Action::Check(CheckId::StorageRead)));
    assert_eq!(v.page, Page::Test(CheckId::StorageRead));
}

#[test]
fn recheck_binds_the_same_pnp_instance_despite_identical_models_and_reordering() {
    let mut device = FoundDevice::new("gpu-A", "gpu", "Одинаковые");
    device.device.hardware_ids = vec![r"PCI\VEN_1234&DEV_5678&SUBSYS_12345678&REV_01".into()];
    device.device.location = Some("pci:2:0:0".into());
    let mut other = device.clone();
    other.key = DeviceKey::new("gpu-B");
    other.device.location = Some("pci:4:0:0".into());
    let adapters = [4, 2].map(|bus| Adapter {
        luid: bus.into(),
        vendor_id: 0x1234,
        device_id: 0x5678,
        subsystem_id: Some(0x12345678),
        location: PciAddress::new(bus, 0, 0),
    });
    let original = device.clone();
    let test = |mut nodes: Vec<FoundDevice>, cards: &[Adapter]| {
        crate::load::gpu::same_device(
            &original.key,
            &original.device,
            adapters[1],
            &mut nodes,
            cards,
        )
    };
    assert!(test(vec![other.clone(), device.clone()], &adapters));
    assert!(test(vec![device.clone(), other.clone()], &adapters));
    assert!(!test(
        vec![other.clone(), device.clone()],
        &[adapters[1], adapters[1]]
    ));
    device.key = DeviceKey::new("gpu-C");
    assert!(!test(vec![device.clone(), other.clone()], &adapters));
    device.key = original.key.clone();
    device.device.problem_code = Some(28);
    assert!(!test(vec![device, other], &adapters));
}

#[test]
fn prepare_error_and_loss_before_any_work_leave_no_started_profile() {
    let (mut session, run) = short(0);
    let workers = Workers::launch_with(run, || 0, || Err::<Idle, _>(LaunchError::Job)).unwrap();
    let signals = workers.signals();
    session.attach_supervisor(signals.clone());
    wait(|| workers.progress().phase == WorkerPhase::Stopped);
    let report = session.snapshot(at(100));
    assert_eq!(report.run.stop_reason, Some(StopReason::WorkerLost));
    assert_eq!(workers.progress().error, Some(LaunchError::Job));
    assert!(report.run.profile.as_ref().unwrap().started.is_empty());
    assert!(report.checks.is_empty());
    report::encode(&report).unwrap();
}

struct ClearingError(LastBlock);
impl Fleet for ClearingError {
    fn poll(&mut self, now: u64, stats: &mut [WorkerStats]) -> Result<bool, LaunchError> {
        if self.0.reaped {
            stats[0].error = None;
            return Ok(true);
        }
        self.0.poll(now, stats)
    }
    fn issue(&mut self, deadline: u64) {
        self.0.issue(deadline);
    }
    fn cancel(&mut self) {
        self.0.cancel();
    }
    fn reap(&mut self, force: bool) -> bool {
        self.0.reap(force)
    }
}

#[test]
fn the_first_fault_within_a_block_is_preserved_when_the_last_status_is_empty() {
    let (mut session, run) = short(0);
    let mut workers = Workers::launch_with(
        run,
        || 0,
        || {
            Ok(ClearingError(LastBlock {
                issued: false,
                cancelled: false,
                wait_reap: false,
                reaped: false,
                fault: LaunchError::Calculation,
            }))
        },
    )
    .unwrap();
    let signals = workers.signals();
    session.attach_supervisor(signals);
    wait(|| workers.progress().stats[0].verified > 0);
    workers.stop(StopReason::Manual);
    wait(|| workers.progress().phase == WorkerPhase::Stopped);
    let report = session.snapshot(at(100));
    assert_eq!(report.run.stop_reason, Some(StopReason::Manual));
    assert_eq!(workers.progress().error, Some(LaunchError::Calculation));
    assert_eq!(report.checks[0].status, CheckStatus::Failed);
    assert_eq!(report.checks[0].details.errors, Some(1));
    report::encode(&report).unwrap();
}

#[test]
fn reserve_result_slots_before_starting_any_work() {
    let (active, run) = short(0);
    let mut session = Session::start(active.view().report_id, at(0), CollectionMode::Selected);
    session.register_device("cpu", "CPU").unwrap();
    for _ in 0..MAX_CHECKS {
        session
            .apply(Event::RecordCheck {
                id: CheckId::WifiConnection,
                device: None,
                method: Method::Automatic,
                outcome: Outcome {
                    status: CheckStatus::Skipped,
                    note: String::new(),
                    details: Default::default(),
                },
            })
            .unwrap();
    }
    assert!(matches!(
        session.begin_profile(&run, &[]),
        Err(SessionError::Limit)
    ));
    assert_eq!(session.view().run.mode, RunMode::None);
}

struct HungAfterFirstBlock {
    issued: Arc<AtomicU64>,
}
impl Fleet for HungAfterFirstBlock {
    fn poll(&mut self, now: u64, stats: &mut [WorkerStats]) -> Result<bool, LaunchError> {
        if self.issued.load(SeqCst) != 0 {
            stats[0].started_ms.get_or_insert(now);
            stats[0].threads = 1;
            stats[0].verified = 1;
        }
        Ok(true)
    }
    fn issue(&mut self, deadline: u64) {
        self.issued.store(deadline, SeqCst);
    }
    fn cancel(&mut self) {}
    fn reap(&mut self, force: bool) -> bool {
        force
    }
}

#[test]
fn one_verified_block_does_not_hide_a_forced_exit_or_replace_the_original_stop() {
    for (cooldown_s, manual) in [(1, false), (0, false), (1, true)] {
        let (mut session, run) = short(cooldown_s);
        let clock = Arc::new(AtomicU64::new(0));
        let copy = clock.clone();
        let deadline = Arc::new(AtomicU64::new(0));
        let issued = deadline.clone();
        let workers = Workers::launch_with(
            run,
            move || copy.load(SeqCst),
            move || Ok(HungAfterFirstBlock { issued }),
        )
        .unwrap();
        let signals = workers.signals();
        session.attach_supervisor(signals.clone());
        wait(|| workers.progress().stats[0].verified == 1);
        for ms in [200, 400, 600, 800] {
            clock.store(ms, SeqCst);
            signals.heartbeat();
            wait(|| {
                signals.confirmed_ms() >= ms && deadline.load(SeqCst) >= (ms + LEASE_MS).min(1_000)
            });
        }
        let earlier = session.snapshot(at(800));
        if manual {
            signals.send(GuardEvent::Manual);
        }
        clock.store(1_000, SeqCst);
        signals.heartbeat();
        wait(|| workers.progress().phase == WorkerPhase::Stopped);
        clock.store(2_000, SeqCst);
        signals.heartbeat();
        wait(|| signals.outcome().is_some());
        let report = session.snapshot(at(2_000));
        assert_eq!(
            report.run.stop_reason,
            Some(if manual {
                StopReason::Manual
            } else {
                StopReason::WorkerLost
            })
        );
        assert_eq!(workers.progress().error, Some(LaunchError::Worker));
        assert_eq!(report.checks[0].details.verified_blocks, Some(1));
        assert_eq!(report.checks[0].status, CheckStatus::Interrupted);
        assert_eq!(earlier.checks[0].status, CheckStatus::Running);
        report::encode(&report).unwrap();
    }
}
