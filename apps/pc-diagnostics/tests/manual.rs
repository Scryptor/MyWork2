#[allow(dead_code)]
mod support;

use pcd::{
    inventory::{ProbeResult, text},
    ui::*,
    *,
};
use support::at;

fn act(view: &mut ViewState, action: Action) -> Vec<Effect> {
    reduce(view, UiEvent::Action(action))
}

fn start(id: CheckId) -> ViewState {
    let mut view = ViewState::new(LaunchMode::Inspect, at(0));
    assert!(matches!(
        reduce(&mut view, UiEvent::Start).as_slice(),
        [Effect::RequestAccess]
    ));
    reduce(&mut view, UiEvent::Access(Access::Declined));
    assert!(act(&mut view, Action::Check(id)).is_empty());
    assert_eq!(view.page, Page::Test(id));
    assert!(view.take_probe().is_none());
    view
}

#[test]
fn power_translation_is_limited_to_power_fields() {
    let mut view = ViewState::new(LaunchMode::Inspect, at(0));
    act(&mut view, Action::Full);
    let s = view.session_mut().unwrap();
    let mut answer = ProbeResult::empty(Group::System, GroupState::Complete);
    answer.system_field("serial", "wmi", text("ac"));
    answer.system_field("model", "wmi", text("idle"));
    answer.system_field("power", "power", text("battery"));
    s.merge_probe(s.poll(Group::System).unwrap(), answer, |_| {})
        .unwrap();
    act(&mut view, Action::Tab(Tab::System));
    let shown = view.reflow(1150, 760).text();
    for expected in ["ac", "idle", "От батареи"] {
        assert!(
            shown.lines().filter(|line| *line == expected).count()
                >= if expected == "idle" { 2 } else { 1 },
            "{shown}"
        );
    }
}

#[test]
fn separate_checks_have_real_controls_before_inventory() {
    let mut missing = vec![];
    for id in [
        CheckId::KeyboardKeys,
        CheckId::DisplayColors,
        CheckId::TouchpadGestures,
        CheckId::PointerMotion,
        CheckId::PowerCharge,
        CheckId::PowerWake,
        CheckId::UsbData,
        CheckId::UsbPower,
        CheckId::UsbVideo,
    ] {
        let mut v = start(id);
        let scene = v.reflow(900, 510);
        assert!(scene.find(Action::Skip).is_some());
        if !scene.buttons.iter().any(|b| {
            b.enabled
                && !matches!(
                    b.action,
                    Action::Skip
                        | Action::Save
                        | Action::Send
                        | Action::Finish
                        | Action::Settings
                        | Action::RetryAccess
                        | Action::Stop
                        | Action::CheckNote
                )
        }) {
            missing.push(id);
        }
    }
    assert!(missing.is_empty(), "{missing:?}");
}

use pcd::checks::{
    key_catalog::{KeyCode, KeyMatch, KeySignal},
    keyboard::{
        KeyEvent::{self, *},
        KeyMap, Mark,
    },
    manual::record_attempt,
};

fn signal(scan: u16) -> KeySignal {
    KeySignal::new(scan, 0)
}

#[test]
fn focus_loss_does_not_pass_key() {
    let mut keys = KeyMap::default();
    let shift = signal(0x2a);
    keys.handle(Down(shift));
    keys.handle(Repeat(shift));
    assert_eq!(keys.held.len(), 1);
    keys.handle(Blur);
    assert!(keys.held.is_empty());
    keys.handle(Repeat(shift));
    keys.handle(Up(shift));
    assert!(keys.result().passed.is_empty());
    assert!(keys.result().stuck.is_empty());
    assert!(keys.result().untested.iter().any(|id| id == "ShiftLeft"));
    let other = signal(0x36);
    keys.handle(Down(shift));
    keys.handle(Down(other));
    assert_eq!(keys.held.len(), 2);
    keys.handle(Up(other));
    assert_eq!(keys.result().passed, ["ShiftRight"]);
    assert!(keys.held.contains("ShiftLeft"));
    keys.handle(Up(shift));
    keys.handle(Blur);
    assert_eq!(keys.result().passed, ["ShiftLeft", "ShiftRight"]);
}

#[test]
fn recheck_one_key_keeps_other_results() {
    let mut keys = KeyMap::default();
    keys.handle(Down(signal(0x1c)));
    keys.handle(Up(signal(0x1c)));
    keys.mark("Space", Mark::Skipped);
    assert_eq!(keys.result().passed, ["Enter"]);
    keys.mark("Space", Mark::Retry);
    keys.handle(Down(signal(0x39)));
    keys.handle(Up(signal(0x39)));
    let summary = keys.result();
    assert_eq!(summary.passed, ["Enter", "Space"]);
    assert!(
        summary
            .passed
            .iter()
            .all(|id| !summary.untested.contains(id))
    );
    let check = record_attempt(
        None,
        CheckId::KeyboardKeys,
        Outcome {
            status: CheckStatus::Observed,
            details: summary.details(),
            note: String::new(),
        },
    );
    assert_eq!(check.device, None);
    assert_eq!(check.method, Method::Manual);
    keys.mark("Enter", Mark::Failed);
    keys.handle(Down(signal(0x1c)));
    keys.handle(Up(signal(0x1c)));
    assert_eq!(keys.result().failed, ["Enter"]);
    assert_eq!(keys.result().passed, ["Space"]);
}

fn key(v: &mut ViewState, event: KeyEvent) {
    assert!(reduce(v, UiEvent::Key(event)).is_empty());
}
fn press(v: &mut ViewState, scan: u16) {
    key(v, Down(signal(scan)));
    key(v, Up(signal(scan)));
}
fn cmd(v: &mut ViewState, a: KeyboardAction) {
    act(v, Action::Keyboard(a));
}
fn saved(v: &mut ViewState) -> Report {
    let snap = v.session_mut().unwrap().snapshot(at(3000));
    let read = report::decode(std::io::Cursor::new(report::encode(&snap).unwrap())).unwrap();
    assert_eq!(read, *snap);
    read
}

fn keyboard_enabled(scene: &Scene, action: KeyboardAction) -> bool {
    scene
        .buttons
        .iter()
        .any(|b| b.action == Action::Keyboard(action) && b.enabled)
}

fn assert_single_extra_pass(scan: u16, id: &str, layout: Layout, count: usize) {
    let mut v = start(CheckId::KeyboardKeys);
    press(&mut v, scan);
    if layout == Layout::Compact87 {
        cmd(&mut v, KeyboardAction::Layout(layout));
    }
    cmd(&mut v, KeyboardAction::Finish);
    let pass = KeyboardAction::Verdict(CheckStatus::Passed);
    assert!(
        keyboard_enabled(&v.reflow(860, 430), pass),
        "{id} {layout:?}"
    );
    cmd(&mut v, pass);
    assert_eq!(v.page, Page::Result(0));
    let r = saved(&mut v);
    let c = &r.checks[0];
    assert_eq!(c.status, CheckStatus::Passed);
    assert_eq!(c.device, None);
    assert_eq!(c.details.layout, Some(layout));
    assert!(c.details.passed.as_ref().unwrap().is_empty());
    assert_eq!(c.details.untested.as_ref().unwrap().len(), count);
    assert_eq!(
        c.details.extra.as_ref().unwrap(),
        &[ExtraKey {
            id: id.into(),
            result: ExtraKeyResult::Passed,
        }]
    );
}

#[test]
fn hidden_numpad_enter_can_be_the_only_confirmed_key() {
    assert_single_extra_pass(0xe01c, "NumpadEnter", Layout::Compact87, 87);
}

#[test]
fn f13_can_be_the_only_confirmed_key_on_either_layout() {
    assert_single_extra_pass(0x64, "F13", Layout::Full104, 104);
    assert_single_extra_pass(0x64, "F13", Layout::Compact87, 87);
}

#[test]
fn a_signal_alone_or_a_defect_still_blocks_a_pass_with_extra_keys() {
    for defect in [
        None,
        Some(("Enter", Mark::Failed)),
        Some(("Enter", Mark::Stuck)),
        Some(("AudioVolumeUp", Mark::Failed)),
        Some(("AudioVolumeUp", Mark::Stuck)),
    ] {
        let mut v = start(CheckId::KeyboardKeys);
        key(&mut v, Command(10));
        if let Some((id, mark)) = defect {
            press(&mut v, 0x64);
            cmd(&mut v, KeyboardAction::Select(KeyMatch::Known(id)));
            cmd(&mut v, KeyboardAction::Mark(mark));
        }
        cmd(&mut v, KeyboardAction::Finish);
        let pass = KeyboardAction::Verdict(CheckStatus::Passed);
        assert!(!keyboard_enabled(&v.reflow(860, 430), pass), "{defect:?}");
        cmd(&mut v, pass);
        assert_eq!(v.panel, Some(Panel::Verdict), "{defect:?}");
    }
}

#[test]
fn test_area_owns_keys() {
    let mut v = start(CheckId::KeyboardKeys);
    for scan in [0x0f, 0x1c, 0x39, 0x01] {
        press(&mut v, scan);
    }
    assert_eq!(v.page, Page::Test(CheckId::KeyboardKeys));
    assert_eq!(v.panel, None);
    assert_eq!(
        v.report().unwrap().checks[0]
            .details
            .passed
            .as_ref()
            .unwrap(),
        &["Enter", "Escape", "Space", "Tab"]
    );
    for action in [
        Action::Settings,
        Action::CheckNote,
        Action::Note,
        Action::Save,
        Action::Close,
        Action::Send,
    ] {
        key(&mut v, Down(signal(0x1e)));
        act(&mut v, action);
        assert!(!v.test_owns_keys());
        press(&mut v, 0x30);
        act(&mut v, Action::Back);
        assert!(v.test_owns_keys());
        key(&mut v, Repeat(signal(0x1e)));
        key(&mut v, Up(signal(0x1e)));
    }
    key(&mut v, Down(signal(0x1e)));
    reduce(&mut v, UiEvent::Inactive);
    press(&mut v, 0x30);
    reduce(&mut v, UiEvent::Active);
    key(&mut v, Up(signal(0x1e)));
    assert_eq!(
        v.report().unwrap().checks[0]
            .details
            .passed
            .as_ref()
            .unwrap()
            .len(),
        4
    );
    act(&mut v, Action::Settings);
    v.input = "2345".into();
    press(&mut v, 0x03);
    act(&mut v, Action::Apply);
    assert_eq!(
        v.report().unwrap().order,
        Some(Order::Number("2345".into()))
    );
    cmd(&mut v, KeyboardAction::Finish);
    assert!(!v.test_owns_keys());
    press(&mut v, 0x1e);
    cmd(&mut v, KeyboardAction::Verdict(CheckStatus::Observed));
    assert_eq!(v.page, Page::Result(0));
    press(&mut v, 0x30);
    assert_eq!(
        saved(&mut v).checks[0]
            .details
            .passed
            .as_ref()
            .unwrap()
            .len(),
        4
    );
}

#[test]
fn keyboard_report_is_only_a_summary_even_if_another_check_arrives() {
    let mut v = start(CheckId::KeyboardKeys);
    let id = v.report().unwrap().report_id;
    v.session_mut()
        .unwrap()
        .apply(support::check(
            CheckId::PowerWake,
            None,
            CheckStatus::Skipped,
        ))
        .unwrap();
    cmd(&mut v, KeyboardAction::Layout(Layout::Compact87));
    key(&mut v, Down(KeySignal::new(0x1e, 0x41)));
    key(&mut v, Up(KeySignal::new(0x1e, 0x51)));
    for code in [0xe01c, 0x1c, 0x6f, 0x76, 0x64, 0x64] {
        press(&mut v, code);
    }
    key(&mut v, Command(10));
    let scene = v.reflow(1140, 730);
    assert!(scene.text().contains("0x006F"));
    assert!(scene.text().contains("Громче"));
    assert!(scene.text().contains("Сигнал получен"));
    cmd(
        &mut v,
        KeyboardAction::Select(KeyMatch::Known("ShiftRight")),
    );
    cmd(&mut v, KeyboardAction::Mark(Mark::Stuck));
    cmd(&mut v, KeyboardAction::Finish);
    cmd(&mut v, KeyboardAction::Verdict(CheckStatus::Failed));
    let r = saved(&mut v);
    assert_eq!(v.page, Page::Result(0));
    assert_eq!(r.checks[0].device, None);
    assert_eq!(r.checks[1].status, CheckStatus::Skipped);
    let d = &r.checks[0].details;
    assert_eq!(d.layout, Some(Layout::Compact87));
    assert_eq!(d.passed.as_ref().unwrap(), &["Enter", "KeyA"]);
    assert_eq!(d.extra.as_ref().unwrap().len(), 3);
    assert_eq!(d.stuck.as_ref().unwrap(), &["ShiftRight"]);
    assert_eq!(d.unknown_seen, Some(true));
    let json = serde_json::to_string(d).unwrap();
    assert!(!json.contains("006F") && !json.contains("0076") && !json.contains("scan"));
    assert!(r.devices.is_empty() && r.inventory.is_empty() && r.samples.is_empty());
    assert!(
        r.collection
            .groups
            .values()
            .all(|s| *s == GroupState::NotRequested)
    );
    assert!(matches!(
        act(&mut v, Action::Full).as_slice(),
        [
            Effect::StartInventory,
            Effect::FindWorkshop,
            Effect::SuggestFolder
        ]
    ));
    assert_eq!(v.report().unwrap().report_id, id);
    assert_eq!(v.report().unwrap().checks, r.checks);
}

fn geometry(scene: &Scene, w: i32, h: i32) {
    for (i, b) in scene.buttons.iter().enumerate() {
        assert!(b.bounds.inside(w, h), "{w}x{h} {b:?}");
        for other in &scene.buttons[..i] {
            assert!(!b.bounds.overlaps(other.bounds), "{w}x{h} {b:?} {other:?}");
        }
        if b.enabled {
            let bounds = b.bounds;
            assert_eq!(
                scene.hit(bounds.x + bounds.w / 2, bounds.y + bounds.h / 2),
                Some(b.action)
            );
        }
    }
}

#[test]
fn physical_rows_and_extra_pages_stay_clickable_after_resize() {
    let mut v = start(CheckId::KeyboardKeys);
    let select = |id| Action::Keyboard(KeyboardAction::Select(KeyMatch::Known(id)));
    for scan in [0x64, 0x6f, 0x76, 0xe030, 0x56, 0x65, 0x66, 0x67, 0x68] {
        press(&mut v, scan);
    }
    for (w, h) in [
        (760, 360),
        (888, 422),
        (900, 467),
        (959, 589),
        (960, 590),
        (1100, 700),
        (1340, 680),
    ] {
        for layout in [Layout::Full104, Layout::Compact87] {
            cmd(&mut v, KeyboardAction::Layout(layout));
            act(&mut v, Action::FirstPage);
            let scene = v.reflow(w, h);
            geometry(&scene, w, h);
            let key = |id| scene.find(select(id)).unwrap();
            assert!(key("ShiftLeft").w > key("KeyA").w);
            assert!(key("Space").w > key("ShiftLeft").w * 2);
            assert!(key("Enter").w > key("KeyA").w);
            assert!(key("ArrowUp").y < key("ArrowLeft").y);
            assert!(key("F5").x - key("F4").x > key("F4").x - key("F3").x);
            assert_eq!(
                scene.find(select("NumpadEnter")).is_some(),
                layout == Layout::Full104
            );
            for id in report::fields::layout_ids(layout) {
                assert!(scene.find(select(id)).is_some(), "{id}");
            }
            assert!(
                scene
                    .find(Action::Keyboard(KeyboardAction::Finish))
                    .is_some()
            );
            assert!(scene.find(Action::Stop).is_some());
            assert!(
                scene.find(select("F13")).is_some()
                    || scene.find(select("IntlBackslash")).is_some()
            );
            act(&mut v, Action::LastPage);
            let last = v.reflow(w, h);
            geometry(&last, w, h);
            let mut seen = false;
            for page in 0..=last.page_number {
                v.page_number = page;
                let next = v.reflow(w, h);
                geometry(&next, w, h);
                seen |= next
                    .find(Action::Keyboard(KeyboardAction::Select(KeyMatch::Unknown(
                        KeyCode::Scan(0x6f),
                    ))))
                    .is_some();
            }
            assert!(seen);
        }
    }
}

fn tool(view: &mut ViewState, a: ManualAction) {
    act(view, Action::Manual(a));
}

#[test]
fn fills_require_manual_assessment_and_leave_on_escape_or_blur() {
    let mut v = start(CheckId::DisplayColors);
    for (fill, expected) in [
        (Fill::White, 0xffffff),
        (Fill::Black, 0),
        (Fill::Red, 0xff0000),
        (Fill::Green, 0x00ff00),
        (Fill::Blue, 0x0000ff),
    ] {
        assert!(
            v.reflow(760, 360)
                .find(Action::Manual(ManualAction::Fill(fill)))
                .is_some()
        );
        tool(&mut v, ManualAction::Fill(fill));
        assert_eq!(v.fill().map(Fill::rgb), Some(expected));
        assert!(!v.test_owns_keys());
        tool(&mut v, ManualAction::EndFill);
        assert!(v.fill().is_none());
    }
    tool(&mut v, ManualAction::Fill(Fill::Black));
    reduce(&mut v, UiEvent::Inactive);
    assert!(v.fill().is_none());
    reduce(&mut v, UiEvent::Active);
    let r = saved(&mut v);
    assert_eq!(r.checks[0].status, CheckStatus::Running);
    assert!(r.devices.is_empty());
    assert!(r.checks[0].details.passed.is_none());
    tool(&mut v, ManualAction::Feature("white", Some(true)));
    tool(&mut v, ManualAction::Feature("pixels", Some(false)));
    tool(&mut v, ManualAction::Done);
    let r = saved(&mut v);
    let c = &r.checks[0];
    assert_eq!(c.status, CheckStatus::Failed);
    assert_eq!(c.details.passed.as_ref().unwrap(), &["white"]);
    assert_eq!(c.details.failed.as_ref().unwrap(), &["pixels"]);
    assert_eq!(c.device.as_ref(), Some(&r.devices[0].id));
    assert_eq!(r.devices[0].origin, Origin::Manual);
    assert!(r.devices[0].present.is_none());
}

#[test]
fn partial_manual_retries_preserve_only_the_features_still_in_doubt() {
    for (id, failed, other, label) in [
        (CheckId::DisplayColors, "pixels", "white", "Пиксели"),
        (CheckId::TouchpadGestures, "tap", "drag", "Касание"),
        (CheckId::PointerMotion, "right", "left", "Правая кнопка"),
        (CheckId::PowerCharge, "charging", "ac", "Зарядка"),
        (CheckId::PowerWake, "wake", "sleep", "Пробуждение"),
    ] {
        let mut v = start(id);
        for (i, (feature, ok)) in [(failed, false), (other, true), (failed, true)]
            .into_iter()
            .enumerate()
        {
            if i > 0 {
                act(&mut v, Action::Repeat);
            }
            tool(&mut v, ManualAction::Feature(feature, Some(ok)));
            tool(&mut v, ManualAction::Done);
            assert_eq!(v.page, Page::Result(i));
            let r = saved(&mut v);
            let mut reader = ViewState::new(LaunchMode::View(None), at(0));
            reduce(
                &mut reader,
                UiEvent::Opened(Ok(Opened {
                    report: r.into(),
                    file: None,
                })),
            );
            let scene = reader.reflow(760, 360);
            let overview = scene.text();
            assert!(
                scene.find(Action::Detail(Detail::Check(i))).is_some(),
                "{overview}"
            );
            assert_eq!(overview.contains("Не перепроверено"), i == 1, "{overview}");
            if i == 1 {
                assert!(
                    overview.contains(label) && overview.contains("Сбой"),
                    "{overview}"
                );
                assert!(scene.find(Action::Detail(Detail::Check(0))).is_some());
            }
        }
    }
}

#[test]
fn automatically_named_manual_positions_do_not_repeat_the_title() {
    for (id, name) in [
        (CheckId::DisplayColors, "Экран"),
        (CheckId::TouchpadGestures, "Тачпад"),
        (CheckId::PointerMotion, "Мышь"),
    ] {
        let mut v = start(id);
        tool(
            &mut v,
            ManualAction::Feature(report::fields::manual_features(id)[0], Some(true)),
        );
        tool(&mut v, ManualAction::Done);
        act(&mut v, Action::Tab(Tab::Checks));
        let text = v.reflow(760, 360).text();
        assert_eq!(text.matches(name).count(), 1, "{text}");
        assert!(text.contains("№1") && text.contains("Попытка 1"), "{text}");
        assert_eq!(
            v.report().unwrap().checks[0].details.location.as_deref(),
            Some(name)
        );
    }
}

#[test]
fn every_manual_feature_can_be_recorded_changed_and_cleared() {
    for id in [
        CheckId::DisplayColors,
        CheckId::TouchpadGestures,
        CheckId::PointerMotion,
        CheckId::PowerCharge,
        CheckId::PowerWake,
    ] {
        let mut v = start(id);
        tool(&mut v, ManualAction::Feature("invalid", Some(true)));
        assert!(v.report().unwrap().devices.is_empty());
        let features = report::fields::manual_features(id);
        for &name in features {
            for (w, h) in [(760, 360), (888, 422), (960, 590), (1100, 700)] {
                let s = v.reflow(w, h);
                geometry(&s, w, h);
                for value in [true, false] {
                    assert!(
                        s.find(Action::Manual(ManualAction::Feature(name, Some(value))))
                            .is_some(),
                        "{name} {w}"
                    );
                }
            }
            tool(&mut v, ManualAction::Feature(name, Some(false)));
            tool(&mut v, ManualAction::Feature(name, None));
            tool(&mut v, ManualAction::Feature(name, Some(true)));
        }
        tool(&mut v, ManualAction::Done);
        let r = saved(&mut v);
        let c = &r.checks[0];
        assert_eq!(c.status, CheckStatus::Passed);
        assert_eq!(c.details.passed.as_ref().unwrap().len(), features.len());
        assert!(c.details.failed.as_ref().unwrap().is_empty());
        assert_eq!(
            r.devices.len(),
            usize::from(!matches!(id, CheckId::PowerCharge | CheckId::PowerWake))
        );
    }
}

#[test]
fn power_and_display_checks_dont_hide_active_stop() {
    for id in [
        CheckId::PowerCharge,
        CheckId::PowerWake,
        CheckId::DisplayColors,
    ] {
        let mut v = start(id);
        let session = v.session_mut().unwrap();
        let event = support::stress(session);
        session.apply(event).unwrap();
        let scene = v.reflow(760, 360);
        geometry(&scene, 760, 360);
        assert!(
            scene
                .buttons
                .iter()
                .any(|b| b.action == Action::Stop && b.enabled)
        );
        tool(&mut v, ManualAction::Fill(Fill::White));
        assert!(v.fill().is_none());
        if id != CheckId::DisplayColors {
            tool(
                &mut v,
                ManualAction::Feature(report::fields::manual_features(id)[0], Some(true)),
            );
            assert!(v.report().unwrap().checks[0].details.passed.is_none());
        }
        assert_eq!(v.report().unwrap().run.state, RunState::Running);
    }
}

fn add_position(v: &mut ViewState, name: &str) {
    tool(v, ManualAction::Add);
    assert_eq!(v.panel, Some(Panel::Location));
    v.input = name.into();
    act(v, Action::Apply);
}

#[test]
fn two_usb_ports_and_three_functions_survive_export_and_repetition() {
    use CheckId::*;
    use CheckStatus::*;
    let mut v = start(UsbData);
    add_position(&mut v, "   ");
    assert_eq!(v.panel, Some(Panel::Location));
    assert!(v.report().unwrap().devices.is_empty());
    act(&mut v, Action::Back);
    add_position(&mut v, "USB-C слева");
    tool(&mut v, ManualAction::Port(Failed));
    assert_eq!(v.page, Page::Result(0));
    act(&mut v, Action::Repeat);
    tool(&mut v, ManualAction::Port(Passed));
    act(&mut v, Action::All);
    act(&mut v, Action::Check(UsbData));
    add_position(&mut v, "USB-A справа");
    tool(&mut v, ManualAction::Port(Failed));
    for (id, result) in [(UsbPower, Passed), (UsbVideo, Failed)] {
        act(&mut v, Action::All);
        act(&mut v, Action::Check(id));
        let scene = v.reflow(760, 360);
        geometry(&scene, 760, 360);
        assert!(
            scene
                .find(Action::Manual(ManualAction::Select(0)))
                .is_some()
        );
        tool(&mut v, ManualAction::Select(0));
        tool(&mut v, ManualAction::Port(result));
    }
    let r = saved(&mut v);
    assert_eq!(r.devices.len(), 2);
    assert!(
        r.devices
            .iter()
            .all(|d| d.origin == Origin::Manual && d.present.is_none() && d.driver.is_none())
    );
    let left = &r.devices[0].id;
    let right = &r.devices[1].id;
    assert_ne!(left, right);
    assert_eq!(r.checks.len(), 5);
    for (c, (id, device, status, n)) in r.checks.iter().zip([
        (UsbData, left, Failed, 1),
        (UsbData, left, Passed, 2),
        (UsbData, right, Failed, 1),
        (UsbPower, left, Passed, 1),
        (UsbVideo, left, Failed, 1),
    ]) {
        assert_eq!(
            (c.id, c.device.as_ref().unwrap(), c.status, c.attempt),
            (id, device, status, n)
        );
        assert_eq!(
            c.details.location.as_deref(),
            Some(if device == left {
                "USB-C слева"
            } else {
                "USB-A справа"
            })
        );
    }
    assert_eq!(r.checks[0].details.transfer_ok, Some(false));
    assert_eq!(r.checks[3].details.connected, Some(true));
    assert!(r.checks[3].details.transfer_ok.is_none());
}

#[test]
fn pointer_pad_observations_do_not_claim_success() {
    for id in [CheckId::PointerMotion, CheckId::TouchpadGestures] {
        let mut v = start(id);
        let scene = v.reflow(800, 425);
        let area = scene.find(Action::Manual(ManualAction::Pad)).unwrap();
        let pointer = |v: &mut ViewState, event| {
            reduce(v, UiEvent::Pointer(event));
        };
        pointer(&mut v, PointerEvent::Move(area.x + 1, area.y + 1));
        pointer(&mut v, PointerEvent::Button(PointerButton::Left, true));
        pointer(&mut v, PointerEvent::Move(area.x + 33, area.y + 12));
        pointer(&mut v, PointerEvent::Button(PointerButton::Left, false));
        pointer(&mut v, PointerEvent::Wheel(120));
        let shown = v.reflow(800, 425).text();
        assert!(shown.contains("Перетаскивание") && shown.contains("Прокрутка"));
        assert!(v.report().unwrap().checks[0].details.passed.is_none());
        assert!(v.report().unwrap().devices.is_empty());
    }
}

#[test]
fn choosing_detected_position_does_not_invent_new_device() {
    let mut v = start(CheckId::PointerMotion);
    let s = v.session_mut().unwrap();
    let a = s.register_device("mouse", "Мышь").unwrap();
    let b = s.register_device("mouse", "Мышь").unwrap();
    tool(&mut v, ManualAction::Feature("motion", Some(true)));
    assert!(v.report().unwrap().checks[0].details.passed.is_none());
    tool(&mut v, ManualAction::Select(1));
    tool(&mut v, ManualAction::Feature("motion", Some(false)));
    tool(&mut v, ManualAction::Done);
    let r = saved(&mut v);
    assert_eq!(r.devices.len(), 2);
    assert_ne!(a, b);
    assert_eq!(r.checks[0].device.as_ref(), Some(&b));
    assert_eq!(r.checks[0].status, CheckStatus::Failed);
}

#[test]
fn at_a_glance_and_reopened_result_explain_which_key_failed() {
    let mut v = start(CheckId::KeyboardKeys);
    press(&mut v, 0x1e);
    press(&mut v, 0x64);
    press(&mut v, 0x6f);
    cmd(
        &mut v,
        KeyboardAction::Select(KeyMatch::Known("ShiftRight")),
    );
    cmd(&mut v, KeyboardAction::Mark(Mark::Failed));
    cmd(&mut v, KeyboardAction::Finish);
    cmd(&mut v, KeyboardAction::Verdict(CheckStatus::Passed));
    assert_eq!(v.panel, Some(Panel::Verdict));
    cmd(&mut v, KeyboardAction::Verdict(CheckStatus::Failed));
    assert!(v.reflow(1140, 730).text().contains("1 из 104"));
    let file = saved(&mut v);
    let mut v = ViewState::new(LaunchMode::View(None), at(0));
    reduce(
        &mut v,
        UiEvent::Opened(Ok(Opened {
            report: std::sync::Arc::new(file),
            file: None,
        })),
    );
    act(&mut v, Action::Detail(Detail::Check(0)));
    let mut all = String::new();
    for _ in 0..50 {
        let scene = v.reflow(900, 480);
        all += &scene.text();
        if !scene
            .buttons
            .iter()
            .any(|b| b.action == Action::NextPage && b.enabled)
        {
            break;
        }
        act(&mut v, Action::NextPage);
    }
    for text in ["1 из 104", "Правый Shift", "Нет отклика", "A / Ф", "F13"] {
        assert!(all.contains(text), "{all}");
    }
    assert!(!all.contains("0x006F"));
}

#[test]
fn manual_position_is_preserved_in_every_retry_and_visible_in_the_list() {
    for id in [
        CheckId::PointerMotion,
        CheckId::TouchpadGestures,
        CheckId::DisplayColors,
        CheckId::UsbVideo,
    ] {
        let mut v = start(id);
        add_position(&mut v, "Позиция справа");
        for attempt in 1..=2 {
            if attempt == 2 {
                act(&mut v, Action::Repeat);
            }
            if id == CheckId::UsbVideo {
                tool(&mut v, ManualAction::Port(CheckStatus::Passed));
            } else {
                tool(
                    &mut v,
                    ManualAction::Feature(report::fields::manual_features(id)[0], Some(true)),
                );
                tool(&mut v, ManualAction::Done);
            }
            assert_eq!(v.page, Page::Result(attempt - 1));
        }
        let r = saved(&mut v);
        assert!(
            r.collection
                .groups
                .values()
                .all(|s| *s == GroupState::NotRequested)
        );
        assert_eq!(r.devices.len(), 1);
        for c in r.checks {
            assert_eq!(c.device.as_ref(), Some(&r.devices[0].id));
            assert_eq!(c.details.location.as_deref(), Some("Позиция справа"));
        }
        act(&mut v, Action::Tab(Tab::Checks));
        assert_eq!(
            v.reflow(1100, 700).text().matches("Позиция справа").count(),
            2
        );
        act(&mut v, Action::Tab(Tab::Devices));
        assert!(v.reflow(1100, 700).text().contains("мастером"));
    }
}

#[test]
fn saving_to_known_folder_drops_unreleased_key_and_keeps_later_progress() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = start(CheckId::KeyboardKeys);
    act(&mut v, Action::Folder);
    v.input = dir.path().to_string_lossy().into();
    let mut files = Files::default();
    let complete = |v: &mut ViewState, files: &mut Files, jobs: Vec<Effect>| {
        for job in jobs {
            let Effect::File(job) = job else { panic!() };
            assert!(reduce(v, files.execute(job)).is_empty());
            assert!(v.error.is_none(), "{:?}", v.error);
        }
    };
    let folder = act(&mut v, Action::Apply);
    complete(&mut v, &mut files, folder);
    key(&mut v, Down(signal(0x1e)));
    let jobs = act(&mut v, Action::Save);
    complete(&mut v, &mut files, jobs);
    key(&mut v, Up(signal(0x1e)));
    press(&mut v, 0x1c);
    assert_eq!(
        v.report().unwrap().checks[0]
            .details
            .passed
            .as_ref()
            .unwrap(),
        &["Enter"]
    );
    let jobs = reduce(&mut v, UiEvent::Tick(at(10_001)));
    assert!(matches!(
        jobs.as_slice(),
        [Effect::File(FileOp::Checkpoint(..))]
    ));
    complete(&mut v, &mut files, jobs);
    files.finish().unwrap();
}

#[test]
fn all_extra_tiles_fit_in_two_rows_and_unknown_signals_have_a_separate_total() {
    let mut v = start(CheckId::KeyboardKeys);
    for code in [0x64, 0x65, 0xe030, 0xe02e, 0x6f, 0x76, 0x56] {
        press(&mut v, code);
    }
    let s = v.reflow(1152, 734);
    assert_eq!(s.page_number, 0);
    assert!(s.find(Action::NextPage).is_none());
    assert!(s.text().contains("ISO у левого Shift"));
    cmd(&mut v, KeyboardAction::Select(KeyMatch::Known("F13")));
    cmd(&mut v, KeyboardAction::Mark(Mark::Failed));
    cmd(&mut v, KeyboardAction::Finish);
    let shown = v.reflow(890, 425).text();
    assert!(
        shown.contains("известных 5") && shown.contains("неизвестн"),
        "{shown}"
    );
    assert!(shown.contains("Нет отклика 1"), "{shown}");
    assert!(!shown.contains("0x006F"));
    cmd(&mut v, KeyboardAction::Verdict(CheckStatus::Failed));
    let shown = v.reflow(890, 425).text();
    assert!(
        shown.contains("известных 5") && shown.contains("неизвестн"),
        "{shown}"
    );
}

#[test]
fn same_location_visible_on_position_selection_test_and_result() {
    let mut v = start(CheckId::UsbData);
    add_position(&mut v, "USB-C слева у края");
    assert!(v.reflow(760, 360).text().contains("USB-C слева у края"));
    tool(&mut v, ManualAction::Port(CheckStatus::Passed));
    assert!(v.reflow(760, 360).text().contains("USB-C слева у края"));
    act(&mut v, Action::All);
    act(&mut v, Action::Check(CheckId::UsbVideo));
    assert!(v.reflow(760, 360).text().contains("USB-C слева у края"));
    tool(&mut v, ManualAction::Select(0));
    assert!(v.reflow(760, 360).text().contains("USB-C слева у края"));
}

#[test]
fn hiding_an_untested_numpad_position_clears_its_unavailable_actions() {
    let select = KeyboardAction::Select(KeyMatch::Known("NumpadAdd"));
    for mark in [
        None,
        Some(Mark::Skipped),
        Some(Mark::Retry),
        Some(Mark::Excluded),
    ] {
        let mut v = start(CheckId::KeyboardKeys);
        cmd(&mut v, select);
        if let Some(mark) = mark {
            cmd(&mut v, KeyboardAction::Mark(mark));
        }
        cmd(&mut v, KeyboardAction::Layout(Layout::Compact87));
        let scene = v.reflow(860, 430);
        assert!(
            scene
                .find(Action::Keyboard(KeyboardAction::Mark(Mark::Stuck)))
                .is_none()
        );
        assert!(
            v.report().unwrap().checks[0]
                .details
                .extra
                .as_ref()
                .unwrap()
                .is_empty()
        );

        press(&mut v, 0x4e);
        let scene = v.reflow(860, 430);
        let retry = KeyboardAction::Mark(Mark::Retry);
        assert!(keyboard_enabled(&scene, select));
        assert!(keyboard_enabled(&scene, retry));
        let r = saved(&mut v);
        let d = &r.checks[0].details;
        assert!(d.excluded.as_ref().unwrap().is_empty());
        assert_eq!(
            d.extra.as_ref().unwrap(),
            &[ExtraKey {
                id: "NumpadAdd".into(),
                result: if mark == Some(Mark::Excluded) {
                    ExtraKeyResult::Observed
                } else {
                    ExtraKeyResult::Passed
                },
            }]
        );
        if mark == Some(Mark::Excluded) {
            assert!(scene.text().contains("Сигнал") && scene.text().contains("исключена"));
            cmd(&mut v, KeyboardAction::Layout(Layout::Full104));
            let r = saved(&mut v);
            let d = &r.checks[0].details;
            assert_eq!(d.excluded.as_ref().unwrap(), &["NumpadAdd"]);
            assert!(d.extra.as_ref().unwrap().is_empty());
            cmd(&mut v, KeyboardAction::Layout(Layout::Compact87));
            cmd(&mut v, select);
            cmd(&mut v, retry);
            press(&mut v, 0x4e);
            let r = saved(&mut v);
            assert_eq!(
                r.checks[0].details.extra.as_ref().unwrap()[0].result,
                ExtraKeyResult::Passed
            );
        }
    }
}
