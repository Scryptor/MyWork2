mod support;

use pcd::{
    report::{self, SavedRevision},
    ui::*,
    *,
};
use std::{path::PathBuf, sync::Arc};
use support::*;

fn inspect() -> ViewState {
    let mut view = ViewState::new(LaunchMode::Inspect, at(0));
    assert!(matches!(
        reduce(&mut view, UiEvent::Start).as_slice(),
        [Effect::RequestAccess]
    ));
    assert_eq!(view.page, Page::Start);
    assert!(view.report().is_none());
    view
}

fn act(view: &mut ViewState, action: Action) -> Vec<Effect> {
    reduce(view, UiEvent::Action(action))
}

fn full(effects: &[Effect]) {
    assert!(matches!(
        effects,
        [
            Effect::StartInventory,
            Effect::FindWorkshop,
            Effect::SuggestFolder
        ]
    ));
}

#[test]
fn trial_explains_limited_sensors_without_offering_an_impossible_retry() {
    for (w, h) in [(760, 360), (1366, 700)] {
        let mut view = inspect();
        reduce(&mut view, UiEvent::Access(Access::Trial));
        let home = compose(&view, w, h);
        assert!(home.find(Action::RetryAccess).is_none());
        assert!(home.text().contains("Пробная сборка"));
        assert!(home.text().contains("датчик"));
        assert!(act(&mut view, Action::RetryAccess).is_empty());
        assert_eq!(view.access, Access::Trial);
        assert!(act(&mut view, Action::Check(CheckId::StorageRead)).is_empty());
        let disk = compose(&view, w, h);
        assert!(disk.find(Action::RetryAccess).is_none());
        assert!(disk.text().contains("Пробная сборка"));
        assert!(!disk.text().contains("После подключения"));
        assert!(act(&mut view, Action::RetryAccess).is_empty());
        assert!(act(&mut view, Action::Skip).is_empty());
        full(&act(&mut view, Action::Full));
        assert!(compose(&view, w, h).find(Action::RetryAccess).is_none());
    }
}

#[test]
fn declined_uac_preserves_basic_scan() {
    let mut view = inspect();
    assert!(reduce(&mut view, UiEvent::Start).is_empty());
    assert!(act(&mut view, Action::RetryAccess).is_empty());
    assert!(reduce(&mut view, UiEvent::Access(Access::Declined)).is_empty());
    assert_eq!(view.page, Page::Start);
    assert_eq!(view.access, Access::Declined);
    assert!(compose(&view, 760, 360).find(Action::RetryAccess).is_some());
    assert!(view.report().is_none());
    full(&act(&mut view, Action::Full));
    let report = view.report().unwrap();
    assert_eq!(report.stage, Stage::Before);
    assert!(report.order.is_none());
    assert_eq!(report.collection.mode, CollectionMode::Full);
    assert!(
        report
            .collection
            .groups
            .values()
            .all(|state| state.waiting())
    );
    assert_eq!(report.run.mode, RunMode::None);
    assert!(act(&mut view, Action::Full).is_empty());
    assert!(compose(&view, 760, 360).find(Action::RetryAccess).is_some());
    assert!(matches!(
        act(&mut view, Action::RetryAccess).as_slice(),
        [Effect::RequestAccess]
    ));
    assert!(act(&mut view, Action::RetryAccess).is_empty());
    assert!(reduce(&mut view, UiEvent::Access(Access::Untrusted)).is_empty());
    assert_eq!(view.access, Access::Untrusted);
    assert!(act(&mut view, Action::Refresh).is_empty());
    assert!(reduce(&mut view, UiEvent::Tick(at(15_000))).is_empty());
    assert_eq!(view.report().unwrap().collection.auto_at_ms, Some(15_000));
}

fn opened() -> Opened {
    let mut session = Session::start(ID, at(0), CollectionMode::Full);
    let start = stress(&mut session);
    session.apply(start).unwrap();
    let report = session.snapshot(at(100));
    let file = SavedRevision {
        key: Baseline {
            report_id: ID,
            revision: report.revision,
        },
        path: PathBuf::from("Проверка экрана.mwdiag"),
        sha256: [0; 32],
    };
    Opened {
        report,
        file: Some(file),
    }
}

#[test]
fn view_only_has_no_side_effects() {
    assert_eq!(
        LaunchMode::parse([] as [&str; 0]).unwrap(),
        LaunchMode::Inspect
    );
    assert_eq!(
        LaunchMode::parse(["--view"]).unwrap(),
        LaunchMode::View(None)
    );
    let path = "Сервис 1/сводка.mwdiag";
    let mode = LaunchMode::parse(["--view", path]).unwrap();
    assert_eq!(mode, LaunchMode::View(Some(path.into())));
    assert!(LaunchMode::parse(["--view", "a", "b"]).is_err());
    assert!(LaunchMode::parse(["--unknown"]).is_err());
    let mut view = ViewState::new(mode, at(0));
    assert!(
        matches!(reduce(&mut view, UiEvent::Start).as_slice(), [Effect::File(FileOp::Read(p))] if p == &PathBuf::from(path))
    );
    assert!(reduce(&mut view, UiEvent::Opened(Ok(opened()))).is_empty());
    assert_eq!(view.page, Page::Summary(Tab::Overview));
    for action in [
        Action::Full,
        Action::Refresh,
        Action::Check(CheckId::KeyboardKeys),
        Action::RetryAccess,
        Action::Stop,
        Action::Finish,
    ] {
        assert!(act(&mut view, action).is_empty());
    }
    assert!(reduce(&mut view, UiEvent::Tick(at(60_000))).is_empty());
    assert_eq!(view.report().unwrap().run.state, RunState::Running);
    assert!(view.session().is_none());
    assert!(reduce(&mut view, UiEvent::Opened(Err("Нужна версия 2".into()))).is_empty());
    assert_eq!(view.report().unwrap().report_id, ID);
    assert_eq!(view.error.as_deref(), Some("Нужна версия 2"));
    assert!(act(&mut view, Action::Send).is_empty());
    assert_eq!(view.panel, Some(Panel::Send));
    let mut picker = ViewState::new(LaunchMode::View(None), at(0));
    assert!(matches!(
        reduce(&mut picker, UiEvent::Start).as_slice(),
        [Effect::Choose(Picker::Open)]
    ));
    assert!(reduce(&mut picker, UiEvent::Start).is_empty());
    assert!(act(&mut picker, Action::Full).is_empty());
}

#[test]
fn keyboard_starts_without_probes() {
    for access in [
        Access::Ready,
        Access::Trial,
        Access::Declined,
        Access::Untrusted,
        Access::Requesting,
    ] {
        let mut view = inspect();
        if access != Access::Requesting {
            assert!(reduce(&mut view, UiEvent::Access(access)).is_empty());
        }
        let keyboard = CheckId::KeyboardKeys;
        assert!(act(&mut view, Action::Check(keyboard)).is_empty());
        assert_eq!(view.page, Page::Test(keyboard));
        assert!(view.test_owns_keys());
        assert!(view.panel.is_none());
        let report = view.report().unwrap();
        let id = report.report_id;
        assert_eq!(report.stage, Stage::Standalone);
        assert_eq!(report.collection.mode, CollectionMode::Selected);
        assert!(
            report
                .collection
                .groups
                .values()
                .all(|state| *state == GroupState::NotRequested)
        );
        assert_eq!(report.checks[0].status, CheckStatus::Running);
        assert!(
            report.devices.is_empty() && report.inventory.is_empty() && report.samples.is_empty()
        );
        assert!(act(&mut view, Action::Skip).is_empty());
        assert_eq!(view.page, Page::Result(0));
        assert!(!view.test_owns_keys());
        let scene = compose(&view, 890, 422);
        for action in [
            Action::Repeat,
            Action::All,
            Action::Full,
            Action::Save,
            Action::Send,
            Action::Finish,
        ] {
            assert!(scene.find(action).is_some(), "{action:?}");
        }
        act(&mut view, Action::Repeat);
        assert_eq!(view.page, Page::Test(keyboard));
        act(&mut view, Action::Skip);
        act(&mut view, Action::All);
        assert_eq!(view.page, Page::All);
        let snap = view.session_mut().unwrap().snapshot(at(50));
        assert_eq!(snap.checks[1].attempt, 2);
        assert_eq!(
            report::decode(std::io::Cursor::new(report::encode(&snap).unwrap())).unwrap(),
            *snap
        );
        reduce(&mut view, UiEvent::Tick(at(60)));
        full(&act(&mut view, Action::Full));
        let report = view.report().unwrap();
        assert_eq!(report.report_id, id);
        assert_eq!(report.checks.len(), 2);
        assert_eq!(report.stage, Stage::Standalone);
        assert_eq!(report.revision, 1);
        assert_eq!(report.collection.mode, CollectionMode::Full);
        assert!(act(&mut view, Action::Full).is_empty());
    }
}

#[test]
fn stage_barcode_and_notes_have_no_partial_commit() {
    let mut view = inspect();
    act(&mut view, Action::Full);
    act(&mut view, Action::Settings);
    act(&mut view, Action::Stage(Stage::After));
    view.input = "0010".into();
    act(&mut view, Action::Apply);
    assert!(view.error.is_some());
    assert_eq!(view.report().unwrap().stage, Stage::Before);
    act(&mut view, Action::Barcode(true));
    view.input = "0010\r\n".into();
    act(&mut view, Action::Apply);
    assert_eq!(view.report().unwrap().stage, Stage::After);
    assert_eq!(
        view.report().unwrap().order,
        Some(Order::Barcode("0010".into()))
    );
    act(&mut view, Action::Note);
    view.input = "я".repeat(2001);
    act(&mut view, Action::Apply);
    assert_eq!(view.panel, Some(Panel::Note));
    assert!(view.report().unwrap().note.is_empty());
    view.input = "Проверить вентилятор".into();
    act(&mut view, Action::Apply);
    assert_eq!(view.report().unwrap().note, view.input);
}

#[test]
fn small_window_keeps_controls_visible() {
    for (width, height, dpi) in [
        (1348, 682, 96),
        (1330, 632, 144),
        (1152, 560, 144),
        (760, 360, 96),
    ] {
        let (w, h) = (width * 96 / dpi, height * 96 / dpi);
        let mut view = inspect();
        reduce(&mut view, UiEvent::Access(Access::Untrusted));
        let home = compose(&view, w, h);
        let keyboard = Action::Check(CheckId::KeyboardKeys);
        for action in [
            Action::Full,
            Action::Open,
            Action::RetryAccess,
            keyboard,
            Action::All,
        ] {
            let item = home.find(action).unwrap();
            assert!(item.inside(w, h));
            assert_eq!(home.hit(item.x + 1, item.y + 1), Some(action));
        }
        act(&mut view, keyboard);
        for action in [
            Action::Skip,
            Action::Full,
            Action::Settings,
            Action::Back,
            Action::Folder,
            Action::Back,
            Action::Send,
            Action::Back,
            Action::Finish,
        ] {
            let scene = compose(&view, w, h);
            for fixed in [Action::Save, Action::Send, Action::Stop] {
                assert!(
                    scene.find(fixed).is_some_and(|r| r.inside(w, h)),
                    "{fixed:?} in {:?} at {w}×{h}",
                    view.page
                );
            }
            for (i, button) in scene.buttons.iter().enumerate() {
                assert!(
                    button.bounds.inside(w, h),
                    "{button:?} in {:?} at {w}×{h}",
                    view.page
                );
                for other in &scene.buttons[..i] {
                    assert!(
                        !button.bounds.overlaps(other.bounds),
                        "{button:?} {other:?}"
                    );
                }
            }
            act(&mut view, action);
        }
    }
}

#[test]
fn large_inventory_has_fast_navigation_and_reason_for_each_node() {
    let mut file = opened();
    let report = Arc::make_mut(&mut file.report);
    for index in 1..MAX_DEVICES {
        let mut device = report.devices[0].clone();
        device.id = serde_json::from_str(&format!("\"d{index}\"")).unwrap();
        device.name = "Модуль".repeat(42);
        if index + 1 == MAX_DEVICES {
            device.problem_code = Some(28);
        }
        report.devices.push(device);
    }
    let mut view = ViewState::new(LaunchMode::View(None), at(0));
    reduce(&mut view, UiEvent::Opened(Ok(file)));
    let scene = compose(&view, 880, 425);
    assert!(scene.text().contains("Нет драйвера"));
    assert!(scene.text().contains("28"));
    act(&mut view, Action::Tab(Tab::Devices));
    let scene = compose(&view, 880, 425);
    assert!(scene.text().contains("2048"));
    assert!(scene.find(Action::LastPage).is_some());
    act(&mut view, Action::LastPage);
    let end = compose(&view, 880, 425);
    assert!(end.find(Action::Detail(Detail::Device(2047))).is_some());
    act(&mut view, Action::Detail(Detail::Device(2047)));
    let details = compose(&view, 880, 425);
    assert!(details.text().contains("Модуль"));
    assert!(details.find(Action::Back).is_some());
}

fn disk(view: &mut ViewState, worker: &mut Files, effects: Vec<Effect>) {
    let mut effects: std::collections::VecDeque<_> = effects.into();
    while let Some(effect) = effects.pop_front() {
        let Effect::File(job) = effect else {
            panic!("Ожидалась только работа с файлом")
        };
        let response = worker.execute(job);
        effects.extend(reduce(view, response));
    }
}

fn save_to(view: &mut ViewState, path: &std::path::Path) -> Vec<Effect> {
    act(view, Action::Folder);
    view.input = path.to_string_lossy().into();
    act(view, Action::Apply)
}

#[test]
fn failed_write_requires_explicit_retry_and_close_waits_for_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let wrong = dir.path().join("не папка");
    std::fs::write(&wrong, b"demo").unwrap();
    let mut files = Files::default();
    let mut view = inspect();
    act(&mut view, Action::Check(CheckId::KeyboardKeys));
    act(&mut view, Action::Skip);
    act(&mut view, Action::Save);
    assert_eq!(view.panel, Some(Panel::Folder));
    let jobs = save_to(&mut view, &wrong);
    assert!(view.saving());
    assert!(act(&mut view, Action::Close).is_empty());
    assert_eq!(view.panel, Some(Panel::Close));
    disk(&mut view, &mut files, jobs);
    assert!(view.saved().is_none() && view.error.is_some());
    assert!(!view.saving());
    act(&mut view, Action::Back);
    let jobs = save_to(&mut view, dir.path());
    disk(&mut view, &mut files, jobs);
    let exported = view.saved().unwrap().clone();
    assert_eq!(
        exported.read_report().unwrap().checks[0].status,
        CheckStatus::Skipped
    );
    let jobs = act(&mut view, Action::Finish);
    assert!(view.saving());
    disk(&mut view, &mut files, jobs);
    assert_eq!(
        view.saved().unwrap().read_report().unwrap().state,
        State::Completed
    );
    assert_eq!(exported.read_report().unwrap().state, State::Running);
    assert!(act(&mut view, Action::Cleanup).is_empty());
    assert_eq!(view.panel, Some(Panel::Cleanup));
    let jobs = act(&mut view, Action::Apply);
    disk(&mut view, &mut files, jobs);
    assert!(view.error.is_none(), "{:?}", view.error);
    assert!(exported.read_verified().is_ok());
    assert!(
        report::recover(dir.path())
            .unwrap()
            .iter()
            .all(|r| r.working.is_none())
    );
}

#[test]
fn refresh_never_repeats_auto_snapshot_and_close_without_folder_is_explicit() {
    let dir = tempfile::tempdir().unwrap();
    let mut files = Files::default();
    let mut view = inspect();
    act(&mut view, Action::Full);
    let jobs = save_to(&mut view, dir.path());
    disk(&mut view, &mut files, jobs);
    assert_eq!(view.saved().unwrap().key.revision, 1);
    let jobs = reduce(&mut view, UiEvent::Tick(at(15_000)));
    disk(&mut view, &mut files, jobs);
    assert_eq!(view.saved().unwrap().key.revision, 2);
    act(&mut view, Action::Refresh);
    let jobs = reduce(&mut view, UiEvent::Tick(at(30_000)));
    disk(&mut view, &mut files, jobs);
    assert_eq!(view.saved().unwrap().key.revision, 2);
    let mut next = inspect();
    act(&mut next, Action::Check(CheckId::KeyboardKeys));
    assert!(act(&mut next, Action::Close).is_empty());
    assert_eq!(next.panel, Some(Panel::Close));
    act(&mut next, Action::Back);
    assert!(next.test_owns_keys());
    act(&mut next, Action::Finish);
    assert_eq!(next.panel, Some(Panel::Finished));
    assert!(matches!(
        act(&mut next, Action::Discard).as_slice(),
        [Effect::Exit]
    ));
}

#[test]
fn working_copy_reopens_without_probes_and_file_copies_keep_original_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    let mut view = inspect();
    let mut files = Files::default();
    act(&mut view, Action::Check(CheckId::KeyboardKeys));
    let start = stress(view.session_mut().unwrap());
    view.session_mut().unwrap().apply(start).unwrap();
    let jobs = save_to(&mut view, dir.path());
    disk(&mut view, &mut files, jobs);
    let original = view.saved().unwrap().clone();
    let mut restored = inspect();
    act(&mut restored, Action::Recover);
    restored.input = dir.path().to_string_lossy().into();
    let jobs = act(&mut restored, Action::Apply);
    disk(&mut restored, &mut files, jobs);
    assert_eq!(restored.page, Page::Recovery);
    assert!(act(&mut restored, Action::Restore(0)).is_empty());
    let report = restored.report().unwrap();
    assert_eq!(report.run.state, RunState::Interrupted);
    assert_eq!(report.state, State::Interrupted);
    assert!(restored.session().is_none());
    let mut file = ViewState::new(LaunchMode::View(Some(original.path.clone())), at(0));
    let jobs = reduce(&mut file, UiEvent::Start);
    disk(&mut file, &mut files, jobs);
    let jobs = save_to(&mut file, target.path());
    disk(&mut file, &mut files, jobs);
    let copied = file.saved().unwrap();
    assert_ne!(copied.path, original.path);
    assert_eq!(
        copied.read_verified().unwrap(),
        original.read_verified().unwrap()
    );
}

#[test]
fn replacing_a_report_never_abandons_an_outstanding_write() {
    let mut view = ViewState::new(LaunchMode::View(Some("Оригинал.mwdiag".into())), at(0));
    reduce(&mut view, UiEvent::Start);
    reduce(&mut view, UiEvent::Opened(Ok(opened())));
    let target = tempfile::tempdir().unwrap();
    let jobs = save_to(&mut view, target.path());
    assert!(view.saving());
    assert!(act(&mut view, Action::Open).is_empty());
    assert!(view.panel.is_none());
    let mut files = Files::default();
    disk(&mut view, &mut files, jobs);
    act(&mut view, Action::Open);
    let load = reduce(
        &mut view,
        UiEvent::Chosen(Picker::Open, Some("Другой.mwdiag".into())),
    );
    assert!(matches!(load.as_slice(), [Effect::File(FileOp::Read(_))]));
    for action in [
        Action::Save,
        Action::Open,
        Action::Folder,
        Action::New,
        Action::Send,
        Action::Recover,
    ] {
        assert!(act(&mut view, action).is_empty());
        assert!(view.panel.is_none(), "{action:?}");
    }
    assert!(!view.saving());
}

#[test]
fn previous_from_end_and_back_after_resize_keep_the_selected_page() {
    let mut file = opened();
    let report = Arc::make_mut(&mut file.report);
    for index in 1..210 {
        let mut d = report.devices[0].clone();
        d.id = serde_json::from_str(&format!("\"d{index}\"")).unwrap();
        report.devices.push(d);
    }
    let mut view = ViewState::new(LaunchMode::View(None), at(0));
    reduce(&mut view, UiEvent::Opened(Ok(file)));
    act(&mut view, Action::Tab(Tab::Devices));
    act(&mut view, Action::LastPage);
    let end = compose(&view, 880, 420);
    act(&mut view, Action::PreviousPage);
    let before = compose(&view, 880, 420);
    assert_eq!(before.page_number + 1, end.page_number);
    act(&mut view, Action::NextPage);
    act(&mut view, Action::Detail(Detail::Device(209)));
    act(&mut view, Action::Back);
    let resized = compose(&view, 1200, 710);
    assert!(resized.find(Action::Detail(Detail::Device(209))).is_some());
}

#[test]
fn previous_failure_remains_visible_after_skipped_retry() {
    let mut view = inspect();
    act(&mut view, Action::Full);
    let session = view.session_mut().unwrap();
    let id = session.register_device("camera", "Пробная камера").unwrap();
    for state in [CheckStatus::Failed, CheckStatus::Skipped] {
        session
            .apply(check(CheckId::CameraPreview, Some(&id), state))
            .unwrap();
    }
    assert!(compose(&view, 940, 530).text().contains("Не работает"));
}

#[test]
fn reflow_normalizes_page_before_the_next_input() {
    let mut file = opened();
    let report = Arc::make_mut(&mut file.report);
    for index in 1..26 {
        let mut d = report.devices[0].clone();
        d.id = serde_json::from_str(&format!("\"d{index}\"")).unwrap();
        report.devices.push(d);
    }
    let mut view = ViewState::new(LaunchMode::View(None), at(0));
    reduce(&mut view, UiEvent::Opened(Ok(file)));
    act(&mut view, Action::Tab(Tab::Devices));
    for _ in 0..10 {
        act(&mut view, Action::NextPage);
    }
    let wide = view.reflow(1880, 980);
    assert_eq!(view.page_number, wide.page_number);
    act(&mut view, Action::PreviousPage);
    assert_eq!(view.reflow(1880, 980).page_number + 1, wide.page_number);
}

#[test]
fn failure_shows_the_utc_time_of_the_last_confirmed_export() {
    let dir = tempfile::tempdir().unwrap();
    let mut files = Files::default();
    let mut view = inspect();
    act(&mut view, Action::Check(CheckId::KeyboardKeys));
    let jobs = save_to(&mut view, dir.path());
    reduce(&mut view, UiEvent::Tick(at(4_000)));
    disk(&mut view, &mut files, jobs);
    let when = at(4_000).utc.format("%H:%M:%S UTC").to_string();
    let original = view.saved().unwrap().clone();
    reduce(&mut view, UiEvent::Tick(at(7_000)));
    let blocked = dir.path().join("носитель");
    std::fs::write(&blocked, b"denied").unwrap();
    let jobs = save_to(&mut view, &blocked);
    disk(&mut view, &mut files, jobs);
    let scene = compose(&view, 880, 420);
    assert!(
        scene.text().contains(&format!("Предыдущая копия {when}")),
        "{}",
        scene.text()
    );
    assert!(view.error.is_some());
    assert_eq!(view.saved(), Some(&original));
}

#[test]
fn notes_are_one_line_only_on_screen_and_survive_a_direct_save() {
    let text = "Разъём слева\r\nПроверить ещё раз.\r\n";
    let mut view = inspect();
    act(&mut view, Action::Check(CheckId::KeyboardKeys));
    act(&mut view, Action::CheckNote);
    view.input = text.into();
    act(&mut view, Action::Apply);
    act(&mut view, Action::Skip);
    assert_eq!(view.report().unwrap().checks[0].note, text);
    let rendered = compose(&view, 880, 420).text();
    assert!(
        rendered
            .lines()
            .any(|line| line.contains("Разъём слева") && line.contains("ещё раз"))
    );
    assert!(!rendered.contains('\r'));
    act(&mut view, Action::Note);
    view.input = text.into();
    act(&mut view, Action::Save);
    assert_eq!(view.report().unwrap().note, text);
    assert_eq!(view.panel, Some(Panel::Folder));
    let dir = tempfile::tempdir().unwrap();
    view.input = dir.path().to_string_lossy().into();
    let jobs = act(&mut view, Action::Save);
    let mut files = Files::default();
    disk(&mut view, &mut files, jobs);
    assert_eq!(view.saved().unwrap().read_report().unwrap().note, text);
}

#[test]
fn order_validation_cannot_be_bypassed_by_the_footer() {
    let mut view = inspect();
    act(&mut view, Action::Full);
    act(&mut view, Action::Settings);
    view.input = "00".into();
    for action in [Action::Save, Action::Send, Action::Finish] {
        assert!(act(&mut view, action).is_empty());
        assert_eq!(view.panel, Some(Panel::Settings));
        assert!(view.error.is_some());
        assert_eq!(view.report().unwrap().state, State::Running);
    }
    act(&mut view, Action::Back);
    act(&mut view, Action::Finish);
    assert_eq!(view.report().unwrap().state, State::Completed);
}

#[test]
fn reminders_do_not_interpret_old_gpu_capabilities_as_fresh() {
    let mut file = opened();
    let r = Arc::make_mut(&mut file.report);
    r.inventory.push(InventoryEntry {
        scope: "system".into(),
        key: "gpu_temperature_available".into(),
        unit: None,
        value: Some(Scalar::Flag(true)),
        source: "demo".into(),
        reason: None,
    });
    let mut view = ViewState::new(LaunchMode::View(None), at(0));
    reduce(&mut view, UiEvent::Opened(Ok(file)));
    act(&mut view, Action::Tab(Tab::System));
    let text = compose(&view, 1100, 675).text();
    assert!(
        text.contains("Идёт опрос") || text.contains("Нет свежих данных"),
        "{text}"
    );
    assert!(!text.lines().any(|line| line == "Да"));
}

#[test]
fn nvme_usage_is_an_estimate_and_maximum_has_a_special_meaning() {
    let mut file = opened();
    let r = Arc::make_mut(&mut file.report);
    for (key, n, unit) in [
        ("wear_percent", 255, "percent"),
        ("bytes_written", 512000, "bytes"),
    ] {
        r.inventory.push(InventoryEntry {
            scope: r.devices[0].id.as_str().into(),
            key: key.into(),
            source: "nvme".into(),
            value: Some(Scalar::Unsigned(n)),
            reason: None,
            unit: Some(unit.into()),
        });
    }
    let mut view = ViewState::new(LaunchMode::View(None), at(0));
    reduce(&mut view, UiEvent::Opened(Ok(file)));
    act(&mut view, Action::Tab(Tab::System));
    let text = compose(&view, 1100, 675).text();
    assert!(text.contains("Больше 254 %"));
    assert!(text.contains("До 512000 байт"));
    assert!(!text.contains("Не работает"));
}

#[test]
fn active_attempt_keeps_the_device_and_identity_during_background_results() {
    let mut view = inspect();
    act(&mut view, Action::Full);
    let session = view.session_mut().unwrap();
    let first = session.register_device("camera", "Пробная камера").unwrap();
    let selected = session.register_device("camera", "Пробная камера").unwrap();
    act(&mut view, Action::Detail(Detail::Device(1)));
    act(&mut view, Action::Check(CheckId::CameraPreview));
    view.session_mut()
        .unwrap()
        .apply(check(
            CheckId::CameraPreview,
            Some(&first),
            CheckStatus::Denied,
        ))
        .unwrap();
    act(&mut view, Action::Skip);
    assert_eq!(view.page, Page::Result(0));
    let report = view.report().unwrap();
    assert_eq!(report.checks[0].device, Some(selected.clone()));
    assert_eq!(report.checks[0].status, CheckStatus::Skipped);
    assert_eq!(report.checks[1].device, Some(first));
    assert_eq!(report.checks[1].status, CheckStatus::Denied);
    act(&mut view, Action::Repeat);
    let report = view.report().unwrap();
    assert_eq!(report.checks[2].device, Some(selected));
    assert_eq!(report.checks[2].attempt, 2);
}

#[test]
fn slow_exports_leave_room_for_the_automatic_and_final_snapshot() {
    let mut view = inspect();
    let dir = tempfile::tempdir().unwrap();
    let mut files = Files::default();
    act(&mut view, Action::Full);
    let jobs = save_to(&mut view, dir.path());
    disk(&mut view, &mut files, jobs);
    let mut backlog = vec![];
    for i in 0..10 {
        act(&mut view, Action::Note);
        view.input = format!("Осмотр {i}");
        backlog.extend(act(&mut view, Action::Save));
    }
    assert!(view.error.is_some());
    backlog.extend(reduce(&mut view, UiEvent::Tick(at(15_000))));
    let auto = view.report().unwrap().revision;
    backlog.extend(act(&mut view, Action::Finish));
    let finished = view.report().unwrap().revision;
    disk(&mut view, &mut files, backlog);
    let revisions: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|file| {
            SavedRevision::open(&file.ok()?.path())
                .ok()
                .map(|f| f.key.revision)
        })
        .collect();
    assert!(revisions.contains(&auto), "{revisions:?}");
    assert!(revisions.contains(&finished));
    assert!(view.saved().is_some_and(|s| s.key.revision == finished));
}

#[test]
fn ending_an_active_inspection_requires_an_explicit_stop() {
    let mut view = inspect();
    act(&mut view, Action::Full);
    let session = view.session_mut().unwrap();
    let start = stress(session);
    session.apply(start).unwrap();
    assert!(act(&mut view, Action::Finish).is_empty());
    assert_eq!(view.report().unwrap().run.state, RunState::Running);
    assert_eq!(view.report().unwrap().state, State::Running);
    let scene = compose(&view, 760, 360);
    assert!(scene.find(Action::Apply).is_some());
    act(&mut view, Action::Back);
    act(&mut view, Action::Folder);
    assert!(
        compose(&view, 760, 360)
            .buttons
            .iter()
            .any(|b| b.action == Action::Stop && b.enabled)
    );
    act(&mut view, Action::Send);
    assert!(matches!(
        act(&mut view, Action::Stop).as_slice(),
        [Effect::StopRun]
    ));
    assert_eq!(view.report().unwrap().state, State::Running);
    act(&mut view, Action::Finish);
    let report = view.report().unwrap();
    assert_eq!(report.state, State::Completed);
    assert_eq!(report.run.stop_reason, Some(StopReason::Manual));
}

#[test]
fn closing_from_a_note_keeps_the_text_if_the_operator_returns() {
    let mut view = inspect();
    act(&mut view, Action::Check(CheckId::KeyboardKeys));
    act(&mut view, Action::CheckNote);
    view.input = "Проверить правый Shift".into();
    act(&mut view, Action::Close);
    act(&mut view, Action::Back);
    assert_eq!(view.report().unwrap().checks[0].note, view.input);
}

#[test]
fn interrupted_save_and_close_waits_for_the_actual_export() {
    let mut view = inspect();
    let dir = tempfile::tempdir().unwrap();
    let mut files = Files::default();
    act(&mut view, Action::Check(CheckId::KeyboardKeys));
    act(&mut view, Action::Close);
    act(&mut view, Action::Suspend);
    assert_eq!(view.panel, Some(Panel::Folder));
    view.input = dir.path().to_string_lossy().into();
    let mut jobs = act(&mut view, Action::Apply);
    assert!(view.saving());
    assert_eq!(jobs.len(), 1);
    let Effect::File(job) = jobs.pop().unwrap() else {
        panic!("Ожидалась запись перед закрытием");
    };
    let reply = files.execute(job);
    assert!(matches!(
        reduce(&mut view, reply).as_slice(),
        [Effect::Exit]
    ));
    let saved = view.saved().unwrap().read_report().unwrap();
    assert_eq!(saved.state, State::Interrupted);
    assert_eq!(saved.stop_reason, Some(InterruptReason::Manual));
}

#[test]
fn finishing_the_active_attempt_from_a_worker_shows_its_result() {
    let mut view = inspect();
    act(&mut view, Action::Check(CheckId::CameraPreview));
    view.session_mut()
        .unwrap()
        .apply(Event::UpdateCheck {
            id: CheckId::CameraPreview,
            device: None,
            attempt: 1,
            outcome: Outcome {
                status: CheckStatus::Interrupted,
                details: CheckDetails::default(),
                note: "Устройство отключено".into(),
            },
        })
        .unwrap();
    reduce(&mut view, UiEvent::Tick(at(500)));
    assert_eq!(view.page, Page::Result(0));
    assert!(
        compose(&view, 760, 360)
            .text()
            .contains("Устройство отключено")
    );
}

#[test]
fn stop_confirmation_saves_a_completed_session() {
    let mut view = inspect();
    act(&mut view, Action::Full);
    let session = view.session_mut().unwrap();
    let start = stress(session);
    session.apply(start).unwrap();
    act(&mut view, Action::Finish);
    assert!(matches!(
        act(&mut view, Action::Apply).as_slice(),
        [Effect::StopRun]
    ));
    assert_eq!(view.panel, Some(Panel::Finished));
    assert_eq!(view.report().unwrap().state, State::Completed);
}

#[test]
fn bluetooth_driver_does_not_confirm_or_overrule_connection_checks() {
    let mut session = Session::start(ID, at(0), CollectionMode::Full);
    let id = session
        .register_device("bluetooth", "Пробный адаптер")
        .unwrap();
    for (status, expected) in [
        (None, "Драйвер установлен · соединение не проверено"),
        (Some(CheckStatus::Passed), "Соединение подтверждено"),
        (Some(CheckStatus::Failed), "Проверка соединения не пройдена"),
    ] {
        if let Some(status) = status {
            session
                .apply(check(CheckId::BluetoothConnection, Some(&id), status))
                .unwrap();
        }
        let mut file = opened();
        file.report = session.snapshot(at(100));
        Arc::make_mut(&mut file.report).devices[0].driver = Some(Driver {
            provider: None,
            version: None,
            date: None,
            inf: None,
            signature: Signature::Unknown,
            signer: None,
            installed_at: None,
            basic_display: None,
        });
        let mut view = ViewState::new(LaunchMode::View(None), at(0));
        reduce(&mut view, UiEvent::Opened(Ok(file)));
        act(&mut view, Action::Tab(Tab::Devices));
        let scene = compose(&view, 1320, 640);
        assert!(scene.text().contains(expected), "{}", scene.text());
    }
}

#[test]
fn failure_details_include_the_time_and_note() {
    let mut view = inspect();
    act(&mut view, Action::Full);
    reduce(&mut view, UiEvent::Tick(at(2000)));
    let session = view.session_mut().unwrap();
    let mut failed = check(CheckId::CameraPreview, None, CheckStatus::Failed);
    if let Event::RecordCheck { outcome, .. } = &mut failed {
        outcome.note = "Изображение прерывается".into();
    }
    session.apply(failed).unwrap();
    act(&mut view, Action::Detail(Detail::Check(0)));
    let text = compose(&view, 1180, 670).text();
    assert!(text.contains("Мастер"));
    assert!(text.contains("Изображение прерывается"));
    assert!(
        text.contains(&at(2000).utc.format("%d.%m.%Y %H:%M:%S UTC").to_string()),
        "{text}"
    );
}

fn system_properties(view: &mut ViewState, fields: &[(&str, &str)]) {
    let session = view.session_mut().unwrap();
    if session.poll(Group::System).is_none() {
        session.apply(Event::Refresh(Group::System)).unwrap();
    }
    let mut result = inventory::ProbeResult::empty(Group::System, GroupState::Complete);
    for &(key, value) in fields {
        result.system_field(key, "wmi", inventory::text(value));
    }
    session
        .merge_probe(session.poll(Group::System).unwrap(), result, |_| {})
        .unwrap();
}

#[test]
fn opened_property_follows_its_key_when_an_inventory_reply_reorders_the_rows() {
    for (index, wanted, other) in [(0, "Unit-01-X", "Demo-44-X"), (1, "Demo-44-X", "Unit-01-X")] {
        let mut view = inspect();
        act(&mut view, Action::Full);
        system_properties(&mut view, &[("model", "Unit-01"), ("serial", "Demo-44")]);
        act(&mut view, Action::Tab(Tab::System));
        act(&mut view, Action::Detail(Detail::Info(index)));
        reduce(&mut view, UiEvent::Tick(at(15_000)));
        system_properties(
            &mut view,
            &[("serial", "Demo-44-X"), ("model", "Unit-01-X")],
        );
        reduce(&mut view, UiEvent::Tick(at(15_001)));
        let scene = view.reflow(860, 410);
        assert!(scene.text().contains(wanted), "{}", scene.text());
        assert!(!scene.text().contains(other));
        assert!(scene.find(Action::Back).is_some());
        act(&mut view, Action::Back);
        assert_eq!(view.page, Page::Summary(Tab::System));
    }
}

#[test]
fn disappearing_property_still_offers_a_way_back_to_the_list() {
    let mut view = inspect();
    act(&mut view, Action::Full);
    let session = view.session_mut().unwrap();
    let mut result = inventory::ProbeResult::empty(Group::Sensors, GroupState::Complete);
    result.gpu_temperatures(vec![(
        telemetry::Adapter {
            luid: 180,
            vendor_id: 0x1234,
            device_id: 0x5999,
            subsystem_id: None,
            location: None,
        },
        Ok(()),
    )]);
    session
        .merge_probe(session.poll(Group::Sensors).unwrap(), result, |_| {})
        .unwrap();
    let index = session
        .view()
        .inventory
        .iter()
        .position(|e| e.key == "gpu_temperature_available")
        .unwrap();
    act(&mut view, Action::Tab(Tab::System));
    act(&mut view, Action::Detail(Detail::Info(index)));
    view.session_mut()
        .unwrap()
        .disconnect_instances([DeviceKey::new("pci-demo")], |_| {})
        .unwrap();
    assert!(view.report().unwrap().inventory.is_empty());
    let scene = view.reflow(760, 360);
    assert!(scene.find(Action::Back).is_some(), "{}", scene.text());
    assert!(scene.text().contains("недоступно"));
    act(&mut view, Action::Back);
    assert_eq!(view.page, Page::Summary(Tab::System));
}

fn two_cameras() -> ViewState {
    let mut view = inspect();
    act(&mut view, Action::Full);
    let session = view.session_mut().unwrap();
    for (key, place, status) in [
        ("cam-left", "Слева", CheckStatus::Failed),
        ("cam-right", "Справа", CheckStatus::Passed),
    ] {
        let mut camera = FoundDevice::new(key, "camera", "Общая модель");
        camera.device.location = Some(place.into());
        camera.set("class", "setupapi", inventory::text("Camera"));
        let id = session.register_instance(camera).unwrap();
        session
            .apply(check(CheckId::CameraPreview, Some(&id), status))
            .unwrap();
    }
    reduce(&mut view, UiEvent::Tick(at(15_000)));
    view
}

#[test]
fn two_cameras_keep_their_device_number_and_location_in_the_list_and_in_details() {
    let mut view = two_cameras();
    let snapshot = view.session_mut().unwrap().snapshot(at(16_000));
    let mut reader = ViewState::new(LaunchMode::View(None), at(0));
    reduce(
        &mut reader,
        UiEvent::Opened(Ok(Opened {
            report: snapshot,
            file: None,
        })),
    );
    for v in [&mut view, &mut reader] {
        for tab in [Tab::Overview, Tab::Checks] {
            act(v, Action::Tab(tab));
            let scene = v.reflow(1490, 1080);
            let text = scene.text();
            for (index, number, location, result) in [
                (0, "№1", "Слева", "Не работает"),
                (1, "№2", "Справа", "Работает"),
            ] {
                let mut lines = text.lines();
                assert!(
                    lines.any(|l| l.contains("Камера")
                        && l.contains(number)
                        && l.contains(location)),
                    "{text}"
                );
                assert_eq!(lines.next(), Some(result));
                act(v, Action::Detail(Detail::Check(index)));
                let card = v.reflow(1100, 695).text();
                for expected in [number, location, result, "Общая модель"] {
                    assert!(card.contains(expected), "{card}");
                }
                act(v, Action::Back);
            }
        }
        for tab in [Tab::Devices, Tab::System] {
            act(v, Action::Tab(tab));
            let list = v.reflow(980, 670).text();
            for (i, number, location) in [(0, "№1", "Слева"), (1, "№2", "Справа")] {
                assert!(
                    list.lines().any(|l| l.contains(number)
                        && l.contains(location)
                        && l.contains("Общая модель")),
                    "{list}"
                );
                let detail = if tab == Tab::Devices {
                    Detail::Device(i)
                } else {
                    Detail::Info(i)
                };
                act(v, Action::Detail(detail));
                let card = v.reflow(1100, 695).text();
                assert!(card.contains(number) && card.contains(location), "{card}");
                act(v, Action::Back);
            }
        }
    }
}

#[test]
fn active_camera_and_result_identify_the_selected_device() {
    let mut view = two_cameras();
    act(&mut view, Action::Detail(Detail::Device(1)));
    for action in [
        Action::Check(CheckId::CameraPreview),
        Action::Skip,
        Action::Repeat,
    ] {
        act(&mut view, action);
        let text = view.reflow(760, 360).text();
        assert!(text.contains("№2") && text.contains("Справа"), "{text}");
        assert!(!text.contains("Слева"));
    }
}

#[test]
fn a_delayed_picker_keeps_the_chosen_path_and_does_not_replace_a_failed_export() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("Другой отчёт.mwdiag");
    for picked_first in [true, false] {
        let mut view = ViewState::new(LaunchMode::View(None), at(0));
        reduce(&mut view, UiEvent::Opened(Ok(opened())));
        let original = view.saved().unwrap().clone();
        let jobs = save_to(&mut view, dir.path());
        assert!(matches!(jobs.as_slice(), [Effect::File(FileOp::Save(..))]));
        reduce(&mut view, UiEvent::Saved(Ok(original.clone())));
        assert!(matches!(
            act(&mut view, Action::Open).as_slice(),
            [Effect::Choose(Picker::Open)]
        ));
        assert!(matches!(
            act(&mut view, Action::Save).as_slice(),
            [Effect::File(FileOp::Save(..))]
        ));
        let picked = UiEvent::Chosen(Picker::Open, Some(target.clone()));
        let failed = UiEvent::Saved(Err(report::SaveError::Denied));
        let replies = if picked_first {
            [picked, failed]
        } else {
            [failed, picked]
        };
        for event in replies {
            assert!(reduce(&mut view, event).is_empty());
        }
        assert_eq!(view.error, Some(report::SaveError::Denied.to_string()));
        assert_eq!(view.saved(), Some(&original));
        assert_eq!(view.panel, Some(Panel::Open));
        assert_eq!(view.input, target.to_string_lossy());
        assert!(
            matches!(act(&mut view,Action::Apply).as_slice(),[Effect::File(FileOp::Read(p))] if *p==target)
        );
    }
}

#[test]
fn cancel_after_an_invalid_note_keeps_the_last_confirmed_text_for_skip() {
    let mut view = inspect();
    act(&mut view, Action::Check(CheckId::KeyboardKeys));
    act(&mut view, Action::CheckNote);
    view.input = "Проверить правый Shift".into();
    act(&mut view, Action::Apply);
    act(&mut view, Action::CheckNote);
    view.input = "я".repeat(2001);
    act(&mut view, Action::Apply);
    assert!(view.error.is_some());
    assert_eq!(view.panel, Some(Panel::CheckNote));
    act(&mut view, Action::Back);
    act(&mut view, Action::Skip);
    assert_eq!(view.page, Page::Result(0));
    assert!(view.error.is_none());
    let check = &view.report().unwrap().checks[0];
    assert_eq!(check.note, "Проверить правый Shift");
    assert_eq!(check.status, CheckStatus::Skipped);
}

#[test]
fn the_same_gpu_property_in_another_scope_cannot_replace_the_open_system_fact() {
    let mut view = inspect();
    act(&mut view, Action::Full);
    let session = view.session_mut().unwrap();
    let mut sensors = inventory::ProbeResult::empty(Group::Sensors, GroupState::Complete);
    let mut rows = vec![];
    let mut readings = vec![];
    for bus in [1, 2] {
        let mut gpu = FoundDevice::new(&format!("pci-demo-{bus}"), "gpu", "Графический адаптер");
        gpu.device
            .hardware_ids
            .push(r"PCI\VEN_1234&DEV_5999".into());
        let location = telemetry::PciAddress::new(bus, 0, 0);
        gpu.device.location = location.map(|p| p.to_string());
        rows.push(gpu);
        readings.push((
            telemetry::Adapter {
                luid: u64::from(bus),
                vendor_id: 0x1234,
                device_id: 0x5999,
                subsystem_id: None,
                location,
            },
            Ok(()),
        ));
    }
    sensors.gpu_temperatures(readings);
    let devices = inventory::ProbeResult::devices(Group::Pnp, GroupState::Complete, rows);
    for result in [devices, sensors] {
        session
            .merge_probe(session.poll(result.group).unwrap(), result, |_| {})
            .unwrap();
    }
    let key = "gpu_temperature_available";
    let i = session
        .view()
        .inventory
        .iter()
        .position(|e| e.scope == "system" && e.key == key)
        .unwrap();
    act(&mut view, Action::Tab(Tab::System));
    act(&mut view, Action::Detail(Detail::Info(i)));
    view.session_mut()
        .unwrap()
        .disconnect_instances([DeviceKey::new("pci-demo-1")], |_| {})
        .unwrap();
    let rows = &view.report().unwrap().inventory;
    assert!(!rows.iter().any(|e| e.scope == "system" && e.key == key));
    assert_eq!(rows[i].key, key);
    let scene = view.reflow(1050, 610);
    assert!(scene.find(Action::Back).is_some());
    assert!(scene.text().contains("недоступно"), "{}", scene.text());
    assert!(!scene.text().contains("Графический адаптер"));
}

#[test]
fn a_new_or_failed_folder_requires_risk_confirmation_until_an_export_there_succeeds() {
    use pcd::telemetry::Metric;
    let temp = tempfile::tempdir().unwrap();
    let mut files = Files::default();
    let mut v = inspect();
    act(&mut v, Action::Charts);
    let report_id = v.report().unwrap().report_id;
    reduce(
        &mut v,
        UiEvent::Readings(ChartFrame {
            report_id,
            at_ms: 0,
            power: Power::Ac,
            groups: vec![SensorGroup::new(
                FoundDevice::new("cpu:CPU0", "cpu", "CPU"),
                vec![Metric::CpuUsage.display(1.)],
            )],
        }),
    );
    act(&mut v, Action::Chart(ChartAction::Profile));
    act(&mut v, Action::Chart(ChartAction::Target(0)));
    let risk = |v: &mut ViewState, expected: bool| {
        act(v, Action::Chart(ChartAction::Review(0)));
        let text = v.reflow(896, 420).text();
        assert_eq!(
            text.contains("Запустить без сохранения"),
            expected,
            "{text}"
        );
        assert_eq!(text.contains("Запустить нагрузку"), !expected, "{text}");
        act(v, Action::Chart(ChartAction::EditProfile));
    };
    let jobs = save_to(&mut v, &temp.path().join("первая"));
    assert!(v.saving());
    risk(&mut v, true);
    disk(&mut v, &mut files, jobs);
    risk(&mut v, false);
    let original = v.saved().unwrap().clone();
    let destination = temp.path().join("вторая");
    let jobs = save_to(&mut v, &destination);
    assert!(v.saving());
    risk(&mut v, true);
    for job in jobs {
        match job {
            Effect::File(FileOp::Save(..)) => {
                reduce(&mut v, UiEvent::Saved(Err(report::SaveError::Denied)));
            }
            Effect::File(op @ FileOp::Checkpoint(..)) => {
                reduce(&mut v, files.execute(op));
            }
            _ => panic!(),
        }
    }
    assert_eq!(v.saved(), Some(&original));
    risk(&mut v, true);
    let retry = act(&mut v, Action::Save);
    disk(&mut v, &mut files, retry);
    assert_eq!(
        v.saved().unwrap().path.parent(),
        Some(destination.as_path())
    );
    risk(&mut v, false);
    files.finish().unwrap();
}

#[test]
fn queued_or_misdirected_exports_cannot_prove_recovery_after_a_write_failure() {
    for mismatch in ["queued", "folder", "report"] {
        let dir = tempfile::tempdir().unwrap();
        let mut files = Files::default();
        let mut v = inspect();
        act(&mut v, Action::Charts);
        let report_id = v.report().unwrap().report_id;
        reduce(
            &mut v,
            UiEvent::Readings(ChartFrame {
                report_id,
                at_ms: 0,
                power: Power::Ac,
                groups: vec![SensorGroup::new(
                    FoundDevice::new("cpu:CPU0", "cpu", "CPU"),
                    vec![pcd::telemetry::Metric::CpuUsage.display(1.)],
                )],
            }),
        );
        act(&mut v, Action::Chart(ChartAction::Profile));
        act(&mut v, Action::Chart(ChartAction::Target(0)));
        let mut first = save_to(&mut v, dir.path()).into_iter();
        let Some(Effect::File(export @ FileOp::Save(..))) = first.next() else {
            panic!()
        };
        reduce(&mut v, files.execute(export));
        let initial = v.saved().unwrap().clone();
        let bytes = initial.read_verified().unwrap();
        let queued = (mismatch == "queued").then(|| act(&mut v, Action::Save));
        assert!(matches!(
            first.next(),
            Some(Effect::File(FileOp::Checkpoint(..)))
        ));
        reduce(&mut v, UiEvent::Checkpoint(Err(report::SaveError::Full)));
        let mut pending = queued
            .unwrap_or_else(|| act(&mut v, Action::Save))
            .into_iter();
        let retry = act(&mut v, Action::Save);
        let Some(Effect::File(job @ FileOp::Save(..))) = pending.next() else {
            panic!()
        };
        let UiEvent::Saved(Ok(mut saved)) = files.execute(job) else {
            panic!()
        };
        match mismatch {
            "folder" => {
                saved.path = dir
                    .path()
                    .join("другая")
                    .join(saved.path.file_name().unwrap())
            }
            "report" => saved.key.report_id = Uuid::new_v4(),
            _ => (),
        }
        reduce(&mut v, UiEvent::Saved(Ok(saved)));
        let Some(Effect::File(job @ FileOp::Checkpoint(..))) = pending.next() else {
            panic!()
        };
        reduce(&mut v, files.execute(job));
        assert_eq!(v.saved(), Some(&initial));
        let risk = |v: &mut ViewState| {
            act(v, Action::Chart(ChartAction::Review(0)));
            let text = v.reflow(896, 420).text();
            act(v, Action::Chart(ChartAction::EditProfile));
            text.contains("Запустить без сохранения")
        };
        assert!(risk(&mut v), "{mismatch}");
        disk(&mut v, &mut files, retry);
        if mismatch != "queued" {
            // Этот повтор стоял в очереди до обнаружения неверного ответа.
            assert!(risk(&mut v), "{mismatch}");
            let current = act(&mut v, Action::Save);
            disk(&mut v, &mut files, current);
        }
        assert!(!risk(&mut v), "{mismatch}");
        assert_eq!(v.saved(), Some(&initial));
        assert_eq!(initial.read_verified().unwrap(), bytes);
        assert_eq!(v.report().unwrap().revision, initial.key.revision);
        files.finish().unwrap();
    }
}

#[test]
fn parent_component_in_selected_folder_confirms_the_same_export_for_live_and_viewer() {
    let dir = tempfile::tempdir().unwrap();
    let nested = dir.path().join("раздел");
    std::fs::create_dir(&nested).unwrap();
    let mut files = Files::default();
    let mut live = inspect();
    act(&mut live, Action::Check(CheckId::KeyboardKeys));
    let jobs = save_to(&mut live, &nested.join("..").join("копия"));
    disk(&mut live, &mut files, jobs);
    assert!(live.error.is_none(), "{:?}", live.error);
    let source = live.saved().unwrap();
    let mut viewer = ViewState::new(LaunchMode::View(Some(source.path.clone())), at(0));
    let jobs = reduce(&mut viewer, UiEvent::Start);
    disk(&mut viewer, &mut files, jobs);
    let folder = nested.join("..").join("архив");
    let jobs = save_to(&mut viewer, &folder);
    disk(&mut viewer, &mut files, jobs);
    assert!(viewer.error.is_none(), "{:?}", viewer.error);
    let copy = viewer.saved().unwrap();
    assert_eq!(
        copy.path.parent().unwrap(),
        std::path::absolute(folder).unwrap()
    );
    assert_eq!(
        copy.read_verified().unwrap(),
        source.read_verified().unwrap()
    );
    files.finish().unwrap();
}
