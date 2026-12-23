#[allow(dead_code)]
mod support;
use pcd::{
    report::{self, CheckpointStatus},
    telemetry::*,
    ui::*,
    *,
};
use std::sync::Arc;
use support::*;

fn act(v: &mut ViewState, a: Action) -> Vec<Effect> {
    reduce(v, UiEvent::Action(a))
}

fn show(v: &mut ViewState, width: i32, height: i32) -> Scene {
    let scene = v.reflow(width, height);
    for (i, b) in scene.buttons.iter().enumerate() {
        assert!(b.bounds.inside(width, height), "{b:?}");
        for other in &scene.buttons[..i] {
            assert!(!b.bounds.overlaps(other.bounds), "{b:?} and {other:?}");
        }
        if b.enabled {
            assert_eq!(scene.hit(b.bounds.x + 1, b.bounds.y + 1), Some(b.action));
        }
    }
    scene
}

fn opened() -> Opened {
    let mut report: Report =
        serde_json::from_slice(include_bytes!("fixtures/v1/report.json")).unwrap();
    report.samples = include_str!("fixtures/v1/samples.ndjson")
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    Opened {
        file: None,
        report: Arc::new(report),
    }
}

#[test]
fn view_rebuilds_graphs_from_samples_only_and_never_opens_live_sources() {
    let mut v = ViewState::new(LaunchMode::View(None), at(0));
    let mut fixture = opened();
    let report = Arc::make_mut(&mut fixture.report);
    report.events.push(ReportEvent {
        at_ms: 16000,
        kind: "throttle_start".into(),
        cause: Some("power_limit".into()),
        target: Some("cpu_temp".into()),
        code: None,
        value: None,
    });
    assert!(reduce(&mut v, UiEvent::Opened(Ok(fixture))).is_empty());
    assert!(show(&mut v, 760, 360).find(Action::Charts).is_some());
    assert!(act(&mut v, Action::Charts).is_empty());
    for (w, h) in [(760, 360), (896, 420), (1280, 650), (1366, 768)] {
        let scene = show(&mut v, w, h);
        let text = scene.text();
        for required in [
            "55,5",
            "56,5",
            "54,5",
            "°C",
            "Пропуски 1",
            "00:02",
            "мощност",
            "неизвестн",
        ] {
            assert!(text.contains(required), "{required} в {text}");
        }
        assert!(scene.find(Action::Chart(ChartAction::Record)).is_none());
    }
    assert!(act(&mut v, Action::Chart(ChartAction::Record)).is_empty());
    assert!(v.session().is_none() && !v.monitor_requested());
}

fn inspect() -> ViewState {
    let mut v = ViewState::new(LaunchMode::Inspect, at(0));
    reduce(&mut v, UiEvent::Start);
    reduce(&mut v, UiEvent::Access(Access::Declined));
    assert!(show(&mut v, 760, 360).find(Action::Charts).is_some());
    assert!(act(&mut v, Action::Charts).is_empty());
    assert!(v.monitor_requested());
    v
}

fn send(v: &mut ViewState, when: u64, usage: f64) -> Vec<Effect> {
    let id = v.report().unwrap().report_id;
    reduce(
        v,
        UiEvent::Readings(ChartFrame {
            report_id: id,
            at_ms: when,
            power: Power::Ac,
            groups: vec![
                SensorGroup::new(
                    FoundDevice::new("cpu:CPU0", "cpu", "Процессор"),
                    vec![
                        Metric::CpuUsage.display(usage),
                        Metric::WmiCpuTemperature.unavailable(ReadingStatus::Denied),
                    ],
                ),
                SensorGroup::new(
                    FoundDevice::new("memory:physical", "memory", "ОЗУ"),
                    memory_observations(8 << 30, 2 << 30).to_vec(),
                ),
            ],
        }),
    )
}

#[test]
fn live_monitor_and_recording_are_separate_and_tolerate_lost_readings() {
    let mut v = inspect();
    assert!(send(&mut v, 0, 42.).is_empty());
    let report = v.report().unwrap();
    assert!(report.samples.is_empty() && report.channels.is_empty() && report.devices.is_empty());
    for (w, h) in [(760, 360), (900, 420), (1280, 650)] {
        let scene = show(&mut v, w, h);
        assert!(scene.text().contains("42,0 %"));
        assert!(scene.text().contains("ОЗУ"));
    }
    act(&mut v, Action::Chart(ChartAction::Select(1)));
    assert!(show(&mut v, 760, 360).text().contains("Нет доступа"));
    act(&mut v, Action::Chart(ChartAction::Select(0)));
    act(&mut v, Action::Chart(ChartAction::Record));
    assert_eq!(v.report().unwrap().channels.len(), 4);
    assert_eq!(v.report().unwrap().samples.len(), 1);
    act(&mut v, Action::Back);
    assert!(v.monitor_requested());
    reduce(&mut v, UiEvent::Tick(at(1000)));
    let report = v.report().unwrap();
    assert!(report.samples[1].values.iter().all(Option::is_none));
    send(&mut v, 0, 99.);
    send(&mut v, 1800, 26.);
    reduce(&mut v, UiEvent::Tick(at(2000)));
    let report = v.report().unwrap();
    assert_eq!(report.samples[2].values[0], Some(26.));
    assert_eq!(
        report.collection.groups[&Group::Network],
        GroupState::NotRequested
    );
    act(&mut v, Action::Charts);
    assert!(show(&mut v, 760, 360).text().contains("Остановить запись"));
    act(&mut v, Action::Settings);
    assert!(show(&mut v, 760, 360).find(Action::Stop).is_some());
    act(&mut v, Action::Stop);
    assert_eq!(v.report().unwrap().state, State::Running);
    assert_eq!(
        v.report().unwrap().run.stop_reason,
        Some(StopReason::Manual)
    );
    report::encode(&v.session_mut().unwrap().snapshot(at(3000))).unwrap();
}

#[test]
fn checkpoints_at_start_and_ten_seconds_do_not_delay_the_stop_button() {
    let mut v = inspect();
    send(&mut v, 0, 42.);
    act(&mut v, Action::Folder);
    let temp = tempfile::tempdir().unwrap();
    v.input = temp.path().to_string_lossy().to_string();
    let mut files = Files::default();
    let jobs = act(&mut v, Action::Apply);
    for job in jobs {
        if let Effect::File(op) = job {
            reduce(&mut v, files.execute(op));
        }
    }
    let start = act(&mut v, Action::Chart(ChartAction::Record));
    assert!(matches!(
        start.as_slice(),
        [Effect::File(FileOp::Checkpoint(..))]
    ));
    for i in 1..10 {
        assert!(reduce(&mut v, UiEvent::Tick(at(1000 * i))).is_empty());
    }
    let ten = reduce(&mut v, UiEvent::Tick(at(10_000)));
    assert!(matches!(
        ten.as_slice(),
        [Effect::File(FileOp::Checkpoint(..))]
    ));
    let stop = act(&mut v, Action::Stop);
    assert!(matches!(
        stop.as_slice(),
        [
            Effect::StopRun,
            Effect::File(FileOp::Save(..)),
            Effect::File(FileOp::Checkpoint(..))
        ]
    ));
    for effect in start.into_iter().chain(ten).chain(stop) {
        if let Effect::File(op) = effect {
            let result = files.execute(op);
            assert!(matches!(
                result,
                UiEvent::Checkpoint(Ok(CheckpointStatus::Stored { .. })) | UiEvent::Saved(Ok(_))
            ));
            reduce(&mut v, result);
        }
    }
    assert!(!v.saving());
    files.finish().unwrap();
}

#[test]
fn changing_sources_keeps_the_old_channel_empty_and_new_data_visible() {
    let mut v = inspect();
    let id = v.report().unwrap().report_id;
    let frame = |at_ms, metric: Metric| {
        UiEvent::Readings(ChartFrame {
            report_id: id,
            at_ms,
            power: Power::Ac,
            groups: vec![SensorGroup::new(
                FoundDevice::new("cpu:CPU0", "cpu", "Процессор"),
                vec![metric.display(56.)],
            )],
        })
    };
    reduce(&mut v, frame(0, Metric::PackageTemperature));
    act(&mut v, Action::Chart(ChartAction::Record));
    reduce(&mut v, frame(900, Metric::WmiPackageTemperature));
    reduce(&mut v, UiEvent::Tick(at(1000)));
    assert_eq!(v.report().unwrap().samples[1].values, [None]);
    assert_eq!(v.report().unwrap().channels[0].source, "lhm_0_9_6");
    act(&mut v, Action::Chart(ChartAction::ShowLive));
    let text = show(&mut v, 1280, 650).text();
    assert!(text.contains("56,0 °C") && text.contains("WMI"), "{text}");
}

#[test]
fn asynchronous_frames_fit_the_grid_for_different_polling_and_recording_offsets() {
    for tick in [77, 80, 81, 100] {
        for latency in [1, 130, 320, 480, 620, 650] {
            for offset in 0..15 {
                let mut v = inspect();
                let start = (40 + offset) * tick;
                let mut next = 0;
                let mut pending = None;
                for now in (0..=start + 10_000).step_by(tick as usize) {
                    v.session_mut()
                        .unwrap()
                        .apply(Event::Tick(at(now)))
                        .unwrap();
                    if let Some(sent) = pending
                        && now - sent >= latency
                    {
                        send(&mut v, sent, (sent / 1000) as f64);
                        pending = None;
                    }
                    if now >= next {
                        pending = Some(now);
                        next += 1000;
                    }
                    reduce(&mut v, UiEvent::Tick(at(now)));
                    if now == start {
                        act(&mut v, Action::Chart(ChartAction::Record));
                    }
                }
                let context = (tick, latency, start);
                let r = v.report().unwrap();
                assert!(r.samples.len() >= 10, "{context:?} {:?}", v.error);
                let mut previous = 0.;
                for (i, row) in r.samples.iter().enumerate() {
                    assert_eq!(row.t_ms, start + i as u64 * 1000);
                    assert!(
                        row.values.iter().all(Option::is_some),
                        "{context:?} {row:?}"
                    );
                    assert!(row.values[0].unwrap() > previous, "{context:?} {row:?}");
                    previous = row.values[0].unwrap();
                }
            }
        }
    }
}

#[test]
fn a_delayed_collector_shows_no_stale_reading_and_does_not_repeat_the_last_value() {
    let mut v = inspect();
    send(&mut v, 0, 42.);
    reduce(&mut v, UiEvent::Tick(at(200)));
    act(&mut v, Action::Chart(ChartAction::Record));
    act(&mut v, Action::Chart(ChartAction::ShowLive));
    reduce(&mut v, UiEvent::Tick(at(2100)));
    let text = show(&mut v, 1280, 650).text();
    assert!(
        !text.contains("42,0 %") && text.contains("Нет ответа"),
        "{text}"
    );
    assert_eq!(v.report().unwrap().samples.last().unwrap().values[0], None);
    send(&mut v, 2200, 62.);
    reduce(&mut v, UiEvent::Tick(at(2250)));
    assert!(show(&mut v, 1280, 650).text().contains("62,0 %"));
    assert_eq!(
        v.report().unwrap().samples.last().unwrap().values[0],
        Some(62.)
    );
}

#[test]
fn checked_channels_do_not_depend_on_symbol_fonts() {
    let mut v = inspect();
    send(&mut v, 0, 42.);
    let scene = show(&mut v, 1280, 650);
    assert!(!scene.text().contains('✓'));
    assert!(scene.find(Action::Chart(ChartAction::Toggle(0))).is_some());
}

#[test]
fn consecutive_lost_polls_are_gaps_even_when_their_neighbours_are_both_fresh() {
    fn next(seed: &mut u64, n: u64) -> u64 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        (*seed >> 33) % n
    }
    for seed in 0..160 {
        let mut rng = seed;
        let mut v = inspect();
        let launch = 3050 + next(&mut rng, 1000);
        let mut now = 0;
        let mut poll_at = 0;
        let mut pending = None;
        let lost = seed % 6;
        while now <= launch + 30_000 {
            v.session_mut()
                .unwrap()
                .apply(Event::Tick(at(now)))
                .unwrap();
            if let Some((sent, ready)) = pending
                && now >= ready
            {
                send(&mut v, sent, (sent / 1000) as f64);
                pending = None;
            }
            if now >= poll_at {
                if !(22_000..22_000 + 1000 * lost).contains(&poll_at) {
                    pending = Some((now, now + 1 + next(&mut rng, 650)));
                }
                poll_at += 1000;
            }
            reduce(&mut v, UiEvent::Tick(at(now)));
            if now >= launch && v.report().unwrap().run.mode == RunMode::None {
                act(&mut v, Action::Chart(ChartAction::Record));
            }
            now += 77 + next(&mut rng, 24);
        }
        let frames: Vec<_> = v
            .report()
            .unwrap()
            .samples
            .iter()
            .map(|s| s.values[0])
            .collect();
        assert_eq!(
            frames.iter().filter(|v| v.is_none()).count(),
            lost as usize,
            "{seed} {frames:?}"
        );
        if lost > 0 {
            assert!(!frames.contains(&Some(22.)));
        }
    }
}

#[test]
fn windows_totals_match_the_single_detected_processor_without_creating_a_second_one() {
    let mut v = inspect();
    let cpu = v
        .session_mut()
        .unwrap()
        .register_instance(FoundDevice::new("cpu:CPU0", "cpu", "Модель №1"))
        .unwrap();
    let id = v.report().unwrap().report_id;
    reduce(
        &mut v,
        UiEvent::Readings(ChartFrame {
            report_id: id,
            at_ms: 0,
            power: Power::Ac,
            groups: vec![SensorGroup::new(
                FoundDevice::new("cpu:aggregate", "cpu", "Процессор"),
                vec![Metric::CpuUsage.display(72.)],
            )],
        }),
    );
    assert!(show(&mut v, 1280, 650).text().contains("Модель №1"));
    act(&mut v, Action::Chart(ChartAction::Record));
    let r = v.report().unwrap();
    assert_eq!(r.devices.len(), 1);
    assert_eq!(r.channels[0].device, cpu);
}

#[test]
fn old_cached_or_ambiguous_values_are_never_shown_as_live_or_exported_as_new() {
    let mut v = inspect();
    send(&mut v, 0, 37.);
    act(&mut v, Action::Chart(ChartAction::Record));
    act(&mut v, Action::Chart(ChartAction::ShowLive));
    let id = v.report().unwrap().report_id;
    for (tick, observations) in [
        (
            1000,
            vec![Metric::CpuUsage.display(50.), Metric::CpuUsage.display(51.)],
        ),
        (
            2000,
            vec![Observation {
                status: ReadingStatus::Cached,
                ..Metric::CpuUsage.display(50.)
            }],
        ),
        (
            3000,
            vec![Observation {
                status: ReadingStatus::Denied,
                ..Metric::CpuUsage.display(50.)
            }],
        ),
    ] {
        reduce(
            &mut v,
            UiEvent::Readings(ChartFrame {
                report_id: id,
                at_ms: tick,
                power: Power::Ac,
                groups: vec![SensorGroup::new(
                    FoundDevice::new("cpu:CPU0", "cpu", "Процессор"),
                    observations,
                )],
            }),
        );
        reduce(&mut v, UiEvent::Tick(at(tick)));
        let text = show(&mut v, 1280, 650).text();
        assert!(
            !text.contains("50,0 %") && !text.contains("51,0 %"),
            "{text}"
        );
        assert_eq!(v.report().unwrap().samples.last().unwrap().values[0], None);
    }
}

#[test]
fn an_observation_retains_the_gap_reason_and_power_transitions_for_reopening() {
    let mut v = inspect();
    send(&mut v, 0, 37.);
    act(&mut v, Action::Chart(ChartAction::Record));
    let id = v.report().unwrap().report_id;
    for (tick, power) in [
        (1000, Power::Ac),
        (2000, Power::Battery),
        (3000, Power::Battery),
        (4000, Power::Ac),
    ] {
        reduce(
            &mut v,
            UiEvent::Readings(ChartFrame {
                report_id: id,
                at_ms: tick,
                power,
                groups: vec![SensorGroup::new(
                    FoundDevice::new("cpu:CPU0", "cpu", "Процессор"),
                    vec![Metric::CpuUsage.unavailable(ReadingStatus::Denied)],
                )],
            }),
        );
        reduce(&mut v, UiEvent::Tick(at(tick)));
    }
    let snapshot = v.session_mut().unwrap().snapshot(at(4000));
    let data = report::decode(std::io::Cursor::new(report::encode(&snapshot).unwrap())).unwrap();
    let events = data
        .events
        .iter()
        .filter(|e| e.kind == "power_change")
        .collect::<Vec<_>>();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].at_ms, 2000);
    assert_eq!(events[0].value, Some(Scalar::Text("battery".into())));
    assert_eq!(events[1].value, Some(Scalar::Text("ac".into())));
    assert!(data.events.iter().any(|e| e.kind == "sample_missing"
        && e.cause.as_deref() == Some("denied")
        && e.target.as_ref() == Some(&data.channels[0].id)));
}

#[test]
fn the_profile_keeps_exact_targets_across_reordering_and_does_not_run_on_preview() {
    use pcd::load::Refusal;
    let mut v = inspect();
    let mut devices = [
        FoundDevice::new("cpu:CPU0", "cpu", "Процессор"),
        FoundDevice::new("memory:physical", "memory", "ОЗУ"),
        FoundDevice::new("gpu:one", "gpu", "Одинаковые карты"),
        FoundDevice::new("gpu:two", "gpu", "Одинаковые карты"),
    ];
    devices[2].device.location = Some("pci:2:0:0".into());
    devices[3].device.location = Some("pci:4:0:0".into());
    let id = v.report().unwrap().report_id;
    let ids: Vec<_> = devices
        .iter()
        .map(|d| {
            v.session_mut()
                .unwrap()
                .register_instance(d.clone())
                .unwrap()
        })
        .collect();
    let frame = |at_ms, positions: &[usize]| {
        UiEvent::Readings(ChartFrame {
            report_id: id,
            at_ms,
            power: Power::Ac,
            groups: positions
                .iter()
                .map(|&i| {
                    SensorGroup::new(
                        devices[i].clone(),
                        vec![match i {
                            0 => Metric::CpuUsage.display(45.),
                            1 => Metric::MemoryAvailable.display(8_589_934_592.),
                            _ => Metric::GpuTemperature.display(40.),
                        }],
                    )
                })
                .collect(),
        })
    };
    reduce(&mut v, frame(0, &[0, 1, 2, 3]));
    act(&mut v, Action::Chart(ChartAction::Profile));
    for (w, h) in [(760, 360), (896, 420), (1280, 650)] {
        let scene = show(&mut v, w, h);
        let text = scene.text();
        for required in [
            "2 мин",
            "10 мин",
            "3 мин",
            "2:0:0",
            "4:0:0",
            "Нет температуры",
            "правил",
        ] {
            assert!(text.contains(required), "{required} {text}");
        }
        for i in 0..4 {
            assert!(scene.find(Action::Chart(ChartAction::Target(i))).is_some());
        }
    }
    for i in [0, 1, 2, 3] {
        assert!(act(&mut v, Action::Chart(ChartAction::Target(i))).is_empty());
    }
    for (phase, up) in [
        (PhaseKind::Idle, false),
        (PhaseKind::Load, true),
        (PhaseKind::Cooldown, false),
    ] {
        act(&mut v, Action::Chart(ChartAction::Duration(phase, up)));
    }
    let plan = v.requested_profile("trial").unwrap();
    assert_eq!([plan.idle_s, plan.load_s, plan.cooldown_s], [60, 660, 120]);
    assert_eq!(
        plan.targets,
        vec![ids[0].clone(), ids[1].clone(), ids[3].clone()]
    );
    assert_eq!(
        plan.requested,
        vec![Workload::Cpu, Workload::Memory, Workload::Gpu]
    );
    assert_eq!(v.report().unwrap().run.mode, RunMode::None);
    assert!(v.report().unwrap().channels.is_empty());
    act(&mut v, Action::Back);
    act(&mut v, Action::Charts);
    act(&mut v, Action::Chart(ChartAction::Profile));
    reduce(&mut v, frame(1000, &[3, 1, 0, 2]));
    assert_eq!(v.requested_profile("trial").unwrap(), plan);
    reduce(&mut v, frame(2000, &[1, 0, 2]));
    assert!(matches!(v.requested_profile("trial"), Err(Refusal::Device)));
    let text = show(&mut v, 760, 360).text();
    assert!(
        text.contains("4:0:0") && text.contains("подключен"),
        "{text}"
    );
    assert_eq!(v.report().unwrap().run.mode, RunMode::None);
}

#[test]
fn legend_and_picker_distinguish_thermal_channels_on_one_device_even_after_selection() {
    for (second, third, names) in [
        (
            Metric::TdieTemperature,
            Metric::WmiTdieTemperature,
            ["1. Пример · Package", "2. LHM · Tdie", "3. WMI · Tdie"],
        ),
        (
            Metric::PackageTemperature,
            Metric::PackageTemperature,
            [
                "1. Пример · Package",
                "2. LHM · Package",
                "3. LHM · Package",
            ],
        ),
    ] {
        let mut v = ViewState::new(LaunchMode::View(None), at(0));
        let mut file = opened();
        let r = Arc::make_mut(&mut file.report);
        for (i, metric) in [second, third].into_iter().enumerate() {
            let mut channel = metric.channel(&r.devices[0].id);
            channel.id = format!("cpu_extra_{i}");
            r.channels.push(channel);
            for sample in &mut r.samples {
                sample.values.push(Some(40. + i as f64));
            }
        }
        report::validate(r).unwrap();
        reduce(&mut v, UiEvent::Opened(Ok(file)));
        act(&mut v, Action::Charts);
        for selected in [0, 2] {
            act(&mut v, Action::Chart(ChartAction::Select(selected)));
            let text = show(&mut v, 760, 360).text();
            for name in names {
                let channel = name.split_once(" · ").unwrap().0;
                assert!(text.contains(&format!("{channel} · №1")), "{text}");
                assert!(text.lines().any(|line| line == name), "{text}");
            }
            let first = text.find(names[selected]).unwrap();
            assert!(
                names.iter().all(|n| text.find(n).unwrap() >= first),
                "{text}"
            );
        }
    }
}

#[test]
fn a_throttle_duration_requires_confirmed_cause_and_a_matching_end() {
    for confirmed in [false, true] {
        let mut v = ViewState::new(LaunchMode::View(None), at(0));
        let mut file = opened();
        let r = Arc::make_mut(&mut file.report);
        for (at_ms, kind) in [(15000, "throttle_start"), (17000, "throttle_end")] {
            r.events.push(ReportEvent {
                at_ms,
                kind: kind.into(),
                cause: confirmed.then_some("power_limit".into()),
                target: Some("cpu_temp".into()),
                code: None,
                value: None,
            });
        }
        reduce(&mut v, UiEvent::Opened(Ok(file)));
        act(&mut v, Action::Charts);
        let text = show(&mut v, 760, 360).text();
        if confirmed {
            assert!(
                text.contains("по мощности") && text.contains("до 00:02"),
                "{text}"
            );
        } else {
            assert!(
                text.contains("длительность неизвестна") && !text.contains("до 00:02"),
                "{text}"
            );
        }
    }
}

#[test]
fn standalone_profile_preparation_only_returns_selected_devices_without_starting_work() {
    let mut v = inspect();
    send(&mut v, 0, 45.);
    act(&mut v, Action::Chart(ChartAction::Profile));
    act(&mut v, Action::Chart(ChartAction::Target(0)));
    let selected = v.profile_devices().unwrap();
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].device.kind, "cpu");
    assert!(v.report().unwrap().devices.is_empty());
    assert!(matches!(
        v.requested_profile("trial"),
        Err(pcd::load::Refusal::Device)
    ));
    let id = v
        .session_mut()
        .unwrap()
        .register_instance(selected[0].clone())
        .unwrap();
    let request = v.requested_profile("trial").unwrap();
    assert_eq!(request.targets, vec![id]);
    assert_eq!(request.requested, vec![Workload::Cpu]);
    assert_eq!(v.report().unwrap().run.mode, RunMode::None);
}

#[test]
fn releasing_or_activating_a_focused_row_after_reordering_cannot_select_another_gpu() {
    for action in [
        ChartAction::Target(0),
        ChartAction::Toggle(0),
        ChartAction::Select(0),
    ] {
        let mut v = inspect();
        let id = v.report().unwrap().report_id;
        let feed = |v: &mut ViewState, at_ms, order: [usize; 2]| {
            let groups = order
                .into_iter()
                .map(|n| {
                    SensorGroup::new(
                        FoundDevice::new(&format!("gpu:{n}"), "gpu", "Две карты"),
                        vec![Metric::GpuTemperature.display(40. + n as f64 + at_ms as f64 / 1000.)],
                    )
                })
                .collect();
            reduce(
                v,
                UiEvent::Readings(ChartFrame {
                    report_id: id,
                    at_ms,
                    power: Power::Ac,
                    groups,
                }),
            );
            reduce(v, UiEvent::Tick(at(at_ms)));
        };
        feed(&mut v, 0, [0, 1]);
        if action == ChartAction::Target(0) {
            act(&mut v, Action::Chart(ChartAction::Profile));
        }
        let press = Action::Chart(action);
        let bounds = show(&mut v, 760, 360).find(press).unwrap();
        let (x, y) = (bounds.x + 1, bounds.y + 1);
        feed(&mut v, 1000, [0, 1]);
        assert_eq!(show(&mut v, 760, 360).hit(x, y), Some(press));
        feed(&mut v, 2000, [1, 0]);
        let scene = show(&mut v, 760, 360);
        assert_ne!(scene.hit(x, y), Some(press));
        assert!(scene.find(press).is_none());
        let before = scene.text();
        act(&mut v, press);
        assert_eq!(show(&mut v, 760, 360).text(), before);
    }
}

fn confirmation(v: &mut ViewState) -> Action {
    let review = show(v, 760, 360)
        .buttons
        .into_iter()
        .find(|b| b.enabled && matches!(b.action, Action::Chart(ChartAction::Review(_))))
        .unwrap();
    assert!(act(v, review.action).is_empty());
    let scene = show(v, 760, 360);
    let text = scene.text();
    assert!(
        text.contains("охлажден") && text.contains("потер") && text.contains("сохран"),
        "{text}"
    );
    assert!(scene.find(Action::Save).is_some());
    scene
        .buttons
        .into_iter()
        .find(|b| b.enabled && matches!(b.action, Action::Chart(ChartAction::Confirm(_))))
        .unwrap()
        .action
}

#[test]
fn confirmation_starts_an_independent_recheck_and_refusal_keeps_the_whole_draft() {
    let mut v = inspect();
    send(&mut v, 0, 40.);
    act(&mut v, Action::Chart(ChartAction::Profile));
    for i in [0, 1] {
        act(&mut v, Action::Chart(ChartAction::Target(i)));
    }
    let confirm = confirmation(&mut v);
    assert!(v.report().unwrap().devices.is_empty());
    let effects = act(&mut v, confirm);
    let [Effect::CheckLoad(plan)] = effects.as_slice() else {
        panic!("{:?}", v.error)
    };
    assert_eq!(plan.request.requested, [Workload::Cpu, Workload::Memory]);
    assert_eq!(plan.request.targets.len(), 2);
    assert_eq!(v.report().unwrap().run.mode, RunMode::None);
    assert!(act(&mut v, confirm).is_empty());
    let effects = reduce(
        &mut v,
        UiEvent::LoadChecked(plan.token, Err(pcd::load::Refusal::Memory)),
    );
    assert!(effects.is_empty());
    assert_eq!(
        v.requested_profile("trial").unwrap().requested,
        [Workload::Cpu, Workload::Memory]
    );
    assert!(show(&mut v, 760, 360).text().contains("Недостаточно"));
    let next = confirmation(&mut v);
    assert_ne!(confirm, next);
    assert!(act(&mut v, confirm).is_empty());
    assert!(matches!(
        act(&mut v, next).as_slice(),
        [Effect::CheckLoad(_)]
    ));
}

#[test]
fn changing_adapter_or_power_during_confirmation_cancels_the_click() {
    let mut v = inspect();
    let report_id = v.report().unwrap().report_id;
    let feed = |v: &mut ViewState, at_ms, luid, power| {
        let mut group = SensorGroup::new(
            FoundDevice::new("gpu:one", "gpu", "Карта"),
            vec![Metric::GpuTemperature.display(40.)],
        );
        group.adapter = Some(Adapter {
            luid,
            vendor_id: 1,
            device_id: 2,
            subsystem_id: None,
            location: PciAddress::new(1, 2, 3),
        });
        reduce(v, UiEvent::Tick(at(at_ms)));
        reduce(
            v,
            UiEvent::Readings(ChartFrame {
                report_id,
                at_ms,
                power,
                groups: vec![group],
            }),
        );
    };
    feed(&mut v, 0, 9, Power::Ac);
    act(&mut v, Action::Chart(ChartAction::Profile));
    act(&mut v, Action::Chart(ChartAction::Target(0)));
    let confirm = confirmation(&mut v);
    feed(&mut v, 100, 9, Power::Battery);
    assert!(act(&mut v, confirm).is_empty());
    assert!(v.report().unwrap().devices.is_empty());
    let confirm = confirmation(&mut v);
    feed(&mut v, 200, 11, Power::Battery);
    assert!(act(&mut v, confirm).is_empty());
    assert!(v.report().unwrap().devices.is_empty());
    assert!(v.profile_devices().is_err());
}

#[test]
fn incompatible_channels_offer_save_and_keep_recording_and_live_observation() {
    let mut v = inspect();
    send(&mut v, 0, 42.);
    act(&mut v, Action::Chart(ChartAction::Record));
    let before = v.report().unwrap().clone();
    act(&mut v, Action::Chart(ChartAction::Profile));
    act(&mut v, Action::Chart(ChartAction::Target(0)));
    let confirm = confirmation(&mut v);
    let effects = act(&mut v, confirm);
    let [Effect::CheckLoad(plan)] = effects.as_slice() else {
        panic!()
    };
    reduce(
        &mut v,
        UiEvent::LoadChecked(plan.token, Err(pcd::load::Refusal::NewRecording)),
    );
    for (width, height) in [(760, 360), (1280, 720)] {
        let scene = show(&mut v, width, height);
        assert!(scene.text().contains("связанный осмотр"));
        assert!(scene.find(Action::Save).is_some());
        assert!(scene.find(Action::Chart(ChartAction::ShowLive)).is_some());
    }
    assert_eq!(v.report().unwrap().samples, before.samples);
    assert_eq!(v.report().unwrap().channels, before.channels);
    assert_eq!(v.report().unwrap().run, before.run);
    act(&mut v, Action::Chart(ChartAction::ShowLive));
    send(&mut v, 900, 23.);
    reduce(&mut v, UiEvent::Tick(at(1000)));
    assert_eq!(v.report().unwrap().samples[1].values[0], Some(23.));
    assert!(show(&mut v, 760, 360).text().contains("23,0 %"));
}

#[test]
fn the_second_click_on_launch_after_a_fast_refusal_cannot_toggle_a_different_device() {
    for (width, height) in [(760, 360), (1280, 720), (1366, 768)] {
        let mut v = inspect();
        let report_id = v.report().unwrap().report_id;
        let mut groups = vec![
            SensorGroup::new(
                FoundDevice::new("cpu:a", "cpu", "CPU"),
                vec![Metric::CpuUsage.display(1.)],
            ),
            SensorGroup::new(
                FoundDevice::new("memory:a", "memory", "ОЗУ"),
                vec![Metric::MemoryAvailable.display(8589934592.)],
            ),
        ];
        for i in 0..8 {
            groups.push(SensorGroup::new(
                FoundDevice::new(&format!("gpu:{i}"), "gpu", "GPU"),
                vec![Metric::GpuTemperature.display(40.)],
            ));
        }
        reduce(
            &mut v,
            UiEvent::Readings(ChartFrame {
                report_id,
                at_ms: 0,
                power: Power::Ac,
                groups,
            }),
        );
        act(&mut v, Action::Chart(ChartAction::Profile));
        for n in 0..=1 {
            act(&mut v, Action::Chart(ChartAction::Target(n)));
        }
        let confirm = confirmation(&mut v);
        let bounds = show(&mut v, width, height).find(confirm).unwrap();
        let effects = act(&mut v, confirm);
        let [Effect::CheckLoad(plan)] = effects.as_slice() else {
            panic!()
        };
        reduce(
            &mut v,
            UiEvent::LoadChecked(plan.token, Err(pcd::load::Refusal::Rule)),
        );
        let scene = show(&mut v, width, height);
        for b in &scene.buttons {
            assert!(
                !b.enabled || !bounds.overlaps(b.bounds),
                "{:?} overlaps {:?}",
                bounds,
                b
            );
        }
        assert!(
            scene
                .find(Action::Chart(ChartAction::EditProfile))
                .is_some()
        );
        assert_eq!(
            v.requested_profile("trial").unwrap().requested,
            [Workload::Cpu, Workload::Memory]
        );
    }
}

#[test]
fn a_stalled_preflight_expires_without_accepting_its_late_reply() {
    let mut v = inspect();
    send(&mut v, 0, 40.);
    act(&mut v, Action::Chart(ChartAction::Profile));
    act(&mut v, Action::Chart(ChartAction::Target(0)));
    let confirm = confirmation(&mut v);
    let effects = act(&mut v, confirm);
    let [Effect::CheckLoad(plan)] = effects.as_slice() else {
        panic!()
    };
    reduce(&mut v, UiEvent::Tick(at(3001)));
    let screen = show(&mut v, 760, 360);
    assert!(!screen.text().contains("Проверяем допуск"));
    assert!(screen.text().contains("свежего"));
    let token = plan.token;
    assert!(
        reduce(
            &mut v,
            UiEvent::LoadChecked(token, Err(pcd::load::Refusal::Memory))
        )
        .is_empty()
    );
    assert_eq!(show(&mut v, 760, 360).text(), screen.text());
}

#[test]
fn a_combined_profile_needs_enough_slots_to_record_each_target() {
    let mut v = inspect();
    send(&mut v, 0, 40.);
    for _ in 1..MAX_CHECKS {
        v.session_mut()
            .unwrap()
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
    act(&mut v, Action::Chart(ChartAction::Profile));
    act(&mut v, Action::Chart(ChartAction::Target(0)));
    assert!(v.profile_devices().is_ok());
    act(&mut v, Action::Chart(ChartAction::Target(1)));
    assert!(matches!(
        v.profile_devices(),
        Err(pcd::load::Refusal::NewRecording)
    ));
    assert_eq!(v.report().unwrap().checks.len(), MAX_CHECKS - 1);
}

#[test]
fn report_write_failure_revokes_the_visible_or_submitted_confirmation_even_on_an_unsafe_retry() {
    for pending in [false, true] {
        for failure in ["export", "checkpoint", "retry"] {
            let temp = tempfile::tempdir().unwrap();
            let mut files = Files::default();
            let mut v = inspect();
            send(&mut v, 0, 40.);
            act(&mut v, Action::Chart(ChartAction::Profile));
            act(&mut v, Action::Chart(ChartAction::Target(0)));
            act(&mut v, Action::Folder);
            v.input = temp.path().to_string_lossy().to_string();
            let mut jobs = act(&mut v, Action::Apply).into_iter();
            let Some(Effect::File(job @ FileOp::Save(..))) = jobs.next() else {
                panic!()
            };
            reduce(&mut v, files.execute(job));
            let original = v.saved().unwrap().clone();
            let Some(Effect::File(checkpoint @ FileOp::Checkpoint(..))) = jobs.next() else {
                panic!()
            };
            reduce(&mut v, files.execute(checkpoint));
            if failure == "checkpoint" {
                reduce(&mut v, UiEvent::Tick(at(10_000)));
                send(&mut v, 10_000, 40.);
                act(&mut v, Action::Note);
                assert!(matches!(
                    act(&mut v, Action::Apply).as_slice(),
                    [Effect::File(FileOp::Checkpoint(..))]
                ));
            } else {
                assert!(matches!(
                    act(&mut v, Action::Save).as_slice(),
                    [Effect::File(FileOp::Save(..))]
                ));
                if failure == "retry" {
                    reduce(&mut v, UiEvent::Saved(Err(report::SaveError::Denied)));
                    assert!(matches!(
                        act(&mut v, Action::Save).as_slice(),
                        [
                            Effect::File(FileOp::Save(..)),
                            Effect::File(FileOp::Checkpoint(..))
                        ]
                    ));
                }
            }
            let old = confirmation(&mut v);
            let Action::Chart(ChartAction::Confirm(token)) = old else {
                panic!()
            };
            let text = show(&mut v, 760, 360).text();
            assert_eq!(
                text.contains("Запустить без сохранения"),
                failure == "retry",
                "{text}"
            );
            if pending {
                assert!(matches!(
                    act(&mut v, old).as_slice(),
                    [Effect::CheckLoad(_)]
                ));
            }
            let failed = if failure == "checkpoint" {
                UiEvent::Checkpoint(Err(report::SaveError::Denied))
            } else {
                UiEvent::Saved(Err(report::SaveError::Denied))
            };
            reduce(&mut v, failed);
            if failure == "export" {
                // В очереди окна остался старый ответ после обрыва канала.
                assert!(!v.saving());
                reduce(&mut v, UiEvent::Saved(Ok(original.clone())));
            }
            assert!(
                show(&mut v, 760, 360)
                    .text()
                    .contains("Нагрузка не запущена"),
                "{pending}/{failure}"
            );
            assert!(
                v.error
                    .as_ref()
                    .unwrap()
                    .contains(&report::SaveError::Denied.to_string())
            );
            assert!(act(&mut v, old).is_empty());
            let next = confirmation(&mut v);
            assert_ne!(old, next);
            assert!(
                show(&mut v, 760, 360)
                    .text()
                    .contains("Запустить без сохранения")
            );
            assert!(
                reduce(
                    &mut v,
                    UiEvent::LoadChecked(token, Err(pcd::load::Refusal::Memory))
                )
                .is_empty()
            );
            assert!(matches!(
                act(&mut v, next).as_slice(),
                [Effect::CheckLoad(_)]
            ));
            assert_eq!(v.saved(), Some(&original));
            assert_eq!(v.report().unwrap().run.mode, RunMode::None);
            files.finish().unwrap();
        }
    }
}

#[test]
fn reusing_a_saved_revision_after_a_full_medium_requires_a_real_new_checkpoint() {
    let dir = tempfile::tempdir().unwrap();
    let mut files = Files::default();
    let mut v = inspect();
    send(&mut v, 0, 40.);
    act(&mut v, Action::Chart(ChartAction::Profile));
    act(&mut v, Action::Chart(ChartAction::Target(0)));
    act(&mut v, Action::Folder);
    v.input = dir.path().to_string_lossy().to_string();
    for job in act(&mut v, Action::Apply) {
        let Effect::File(job) = job else { panic!() };
        reduce(&mut v, files.execute(job));
    }
    let initial = v.saved().unwrap().clone();
    let bytes = initial.read_verified().unwrap();
    let expect_risk = |v: &mut ViewState, expected: bool| {
        confirmation(v);
        let text = show(v, 760, 360).text();
        assert_eq!(
            text.contains("Запустить без сохранения"),
            expected,
            "{text}"
        );
        assert_eq!(text.contains("Запустить нагрузку"), !expected, "{text}");
        act(v, Action::Chart(ChartAction::EditProfile));
    };
    expect_risk(&mut v, false);
    reduce(&mut v, UiEvent::Tick(at(10_000)));
    send(&mut v, 10_000, 42.);
    // Текст не изменился. Настало время очередной рабочей копии.
    act(&mut v, Action::Note);
    assert!(matches!(
        act(&mut v, Action::Apply).as_slice(),
        [Effect::File(FileOp::Checkpoint(..))]
    ));
    reduce(&mut v, UiEvent::Checkpoint(Err(report::SaveError::Full)));
    expect_risk(&mut v, true);
    for step in 0..3 {
        let mut jobs = act(&mut v, Action::Save).into_iter();
        let Some(Effect::File(export @ FileOp::Save(..))) = jobs.next() else {
            panic!()
        };
        let response = files.execute(export);
        assert!(matches!(&response, UiEvent::Saved(Ok(saved)) if saved == &initial));
        reduce(&mut v, response);
        expect_risk(&mut v, true);
        let Some(Effect::File(checkpoint @ FileOp::Checkpoint(..))) = jobs.next() else {
            panic!()
        };
        assert!(jobs.next().is_none());
        let reply = match step {
            0 => UiEvent::Checkpoint(Err(report::SaveError::Full)),
            1 => UiEvent::Checkpoint(Ok(CheckpointStatus::Coalesced)),
            _ => files.execute(checkpoint),
        };
        reduce(&mut v, reply);
        if step == 0 {
            let time = at(0).utc.format("%H:%M:%S UTC");
            assert!(
                show(&mut v, 760, 360)
                    .text()
                    .contains(&format!("Предыдущая копия {time}"))
            );
        }
        expect_risk(&mut v, step != 2);
        assert_eq!(v.saved(), Some(&initial));
        assert_eq!(initial.read_verified().unwrap(), bytes);
        assert_eq!(v.report().unwrap().revision, initial.key.revision);
    }
    files.finish().unwrap();
    assert_eq!(
        std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|f| f.path().extension().is_some_and(|s| s == "mwdiag"))
            .count(),
        1
    );
}

#[test]
fn manually_rebinding_a_selected_profile_still_requires_checking_conditions_first() {
    let mut file = opened();
    let previous = Arc::make_mut(&mut file.report);
    previous.collection.mode = CollectionMode::Selected;
    previous.collection.auto_at_ms = None;
    previous.run.mode = RunMode::Stress;
    previous.run.phases[0].phase = PhaseKind::Load;
    previous.run.profile = Some(Profile {
        algorithm: load::ALGORITHM.into(),
        targets: vec![previous.devices[0].id.clone()],
        requested: vec![Workload::Cpu],
        started: vec![Workload::Cpu],
        idle_s: 0,
        load_s: 60,
        cooldown_s: 0,
        threads: 1,
        memory_bytes: 0,
        limits: vec![Limit {
            channel: previous.channels[0].id.clone(),
            max_degc: 88.,
            source: LimitSource::Simulator,
            rule: "demo.cpu".into(),
        }],
    });
    report::validate(previous).unwrap();
    file.file = Some(report::SavedRevision {
        key: report::compare::key(previous),
        path: "пример.mwdiag".into(),
        sha256: [0; 32],
    });
    let mut v = ViewState::new(LaunchMode::View(None), at(0));
    reduce(&mut v, UiEvent::Opened(Ok(file)));
    assert!(act(&mut v, Action::RepeatProfile).is_empty());
    let effects = act(&mut v, Action::Apply);
    assert!(
        !effects
            .iter()
            .any(|e| matches!(e, Effect::Launch(_) | Effect::CheckLoad(_)))
    );
    send(&mut v, 0, 10.);
    act(&mut v, Action::Chart(ChartAction::Target(0)));
    let confirm = confirmation(&mut v);
    let status = show(&mut v, 760, 360).text();
    assert!(
        status.contains("Сверить условия") && !status.contains("Запустить"),
        "{status}"
    );
    let effects = act(&mut v, confirm);
    let [Effect::CheckLoad(plan)] = effects.as_slice() else {
        panic!("{:?}", v.error)
    };
    assert!(
        reduce(
            &mut v,
            UiEvent::LoadChecked(plan.token, Err(load::Refusal::Rule))
        )
        .is_empty()
    );
    assert_eq!(v.report().unwrap().run.mode, RunMode::None);
    let refusal = show(&mut v, 760, 360);
    assert!(refusal.text().contains("Нет проверенного правила"));
    assert!(refusal.find(Action::Chart(ChartAction::ShowLive)).is_some());
}

#[test]
fn selecting_only_memory_requests_cpu_control_without_adding_cpu_work() {
    let mut v = inspect();
    send(&mut v, 0, 40.);
    act(&mut v, Action::Chart(ChartAction::Profile));
    act(&mut v, Action::Chart(ChartAction::Target(1)));
    let confirm = confirmation(&mut v);
    let effects = act(&mut v, confirm);
    let [Effect::CheckLoad(plan)] = effects.as_slice() else {
        panic!("{:?}", v.error);
    };
    assert_eq!(plan.request.requested, [Workload::Memory]);
    let ram = plan.devices.iter().find(|d| d.kind == "memory").unwrap();
    assert_eq!(plan.request.targets, std::slice::from_ref(&ram.id));
    assert!(plan.devices.iter().any(|d| d.kind == "cpu"));
    assert!(
        reduce(
            &mut v,
            UiEvent::LoadChecked(plan.token, Err(load::Refusal::Sensor))
        )
        .is_empty()
    );
    assert_eq!(v.report().unwrap().run.mode, RunMode::None);
}
