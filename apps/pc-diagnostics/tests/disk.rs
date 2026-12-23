#[allow(dead_code)]
mod support;
use pcd::{checks::disk::*, ui::*, *};
use std::sync::atomic::Ordering;
use support::at;

fn act(v: &mut ViewState, a: Action) -> Vec<Effect> {
    reduce(v, UiEvent::Action(a))
}

fn show(v: &mut ViewState) -> Scene {
    let mut last = None;
    for (w, h) in [(1280, 720), (896, 420), (760, 360)] {
        let scene = compose(v, w, h);
        for (i, b) in scene.buttons.iter().enumerate() {
            assert!(b.bounds.inside(w, h), "{b:?}");
            for other in &scene.buttons[..i] {
                assert!(!b.bounds.overlaps(other.bounds), "{b:?} and {other:?}");
            }
        }
        last = Some(scene);
    }
    last.unwrap()
}

fn enabled(v: &mut ViewState, a: Action) -> bool {
    show(v).buttons.iter().any(|b| b.action == a && b.enabled)
}

fn state(access: Access) -> ViewState {
    let mut v = ViewState::new(LaunchMode::Inspect, at(0));
    reduce(&mut v, UiEvent::Start);
    reduce(&mut v, UiEvent::Access(access));
    act(&mut v, Action::All);
    assert!(enabled(&mut v, Action::Check(CheckId::StorageRead)));
    v
}

fn target(number: u32) -> DiskTarget {
    DiskTarget {
        id: Uuid::new_v4(),
        number,
        serial: format!("DEMO{number}"),
        healthy: Some(true),
        program: false,
    }
}
fn list(rows: Vec<DiskTarget>, reports: Option<Vec<u32>>) -> DiskList {
    let devices = rows
        .iter()
        .map(|d| {
            let mut disk =
                FoundDevice::new(&format!("lab{}", d.number), "disk", "Демонстрационный диск");
            disk.witness = Some(d.serial.clone());
            disk.set("serial", "wmi", Ok(Scalar::Text(d.serial.clone())));
            (d.number, disk)
        })
        .collect();
    DiskList::new(rows, devices, reports)
}

fn begin(v: &mut ViewState) -> DiskJob {
    let mut effects = act(v, Action::Check(CheckId::StorageRead));
    let Some(Effect::ListDisks(token, _)) = effects.pop() else {
        panic!("no list")
    };
    let disk = target(7);
    let id = disk.id;
    reduce(
        v,
        UiEvent::DiskList(token, Ok(list(vec![disk], Some(vec![9, 1])))),
    );
    let select = Action::Disk(DiskAction::Select(id));
    let start = Action::Disk(DiskAction::Read(id));
    assert!(enabled(v, select));
    assert!(!enabled(v, start));
    assert!(act(v, start).is_empty());
    assert!(act(v, select).is_empty());
    assert!(enabled(v, start));
    let mut effects = act(v, start);
    let Some(Effect::ReadDisk(job)) = effects.pop() else {
        panic!("no probe")
    };
    assert_eq!(job.id, id);
    assert!(act(v, start).is_empty());
    assert!(!enabled(v, Action::Skip));
    assert!(enabled(v, Action::Stop));
    *job
}

#[test]
fn disk_read_is_separate_explicit_and_needs_trusted_access() {
    let mut v = state(Access::Declined);
    assert!(act(&mut v, Action::Check(CheckId::StorageRead)).is_empty());
    assert!(show(&mut v).text().contains("доступ"));
    assert!(enabled(&mut v, Action::RetryAccess));
    assert!(enabled(&mut v, Action::Disk(DiskAction::Unavailable)));
    act(&mut v, Action::Disk(DiskAction::Unavailable));
    let check = &v.report().unwrap().checks[0];
    assert_eq!(check.status, CheckStatus::Denied);
    assert_eq!(check.method, Method::Automatic);
    assert!(report::encode(&v.session_mut().unwrap().snapshot(at(8000))).is_ok());
}

#[test]
fn drive_selection_requires_matching_identity_and_is_invalidated_by_refresh() {
    let mut v = state(Access::Ready);
    let Some(Effect::ListDisks(token, _)) = act(&mut v, Action::Check(CheckId::StorageRead)).pop()
    else {
        panic!()
    };
    let good = target(3);
    let id = good.id;
    let mut rows: Vec<_> = (0..23).map(target).collect();
    rows[0].healthy = None;
    rows[1].program = true;
    rows[3] = good;
    let first = rows[0].id;
    let last = rows.last().unwrap().id;
    reduce(
        &mut v,
        UiEvent::DiskList(token, Ok(list(rows, Some(vec![2])))),
    );
    assert!(!enabled(&mut v, Action::Disk(DiskAction::Select(first))));
    assert!(act(&mut v, Action::Disk(DiskAction::Read(first))).is_empty());
    assert!(enabled(&mut v, Action::LastPage));
    act(&mut v, Action::LastPage);
    assert!(enabled(&mut v, Action::Disk(DiskAction::Select(last))));
    act(&mut v, Action::Disk(DiskAction::Select(last)));
    let Some(Effect::ListDisks(new, _)) = act(&mut v, Action::Disk(DiskAction::Refresh)).pop()
    else {
        panic!()
    };
    let other = target(3);
    let changed = other.id;
    let mut stale = FoundDevice::new("other", "disk", "Диск");
    stale.witness = Some("DIFFERENT".into());
    reduce(
        &mut v,
        UiEvent::DiskList(
            new,
            Ok(DiskList::new(vec![other], vec![(3, stale)], Some(vec![]))),
        ),
    );
    assert!(!enabled(&mut v, Action::Disk(DiskAction::Select(changed))));
    assert!(act(&mut v, Action::Disk(DiskAction::Read(last))).is_empty());
    assert!(act(&mut v, Action::Disk(DiskAction::Read(id))).is_empty());
}

#[test]
fn cancel_does_not_allow_a_repeat_until_confirmed_and_progress_is_kept() {
    let mut v = state(Access::Ready);
    let job = begin(&mut v);
    let mut result = DiskResult {
        id: job.id,
        code: DiskCode::Running,
        bytes: 4096,
        duration_ms: 17,
    };
    reduce(&mut v, UiEvent::DiskFinished(job.token, Ok(result)));
    assert!(show(&mut v).text().contains("4096"));
    act(&mut v, Action::Stop);
    assert!(job.cancel.load(Ordering::Acquire));
    for action in [
        Action::Skip,
        Action::Repeat,
        Action::Full,
        Action::Finish,
        Action::Charts,
    ] {
        assert!(act(&mut v, action).is_empty());
        assert_eq!(v.page, Page::Test(CheckId::StorageRead));
    }
    result.code = DiskCode::Cancelled;
    reduce(&mut v, UiEvent::DiskFinished(Uuid::new_v4(), Ok(result)));
    assert_eq!(v.report().unwrap().checks[0].status, CheckStatus::Running);
    reduce(&mut v, UiEvent::DiskFinished(job.token, Ok(result)));
    assert_eq!(v.page, Page::Result(0));
    let check = &v.report().unwrap().checks[0];
    assert!(check.device.is_some());
    assert_eq!(check.status, CheckStatus::Interrupted);
    assert_eq!(check.details.tested_bytes, Some(4096));
    assert_eq!(check.details.duration_ms, Some(17));
    assert!(show(&mut v).text().contains("4096"));
    assert!(matches!(
        act(&mut v, Action::Repeat).pop(),
        Some(Effect::ListDisks(..))
    ));
    assert!(v.report().unwrap().checks[1].device.is_none());
    report::encode(&v.session_mut().unwrap().snapshot(at(8000))).unwrap();
}

#[test]
fn result_is_an_observation_of_actual_bytes_and_errors_never_a_health_verdict() {
    for (code, status, bytes) in [
        (DiskCode::Complete, CheckStatus::Observed, 16 * 1024 * 1024),
        (DiskCode::Timeout, CheckStatus::Unavailable, 8192),
        (DiskCode::Error, CheckStatus::Error, 4096),
        (DiskCode::Changed, CheckStatus::Interrupted, 0),
        (DiskCode::Denied, CheckStatus::Denied, 0),
    ] {
        let mut v = state(Access::Ready);
        let job = begin(&mut v);
        let result = DiskResult {
            id: job.id,
            code,
            bytes,
            duration_ms: 1000,
        };
        reduce(&mut v, UiEvent::DiskFinished(job.token, Ok(result)));
        let check = &v.report().unwrap().checks[0];
        assert_eq!(check.status, status);
        assert_eq!(check.details.tested_bytes, Some(bytes));
        assert_eq!(check.details.duration_ms, Some(1000));
        assert_eq!(
            check.details.errors,
            Some(u64::from(code == DiskCode::Error))
        );
        report::encode(&v.session_mut().unwrap().snapshot(at(8000))).unwrap();
    }
}

#[test]
fn missing_acknowledgement_blocks_new_reads_and_preserves_partial_count() {
    let mut v = state(Access::Ready);
    let job = begin(&mut v);
    let progress = DiskResult {
        id: job.id,
        code: DiskCode::Running,
        bytes: 32768,
        duration_ms: 7200,
    };
    reduce(&mut v, UiEvent::DiskFinished(job.token, Ok(progress)));
    reduce(
        &mut v,
        UiEvent::DiskFinished(job.token, Err(DiskError::Unconfirmed)),
    );
    assert_eq!(v.report().unwrap().checks[0].status, CheckStatus::Error);
    assert_eq!(
        v.report().unwrap().checks[0].details.tested_bytes,
        Some(32768)
    );
    assert!(show(&mut v).text().contains("не подтверждена"));
    assert!(act(&mut v, Action::Repeat).is_empty());
    assert!(act(&mut v, Action::Check(CheckId::StorageRead)).is_empty());
    assert!(act(&mut v, Action::New).is_empty());
    report::encode(&v.session_mut().unwrap().snapshot(at(8000))).unwrap();
}

#[test]
fn saving_to_a_new_medium_invalidates_the_list_before_reading() {
    let mut v = state(Access::Ready);
    let Some(Effect::ListDisks(token, _)) = act(&mut v, Action::Check(CheckId::StorageRead)).pop()
    else {
        panic!()
    };
    let selected = target(3);
    let id = selected.id;
    reduce(
        &mut v,
        UiEvent::DiskList(token, Ok(list(vec![selected], Some(vec![])))),
    );
    act(&mut v, Action::Disk(DiskAction::Select(id)));
    assert!(enabled(&mut v, Action::Disk(DiskAction::Read(id))));
    act(&mut v, Action::Save);
    let folder = std::env::temp_dir().join("demo-7");
    v.input = folder.to_string_lossy().into();
    let effects = act(&mut v, Action::Apply);
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, Effect::File(FileOp::Save(..))))
    );
    assert!(!enabled(&mut v, Action::Disk(DiskAction::Read(id))));
    let Some(Effect::ListDisks(token, folders)) =
        act(&mut v, Action::Disk(DiskAction::Refresh)).pop()
    else {
        panic!()
    };
    assert_eq!(folders, vec![folder]);
    let changed = target(3);
    let id = changed.id;
    reduce(
        &mut v,
        UiEvent::DiskList(token, Ok(list(vec![changed], Some(vec![0, 3])))),
    );
    assert!(!enabled(&mut v, Action::Disk(DiskAction::Select(id))));
    assert!(act(&mut v, Action::Disk(DiskAction::Read(id))).is_empty());
}

#[test]
fn selected_disk_remains_explicit_after_an_attempt_begins() {
    let mut v = state(Access::Ready);
    let job = begin(&mut v);
    let text = show(&mut v).text();
    assert!(text.contains("№7") && text.contains("DEMO7"), "{text}");
    act(&mut v, Action::Save);
    assert!(enabled(&mut v, Action::Stop));
    act(&mut v, Action::Stop);
    assert!(job.cancel.load(Ordering::Acquire));
}

#[test]
fn waiting_for_an_old_disk_request_does_not_block_independent_checks_or_their_repeats() {
    let mut v = state(Access::Ready);
    let job = begin(&mut v);
    reduce(
        &mut v,
        UiEvent::DiskFinished(job.token, Err(DiskError::Unconfirmed)),
    );
    for check in [CheckId::KeyboardKeys, CheckId::CameraPreview] {
        assert!(act(&mut v, Action::Check(check)).is_empty());
        assert_eq!(v.page, Page::Test(check));
        act(&mut v, Action::Skip);
        assert!(act(&mut v, Action::Repeat).is_empty());
        assert_eq!(v.page, Page::Test(check));
        act(&mut v, Action::Skip);
    }
    assert!(act(&mut v, Action::Check(CheckId::StorageRead)).is_empty());
    assert_eq!(v.report().unwrap().checks.len(), 5);
    assert_eq!(v.report().unwrap().checks[0].status, CheckStatus::Error);
    assert!(show(&mut v).text().contains("не подтверждена"));
}

#[test]
fn a_late_closure_is_bound_to_the_failed_attempt_and_prompts_for_access_once() {
    let mut v = state(Access::Ready);
    let mut stale = Uuid::new_v4();
    for index in 0..2 {
        let job = begin(&mut v);
        reduce(&mut v, UiEvent::DiskClosed(stale));
        reduce(
            &mut v,
            UiEvent::DiskFinished(
                job.token,
                Ok(DiskResult {
                    id: job.id,
                    code: DiskCode::Running,
                    bytes: 4096,
                    duration_ms: 40,
                }),
            ),
        );
        reduce(
            &mut v,
            UiEvent::DiskFinished(job.token, Err(DiskError::Unconfirmed)),
        );
        let saved_check = v.report().unwrap().checks[index].clone();
        assert_eq!(saved_check.details.tested_bytes, Some(4096));
        assert_eq!(saved_check.status, CheckStatus::Error);
        assert!(reduce(&mut v, UiEvent::DiskClosed(stale)).is_empty());
        assert!(!enabled(&mut v, Action::RetryAccess));
        assert!(!enabled(&mut v, Action::Repeat));
        assert!(act(&mut v, Action::RetryAccess).is_empty());
        assert!(act(&mut v, Action::Repeat).is_empty());
        assert_eq!(v.page, Page::Result(index));
        assert!(reduce(&mut v, UiEvent::DiskClosed(job.token)).is_empty());
        assert!(show(&mut v).text().contains("Повторите запрос"));
        assert_eq!(v.access, Access::Unavailable);
        assert!(enabled(&mut v, Action::RetryAccess));
        assert!(matches!(
            act(&mut v, Action::RetryAccess).as_slice(),
            [Effect::RequestAccess]
        ));
        assert!(reduce(&mut v, UiEvent::DiskClosed(job.token)).is_empty());
        assert_eq!(v.access, Access::Requesting);
        reduce(&mut v, UiEvent::Access(Access::Ready));
        assert_eq!(v.report().unwrap().checks[index], saved_check);
        stale = job.token;
    }
    assert!(matches!(
        act(&mut v, Action::Repeat).as_slice(),
        [Effect::ListDisks(..)]
    ));
    assert_eq!(v.report().unwrap().checks.len(), 3);
}

#[test]
fn late_disk_exit_allows_changing_the_report_folder_and_starting_another_inspection() {
    let mut v = state(Access::Ready);
    let temp = tempfile::tempdir().unwrap();
    let mut files = Files::default();
    let mut finish = |v: &mut ViewState, effects: Vec<Effect>| {
        let mut jobs: std::collections::VecDeque<_> = effects.into();
        while let Some(Effect::File(job)) = jobs.pop_front() {
            jobs.extend(reduce(v, files.execute(job)));
        }
        assert!(!v.saving());
    };
    act(&mut v, Action::Check(CheckId::KeyboardKeys));
    act(&mut v, Action::Skip);
    act(&mut v, Action::Folder);
    v.input = temp.path().join("до").to_string_lossy().to_string();
    let jobs = act(&mut v, Action::Apply);
    finish(&mut v, jobs);
    let job = begin(&mut v);
    let jobs = reduce(
        &mut v,
        UiEvent::DiskFinished(job.token, Err(DiskError::Unconfirmed)),
    );
    finish(&mut v, jobs);
    let jobs = act(&mut v, Action::Save);
    assert!(matches!(jobs.first(), Some(Effect::File(FileOp::Save(..)))));
    finish(&mut v, jobs);
    let earlier = v.saved().unwrap().clone();
    assert_eq!(
        earlier.read_report().unwrap().checks[1].status,
        CheckStatus::Error
    );
    let jobs = act(&mut v, Action::Finish);
    finish(&mut v, jobs);
    act(&mut v, Action::Back);
    let id = v.report().unwrap().report_id;
    assert!(act(&mut v, Action::New).is_empty());
    assert_eq!(v.report().unwrap().report_id, id);
    act(&mut v, Action::Folder);
    v.input = temp.path().join("после").to_string_lossy().to_string();
    assert!(act(&mut v, Action::Apply).is_empty());
    assert_eq!(v.panel, Some(Panel::Folder));
    reduce(&mut v, UiEvent::DiskClosed(job.token));
    assert!(show(&mut v).text().contains("Повторите запрос"));
    assert!(v.error.is_none());
    let jobs = act(&mut v, Action::Apply);
    assert!(matches!(jobs.first(), Some(Effect::File(FileOp::Save(..)))));
    finish(&mut v, jobs);
    assert_eq!(
        v.saved().unwrap().path.parent().unwrap(),
        temp.path().join("после")
    );
    assert!(earlier.read_verified().is_ok());
    assert!(matches!(
        act(&mut v, Action::New).as_slice(),
        [Effect::File(FileOp::Release)]
    ));
    assert!(v.report().is_none());
    assert!(enabled(&mut v, Action::RetryAccess));
    files.finish().unwrap();
}
