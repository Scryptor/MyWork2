//! Только ожидание и отметка времени. Тесты не запускают load-worker.
use super::*;
use crate::load::Permit;
use std::thread::sleep;
use std::time::{Duration, Instant};

const CHILD: &str = "--exact win::job::tests::fake_worker_idle --test-threads=1";

fn until(mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(8);
    while !f() {
        assert!(
            Instant::now() < end,
            "истёк срок ожидания тестового процесса"
        );
        sleep(Duration::from_millis(5));
    }
}

#[test]
fn fake_worker_idle() {
    // Без унаследованного канала обычный запуск всех тестов ничего не делает.
    if std::env::var_os(CHANNEL).is_none() {
        assert!(Mailbox::inherited().is_err());
        return;
    }
    let mailbox = Mailbox::inherited().unwrap();
    let slot = mailbox.slot();
    let mut permit = Permit::default();
    let mut flags = 0;
    let sibling = slot.sibling.load(Acquire) as HANDLE;
    // Ни дескриптор задания, ни постороннее наследуемое событие не передаются.
    if !sibling.is_null() && unsafe { GetHandleInformation(sibling, &mut flags) } != 0 {
        unsafe {
            SetEvent(sibling);
        }
    }
    slot.ready.store(true, Release);
    let until = Instant::now() + Duration::from_secs(10);
    while !permit.ended() && !slot.cancelled.load(Acquire) && Instant::now() < until {
        if slot.permits(&mut permit) {
            slot.verified.fetch_add(1, Release);
        }
        sleep(Duration::from_millis(5));
    }
    slot.test_exit.store(monotonic_ms(), Release);
    if slot.work.load(Acquire) != 9 {
        slot.finished.store(true, Release);
    }
}

fn start(job: &Job) -> Child {
    let path = std::env::current_exe().unwrap();
    let child = job
        .spawn(&path, CHILD, |slot| {
            assert_eq!(slot.deadline.load(Acquire), 0);
        })
        .unwrap();
    until(|| child.slot().ready.load(Acquire));
    assert_eq!(child.slot().verified.load(Acquire), 0);
    child
}

#[test]
fn running_idle_process_cannot_outlive_a_paused_controller_lease() {
    let job = Job::new().unwrap();
    let children = [start(&job), start(&job), start(&job)];
    let at = monotonic_ms();
    for child in &children {
        child.slot().deadline.store(at + 600, Release);
    }
    for child in &children {
        until(|| child.exited());
        let slot = child.slot();
        assert!(slot.verified.load(Acquire) > 0);
        let stopped = slot.test_exit.load(Acquire);
        assert!(
            (at + 600..=at + 1000).contains(&stopped),
            "{at} / {stopped}"
        );
    }
}

#[test]
fn a_late_grant_reaches_the_child_already_expired() {
    let job = Job::new().unwrap();
    let child = start(&job);
    child.slot().deadline.store(monotonic_ms() - 1, Release);
    until(|| child.exited());
    assert_eq!(child.slot().verified.load(Acquire), 0);
}

#[test]
fn explicit_stop_is_acknowledged_and_never_renews() {
    let job = Job::new().unwrap();
    let child = start(&job);
    child.slot().deadline.store(monotonic_ms() + 600, Release);
    until(|| child.slot().verified.load(Acquire) >= 2);
    child.cancel();
    child.slot().deadline.store(monotonic_ms() + 600, Release);
    until(|| child.exited());
    assert!(child.slot().test_exit.load(Acquire) > 0);
    assert!(child.completed());
}

#[test]
fn dropping_the_sole_owner_terminates_the_child_without_inheriting_other_handles() {
    let job = Job::new().unwrap();
    let mut flags = 0;
    assert_ne!(
        unsafe { GetHandleInformation(job.0.as_raw_handle(), &mut flags) },
        0
    );
    assert_eq!(flags & HANDLE_FLAG_INHERIT, 0);
    let attributes = inheritance();
    let extra = unsafe { OwnedHandle::from_raw_handle(CreateEventW(&attributes, 1, 0, null())) };
    let child = job
        .spawn(&std::env::current_exe().unwrap(), CHILD, |slot| {
            slot.sibling.store(extra.as_raw_handle() as u64, Release);
        })
        .unwrap();
    until(|| child.slot().ready.load(Acquire));
    assert_eq!(
        unsafe { WaitForSingleObject(extra.as_raw_handle(), 0) },
        WAIT_TIMEOUT
    );
    child.slot().deadline.store(monotonic_ms() + 600, Release);
    until(|| child.slot().verified.load(Acquire) > 0);
    drop(job);
    until(|| child.exited());
    assert_eq!(child.slot().test_exit.load(Acquire), 0);
    assert!(!child.completed());
}

#[test]
fn an_unlaunchable_member_does_not_orphan_its_siblings() {
    let job = Job::new().unwrap();
    let child = start(&job);
    let missing = std::env::current_exe()
        .unwrap()
        .with_file_name("no-such-load-worker.exe");
    assert!(job.spawn(&missing, CHILD, |_| {}).is_err());
    drop(job);
    until(|| child.exited());
}

#[test]
fn rejected_job_retains_the_suspended_process_until_termination_is_confirmed() {
    let event = unsafe { CreateEventW(null(), 1, 0, null()) };
    assert!(!event.is_null());
    // Это действительный дескриптор события. Присоединить процесс к нему
    // как к заданию нельзя, поток исполнителя не должен возобновиться.
    let invalid = Job(
        unsafe { OwnedHandle::from_raw_handle(event) },
        Default::default(),
    );
    assert!(
        invalid
            .spawn(&std::env::current_exe().unwrap(), CHILD, |_| {})
            .is_err()
    );
    let process = invalid.failed_process().unwrap();
    until(|| unsafe { WaitForSingleObject(process.as_raw_handle(), 0) == WAIT_OBJECT_0 });
}

#[test]
fn exit_zero_after_a_block_without_the_final_acknowledgement_is_an_error() {
    let job = Job::new().unwrap();
    let child = job
        .spawn(&std::env::current_exe().unwrap(), CHILD, |slot| {
            slot.work.store(9, Release);
        })
        .unwrap();
    until(|| child.slot().ready.load(Acquire));
    child.slot().deadline.store(monotonic_ms() + 600, Release);
    until(|| child.slot().verified.load(Acquire) > 0);
    child.cancel();
    until(|| child.exited());
    assert!(child.slot().test_exit.load(Acquire) > 0);
    assert!(!child.completed());
}
