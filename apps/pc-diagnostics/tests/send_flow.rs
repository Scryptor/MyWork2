mod support;
use pcd::{
    delivery::*,
    report::{SavedRevision, Store},
    ui::*,
    *,
};
use std::{fs, path::Path};
use support::*;

fn workshop() -> Workshop {
    parse_reply(
        "MyWork/1 8443 Маяк".as_bytes(),
        "192.168.1.9:37409".parse().unwrap(),
    )
    .unwrap()
}

fn destination() -> Destination {
    Destination {
        workshop: workshop(),
        target_order: Order::Number("1050".into()),
    }
}

fn save_without_order(dir: &Path) -> SavedRevision {
    let store = Store::new(dir).unwrap();
    let mut s = Session::start(ID, at(0), CollectionMode::Selected);
    s.apply(check(CheckId::PowerWake, None, CheckStatus::Skipped))
        .unwrap();
    let saved = store.save(s.snapshot(at(100))).unwrap();
    store.finish().unwrap();
    saved
}

#[test]
fn order_selected_on_another_pc_does_not_change_archive() {
    let from = tempfile::tempdir().unwrap();
    let to = tempfile::tempdir().unwrap();
    let original = save_without_order(from.path());
    assert_eq!(original.read_report().unwrap().order, None);
    let bytes = original.read_verified().unwrap();
    let store = Store::new(to.path()).unwrap();
    let copy = store.save_copy(&original).unwrap();
    store.finish().unwrap();
    let item = prepare(copy.clone(), destination()).unwrap();
    assert_eq!(item.snapshot.path.parent(), Some(to.path()));
    assert_eq!(item.snapshot.key, original.key);
    assert_eq!(item.snapshot.sha256, original.sha256);
    assert_eq!(item.target.target_order, Order::Number("1050".into()));
    assert_eq!(item.read_verified().unwrap(), bytes);
    assert_eq!(original.read_verified().unwrap(), bytes);
    assert_eq!(PendingSend::open(copy.clone()).unwrap(), item);
    assert_eq!(prepare(copy.clone(), destination()).unwrap(), item);
    let mut changed = destination();
    changed.target_order = Order::Number("1051".into());
    assert!(matches!(
        prepare(copy.clone(), changed),
        Err(QueueError::OrderConflict)
    ));
    assert_eq!(PendingSend::open(copy).unwrap(), item);
}

#[test]
fn queue_failure_is_not_save_failure() {
    let dir = tempfile::tempdir().unwrap();
    let snapshot = save_without_order(dir.path());
    let path = queue::record_path(&snapshot).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(prepare(snapshot.clone(), destination()).is_err());
    let bytes = snapshot.read_verified().unwrap();
    fs::remove_dir(path).unwrap();
    let item = prepare(snapshot.clone(), destination()).unwrap();
    assert_eq!(item.snapshot, snapshot);
    assert_eq!(item.read_verified().unwrap(), bytes);
}

#[test]
fn finish_after_guard_stop_sends_once() {
    let mut s = Session::start(ID, at(0), CollectionMode::Selected);
    s.apply(Event::SetOrder(Some(destination().target_order)))
        .unwrap();
    s.apply(Event::SetDestination(Some(workshop().address)))
        .unwrap();
    s.apply(Event::SetConsent(Some(Milestone::InspectionCompleted)))
        .unwrap();
    let start = stress(&mut s);
    s.apply(start).unwrap();
    s.apply(Event::Tick(at(2000))).unwrap();
    s.apply(Event::RunStopped(StopReason::Temperature)).unwrap();
    let stopped = s.take_milestone_with_request().unwrap();
    assert_eq!(stopped.0, Milestone::RunEnded);
    assert!(stopped.2.is_none());
    assert_eq!(s.consent(), Some(Milestone::InspectionCompleted));
    let camera = s.register_device("camera", "Камера").unwrap();
    s.apply(check(
        CheckId::CameraPreview,
        Some(&camera),
        CheckStatus::Observed,
    ))
    .unwrap();
    s.apply(Event::Complete).unwrap();
    let (kind, report, request) = s.take_milestone_with_request().unwrap();
    assert_eq!(kind, Milestone::InspectionCompleted);
    assert_eq!(report.run.stop_reason, Some(StopReason::Temperature));
    assert_eq!(report.checks.last().unwrap().id, CheckId::CameraPreview);
    assert_eq!(request.unwrap().address, workshop().address);
    assert_eq!(s.consent(), None);
    assert!(s.take_milestone_with_request().is_none());
}

fn act(v: &mut ViewState, a: Action) -> Vec<Effect> {
    reduce(v, UiEvent::Action(a))
}

#[test]
fn save_and_send_keep_stop_available() {
    for send in [false, true] {
        let mut v = ViewState::new(LaunchMode::Inspect, at(0));
        act(&mut v, Action::Charts);
        let s = v.session_mut().unwrap();
        let start = stress(s);
        s.apply(start).unwrap();
        if send {
            assert!(matches!(
                act(&mut v, Action::Send).as_slice(),
                [Effect::FindWorkshop]
            ));
            act(&mut v, Action::Delivery(SendAction::Order));
            assert!(compose(&v, 760, 360).find(Action::Edit).is_some());
        } else {
            act(&mut v, Action::Save);
            assert!(matches!(
                act(&mut v, Action::Browse).as_slice(),
                [Effect::Choose(Picker::Folder)]
            ));
        }
        for ms in (200..=2000).step_by(200) {
            reduce(&mut v, UiEvent::Tick(at(ms)));
            let scene = compose(&v, 760, 360);
            assert!(
                scene
                    .buttons
                    .iter()
                    .any(|b| b.action == Action::Stop && b.enabled)
            );
        }
        assert_eq!(v.report().unwrap().run.state, RunState::Running);
        assert!(matches!(
            act(&mut v, Action::Stop).as_slice(),
            [Effect::StopRun]
        ));
        assert_eq!(
            v.report().unwrap().run.stop_reason,
            Some(StopReason::Manual)
        );
    }
}

#[test]
fn retry_refuses_a_different_order_workshop_revision_or_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let file = save_without_order(dir.path());
    let item = prepare(file.clone(), destination()).unwrap();
    let path = queue::record_path(&file).unwrap();
    let manifest = fs::read(&path).unwrap();
    let bytes = file.read_verified().unwrap();
    let mut other = destination();
    other.workshop.address.set_port(8444);
    assert!(matches!(
        prepare(file.clone(), other),
        Err(QueueError::DestinationConflict)
    ));
    for (field, invalid) in [
        ("file", serde_json::json!("../out.mwdiag")),
        ("file", serde_json::json!(r"\\host\outside.mwdiag")),
        ("file", serde_json::json!("another.mwdiag")),
        ("file", serde_json::json!("a:stream.mwdiag")),
        (
            "target_order",
            serde_json::json!({"kind":"number","value":"1051"}),
        ),
        ("revision", serde_json::json!(file.key.revision + 1)),
        ("report_id", serde_json::json!(Uuid::new_v4())),
        ("state", serde_json::json!("accepted")),
        ("stage", serde_json::json!("before")),
        ("sha256", serde_json::json!("00".repeat(32))),
    ] {
        let mut data: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
        data[field] = invalid;
        fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
        assert!(item.read_verified().is_err(), "{field}");
        assert!(PendingSend::open(file.clone()).is_err(), "{field}");
        assert!(prepare(file.clone(), destination()).is_err(), "{field}");
    }
    fs::write(&path, &manifest).unwrap();
    for edit in 0..3 {
        let mut r = item.snapshot.read_report().unwrap();
        match edit {
            0 => r.report_id = Uuid::new_v4(),
            1 => r.revision += 1,
            _ => r.note = "Изменённый файл".into(),
        }
        fs::write(&file.path, report::encode(&r).unwrap()).unwrap();
        assert!(item.read_verified().is_err());
        let replacement = SavedRevision::open(&file.path).unwrap();
        assert!(PendingSend::open(replacement).is_err());
        fs::write(&file.path, &bytes).unwrap();
    }
    fs::remove_file(&file.path).unwrap();
    assert!(item.read_verified().is_err());
    fs::write(&file.path, &bytes).unwrap();
    fs::remove_file(&path).unwrap();
    assert!(item.read_verified().is_err());
}

#[test]
fn the_original_order_cannot_be_overridden_in_the_queue() {
    let dir = tempfile::tempdir().unwrap();
    let file = save_without_order(dir.path());
    let mut report = file.read_report().unwrap();
    report.order = Some(Order::Number("1051".into()));
    fs::write(&file.path, report::encode(&report).unwrap()).unwrap();
    let file = SavedRevision::open(&file.path).unwrap();
    assert!(matches!(
        prepare(file.clone(), destination()),
        Err(QueueError::OrderConflict)
    ));
    assert!(!queue::record_path(&file).unwrap().exists());
}

#[cfg(unix)]
#[test]
fn links_never_substitute_for_the_local_copy_or_queue_record() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let foreign = tempfile::tempdir().unwrap();
    let file = save_without_order(dir.path());
    let item = prepare(file.clone(), destination()).unwrap();
    let path = queue::record_path(&file).unwrap();
    for original in [&file.path, &path] {
        let remote = foreign.path().join(original.file_name().unwrap());
        fs::rename(original, &remote).unwrap();
        symlink(&remote, original).unwrap();
        assert!(item.read_verified().is_err());
        assert!(prepare(file.clone(), destination()).is_err());
        fs::remove_file(original).unwrap();
        fs::hard_link(&remote, original).unwrap();
        assert!(item.read_verified().is_err());
        fs::remove_file(original).unwrap();
        fs::rename(remote, original).unwrap();
    }
    let linked = foreign.path().join("link");
    symlink(dir.path(), &linked).unwrap();
    let mut forged = file.clone();
    forged.path = linked.join(file.path.file_name().unwrap());
    assert!(PendingSend::open(forged).is_err());
    assert!(item.read_verified().is_ok());
}

#[test]
fn consent_matches_only_one_selected_future_milestone() {
    let mut consent = Consent::new(Milestone::InspectionCompleted, workshop().address).unwrap();
    assert!(on_milestone(Milestone::InventoryReady, &mut consent).is_none());
    assert!(on_milestone(Milestone::RunEnded, &mut consent).is_none());
    assert_eq!(
        on_milestone(Milestone::InspectionCompleted, &mut consent)
            .unwrap()
            .address,
        workshop().address
    );
    assert!(on_milestone(Milestone::InspectionCompleted, &mut consent).is_none());
    assert!(Consent::new(Milestone::RunEnded, workshop().address).is_none());
}

fn run_files(v: &mut ViewState, files: &mut Files, jobs: Vec<Effect>) -> usize {
    let mut tasks: std::collections::VecDeque<_> = jobs.into();
    let mut queues = 0;
    while let Some(task) = tasks.pop_front() {
        let Effect::File(job) = task else {
            panic!("Лишняя команда")
        };
        queues += usize::from(matches!(job, FileOp::Queue(_)));
        tasks.extend(reduce(v, files.execute(job)));
    }
    queues
}

fn send(v: &mut ViewState, a: SendAction) -> Vec<Effect> {
    act(v, Action::Delivery(a))
}

fn choose(v: &mut ViewState) {
    send(v, SendAction::Address);
    v.input = workshop().address.to_string();
    act(v, Action::Apply);
    assert_eq!(v.panel, Some(Panel::Send));
}

fn set_order(v: &mut ViewState, value: &str, barcode: bool) {
    send(v, SendAction::Order);
    act(v, Action::Barcode(barcode));
    v.input = value.into();
    act(v, Action::Apply);
    assert_eq!(v.panel, Some(Panel::Send), "{:?}", v.error);
}

fn folder(v: &mut ViewState, dir: &Path) -> Vec<Effect> {
    assert_eq!(v.panel, Some(Panel::SendFolder), "{:?}", v.error);
    v.input = dir.to_string_lossy().into();
    act(v, Action::Apply)
}

fn selected() -> ViewState {
    let mut v = ViewState::new(LaunchMode::Inspect, at(0));
    assert!(act(&mut v, Action::Check(CheckId::KeyboardKeys)).is_empty());
    assert!(act(&mut v, Action::Skip).is_empty());
    assert!(matches!(
        act(&mut v, Action::Send).as_slice(),
        [Effect::FindWorkshop]
    ));
    v
}

#[test]
fn same_name_requires_explicit_choice_and_late_results_do_not_redirect() {
    let mut v = selected();
    let mut another = workshop();
    another.address = "192.168.1.10:8444".parse().unwrap();
    let id = v.discovery_token().unwrap();
    reduce(
        &mut v,
        UiEvent::Workshops(id, Some(vec![workshop(), another.clone()])),
    );
    assert_eq!(v.session().unwrap().destination(), None);
    send(&mut v, SendAction::Workshops);
    let list = compose(&v, 760, 360).text();
    assert!(
        list.contains("192.168.1.9:8443") && list.contains("192.168.1.10:8444"),
        "{list}"
    );
    send(&mut v, SendAction::Choose(another.address));
    assert_eq!(v.session().unwrap().destination(), Some(another.address));
    assert!(matches!(
        send(&mut v, SendAction::Discover).as_slice(),
        [Effect::FindWorkshop]
    ));
    let new_id = v.discovery_token().unwrap();
    assert_ne!(id, new_id);
    reduce(&mut v, UiEvent::Workshops(id, Some(vec![workshop()])));
    assert_eq!(v.discovery_token(), Some(new_id));
    reduce(&mut v, UiEvent::Workshops(new_id, Some(vec![])));
    assert_eq!(v.session().unwrap().destination(), Some(another.address));
}

#[test]
fn viewer_is_silent_until_operator_selects_send_and_preserves_a_complete_barcode() {
    let source = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let original = save_without_order(source.path());
    let bytes = original.read_verified().unwrap();
    let mut v = ViewState::new(LaunchMode::View(Some(original.path.clone())), at(0));
    let mut files = Files::default();
    let jobs = reduce(&mut v, UiEvent::Start);
    assert_eq!(run_files(&mut v, &mut files, jobs), 0);
    assert!(act(&mut v, Action::Send).is_empty());
    assert!(compose(&v, 760, 360).text().contains("Без заказа"));
    choose(&mut v);
    set_order(&mut v, "0001050\r\n", true);
    send(&mut v, SendAction::Preview);
    let text = compose(&v, 760, 360).text();
    assert!(
        text.contains("0001050") && !text.contains("После завершения осмотра"),
        "{text}"
    );
    assert_eq!(v.report().unwrap().order, None);
    assert!(send(&mut v, SendAction::Now).is_empty());
    let jobs = folder(&mut v, dir.path());
    assert_eq!(run_files(&mut v, &mut files, jobs), 1);
    let item = PendingSend::open(v.saved().unwrap().clone()).unwrap();
    assert_eq!(item.target.target_order, Order::Barcode("0001050".into()));
    assert_eq!(item.read_verified().unwrap(), bytes);
    assert_eq!(original.read_verified().unwrap(), bytes);
    assert_eq!(v.report().unwrap().order, None);
    assert!(compose(&v, 760, 360).text().contains("Ждёт отправки"));
    assert!(!queue::record_path(&original).unwrap().exists());
    files.finish().unwrap();
    let mut restarted = ViewState::new(LaunchMode::View(Some(item.snapshot.path.clone())), at(0));
    let jobs = reduce(&mut restarted, UiEvent::Start);
    assert_eq!(run_files(&mut restarted, &mut files, jobs), 0);
    assert!(restarted.discovery_token().is_none());
    act(&mut restarted, Action::Send);
    let jobs = send(&mut restarted, SendAction::Queue);
    assert_eq!(run_files(&mut restarted, &mut files, jobs), 1);
    let text = compose(&restarted, 760, 360).text();
    assert!(
        text.contains("0001050") && text.contains("Ждёт отправки"),
        "{text}"
    );
}

#[test]
fn automatic_inventory_and_manual_confirmation_share_the_exact_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = ViewState::new(LaunchMode::Inspect, at(0));
    let mut files = Files::default();
    act(&mut v, Action::Full);
    act(&mut v, Action::Send);
    choose(&mut v);
    set_order(&mut v, "1050", false);
    send(&mut v, SendAction::Preview);
    send(&mut v, SendAction::Auto(Milestone::InventoryReady));
    let jobs = folder(&mut v, dir.path());
    assert_eq!(run_files(&mut v, &mut files, jobs), 0);
    assert_eq!(
        v.session().unwrap().consent(),
        Some(Milestone::InventoryReady)
    );
    let jobs = act(&mut v, Action::Save);
    assert_eq!(run_files(&mut v, &mut files, jobs), 0);
    let partial = v.saved().unwrap().clone();
    assert!(!queue::record_path(&partial).unwrap().exists());
    act(&mut v, Action::Send);
    send(&mut v, SendAction::Preview);
    let mut jobs = reduce(&mut v, UiEvent::Tick(at(15000)));
    jobs.extend(send(&mut v, SendAction::Now));
    assert_eq!(run_files(&mut v, &mut files, jobs), 1, "{:?}", v.error);
    assert!(v.session().unwrap().consent().is_none());
    let auto = v.saved().unwrap().clone();
    assert_eq!(auto.key.report_id, partial.key.report_id);
    assert_eq!(auto.key.revision, partial.key.revision + 1);
    assert_eq!(
        PendingSend::open(auto.clone()).unwrap().target.target_order,
        destination().target_order
    );
    assert_eq!(
        auto.read_report().unwrap().collection.auto_at_ms,
        Some(15000)
    );
    let mut jobs = act(&mut v, Action::Refresh);
    jobs.extend(reduce(&mut v, UiEvent::Tick(at(30000))));
    jobs.extend(act(&mut v, Action::Finish));
    assert_eq!(run_files(&mut v, &mut files, jobs), 0);
    assert!(v.error.is_none(), "{:?}", v.error);
    files.finish().unwrap();
}

#[test]
fn no_destination_saves_only_and_ordinary_save_never_creates_a_queue() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = selected();
    send(&mut v, SendAction::Preview);
    let text = compose(&v, 760, 360).text();
    assert!(!text.contains("После автоматического сбора"));
    send(&mut v, SendAction::Now);
    let jobs = folder(&mut v, dir.path());
    let mut files = Files::default();
    assert_eq!(run_files(&mut v, &mut files, jobs), 0);
    let first = v.saved().unwrap().clone();
    assert!(!queue::record_path(&first).unwrap().exists());
    assert!(compose(&v, 760, 360).text().contains("позже"));
    act(&mut v, Action::Send);
    choose(&mut v);
    set_order(&mut v, "1050", false);
    let jobs = act(&mut v, Action::Save);
    assert_eq!(run_files(&mut v, &mut files, jobs), 0);
    let last = v.saved().unwrap();
    assert!(last.key.revision > first.key.revision);
    assert!(!queue::record_path(last).unwrap().exists());
    files.finish().unwrap();
}

#[test]
fn status_link_is_not_a_barcode_for_delivery() {
    let dir = tempfile::tempdir().unwrap();
    let file = save_without_order(dir.path());
    for link in [
        "https://status.invalid/demo",
        "HTTP://status.invalid/q",
        "  https://status.invalid/a",
    ] {
        let mut target = destination();
        target.target_order = Order::Barcode(link.into());
        assert!(matches!(
            prepare(file.clone(), target),
            Err(QueueError::InvalidDestination)
        ));
        let mut v = selected();
        send(&mut v, SendAction::Order);
        act(&mut v, Action::Barcode(true));
        v.input = link.into();
        act(&mut v, Action::Apply);
        assert!(v.error.is_some());
        assert!(v.report().unwrap().order.is_none());
    }
}

#[test]
fn the_queue_button_retries_the_failed_item_not_a_newer_export() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = selected();
    let mut files = Files::default();
    choose(&mut v);
    set_order(&mut v, "1050", false);
    send(&mut v, SendAction::Preview);
    send(&mut v, SendAction::Now);
    let mut jobs = folder(&mut v, dir.path()).into_iter();
    let Effect::File(job) = jobs.next().unwrap() else {
        panic!()
    };
    let rest = reduce(&mut v, files.execute(job));
    let first = v.saved().unwrap().clone();
    let path = queue::record_path(&first).unwrap();
    assert!(!path.exists());
    fs::create_dir(&path).unwrap();
    assert_eq!(run_files(&mut v, &mut files, jobs.chain(rest).collect()), 1);
    assert!(
        compose(&v, 760, 360)
            .text()
            .contains("Файл сохранён · очереди нет")
    );
    assert!(first.read_verified().is_ok());
    fs::remove_dir(path).unwrap();
    act(&mut v, Action::Back);
    act(&mut v, Action::Note);
    v.input = "Второй снимок".into();
    let next = act(&mut v, Action::Save);
    run_files(&mut v, &mut files, next);
    let second = v.saved().unwrap().clone();
    assert_ne!(first.key, second.key);
    act(&mut v, Action::Send);
    let saves = (0..8)
        .flat_map(|_| act(&mut v, Action::Save))
        .collect::<Vec<_>>();
    assert_eq!(saves.len(), 8);
    assert!(send(&mut v, SendAction::Queue).is_empty());
    let message = compose(&v, 760, 360).text();
    assert!(message.contains("Файл сохранён · очереди нет"), "{message}");
    assert!(send(&mut v, SendAction::Retry).is_empty());
    assert_eq!(run_files(&mut v, &mut files, saves), 0);
    assert!(!queue::record_path(&first).unwrap().exists());
    let jobs = send(&mut v, SendAction::Retry);
    assert_eq!(run_files(&mut v, &mut files, jobs), 1);
    assert_eq!(PendingSend::open(first.clone()).unwrap().snapshot, first);
    assert!(!queue::record_path(&second).unwrap().exists());
    files.finish().unwrap();
}

#[test]
fn consent_for_finish_survives_run_stop_and_only_the_final_revision_is_queued() {
    for reason in [
        StopReason::Temperature,
        StopReason::Manual,
        StopReason::PowerChange,
        StopReason::Sleep,
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut v = selected();
        let mut files = Files::default();
        choose(&mut v);
        set_order(&mut v, "1050", false);
        send(&mut v, SendAction::Preview);
        let scene = compose(&v, 760, 360);
        assert!(
            scene
                .find(Action::Delivery(SendAction::Auto(
                    Milestone::InventoryReady
                )))
                .is_none()
        );
        send(&mut v, SendAction::Auto(Milestone::InspectionCompleted));
        let jobs = folder(&mut v, dir.path());
        assert_eq!(run_files(&mut v, &mut files, jobs), 0);
        let s = v.session_mut().unwrap();
        let start = stress(s);
        s.apply(start).unwrap();
        s.apply(Event::Tick(at(2000))).unwrap();
        s.apply(Event::RunStopped(reason)).unwrap();
        let jobs = reduce(&mut v, UiEvent::Tick(at(2000)));
        assert_eq!(run_files(&mut v, &mut files, jobs), 0);
        let stopped = v.saved().unwrap().clone();
        assert_eq!(
            v.session().unwrap().consent(),
            Some(Milestone::InspectionCompleted)
        );
        let s = v.session_mut().unwrap();
        let camera = s.register_device("camera", "Камера").unwrap();
        s.apply(check(
            CheckId::CameraPreview,
            Some(&camera),
            CheckStatus::Observed,
        ))
        .unwrap();
        let jobs = act(&mut v, Action::Finish);
        assert_eq!(run_files(&mut v, &mut files, jobs), 1, "{:?}", v.error);
        assert!(!queue::record_path(&stopped).unwrap().exists());
        let item = PendingSend::open(v.saved().unwrap().clone()).unwrap();
        let r = item.snapshot.read_report().unwrap();
        assert_eq!(r.run.stop_reason, Some(reason));
        assert_eq!(r.state, State::Completed);
        assert!(r.revision > stopped.key.revision);
        assert_eq!(r.checks.last().unwrap().id, CheckId::CameraPreview);
        assert_eq!(v.session().unwrap().consent(), None);
        assert!(act(&mut v, Action::Finish).is_empty());
        files.finish().unwrap();
    }
}

#[test]
fn a_new_destination_order_or_stage_revokes_the_one_time_consent() {
    for mode in 0..3 {
        let dir = tempfile::tempdir().unwrap();
        let mut v = selected();
        choose(&mut v);
        set_order(&mut v, "1050", false);
        send(&mut v, SendAction::Preview);
        send(&mut v, SendAction::Auto(Milestone::InspectionCompleted));
        folder(&mut v, dir.path());
        assert_eq!(
            v.session().unwrap().consent(),
            Some(Milestone::InspectionCompleted)
        );
        match mode {
            0 => set_order(&mut v, "1051", false),
            1 => {
                send(&mut v, SendAction::Order);
                act(&mut v, Action::Stage(Stage::After));
                act(&mut v, Action::Apply);
            }
            _ => {
                send(&mut v, SendAction::Address);
                v.input = "192.168.10.2:8444".into();
                act(&mut v, Action::Apply);
            }
        }
        assert_eq!(v.session().unwrap().consent(), None);
        let mut files = Files::default();
        let jobs = act(&mut v, Action::Finish);
        assert_eq!(run_files(&mut v, &mut files, jobs), 0);
        files.finish().unwrap();
    }
}

#[test]
fn timeout_during_folder_selection_does_not_arm_a_past_event() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = ViewState::new(LaunchMode::Inspect, at(0));
    act(&mut v, Action::Full);
    act(&mut v, Action::Send);
    choose(&mut v);
    set_order(&mut v, "1050", false);
    send(&mut v, SendAction::Preview);
    send(&mut v, SendAction::Auto(Milestone::InventoryReady));
    reduce(&mut v, UiEvent::Tick(at(15000)));
    assert!(folder(&mut v, dir.path()).is_empty());
    assert!(v.session().unwrap().consent().is_none());
    assert!(v.error.is_some());
    assert_eq!(v.panel, Some(Panel::SendPreview));
    assert!(
        compose(&v, 760, 360)
            .find(Action::Delivery(SendAction::Auto(
                Milestone::InventoryReady
            )))
            .is_none()
    );
    assert!(dir.path().read_dir().unwrap().next().is_none());
}

#[test]
fn conflict_in_read_only_preview_preserves_the_original() {
    let dir = tempfile::tempdir().unwrap();
    let file = save_without_order(dir.path());
    let mut r = file.read_report().unwrap();
    r.order = Some(Order::Number("1050".into()));
    let bytes = report::encode(&r).unwrap();
    fs::write(&file.path, &bytes).unwrap();
    let mut files = Files::default();
    let mut v = ViewState::new(LaunchMode::View(Some(file.path.clone())), at(0));
    let jobs = reduce(&mut v, UiEvent::Start);
    run_files(&mut v, &mut files, jobs);
    act(&mut v, Action::Send);
    choose(&mut v);
    set_order(&mut v, "1051", false);
    send(&mut v, SendAction::Preview);
    let scene = compose(&v, 760, 360);
    assert!(scene.text().contains("В отчёте № 1050 · выбран № 1051"));
    assert!(send(&mut v, SendAction::Now).is_empty());
    assert!(v.error.is_some());
    assert_eq!(fs::read(&file.path).unwrap(), bytes);
    assert!(!queue::record_path(&file).unwrap().exists());
}

#[test]
fn a_ready_file_has_an_explicit_read_only_retry_with_the_original_stage() {
    let dir = tempfile::tempdir().unwrap();
    let file = save_without_order(dir.path());
    let item = prepare(file.clone(), destination()).unwrap();
    let mut v = ViewState::new(LaunchMode::View(Some(file.path.clone())), at(0));
    let mut files = Files::default();
    let jobs = reduce(&mut v, UiEvent::Start);
    run_files(&mut v, &mut files, jobs);
    act(&mut v, Action::Send);
    let jobs = send(&mut v, SendAction::Queue);
    run_files(&mut v, &mut files, jobs);
    let scene = compose(&v, 760, 360);
    assert!(
        scene.text().contains("Без привязки к этапу · № 1050"),
        "{}",
        scene.text()
    );
    assert!(scene.text().contains("№ 1050"));
    assert!(scene.find(Action::Delivery(SendAction::Retry)).is_some());
    let jobs = send(&mut v, SendAction::Retry);
    assert!(jobs.iter().any(|e| matches!(e, Effect::FindWorkshop)));
    assert_eq!(
        run_files(
            &mut v,
            &mut files,
            jobs.into_iter()
                .filter(|e| matches!(e, Effect::File(_)))
                .collect()
        ),
        1
    );
    assert_eq!(PendingSend::open(file).unwrap(), item);
    assert!(v.session().is_none());
    assert!(!compose(&v, 760, 360).text().contains("Доставлен"));
}

#[test]
fn retry_shows_only_the_pinned_endpoint_even_when_a_namesake_is_online() {
    let dir = tempfile::tempdir().unwrap();
    let file = save_without_order(dir.path());
    let item = prepare(file.clone(), destination()).unwrap();
    let mut v = ViewState::new(LaunchMode::View(Some(file.path.clone())), at(0));
    let mut files = Files::default();
    let jobs = reduce(&mut v, UiEvent::Start);
    run_files(&mut v, &mut files, jobs);
    act(&mut v, Action::Send);
    let jobs = send(&mut v, SendAction::Queue);
    run_files(&mut v, &mut files, jobs);
    for found in [false, true] {
        let jobs = send(&mut v, SendAction::Retry);
        let id = v.discovery_token().unwrap();
        assert!(jobs.iter().any(|e| matches!(e, Effect::FindWorkshop)));
        run_files(
            &mut v,
            &mut files,
            jobs.into_iter()
                .filter(|e| matches!(e, Effect::File(_)))
                .collect(),
        );
        let mut reply = workshop();
        if !found {
            reply.address.set_port(8444);
        }
        reduce(&mut v, UiEvent::Workshops(id, Some(vec![reply])));
        let text = compose(&v, 760, 360).text();
        assert!(
            text.contains(if found {
                "Мастерская найдена"
            } else {
                "Мастерская не ответила"
            }),
            "{text}"
        );
        assert!(text.contains("Ждёт отправки") && text.contains("Приём пока недоступен"));
        assert!(!text.contains("Доставлен"));
        assert_eq!(PendingSend::open(file.clone()).unwrap(), item);
    }
}

#[test]
fn a_new_export_is_visible_alongside_the_previous_queued_revision() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = selected();
    let mut files = Files::default();
    choose(&mut v);
    set_order(&mut v, "1050", false);
    send(&mut v, SendAction::Preview);
    send(&mut v, SendAction::Now);
    let jobs = folder(&mut v, dir.path());
    run_files(&mut v, &mut files, jobs);
    let first = v.saved().unwrap().clone();
    assert!(
        compose(&v, 760, 360)
            .text()
            .contains("Приём пока недоступен · файл сохранён")
    );
    act(&mut v, Action::Back);
    act(&mut v, Action::Note);
    v.input = "Второй снимок".into();
    let jobs = act(&mut v, Action::Save);
    run_files(&mut v, &mut files, jobs);
    let latest = v.saved().unwrap().clone();
    let text = compose(&v, 760, 360).text();
    assert!(
        text.contains(&format!("Редакция {}", latest.key.revision)),
        "{text}"
    );
    assert!(text.contains(latest.path.file_name().unwrap().to_str().unwrap()));
    act(&mut v, Action::Send);
    let text = compose(&v, 760, 360).text();
    assert!(text.contains(&format!("Ждёт отправки · ред. {}", first.key.revision)));
    let jobs = act(&mut v, Action::Finish);
    run_files(&mut v, &mut files, jobs);
    assert!(compose(&v, 760, 360).text().contains("192.168.1.9:8443"));
    files.finish().unwrap();
}

#[test]
fn a_later_success_does_not_hide_a_failed_send_or_change_its_original_stage() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = selected();
    let mut files = Files::default();
    choose(&mut v);
    set_order(&mut v, "1050", false);
    send(&mut v, SendAction::Preview);
    send(&mut v, SendAction::Now);
    let mut jobs = folder(&mut v, dir.path()).into_iter();
    let Effect::File(job) = jobs.next().unwrap() else {
        panic!()
    };
    let rest = reduce(&mut v, files.execute(job));
    let original = v.saved().unwrap().clone();
    let marker = queue::record_path(&original).unwrap();
    fs::create_dir(&marker).unwrap();
    run_files(&mut v, &mut files, jobs.chain(rest).collect());
    fs::remove_dir(&marker).unwrap();
    send(&mut v, SendAction::Order);
    act(&mut v, Action::Stage(Stage::After));
    act(&mut v, Action::Apply);
    send(&mut v, SendAction::Preview);
    let mut jobs = send(&mut v, SendAction::Now).into_iter();
    let Some(Effect::File(save)) = jobs.next() else {
        panic!()
    };
    let prepare = reduce(&mut v, files.execute(save));
    assert!(matches!(
        prepare.as_slice(),
        [Effect::File(FileOp::Queue(_))]
    ));
    let text = compose(&v, 760, 360).text();
    assert!(text.contains("Файл сохранён · очереди нет"), "{text}");
    run_files(&mut v, &mut files, jobs.chain(prepare).collect());
    let later = v.saved().unwrap().clone();
    assert_ne!(original.key, later.key);
    assert!(PendingSend::open(later.clone()).is_ok());
    send(&mut v, SendAction::Queue);
    let text = compose(&v, 760, 360).text();
    assert!(text.contains("Файл сохранён · очереди нет"), "{text}");
    assert!(text.contains("Без привязки"), "{text}");
    let jobs = send(&mut v, SendAction::Retry);
    run_files(&mut v, &mut files, jobs);
    assert_eq!(
        PendingSend::open(original).unwrap().stage,
        Stage::Standalone
    );
    assert_eq!(PendingSend::open(later).unwrap().stage, Stage::After);
    files.finish().unwrap();
}

#[test]
fn the_keyboard_never_records_the_order_and_all_send_pages_leave_the_footer_operable() {
    let mut v = ViewState::new(LaunchMode::Inspect, at(0));
    act(&mut v, Action::Check(CheckId::KeyboardKeys));
    let before = v.report().unwrap().checks[0].details.clone();
    act(&mut v, Action::Send);
    let id = v.discovery_token().unwrap();
    let rows = (0..64)
        .map(|i| {
            let mut w = workshop();
            w.address.set_port(8000 + i);
            w
        })
        .collect();
    reduce(&mut v, UiEvent::Workshops(id, Some(rows)));
    let layouts = |v: &ViewState| {
        assert!(!v.test_owns_keys());
        for (w, h) in [(760, 360), (768, 373), (890, 422), (960, 590), (1366, 720)] {
            let scene = compose(v, w, h);
            for (i, b) in scene.buttons.iter().enumerate() {
                assert!(b.bounds.inside(w, h));
                assert!(
                    scene.buttons[..i]
                        .iter()
                        .all(|other| !b.bounds.overlaps(other.bounds))
                );
                assert_eq!(
                    scene.hit(b.bounds.x + 1, b.bounds.y + 1),
                    b.enabled.then_some(b.action)
                );
            }
            for fixed in [Action::Save, Action::Send, Action::Stop] {
                assert!(scene.find(fixed).is_some());
            }
        }
    };
    layouts(&v);
    send(&mut v, SendAction::Workshops);
    layouts(&v);
    while compose(&v, 760, 360)
        .buttons
        .iter()
        .any(|b| b.enabled && b.action == Action::Delivery(SendAction::Next))
    {
        send(&mut v, SendAction::Next);
    }
    let mut address = workshop().address;
    address.set_port(8063);
    assert!(
        compose(&v, 760, 360)
            .find(Action::Delivery(SendAction::Choose(address)))
            .is_some()
    );
    send(&mut v, SendAction::Choose(address));
    send(&mut v, SendAction::Order);
    layouts(&v);
    v.input = "1050".into();
    act(&mut v, Action::Apply);
    for action in [
        SendAction::Address,
        SendAction::Folder,
        SendAction::Queue,
        SendAction::Preview,
    ] {
        send(&mut v, action);
        layouts(&v);
        if action == SendAction::Preview {
            send(&mut v, SendAction::Contents);
            layouts(&v);
            act(&mut v, Action::Back);
        }
        act(&mut v, Action::Back);
    }
    act(&mut v, Action::Back);
    assert!(v.test_owns_keys());
    assert_eq!(v.report().unwrap().checks[0].details, before);
}

#[test]
fn arming_completion_selects_the_folder_without_claiming_an_early_save() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = selected();
    choose(&mut v);
    set_order(&mut v, "1050", false);
    send(&mut v, SendAction::Preview);
    send(&mut v, SendAction::Auto(Milestone::InspectionCompleted));
    assert!(folder(&mut v, dir.path()).is_empty());
    assert!(v.saved().is_none());
    for _ in 0..2 {
        let text = compose(&v, 760, 360).text();
        assert!(text.contains("Нет сохранённой копии"), "{text}");
        assert!(
            text.contains("Папка выбрана") && !text.contains("Выберите папку для отчётов"),
            "{text}"
        );
        act(&mut v, Action::Back);
    }
}

#[test]
fn finishing_early_discards_consent_even_if_the_last_inventory_reply_arrives_late() {
    let mut consent = Consent::new(Milestone::InventoryReady, workshop().address).unwrap();
    assert!(on_milestone(Milestone::InspectionCompleted, &mut consent).is_none());
    assert!(on_milestone(Milestone::InventoryReady, &mut consent).is_none());
    let mut session = Session::start(ID, at(0), CollectionMode::Full);
    let late = session.poll(Group::Pnp).unwrap();
    session
        .apply(Event::SetOrder(Some(destination().target_order)))
        .unwrap();
    session
        .apply(Event::SetDestination(Some(workshop().address)))
        .unwrap();
    session
        .apply(Event::SetConsent(Some(Milestone::InventoryReady)))
        .unwrap();
    session.apply(Event::Complete).unwrap();
    assert!(session.consent().is_none());
    assert!(
        session
            .apply(Event::GroupFinished {
                poll: late,
                state: GroupState::Complete
            })
            .is_err()
    );
    let (kind, done, request) = session.take_milestone_with_request().unwrap();
    assert_eq!(kind, Milestone::InspectionCompleted);
    assert_eq!(done.collection.auto_at_ms, None);
    assert!(request.is_none());
    assert!(session.take_milestone_with_request().is_none());
}

#[cfg(unix)]
#[test]
fn relative_view_argument_can_reopen_a_queue_after_restart_without_changing_directory() {
    let dir = tempfile::tempdir().unwrap();
    let file = save_without_order(dir.path());
    prepare(file.clone(), destination()).unwrap();
    let cwd = std::env::current_dir().unwrap();
    let mut relative = std::path::PathBuf::new();
    for _ in cwd.components().skip(1) {
        relative.push("..");
    }
    relative.push(file.path.strip_prefix("/").unwrap());
    assert!(relative.is_relative());
    let mut view = ViewState::new(LaunchMode::View(Some(relative)), at(0));
    let mut files = Files::default();
    let jobs = reduce(&mut view, UiEvent::Start);
    run_files(&mut view, &mut files, jobs);
    assert!(act(&mut view, Action::Send).is_empty());
    let jobs = send(&mut view, SendAction::Queue);
    run_files(&mut view, &mut files, jobs);
    let text = compose(&view, 760, 360).text();
    assert!(
        text.contains("Ждёт отправки") && text.contains("№ 1050"),
        "{text}"
    );
    assert_eq!(std::env::current_dir().unwrap(), cwd);
}

fn queue_read(v: &mut ViewState, action: SendAction) -> FileOp {
    let mut effects = send(v, action);
    assert_eq!(effects.len(), 1);
    let Some(Effect::File(job @ FileOp::Queue(_))) = effects.pop() else {
        panic!("При открытии очереди нужна только локальная проверка")
    };
    job
}

fn read_page(v: &mut ViewState, files: &mut Files, action: SendAction) -> String {
    let job = queue_read(v, action);
    assert!(reduce(v, files.execute(job)).is_empty());
    compose(v, 760, 360).text()
}

#[test]
fn returning_to_a_confirmed_entry_verifies_its_original_archive_and_recipient_without_writes() {
    let dir = tempfile::tempdir().unwrap();
    let file = save_without_order(dir.path());
    let item = prepare(file.clone(), destination()).unwrap();
    let marker = queue::record_path(&file).unwrap();
    let bytes = item.read_verified().unwrap();
    let record = fs::read(&marker).unwrap();
    let mut v = ViewState::new(LaunchMode::View(Some(file.path.clone())), at(0));
    let mut files = Files::default();
    let jobs = reduce(&mut v, UiEvent::Start);
    run_files(&mut v, &mut files, jobs);
    assert!(act(&mut v, Action::Send).is_empty());
    assert!(read_page(&mut v, &mut files, SendAction::Queue).contains("Ждёт отправки"));

    for (case, expected) in [
        (0, "Сохранённый файл не найден"),
        (1, "Файл изменён"),
        (2, "нет записи в очереди"),
        (3, "Запись очереди повреждена"),
        (4, "другому номеру"),
        (5, "другая мастерская"),
    ] {
        act(&mut v, Action::Back);
        match case {
            0 => fs::remove_file(&file.path).unwrap(),
            1 => fs::write(&file.path, b"wrong bytes").unwrap(),
            2 => fs::remove_file(&marker).unwrap(),
            3 => fs::write(&marker, b"{}").unwrap(),
            _ => {
                fs::remove_file(&marker).unwrap();
                let mut other = destination();
                if case == 4 {
                    other.target_order = Order::Number("1051".into());
                } else {
                    other.workshop.address.set_port(8444);
                }
                prepare(file.clone(), other).unwrap();
            }
        }
        let current = (fs::read(&file.path).ok(), fs::read(&marker).ok());
        for _ in 0..2 {
            let text = read_page(&mut v, &mut files, SendAction::Queue);
            assert!(text.contains(expected), "{text}");
            assert!(
                text.contains("№ 1050") && text.contains("192.168.1.9:8443"),
                "{text}"
            );
            assert!(
                !text.contains("Ждёт отправки") && !text.contains("файл сохранён"),
                "{text}"
            );
            assert_eq!(current, (fs::read(&file.path).ok(), fs::read(&marker).ok()));
            assert!(v.discovery_token().is_none());
            act(&mut v, Action::Back);
        }
        fs::write(&file.path, &bytes).unwrap();
        fs::write(&marker, &record).unwrap();
        let text = read_page(&mut v, &mut files, SendAction::Queue);
        assert!(text.contains("Ждёт отправки"), "{text}");
    }
    assert_eq!(item.read_verified().unwrap(), bytes);
}

#[test]
fn a_plain_save_is_neutral_and_does_not_hide_the_next_successful_queue() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = selected();
    let mut files = Files::default();
    act(&mut v, Action::Back);
    act(&mut v, Action::Save);
    v.input = dir.path().to_string_lossy().into();
    let jobs = act(&mut v, Action::Apply);
    run_files(&mut v, &mut files, jobs);
    let first = v.saved().unwrap().clone();
    act(&mut v, Action::Send);
    let text = read_page(&mut v, &mut files, SendAction::Queue);
    assert!(!text.contains("Очередь не подтверждена"), "{text}");
    assert!(
        compose(&v, 760, 360)
            .find(Action::Delivery(SendAction::Retry))
            .is_none()
    );
    act(&mut v, Action::Back);
    choose(&mut v);
    set_order(&mut v, "1050", false);
    send(&mut v, SendAction::Preview);
    let jobs = send(&mut v, SendAction::Now);
    run_files(&mut v, &mut files, jobs);
    let file = v.saved().unwrap();
    assert!(file.key.revision > first.key.revision);
    assert!(PendingSend::open(file.clone()).is_ok());
    assert!(!queue::record_path(&first).unwrap().exists());
    let text = compose(&v, 760, 360).text();
    assert!(
        text.contains(&format!("Ждёт отправки · ред. {}", file.key.revision)),
        "{text}"
    );
    assert!(!text.contains("Очередь не подтверждена"), "{text}");
    files.finish().unwrap();
}

#[test]
fn opening_a_plain_save_cannot_claim_a_missing_or_replaced_file_is_saved() {
    let dir = tempfile::tempdir().unwrap();
    let file = save_without_order(dir.path());
    let mut v = ViewState::new(LaunchMode::View(Some(file.path.clone())), at(0));
    let mut files = Files::default();
    let jobs = reduce(&mut v, UiEvent::Start);
    run_files(&mut v, &mut files, jobs);
    act(&mut v, Action::Send);
    fs::remove_file(&file.path).unwrap();
    let text = read_page(&mut v, &mut files, SendAction::Queue);
    assert!(text.contains("Сохранённый файл не найден"), "{text}");
    act(&mut v, Action::Back);
    fs::write(&file.path, b"new").unwrap();
    let text = read_page(&mut v, &mut files, SendAction::Queue);
    assert!(text.contains("Файл изменён"), "{text}");
}

#[test]
fn browsing_older_entries_keeps_the_selected_page_even_when_checks_and_retries_finish_late() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = selected();
    let mut files = Files::default();
    choose(&mut v);
    set_order(&mut v, "1050", false);
    send(&mut v, SendAction::Preview);
    send(&mut v, SendAction::Now);
    let jobs = folder(&mut v, dir.path());
    run_files(&mut v, &mut files, jobs);
    let first = v.saved().unwrap().clone();
    set_order(&mut v, "1051", false);
    send(&mut v, SendAction::Preview);
    let jobs = send(&mut v, SendAction::Now);
    run_files(&mut v, &mut files, jobs);
    let second = v.saved().unwrap().clone();
    let check_new = queue_read(&mut v, SendAction::Queue);
    let fresh = files.execute(check_new);
    let check_old = queue_read(&mut v, SendAction::Next);
    fs::remove_file(&first.path).unwrap();
    assert!(reduce(&mut v, files.execute(check_old)).is_empty());
    assert!(reduce(&mut v, fresh).is_empty());
    let text = compose(&v, 760, 360).text();
    assert!(
        text.contains("2 из 2")
            && text.contains("№ 1050")
            && text.contains("Сохранённый файл не найден"),
        "{text}"
    );
    let text = read_page(&mut v, &mut files, SendAction::Previous);
    assert!(
        text.contains("1 из 2") && text.contains("№ 1051") && text.contains("Ждёт отправки"),
        "{text}"
    );
    let retry = send(&mut v, SendAction::Retry)
        .into_iter()
        .find_map(|e| match e {
            Effect::File(job) => Some(files.execute(job)),
            _ => None,
        })
        .unwrap();
    let old = queue_read(&mut v, SendAction::Next);
    assert!(reduce(&mut v, retry).is_empty());
    assert!(reduce(&mut v, files.execute(old)).is_empty());
    let text = compose(&v, 760, 360).text();
    assert!(
        text.contains("2 из 2")
            && text.contains("№ 1050")
            && text.contains("Сохранённый файл не найден"),
        "{text}"
    );
    assert_eq!(
        PendingSend::open(second).unwrap().target.target_order,
        Order::Number("1051".into())
    );
    assert!(!v.saving());
    files.finish().unwrap();
}

#[test]
fn a_late_empty_read_cannot_replace_the_same_files_successful_manual_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let file = save_without_order(dir.path());
    let mut files = Files::default();
    let mut v = ViewState::new(LaunchMode::View(Some(file.path.clone())), at(0));
    let jobs = reduce(&mut v, UiEvent::Start);
    run_files(&mut v, &mut files, jobs);
    act(&mut v, Action::Send);
    send(&mut v, SendAction::Folder);
    let jobs = folder(&mut v, dir.path());
    run_files(&mut v, &mut files, jobs);
    let check = queue_read(&mut v, SendAction::Queue);
    let late = files.execute(check);
    act(&mut v, Action::Back);
    choose(&mut v);
    set_order(&mut v, "1050", false);
    send(&mut v, SendAction::Preview);
    let jobs = send(&mut v, SendAction::Now);
    run_files(&mut v, &mut files, jobs);
    assert_eq!(v.saved(), Some(&file));
    assert!(reduce(&mut v, late).is_empty());
    let text = compose(&v, 760, 360).text();
    assert!(
        text.contains("Ждёт отправки") && !text.contains("Очередь не подтверждена"),
        "{text}"
    );
    let text = read_page(&mut v, &mut files, SendAction::Queue);
    assert!(text.contains("№ 1050") && !text.contains("из 2"), "{text}");
    assert!(!v.saving());
    files.finish().unwrap();
}

#[test]
fn revisiting_before_the_first_reply_coalesces_into_a_fresh_local_check() {
    let dir = tempfile::tempdir().unwrap();
    let file = save_without_order(dir.path());
    let item = prepare(file.clone(), destination()).unwrap();
    let mut files = Files::default();
    let mut v = ViewState::new(LaunchMode::View(Some(file.path.clone())), at(0));
    let jobs = reduce(&mut v, UiEvent::Start);
    run_files(&mut v, &mut files, jobs);
    act(&mut v, Action::Send);
    let first = queue_read(&mut v, SendAction::Queue);
    let stale = files.execute(first);
    fs::remove_file(queue::record_path(&file).unwrap()).unwrap();
    for _ in 0..10 {
        act(&mut v, Action::Back);
        assert!(send(&mut v, SendAction::Queue).is_empty());
    }
    let fresh = reduce(&mut v, stale);
    assert_eq!(run_files(&mut v, &mut files, fresh), 1);
    let text = compose(&v, 760, 360).text();
    assert!(
        text.contains("нет записи в очереди") && text.contains("№ 1050"),
        "{text}"
    );
    assert!(!v.saving());
    assert!(v.discovery_token().is_none());
    assert!(matches!(item.read_verified(), Err(QueueError::NotQueued)));
}

#[test]
fn a_new_confirmation_keeps_the_open_page_but_is_visible_when_returning_to_send() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = selected();
    let mut files = Files::default();
    send(&mut v, SendAction::Preview);
    send(&mut v, SendAction::Now);
    let jobs = folder(&mut v, dir.path());
    run_files(&mut v, &mut files, jobs);
    let original = v.saved().unwrap().clone();
    choose(&mut v);
    set_order(&mut v, "1050", false);
    send(&mut v, SendAction::Preview);
    let jobs = send(&mut v, SendAction::Now);
    let old = queue_read(&mut v, SendAction::Queue);
    run_files(&mut v, &mut files, jobs);
    let new = v.saved().unwrap().clone();
    assert_ne!(original.key, new.key);
    assert!(reduce(&mut v, files.execute(old)).is_empty());
    let text = compose(&v, 760, 360).text();
    assert!(
        text.contains("1 из 2")
            && text.contains(&format!("Файл сохранён · ред. {}", original.key.revision)),
        "{text}"
    );
    act(&mut v, Action::Back);
    let text = compose(&v, 760, 360).text();
    assert!(
        text.contains(&format!("Ждёт отправки · ред. {}", new.key.revision)),
        "{text}"
    );
    assert!(PendingSend::open(new).is_ok());
    files.finish().unwrap();
}

#[test]
fn retry_cannot_duplicate_a_manual_request_for_the_same_recipient_and_revision() {
    let dir = tempfile::tempdir().unwrap();
    let file = save_without_order(dir.path());
    let marker = queue::record_path(&file).unwrap();
    let mut files = Files::default();
    let mut v = ViewState::new(LaunchMode::View(Some(file.path.clone())), at(0));
    let jobs = reduce(&mut v, UiEvent::Start);
    run_files(&mut v, &mut files, jobs);
    act(&mut v, Action::Send);
    choose(&mut v);
    set_order(&mut v, "1050", false);
    send(&mut v, SendAction::Preview);
    send(&mut v, SendAction::Now);
    fs::create_dir(&marker).unwrap();
    let jobs = folder(&mut v, dir.path());
    run_files(&mut v, &mut files, jobs);
    assert!(
        compose(&v, 760, 360)
            .text()
            .contains("Файл сохранён · очереди нет")
    );
    fs::remove_dir(&marker).unwrap();

    send(&mut v, SendAction::Preview);
    let mut jobs = send(&mut v, SendAction::Now);
    assert!(send(&mut v, SendAction::Queue).is_empty());
    for _ in 0..2 {
        assert!(send(&mut v, SendAction::Retry).is_empty());
        assert!(
            compose(&v, 760, 360)
                .buttons
                .iter()
                .any(|b| b.action == Action::Delivery(SendAction::Retry) && !b.enabled)
        );
        assert_eq!(jobs.len(), 1);
        let Some(Effect::File(job)) = jobs.pop() else {
            panic!()
        };
        jobs = reduce(&mut v, files.execute(job));
    }
    assert!(jobs.is_empty());
    assert!(compose(&v, 760, 360).text().contains("Ждёт отправки"));
    assert_eq!(
        PendingSend::open(file).unwrap().target.target_order,
        Order::Number("1050".into())
    );
    assert!(!v.saving());
    files.finish().unwrap();
}

fn queued_history(folder_path: &Path, count: usize) -> (ViewState, Files, Vec<SavedRevision>) {
    let mut v = selected();
    let mut files = Files::default();
    let discovery = v.discovery_token().unwrap();
    reduce(
        &mut v,
        UiEvent::Workshops(discovery, Some(vec![workshop()])),
    );
    choose(&mut v);
    set_order(&mut v, "1050", false);
    send(&mut v, SendAction::Preview);
    send(&mut v, SendAction::Auto(Milestone::InspectionCompleted));
    let jobs = folder(&mut v, folder_path);
    run_files(&mut v, &mut files, jobs);
    let mut snapshots = Vec::new();
    for i in 0..count {
        v.session_mut()
            .unwrap()
            .apply(Event::SetNote(format!("Снимок {i}")))
            .unwrap();
        send(&mut v, SendAction::Preview);
        let jobs = send(&mut v, SendAction::Now);
        assert_eq!(run_files(&mut v, &mut files, jobs), 1);
        snapshots.push(v.saved().unwrap().clone());
    }
    assert_eq!(
        v.session().unwrap().consent(),
        Some(Milestone::InspectionCompleted)
    );
    assert!(!v.saving());
    (v, files, snapshots)
}

fn browse_without_replies(v: &mut ViewState, count: usize) -> Vec<Effect> {
    let mut jobs = send(v, SendAction::Queue);
    for _ in 1..count {
        jobs.extend(send(v, SendAction::Next));
    }
    assert!(
        jobs.iter()
            .all(|e| matches!(e, Effect::File(FileOp::Queue(_))))
    );
    jobs
}

#[test]
fn rapid_page_changes_leave_room_for_the_completed_snapshot_and_exactly_one_request() {
    let dir = tempfile::tempdir().unwrap();
    let (mut v, mut files, previous) = queued_history(dir.path(), 14);
    let mut jobs = browse_without_replies(&mut v, previous.len());
    let reads = jobs.len();
    let finish = act(&mut v, Action::Finish);
    assert!(
        v.error.is_none(),
        "После {reads} чтений потерян итоговый снимок. {:?}",
        v.error
    );
    assert!(reads <= 8);
    assert!(matches!(
        finish.as_slice(),
        [
            Effect::File(FileOp::Save(..)),
            Effect::File(FileOp::Checkpoint(..))
        ]
    ));
    jobs.extend(finish);
    assert_eq!(run_files(&mut v, &mut files, jobs), reads + 1);
    let item = PendingSend::open(v.saved().unwrap().clone()).unwrap();
    assert_eq!(item.target.target_order, Order::Number("1050".into()));
    assert_eq!(item.target.workshop.address, workshop().address);
    assert_eq!(item.snapshot.read_report().unwrap().state, State::Completed);
    assert!(item.snapshot.key.revision > previous.last().unwrap().key.revision);
    assert!(act(&mut v, Action::Finish).is_empty());
    assert!(!v.saving());
    assert!(v.session().unwrap().consent().is_none());
    files.finish().unwrap();
}

#[test]
fn only_the_last_selected_page_is_checked_when_the_manual_queue_clears() {
    let dir = tempfile::tempdir().unwrap();
    let (mut v, mut files, snapshots) = queued_history(dir.path(), 14);
    let mut jobs = browse_without_replies(&mut v, snapshots.len());
    assert_eq!(jobs.len(), 8);
    assert!(send(&mut v, SendAction::Previous).is_empty());
    fs::remove_file(&snapshots[1].path).unwrap();
    let scene = compose(&v, 760, 360);
    assert!(scene.text().contains("13 из 14"), "{}", scene.text());
    assert!(!scene.text().contains("Ждёт отправки"), "{}", scene.text());
    assert!(
        scene
            .buttons
            .iter()
            .any(|b| b.action == Action::Delivery(SendAction::Retry) && !b.enabled)
    );
    assert!(send(&mut v, SendAction::Retry).is_empty());
    let Some(Effect::File(job)) = jobs.pop() else {
        panic!()
    };
    let next = reduce(&mut v, files.execute(job));
    assert_eq!(run_files(&mut v, &mut files, next), 1);
    assert_eq!(run_files(&mut v, &mut files, jobs), 7);
    let text = compose(&v, 760, 360).text();
    assert!(
        text.contains("13 из 14") && text.contains("Сохранённый файл не найден"),
        "{text}"
    );
    assert!(v.discovery_token().is_none());
    assert!(!v.saving());
    files.finish().unwrap();
}

#[test]
fn pending_manual_exports_delay_a_page_read_and_block_explicit_retries_without_udp() {
    let dir = tempfile::tempdir().unwrap();
    let (mut v, mut files, snapshots) = queued_history(dir.path(), 1);
    for inspect in [false, true] {
        if !inspect {
            read_page(&mut v, &mut files, SendAction::Queue);
        }
        let mut jobs = vec![];
        for _ in 0..8 {
            jobs.extend(act(&mut v, Action::Save));
        }
        assert_eq!(jobs.len(), 8);
        assert!(v.error.is_none(), "{:?}", v.error);
        if inspect {
            assert!(send(&mut v, SendAction::Queue).is_empty());
            assert!(!compose(&v, 760, 360).text().contains("Ждёт отправки"));
        }
        assert!(send(&mut v, SendAction::Retry).is_empty());
        assert!(v.discovery_token().is_none());
        let Some(Effect::File(job)) = jobs.pop() else {
            panic!()
        };
        let next = reduce(&mut v, files.execute(job));
        assert_eq!(run_files(&mut v, &mut files, next), usize::from(inspect));
        assert_eq!(run_files(&mut v, &mut files, jobs), 0);
        assert!(!v.saving());
        assert_eq!(v.saved(), snapshots.first());
        assert!(compose(&v, 760, 360).text().contains("Ждёт отправки"));
        act(&mut v, Action::Back);
    }
    files.finish().unwrap();
}
