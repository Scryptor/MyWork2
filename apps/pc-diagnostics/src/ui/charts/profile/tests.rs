//! Имитатор даёт только ApprovedRun<()>. У такого допуска нет пути в Effect::Launch.
use super::*;
use crate::{
    load::{ALGORITHM, Boundary},
    ui::*,
};

fn at(monotonic_ms: u64) -> Timestamp {
    Timestamp {
        monotonic_ms,
        utc: chrono::DateTime::from_timestamp_millis(monotonic_ms as i64 + 1_790_000_000_000)
            .unwrap(),
    }
}

fn setup() -> ViewState {
    let mut v = ViewState::new(LaunchMode::Inspect, at(0));
    reduce(&mut v, UiEvent::Action(Action::Full));
    let mut cpu = FoundDevice::new("cpu:CPU0", "cpu", "CPU");
    cpu.device.hardware_ids = vec!["TEST_CPU&REV_12".into()];
    let s = v.session_mut().unwrap();
    let mut fields =
        inventory::ProbeResult::devices(Group::System, GroupState::Complete, vec![cpu.clone()]);
    fields.system_field("serial", "wmi", inventory::text("TEST-S123"));
    fields.system_field("model", "wmi", inventory::text("TEST-N12"));
    s.merge_probe(s.poll(Group::System).unwrap(), fields, |_| {})
        .unwrap();
    let mut previous = s.view().clone();
    previous.report_id = Uuid::new_v4();
    previous.revision = 1;
    let id = previous.devices[0].id.clone();
    let channel = Metric::PackageTemperature.channel(&id);
    previous.run.mode = RunMode::Stress;
    previous.run.state = RunState::Completed;
    previous.run.power = Power::Ac;
    previous.run.phases = vec![Phase {
        phase: PhaseKind::Load,
        start_ms: 0,
        end_ms: Some(1000),
    }];
    previous.run.profile = Some(Profile {
        algorithm: ALGORITHM.into(),
        requested: vec![Workload::Cpu],
        started: vec![Workload::Cpu],
        targets: vec![id],
        idle_s: 0,
        load_s: 1,
        cooldown_s: 0,
        threads: 1,
        memory_bytes: 0,
        limits: vec![Limit {
            channel: channel.id.clone(),
            source: LimitSource::Device,
            rule: "rule.old".into(),
            max_degc: 80.,
        }],
    });
    previous.channels.push(channel);
    previous.elapsed_ms = 1000;
    previous.captured_at = at(1000).utc;
    previous.samples = vec![Sample {
        t_ms: 0,
        values: vec![Some(41.)],
    }];
    report::validate(&previous).unwrap();
    s.link(&previous).unwrap();
    let report_id = s.view().report_id;
    v.prepare_repeat(Arc::new(previous));
    reduce(
        &mut v,
        UiEvent::Readings(ChartFrame {
            report_id,
            at_ms: 0,
            power: Power::Ac,
            groups: vec![SensorGroup::new(
                cpu,
                vec![Metric::PackageTemperature.display(40.)],
            )],
        }),
    );
    let review = v
        .reflow(760, 360)
        .buttons
        .into_iter()
        .find(|b| b.enabled && matches!(b.action, Action::Chart(ChartAction::Review(_))))
        .unwrap();
    assert!(reduce(&mut v, UiEvent::Action(review.action)).is_empty());
    v
}

fn next(v: &mut ViewState) -> Box<LoadPlan> {
    let choice = v
        .reflow(760, 360)
        .buttons
        .into_iter()
        .find(|b| b.enabled && matches!(b.action, Action::Chart(ChartAction::Confirm(_))))
        .unwrap();
    let mut effects = reduce(v, UiEvent::Action(choice.action));
    let Some(Effect::CheckLoad(plan)) = effects.pop() else {
        panic!("{:?}", v.error)
    };
    assert!(effects.is_empty());
    plan
}

fn measurement(
    plan: &LoadPlan,
    rule: &str,
    metric: Metric,
    boundary: f64,
    ms: u64,
) -> CheckedLoad<()> {
    let channel = metric.channel(&plan.request.targets[0]);
    CheckedLoad {
        generation: 1,
        power: Power::Ac,
        adapters: vec![],
        controls: None,
        samples: vec![ControlSample {
            channel: channel.clone(),
            generation: 1,
            sequence: ms + 1,
            measured_ms: ms,
            value: 40.,
        }],
        evidence: vec![LimitEvidence {
            authority: (),
            channel,
            generation: 1,
            source: Boundary::Device,
            metric,
            rule: rule.into(),
            boundary_degc: boundary,
            margin_degc: 10.,
        }],
    }
}

#[test]
fn changed_rule_at_the_same_power_needs_confirmation_and_a_fresh_admission() {
    let mut v = setup();
    let first = next(&mut v);
    let reply = measurement(&first, "rule.local", Metric::PackageTemperature, 90., 0);
    assert!(v.checked_load(first.token, Ok(reply)).unwrap().is_none());
    assert_eq!(v.report().unwrap().run.mode, RunMode::None);
    for (w, h) in [(760, 360), (896, 420), (1366, 700)] {
        let scene = v.reflow(w, h);
        let info = scene.text();
        for hint in [
            "rule.old",
            "rule.local",
            "80 °C",
            "Запустить без сохранения",
        ] {
            assert!(info.contains(hint), "{hint} → {info}");
        }
        for (i, b) in scene.buttons.iter().enumerate() {
            assert!(b.bounds.inside(w, h));
            assert!(
                scene.buttons[..i]
                    .iter()
                    .all(|other| !other.bounds.overlaps(b.bounds))
            );
        }
    }
    assert!(
        reduce(
            &mut v,
            UiEvent::Action(Action::Chart(ChartAction::Confirm(first.token)))
        )
        .is_empty()
    );
    let second = next(&mut v);
    assert_ne!(first.token, second.token);
    let late = measurement(&first, "rule.local", Metric::PackageTemperature, 90., 0);
    assert!(v.checked_load(first.token, Ok(late)).unwrap().is_none());
    reduce(&mut v, UiEvent::Tick(at(200)));
    let changed = measurement(
        &second,
        "rule.changed",
        Metric::PackageTemperature,
        90.,
        200,
    );
    assert!(v.checked_load(second.token, Ok(changed)).unwrap().is_none());
    assert_eq!(v.report().unwrap().run.mode, RunMode::None);
    let screen = v.reflow(760, 360).text();
    assert!(
        screen.contains("rule.changed") && screen.contains("изменились"),
        "{screen}"
    );
    let third = next(&mut v);
    assert_ne!(second.token, third.token);
    reduce(&mut v, UiEvent::Tick(at(400)));
    let verified = measurement(&third, "rule.changed", Metric::PackageTemperature, 90., 400);
    let approved: ApprovedRun<()> = v.checked_load(third.token, Ok(verified)).unwrap().unwrap();
    assert_eq!(approved.approved_ms(), 400);
    assert_eq!(approved.samples()[0].measured_ms, 400);
    assert_eq!(approved.profile().limits[0].rule, "rule.changed");
    assert_eq!(v.report().unwrap().run.mode, RunMode::Stress);
}

#[test]
fn changed_source_and_limit_are_visible_and_old_measurements_do_not_survive_review() {
    let mut v = setup();
    let first = next(&mut v);
    let reply = measurement(&first, "rule.old", Metric::WmiPackageTemperature, 88., 0);
    assert!(v.checked_load(first.token, Ok(reply)).unwrap().is_none());
    let screen = v.reflow(760, 360).text();
    for hint in ["WMI · LibreHardwareMonitor", "80 °C", "78 °C"] {
        assert!(screen.contains(hint), "{hint} → {screen}");
    }
    let old = v.charts.frame.as_ref().unwrap();
    let frame = ChartFrame {
        report_id: old.report_id,
        at_ms: 3_001,
        power: Power::Ac,
        groups: vec![SensorGroup::new(
            old.groups[0].device.clone(),
            vec![Metric::PackageTemperature.display(40.)],
        )],
    };
    reduce(&mut v, UiEvent::Tick(at(3_001)));
    reduce(&mut v, UiEvent::Readings(frame));
    let second = next(&mut v);
    let stale = measurement(&second, "rule.old", Metric::WmiPackageTemperature, 88., 0);
    assert!(matches!(
        v.checked_load(second.token, Ok(stale)),
        Err(Refusal::Sensor)
    ));
    assert_eq!(v.report().unwrap().run.mode, RunMode::None);
}

#[test]
fn long_rules_can_be_read_before_confirming_and_back_invalidates_an_old_button() {
    let mut v = setup();
    let first = next(&mut v);
    let rule = "local-control-rule-id-2011";
    let reply = measurement(&first, rule, Metric::PackageTemperature, 90., 0);
    assert!(v.checked_load(first.token, Ok(reply)).unwrap().is_none());
    let confirm = |v: &mut ViewState| {
        v.reflow(760, 360)
            .buttons
            .into_iter()
            .find(|b| b.enabled && matches!(b.action, Action::Chart(ChartAction::Confirm(_))))
            .unwrap()
            .action
    };
    let page = v.reflow(760, 360).text();
    assert!(
        page.contains("Далее") && !page.contains("Запустить"),
        "{page}"
    );
    let more = confirm(&mut v);
    assert!(reduce(&mut v, UiEvent::Action(more)).is_empty());
    let page = v.reflow(760, 360);
    assert!(page.text().contains("2011") && page.text().contains("Запустить"));
    let old = confirm(&mut v);
    let back = page
        .buttons
        .into_iter()
        .find(|b| b.enabled && matches!(b.action, Action::Chart(ChartAction::PreviousCondition(_))))
        .unwrap()
        .action;
    assert!(reduce(&mut v, UiEvent::Action(back)).is_empty());
    assert!(reduce(&mut v, UiEvent::Action(old)).is_empty());
    assert_eq!(v.report().unwrap().run.mode, RunMode::None);
}
