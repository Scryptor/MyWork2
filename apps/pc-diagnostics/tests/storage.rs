mod support;

use std::{
    fs::{self, File},
    io::{self, Cursor, Write},
    path::{Path, PathBuf},
    sync::{Arc, Barrier},
};

use pcd::{report::*, *};
use sha2::{Digest, Sha256};
use support::*;
use tempfile::{TempPath, tempdir};

fn snapshot(revision: u32) -> Arc<Report> {
    let mut report: Report =
        serde_json::from_slice(include_bytes!("fixtures/v1/report.json")).unwrap();
    report.revision = revision;
    report.samples = include_str!("fixtures/v1/samples.ndjson")
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    Arc::new(report)
}

fn files(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mwdiag"))
        })
        .collect()
}

fn working_dir(dir: &Path) -> PathBuf {
    dir.join(format!(".mwdiag-{ID}"))
}

// Файловая система и все проверки настоящие. Прерываем лишь одну операцию носителя.
struct BrokenWrite(io::ErrorKind);
impl ExportMedia for BrokenWrite {
    fn write(&self, file: &mut File, bytes: &[u8]) -> io::Result<()> {
        file.write_all(&bytes[..bytes.len() / 2])?;
        Err(self.0.into())
    }
}

#[test]
fn lost_media_keeps_previous_revision() {
    let dir = tempdir().unwrap();
    let first = Store::new(dir.path()).unwrap().save(snapshot(1)).unwrap();
    let original = fs::read(&first.path).unwrap();
    for error in [
        io::ErrorKind::StorageFull,
        io::ErrorKind::PermissionDenied,
        io::ErrorKind::NotConnected,
    ] {
        let offline = Store::with_media(dir.path(), BrokenWrite(error)).unwrap();
        assert!(offline.save(snapshot(2)).is_err());
        assert_eq!(files(dir.path()), std::slice::from_ref(&first.path));
        let item = recover(dir.path()).unwrap().pop().unwrap();
        let recovered = item.latest.unwrap().key;
        assert_eq!(recovered.revision, 1);
        assert!(item.working.is_none());
        assert_eq!(first.read_verified().unwrap(), original);
    }
    let mut changed = (*snapshot(2)).clone();
    changed.note.clear();
    let store = Store::new(dir.path()).unwrap();
    assert!(matches!(
        store.save(Arc::new(changed)),
        Err(SaveError::Conflict)
    ));
    assert_eq!(store.save(snapshot(2)).unwrap().key.revision, 2);
}

struct Disconnected;
impl ExportMedia for Disconnected {
    fn publish(&self, source: TempPath, path: &Path) -> io::Result<()> {
        source.persist_noclobber(path).unwrap();
        Err(io::ErrorKind::NotConnected.into())
    }
}

#[test]
fn published_before_disconnect_is_verified_once() {
    let dir = tempdir().unwrap();
    let first = Store::new(dir.path()).unwrap().save(snapshot(1)).unwrap();
    let offline = Store::with_media(dir.path(), Disconnected).unwrap();
    let second = snapshot(2);
    assert!(matches!(
        offline.save(second.clone()),
        Err(SaveError::Uncertain)
    ));
    let item = recover(dir.path()).unwrap().pop().unwrap();
    let saved = item.latest.unwrap();
    assert_eq!(saved.key.revision, 2);
    assert!(item.working.is_none());
    let bytes = saved.read_verified().unwrap();
    assert_eq!(decode(Cursor::new(&bytes)).unwrap(), *second);
    assert_eq!(offline.save(second.clone()).unwrap(), saved);
    assert_eq!(Store::new(dir.path()).unwrap().save(second).unwrap(), saved);
    assert_eq!(saved.read_verified().unwrap(), bytes);
    assert_eq!(files(dir.path()).len(), 2);
    assert!(first.read_verified().is_ok());
}

struct Damaged;
impl ExportMedia for Damaged {
    fn write(&self, file: &mut File, bytes: &[u8]) -> io::Result<()> {
        file.write_all(&bytes[..bytes.len() / 2])
    }
}

#[test]
fn verify_staged_and_published_bytes() {
    let dir = tempdir().unwrap();
    let bad = Store::with_media(dir.path(), Damaged).unwrap();
    assert!(bad.save(snapshot(1)).is_err());
    assert!(files(dir.path()).is_empty());
    let store = Store::new(dir.path()).unwrap();
    let first = store.save(snapshot(1)).unwrap();
    let second = store.save(snapshot(2)).unwrap();
    fs::write(&second.path, b"PK").unwrap();
    assert!(second.read_verified().is_err());
    assert!(store.save(snapshot(2)).is_err());
    assert_eq!(files(dir.path()).len(), 2);
    assert_eq!(
        recover(dir.path()).unwrap().pop().unwrap().latest.unwrap(),
        first
    );
}

#[test]
fn filenames_are_safe_and_no_export_is_replaced() {
    let root = tempdir().unwrap();
    let dir = root.path().join("Отчёты №1");
    fs::create_dir(&dir).unwrap();
    let store = Store::new(&dir).unwrap();
    let existing = dir.join("1050_before_20261222T101500Z_12ac347e_r0001.mwdiag");
    fs::write(&existing, b"other").unwrap();
    let saved = store.save(snapshot(1)).unwrap();
    assert_ne!(saved.path, existing);
    assert_eq!(fs::read(&existing).unwrap(), b"other");
    assert_eq!(saved.path.parent(), Some(dir.as_path()));
    assert_eq!(saved, store.save(snapshot(1)).unwrap());
    assert_eq!(
        saved.sha256,
        <[u8; 32]>::from(Sha256::digest(fs::read(&saved.path).unwrap()))
    );
    for (revision, order, name) in [
        (
            2,
            None,
            "no-order_before_20261222T101500Z_12ac347e_r0002.mwdiag",
        ),
        (
            3,
            Some(Order::Barcode("00/..:абв".into())),
            "barcode_before_20261222T101500Z_12ac347e_r0003.mwdiag",
        ),
        (
            4,
            Some(Order::Number("100".into())),
            "100_before_20261222T101500Z_12ac347e_r0004.mwdiag",
        ),
    ] {
        let mut r = (*snapshot(revision)).clone();
        r.order = order;
        assert_eq!(store.save(Arc::new(r)).unwrap().path, dir.join(name));
    }
    let mut other = (*snapshot(1)).clone();
    other.stage = Stage::After;
    assert!(Store::new(&dir).unwrap().save(Arc::new(other)).is_err());
    assert_eq!(files(&dir).len(), 5);
    assert!(Store::new(&existing).is_err());
}

#[test]
fn copied_archive_keeps_original_zip_bytes_and_requires_original_key() {
    let source = tempdir().unwrap();
    let dir = tempdir().unwrap();
    let path = source.path().join("другой файл.mwdiag");
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("report.json", options).unwrap();
    zip.write_all(include_bytes!("fixtures/v1/report.json"))
        .unwrap();
    zip.start_file("samples.ndjson", options).unwrap();
    zip.write_all(include_bytes!("fixtures/v1/samples.ndjson"))
        .unwrap();
    let raw = zip.finish().unwrap().into_inner();
    assert_ne!(encode(&snapshot(2)).unwrap(), raw);
    fs::write(&path, &raw).unwrap();
    let original = SavedRevision::open(&path).unwrap();
    assert_eq!(files(source.path()).len(), 1);
    let store = Store::new(dir.path()).unwrap();
    let copy = store.save_copy(&original).unwrap();
    assert_eq!(copy.key, original.key);
    assert_eq!(copy.sha256, original.sha256);
    assert_eq!(copy.read_verified().unwrap(), raw);
    assert_eq!(store.save(snapshot(2)).unwrap(), copy);
    let mut wrong = original.clone();
    wrong.key.revision += 1;
    assert!(wrong.read_verified().is_err());
    assert!(store.save_copy(&wrong).is_err());
    fs::write(&path, encode(&snapshot(2)).unwrap()).unwrap();
    assert!(original.read_verified().is_err());
    assert!(store.save_copy(&original).is_err());
    assert_eq!(copy.read_verified().unwrap(), raw);
}

#[test]
fn canceled_note_edit_preserves_the_public_snapshot() {
    let mut session = Session::start(ID, at(0), CollectionMode::Selected);
    session.apply(Event::SetNote("Проверить".into())).unwrap();
    let before = session.snapshot(at(100));
    session.apply(Event::SetNote("Отмена".into())).unwrap();
    session.apply(Event::SetNote("Проверить".into())).unwrap();
    assert_eq!(session.snapshot(at(800)), before);
    session
        .apply(check(CheckId::CameraPreview, None, CheckStatus::Pending))
        .unwrap();
    assert_eq!(session.snapshot(at(900)).revision, 2);
}

fn active() -> Report {
    let mut session = Session::start(ID, at(0), CollectionMode::Full);
    let start = stress(&mut session);
    session.apply(start).unwrap();
    session
        .apply(check(CheckId::CameraPreview, None, CheckStatus::Pending))
        .unwrap();
    session
        .apply(check(CheckId::WifiConnection, None, CheckStatus::Running))
        .unwrap();
    let mut report = (*session.snapshot(at(2_500))).clone();
    report.samples = vec![
        Sample {
            t_ms: 0,
            values: vec![Some(55.)],
        },
        Sample {
            t_ms: 2_000,
            values: vec![None],
        },
    ];
    report
}

fn next_sample(report: &mut Report, t_ms: u64) {
    report.elapsed_ms = t_ms;
    report.captured_at = at(t_ms).utc;
    report.samples.push(Sample {
        t_ms,
        values: vec![Some(56.)],
    });
}

#[test]
fn idle_session_before_first_snapshot_and_one_writer() {
    let dir = tempdir().unwrap();
    let mut session = Session::start(ID, at(0), CollectionMode::Selected);
    session.apply(Event::Tick(at(4_000))).unwrap();
    let mut writer = CheckpointStore::new(dir.path(), ID).unwrap();
    writer.append(session.checkpoint(0).unwrap()).unwrap();
    assert!(matches!(
        CheckpointStore::new(dir.path(), ID),
        Err(SaveError::Busy)
    ));
    assert!(matches!(
        Store::new(dir.path()).unwrap().save(snapshot(1)),
        Err(SaveError::Busy)
    ));
    assert!(matches!(recover(dir.path()), Err(SaveError::Busy)));
    assert_eq!(session.snapshot(at(4_500)).revision, 1);
    drop(writer);
    let item = recover(dir.path()).unwrap().pop().unwrap();
    assert_eq!(item.reserved, 0);
    assert!(item.latest.is_none());
    let recovered = item.working.unwrap().report;
    assert_eq!(recovered.elapsed_ms, 4_000);
    assert_eq!(recovered.baseline, None);
    assert_eq!(recovered.state, State::Interrupted);
    assert_eq!(recovered.run.state, RunState::NotStarted);
    assert!(files(dir.path()).is_empty());
    assert_eq!(
        encode(&recovered).unwrap(),
        encode(&decode(Cursor::new(encode(&recovered).unwrap())).unwrap()).unwrap()
    );
}

#[test]
fn crash_interrupts_active_load_and_all_unfinished_checks() {
    let dir = tempdir().unwrap();
    let mut writer = CheckpointStore::new(dir.path(), ID).unwrap();
    writer
        .append(CheckpointDelta::from_report(&active(), 0).unwrap())
        .unwrap();
    drop(writer);
    let item = recover(dir.path()).unwrap().pop().unwrap();
    assert_eq!(item.report_id, ID);
    let r = item.working.unwrap().report;
    assert_ne!(r.report_id, ID);
    assert_eq!(r.stop_reason, Some(InterruptReason::Crash));
    assert_eq!(r.run.state, RunState::Interrupted);
    assert_eq!(r.run.stop_reason, Some(StopReason::Crash));
    assert_eq!(r.run.stopped_at_ms, Some(2_500));
    assert_eq!(r.run.phases.last().unwrap().end_ms, Some(2_500));
    assert_eq!(r.samples.last().unwrap().t_ms, 2_000);
    assert!(r.events.iter().any(|e| e.kind == "stop_unconfirmed"));
    assert!(!r.events.iter().any(|e| e.kind == "workers_stopped"));
    assert_eq!(
        r.checks.iter().map(|c| c.status).collect::<Vec<_>>(),
        [CheckStatus::Interrupted; 2]
    );
    assert!(
        r.collection
            .groups
            .values()
            .all(|s| *s == GroupState::Interrupted)
    );
    validate(&r).unwrap();
}

#[test]
fn torn_tail_uses_last_valid_generation() {
    let dir = tempdir().unwrap();
    let mut r = active();
    let saved = Store::new(dir.path())
        .unwrap()
        .save(Arc::new(r.clone()))
        .unwrap();
    r.run.phases.last_mut().unwrap().end_ms = Some(2_500);
    r.run.state = RunState::Protected;
    r.run.stop_reason = Some(StopReason::SensorLost);
    r.run.stopped_at_ms = Some(2_500);
    r.run.phases.push(Phase {
        phase: PhaseKind::Cooldown,
        start_ms: 2_500,
        end_ms: None,
    });
    r.revision = 2;
    let mut writer = CheckpointStore::new(dir.path(), ID).unwrap();
    writer
        .append(CheckpointDelta::from_report(&r, 0).unwrap())
        .unwrap();
    let work = working_dir(dir.path());
    let samples_path = work.join("samples.ndjson");
    let original = fs::read(&samples_path).unwrap();
    r.revision = 3;
    next_sample(&mut r, 4_000);
    writer
        .append(CheckpointDelta::from_report(&r, writer.rows()).unwrap())
        .unwrap();
    assert_eq!(writer.rows(), 3);
    drop(writer);
    let all = fs::read(&samples_path).unwrap();
    assert!(all.starts_with(&original));
    fs::write(&samples_path, &all[..all.len() - 5]).unwrap();
    let item = recover(dir.path()).unwrap().pop().unwrap();
    assert_eq!(item.reserved, 3);
    assert_eq!(item.working.unwrap().generation, 1);
    fs::write(work.join("state.0"), b"broken").unwrap();
    let item = recover(dir.path()).unwrap().pop().unwrap();
    assert_eq!(item.reserved, 3);
    assert_eq!(item.latest.as_ref().unwrap(), &saved);
    let working = item.working.unwrap();
    assert_eq!(working.generation, 1);
    let restored = &working.report;
    assert_ne!(restored.report_id, ID);
    assert_eq!(restored.baseline, Some(saved.key));
    assert_eq!(restored.run.state, RunState::Protected);
    assert_eq!(restored.run.stop_reason, Some(StopReason::SensorLost));
    assert_eq!(restored.run.stopped_at_ms, Some(2_500));
    assert_eq!(restored.run.phases.last().unwrap().end_ms, Some(2_500));
    assert_eq!(restored.samples, r.samples[..2]);
    validate(restored).unwrap();
}

#[test]
fn checksum_rejects_a_well_formed_but_altered_sample_and_bad_state() {
    let dir = tempdir().unwrap();
    let mut writer = CheckpointStore::new(dir.path(), ID).unwrap();
    let mut r = active();
    writer
        .append(CheckpointDelta::from_report(&r, 0).unwrap())
        .unwrap();
    next_sample(&mut r, 3_000);
    writer
        .append(CheckpointDelta::from_report(&r, writer.rows()).unwrap())
        .unwrap();
    let work = working_dir(dir.path());
    let samples = work.join("samples.ndjson");
    drop(writer);
    let valid = fs::read_to_string(&samples).unwrap();
    fs::write(&samples, valid.replace("56.0", "57.0")).unwrap();
    assert_eq!(
        recover(dir.path()).unwrap()[0]
            .working
            .as_ref()
            .unwrap()
            .generation,
        1
    );
    fs::write(&samples, valid).unwrap();
    assert_eq!(
        recover(dir.path()).unwrap()[0]
            .working
            .as_ref()
            .unwrap()
            .generation,
        2
    );
    let state = work.join("state.0");
    let mut data = fs::read(&state).unwrap();
    let index = data.windows(8).position(|w| w == b"Demo CPU").unwrap();
    data[index] = b'F';
    fs::write(&state, data).unwrap();
    assert_eq!(
        recover(dir.path()).unwrap()[0]
            .working
            .as_ref()
            .unwrap()
            .generation,
        1
    );
    fs::write(work.join("state.1"), b"corrupt").unwrap();
    assert!(recover(dir.path()).is_err());
}

#[test]
fn invalid_or_missing_rows_leave_the_confirmed_generation_intact() {
    let dir = tempdir().unwrap();
    let mut writer = CheckpointStore::new(dir.path(), ID).unwrap();
    let mut r = active();
    writer
        .append(CheckpointDelta::from_report(&r, 0).unwrap())
        .unwrap();
    next_sample(&mut r, 3_000);
    r.samples[2].values[0] = Some(f64::NAN);
    assert!(
        writer
            .append(CheckpointDelta::from_report(&r, 2).unwrap())
            .is_err()
    );
    r.samples[2].values[0] = Some(45.0);
    assert!(
        writer
            .append(CheckpointDelta::from_report(&r, 3).unwrap())
            .is_err()
    );
    r.samples[0].values[0] = Some(100.);
    assert!(
        writer
            .append(CheckpointDelta::from_report(&r, 0).unwrap())
            .is_err()
    );
    assert_eq!(writer.rows(), 2);
    r.samples[0].values[0] = Some(55.);
    writer
        .append(CheckpointDelta::from_report(&r, 0).unwrap())
        .unwrap();
    drop(writer);
    assert_eq!(
        recover(dir.path()).unwrap()[0]
            .working
            .as_ref()
            .unwrap()
            .report
            .samples,
        r.samples
    );
}

#[test]
fn matching_live_checkpoint_has_interrupted_view_and_immutable_export() {
    let dir = tempdir().unwrap();
    let store = Store::new(dir.path()).unwrap();
    let report = snapshot(1);
    let saved = store.save(report.clone()).unwrap();
    store
        .submit_checkpoint(CheckpointDelta::from_report(&report, 0).unwrap())
        .unwrap()
        .recv()
        .unwrap()
        .unwrap();
    store.finish().unwrap();
    let item = recover(dir.path()).unwrap().pop().unwrap();
    let restored = item.working.unwrap().report;
    assert_eq!(restored.state, State::Interrupted);
    assert_eq!(restored.stop_reason, Some(InterruptReason::Crash));
    assert_eq!(restored.run.state, RunState::Interrupted);
    assert_eq!(restored.run.stopped_at_ms, Some(report.elapsed_ms));
    assert_eq!(restored.baseline, Some(saved.key));
    assert_ne!(restored.report_id, report.report_id);
    assert_eq!(item.latest.unwrap(), saved);
    assert_eq!(saved.read_report().unwrap(), *report);
    assert_eq!(files(dir.path()).len(), 1);
    let work = working_dir(dir.path());
    let other = work.join("не удалять.txt");
    fs::write(&other, b"other").unwrap();
    let bad = SavedRevision {
        sha256: [0; 32],
        ..saved.clone()
    };
    assert!(cleanup_working_copy(dir.path(), ID, &bad).is_err());
    assert!(work.join("samples.ndjson").exists());
    cleanup_working_copy(dir.path(), ID, &saved).unwrap();
    assert!(!work.join("samples.ndjson").exists());
    assert_eq!(fs::read(other).unwrap(), b"other");
    assert_eq!(files(dir.path()), std::slice::from_ref(&saved.path));
    assert!(saved.read_verified().is_ok());
}

#[test]
fn checkpoint_schedule_skips_ticks_without_changes_and_forces_phase_and_check() {
    use CheckpointTrigger::*;
    let mut schedule = CheckpointSchedule::default();
    assert!(!schedule.due(500, Change));
    assert!(!schedule.due(9_999, Tick));
    assert!(schedule.due(10_000, Tick));
    assert!(!schedule.due(20_000, Tick));
    assert!(schedule.due(20_010, Change));
    assert!(schedule.due(20_020, PhaseChanged));
    assert!(schedule.due(20_030, CheckFinished));
    assert!(!schedule.due(30_029, Change));
    assert!(schedule.due(30_030, Tick));
}

struct SlowMedia(Arc<Barrier>, Arc<Barrier>);
impl ExportMedia for SlowMedia {
    fn write(&self, file: &mut File, bytes: &[u8]) -> io::Result<()> {
        self.0.wait();
        self.1.wait();
        file.write_all(bytes)
    }
}

#[test]
fn slow_writer_coalesces_only_checkpoints_and_keeps_every_sample() {
    let dir = tempdir().unwrap();
    let start = Arc::new(Barrier::new(2));
    let resume = Arc::new(Barrier::new(2));
    let store = Store::with_media(dir.path(), SlowMedia(start.clone(), resume.clone())).unwrap();
    let mut r = active();
    let first = store.submit(Arc::new(r.clone())).unwrap();
    start.wait();
    let early = store
        .submit_checkpoint(CheckpointDelta::from_report(&r, 0).unwrap())
        .unwrap();
    next_sample(&mut r, 3_000);
    let last = store
        .submit_checkpoint(CheckpointDelta::from_report(&r, 2).unwrap())
        .unwrap();
    r.revision = 2;
    let second = store.submit(Arc::new(r.clone())).unwrap();
    let mut accepted = vec![first, second];
    for revision in 3..100 {
        r.revision = revision;
        match store.submit(Arc::new(r.clone())) {
            Ok(rx) => accepted.push(rx),
            Err(SaveError::QueueFull) => break,
            Err(e) => panic!("{e}"),
        }
    }
    assert!(accepted.len() < 99);
    for (index, rx) in accepted.iter().enumerate() {
        if index != 0 {
            start.wait();
        }
        resume.wait();
        assert_eq!(rx.recv().unwrap().unwrap().key.revision, index as u32 + 1);
    }
    assert_eq!(early.recv().unwrap().unwrap(), CheckpointStatus::Coalesced);
    assert_eq!(
        last.recv().unwrap().unwrap(),
        CheckpointStatus::Stored {
            rows: 3,
            elapsed_ms: 3_000
        }
    );
    store.finish().unwrap();
    assert_eq!(files(dir.path()).len(), accepted.len());
    let work = working_dir(dir.path());
    let text = fs::read_to_string(work.join("samples.ndjson")).unwrap();
    let samples: Vec<Sample> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(samples, r.samples);
}

#[cfg(unix)]
#[test]
fn symlinks_cannot_redirect_recovery_or_checkpoint_writes() {
    use std::os::unix::fs::symlink;
    let dir = tempdir().unwrap();
    let outside = tempdir().unwrap();
    let secret = outside.path().join("unrelated");
    fs::write(&secret, encode(&snapshot(1)).unwrap()).unwrap();
    let path = dir.path().join("renamed.mwdiag");
    symlink(&secret, &path).unwrap();
    assert!(SavedRevision::open(&path).is_err());
    let work = working_dir(dir.path());
    symlink(outside.path(), &work).unwrap();
    assert!(CheckpointStore::new(dir.path(), ID).is_err());
    assert!(Store::new(dir.path()).unwrap().save(snapshot(1)).is_err());
    assert!(recover(dir.path()).is_err());
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 1);
    assert_eq!(fs::read(&secret).unwrap(), encode(&snapshot(1)).unwrap());
}

#[test]
fn renamed_exports_are_identified_by_content() {
    let dir = tempdir().unwrap();
    let store = Store::new(dir.path()).unwrap();
    let first = snapshot(1);
    let saved = store.save(first.clone()).unwrap();
    let renamed = dir.path().join("осмотр.mwdiag");
    fs::rename(&saved.path, &renamed).unwrap();
    assert_eq!(store.save(first.clone()).unwrap().path, renamed);
    assert_eq!(
        Store::new(dir.path())
            .unwrap()
            .save(first.clone())
            .unwrap()
            .path,
        renamed
    );
    assert_eq!(files(dir.path()).len(), 1);
    let other = tempdir().unwrap();
    fs::copy(renamed, other.path().join("чужой.mwdiag")).unwrap();
    let mut conflicting = (*first).clone();
    conflicting.order = None;
    assert!(matches!(
        Store::new(other.path())
            .unwrap()
            .save(Arc::new(conflicting)),
        Err(SaveError::Conflict)
    ));
    assert_eq!(files(other.path()).len(), 1);
}

#[test]
fn valid_zip_with_replaced_revision_does_not_confirm_a_previous_write() {
    let dir = tempdir().unwrap();
    let store = Store::new(dir.path()).unwrap();
    let first = store.save(snapshot(1)).unwrap();
    let second = store.save(snapshot(2)).unwrap();
    let mut altered = (*snapshot(2)).clone();
    altered.note.clear();
    fs::write(&second.path, encode(&altered).unwrap()).unwrap();
    assert!(second.read_verified().is_err());
    let item = recover(dir.path()).unwrap().pop().unwrap();
    assert_eq!(item.latest, Some(first));
    assert_eq!(item.reserved, 2);
    assert!(store.save(snapshot(2)).is_err());
}

#[test]
fn recovery_and_explicit_cleanup_of_a_moved_read_only_checkpoint() {
    let root = tempdir().unwrap();
    let new_dir = root.path().join("другой ПК");
    let old_dir = root.path().join("с флешки");
    fs::create_dir(&old_dir).unwrap();
    let r = active();
    let mut writer = CheckpointStore::new(&old_dir, ID).unwrap();
    writer
        .append(CheckpointDelta::from_report(&r, 0).unwrap())
        .unwrap();
    drop(writer);
    fs::rename(&old_dir, &new_dir).unwrap();
    let lock = working_dir(&new_dir).join("owner.lock");
    let permissions = fs::metadata(&lock).unwrap().permissions();
    let mut read_only = permissions.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&lock, read_only).unwrap();
    let result = recover(&new_dir);
    fs::set_permissions(&lock, permissions).unwrap();
    let item = result.unwrap().pop().unwrap();
    let recovered = item.working.unwrap().report;
    let store = Store::new(root.path()).unwrap();
    let mut without_rows = r;
    without_rows.samples.clear();
    without_rows.revision += 1;
    let different = store.save(Arc::new(without_rows)).unwrap();
    assert!(cleanup_working_copy(&new_dir, ID, &different).is_err());
    let confirmed = store.save(recovered).unwrap();
    cleanup_working_copy(&new_dir, ID, &confirmed).unwrap();
    assert!(recover(&new_dir).unwrap().is_empty());
    assert!(confirmed.read_verified().is_ok());
}

#[test]
fn leave_room_for_interrupted_worker_outcome() {
    let dir = tempdir().unwrap();
    let mut writer = CheckpointStore::new(dir.path(), ID).unwrap();
    let mut r = active();
    writer
        .append(CheckpointDelta::from_report(&r, 0).unwrap())
        .unwrap();
    r.events = vec![
        ReportEvent {
            at_ms: 1000,
            kind: "sample_missing".into(),
            target: Some("cpu_temp".into()),
            cause: None,
            code: None,
            value: None
        };
        MAX_EVENTS
    ];
    assert!(
        writer
            .append(CheckpointDelta::from_report(&r, 2).unwrap())
            .is_err()
    );
    drop(writer);
    let item = recover(dir.path()).unwrap().pop().unwrap();
    assert_eq!(item.working.unwrap().generation, 1);
}

#[test]
fn an_unfinished_work_directory_does_not_hide_other_exports() {
    let dir = tempdir().unwrap();
    let first = Store::new(dir.path()).unwrap().save(snapshot(1)).unwrap();
    let orphan = dir
        .path()
        .join(".mwdiag-12ac347e-9fd9-45f1-b236-000000000002");
    fs::create_dir(&orphan).unwrap();
    assert_eq!(
        recover(dir.path()).unwrap()[0].latest.as_ref(),
        Some(&first)
    );
    assert_eq!(fs::read_dir(orphan).unwrap().count(), 0);
}

#[test]
fn replacing_the_row_file_does_not_acknowledge_an_unreachable_write() {
    let dir = tempdir().unwrap();
    let mut r = active();
    let mut writer = CheckpointStore::new(dir.path(), ID).unwrap();
    writer
        .append(CheckpointDelta::from_report(&r, 0).unwrap())
        .unwrap();
    let path = working_dir(dir.path()).join("samples.ndjson");
    let moved = path.with_extension("other");
    #[cfg(windows)]
    {
        assert!(fs::rename(&path, &moved).is_err());
        next_sample(&mut r, 3_000);
        writer
            .append(CheckpointDelta::from_report(&r, 2).unwrap())
            .unwrap();
    }
    #[cfg(not(windows))]
    {
        fs::rename(&path, &moved).unwrap();
        fs::write(&path, b"other").unwrap();
        next_sample(&mut r, 3_000);
        assert!(
            writer
                .append(CheckpointDelta::from_report(&r, 2).unwrap())
                .is_err()
        );
        assert_eq!(writer.rows(), 2);
        assert_eq!(fs::read(&path).unwrap(), b"other");
    }
}

#[test]
fn late_checkpoint_does_not_roll_back_protection_or_revision() {
    let dir = tempdir().unwrap();
    let mut writer = CheckpointStore::new(dir.path(), ID).unwrap();
    let mut session = Session::start(ID, at(0), CollectionMode::Full);
    let start = stress(&mut session);
    session.apply(start).unwrap();
    let active = session.snapshot(at(100));
    session
        .apply(Event::RunStopped(StopReason::Temperature))
        .unwrap();
    writer.append(session.checkpoint(0).unwrap()).unwrap();
    assert!(
        writer
            .append(CheckpointDelta::from_report(&active, 0).unwrap())
            .is_err()
    );
    drop(writer);
    let item = recover(dir.path()).unwrap().pop().unwrap();
    assert_eq!(
        item.working.unwrap().report.run.stop_reason,
        Some(StopReason::Temperature)
    );
}

#[cfg(unix)]
#[test]
fn replacing_a_locked_work_directory_does_not_redirect_reservations() {
    use std::os::unix::fs::symlink;
    let dir = tempdir().unwrap();
    let outside = tempdir().unwrap();
    let mut writer = CheckpointStore::new(dir.path(), ID).unwrap();
    let work = working_dir(dir.path());
    fs::rename(&work, dir.path().join("old")).unwrap();
    symlink(outside.path(), &work).unwrap();
    assert!(
        writer
            .append(CheckpointDelta::from_report(&active(), 0).unwrap())
            .is_err()
    );
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[test]
fn copied_after_first_save_conflicts_before_reservation() {
    let dir = tempdir().unwrap();
    let store = Store::new(dir.path()).unwrap();
    let first = store.save(snapshot(1)).unwrap();
    let foreign = dir.path().join("привезли.mwdiag");
    let mut other = (*snapshot(2)).clone();
    other.note.clear();
    let bytes = encode(&other).unwrap();
    fs::write(&foreign, &bytes).unwrap();
    assert!(matches!(store.save(snapshot(2)), Err(SaveError::Conflict)));
    assert_eq!(fs::read(&foreign).unwrap(), bytes);
    assert_eq!(files(dir.path()).len(), 2);
    assert!(first.read_verified().is_ok());
    fs::remove_file(foreign).unwrap();
    assert_eq!(store.save(Arc::new(other)).unwrap().key.revision, 2);
}

#[test]
fn a_same_size_replacement_invalidates_the_export_index() {
    let dir = tempdir().unwrap();
    let store = Store::new(dir.path()).unwrap();
    let mut other = (*snapshot(2)).clone();
    other.order = None;
    let bytes = encode(&other).unwrap();
    let file = dir.path().join("копия.MWDIAG");
    fs::write(&file, vec![0; bytes.len()]).unwrap();
    let modified = fs::metadata(&file).unwrap().modified().unwrap();
    store.save(snapshot(1)).unwrap();
    fs::write(&file, &bytes).unwrap();
    File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    assert!(matches!(store.save(snapshot(2)), Err(SaveError::Conflict)));
    assert_eq!(fs::read(&file).unwrap(), bytes);
    assert_eq!(files(dir.path()).len(), 2);
}

#[test]
fn conflicting_valid_files_are_detected_before_reservation_filtering() {
    let dir = tempdir().unwrap();
    let store = Store::new(dir.path()).unwrap();
    let r = snapshot(1);
    let first = store.save(r.clone()).unwrap();
    let mut other = (*r).clone();
    other.note.clear();
    let file = dir.path().join("другие данные.mwdiag");
    fs::write(&file, encode(&other).unwrap()).unwrap();
    assert!(matches!(recover(dir.path()), Err(SaveError::Conflict)));
    assert!(matches!(store.save(r), Err(SaveError::Conflict)));
    assert_eq!(
        first.read_verified().unwrap(),
        encode(&snapshot(1)).unwrap()
    );
    assert_eq!(files(dir.path()).len(), 2);
}

#[test]
fn a_terminal_export_wins_over_its_own_or_an_older_running_checkpoint() {
    let dir = tempdir().unwrap();
    let store = Store::new(dir.path()).unwrap();
    let r = snapshot(1);
    let mut completed = (*snapshot(2)).clone();
    completed.state = State::Completed;
    completed.run.state = RunState::Completed;
    completed.run.phases.last_mut().unwrap().end_ms = Some(completed.elapsed_ms);
    let completed = Arc::new(completed);
    let mut writer = CheckpointStore::new(dir.path(), ID).unwrap();
    writer
        .append(CheckpointDelta::from_report(&r, 0).unwrap())
        .unwrap();
    drop(writer);
    let saved = store.save(completed.clone()).unwrap();
    let item = recover(dir.path()).unwrap().pop().unwrap();
    assert!(item.working.is_none());
    assert_eq!(item.latest.as_ref(), Some(&saved));
    cleanup_working_copy(dir.path(), ID, &saved).unwrap();
    let mut writer = CheckpointStore::new(dir.path(), ID).unwrap();
    writer
        .append(CheckpointDelta::from_report(&completed, 0).unwrap())
        .unwrap();
    drop(writer);
    let item = recover(dir.path()).unwrap().pop().unwrap();
    assert!(item.working.is_none());
    assert_eq!(item.latest.as_ref(), Some(&saved));
}

#[test]
fn cleanup_never_removes_an_unknown_slot() {
    let dir = tempdir().unwrap();
    let saved = Store::new(dir.path()).unwrap().save(snapshot(1)).unwrap();
    let mut writer = CheckpointStore::new(dir.path(), ID).unwrap();
    writer
        .append(CheckpointDelta::from_report(&snapshot(1), 0).unwrap())
        .unwrap();
    drop(writer);
    let work = working_dir(dir.path());
    fs::write(work.join("state.0"), b"foreign").unwrap();
    assert!(cleanup_working_copy(dir.path(), ID, &saved).is_err());
    assert_eq!(fs::read(work.join("state.0")).unwrap(), b"foreign");
    assert!(work.join("state.1").exists());
    assert!(work.join("samples.ndjson").exists());
    assert!(saved.read_verified().is_ok());
}

#[test]
fn cleanup_checks_both_generations_before_deleting_either() {
    let dir = tempdir().unwrap();
    let saved = Store::new(dir.path()).unwrap().save(snapshot(1)).unwrap();
    let mut writer = CheckpointStore::new(dir.path(), ID).unwrap();
    writer
        .append(CheckpointDelta::from_report(&snapshot(1), 0).unwrap())
        .unwrap();
    writer
        .append(CheckpointDelta::from_report(&snapshot(1), 3).unwrap())
        .unwrap();
    drop(writer);
    let work = working_dir(dir.path());
    let old = work.join("state.1");
    let new = work.join("state.0");
    let state = fs::read(&new).unwrap();
    let moved = work.join("unavailable");
    fs::rename(&old, &moved).unwrap();
    fs::create_dir(&old).unwrap();
    assert!(cleanup_working_copy(dir.path(), ID, &saved).is_err());
    assert_eq!(fs::read(&new).unwrap(), state);
    assert!(work.join("samples.ndjson").exists());
    fs::remove_dir(&old).unwrap();
    fs::rename(&moved, &old).unwrap();
    cleanup_working_copy(dir.path(), ID, &saved).unwrap();
    assert!(!new.exists() && !old.exists() && !work.join("samples.ndjson").exists());
    assert!(saved.read_verified().is_ok());
}

fn near_limit(mut r: Report, count: usize, status: CheckStatus, spare: usize) -> Report {
    let mut check = r.checks[0].clone();
    check.note.clear();
    if status != CheckStatus::Passed {
        check.details = CheckDetails::default();
    }
    check.status = status;
    r.checks = (1..=count)
        .map(|id| Check {
            attempt: id as u32,
            ..check.clone()
        })
        .collect();
    let bytes = MAX_REPORT_BYTES - spare - serde_json::to_vec(&r).unwrap().len();
    for (i, c) in r.checks.iter_mut().enumerate() {
        c.note = "a".repeat(bytes / count + usize::from(i < bytes % count));
        assert!(c.note.len() <= MAX_NOTE_CHARS);
    }
    assert_eq!(
        serde_json::to_vec(&r).unwrap().len(),
        MAX_REPORT_BYTES - spare
    );
    validate(&r).unwrap();
    r
}

fn assert_too_large_to_restore(base: &Report, r: Report) {
    let dir = tempdir().unwrap();
    let saved = Store::new(dir.path())
        .unwrap()
        .save(Arc::new(base.clone()))
        .unwrap();
    let mut writer = CheckpointStore::new(dir.path(), ID).unwrap();
    writer
        .append(CheckpointDelta::from_report(base, 0).unwrap())
        .unwrap();
    let next = CheckpointDelta::from_report(&r, writer.rows()).unwrap();
    assert!(matches!(
        writer.append(next),
        Err(SaveError::Report(ReportError::Limit("report.json")))
    ));
    drop(writer);
    let item = recover(dir.path()).unwrap().pop().unwrap();
    let restored = item.working.unwrap();
    assert_eq!(restored.generation, 1);
    assert_eq!(restored.report.baseline, Some(saved.key));
    assert_eq!(restored.report.checks.len(), base.checks.len());
    assert!(saved.read_verified().is_ok());
}

#[test]
fn reserve_space_for_new_identity_and_baseline() {
    let r = snapshot(1);
    assert_too_large_to_restore(&r, near_limit((*r).clone(), 2048, CheckStatus::Passed, 32));
}

#[test]
fn reserve_space_for_every_pending_attempt() {
    let r = snapshot(1);
    assert_too_large_to_restore(
        &r,
        near_limit((*r).clone(), 4096, CheckStatus::Pending, 4096),
    );
}

#[test]
fn reserve_space_for_worker_outcome_at_the_json_boundary() {
    let r = active();
    assert_too_large_to_restore(&r, near_limit(r.clone(), 2048, CheckStatus::Skipped, 105));
}

#[test]
fn previously_accepted_oversized_projection_falls_back_to_an_older_generation() {
    let dir = tempdir().unwrap();
    let saved = Store::new(dir.path()).unwrap().save(snapshot(1)).unwrap();
    let mut small = (*snapshot(1)).clone();
    small.note = "Последняя целая точка".into();
    let mut writer = CheckpointStore::new(dir.path(), ID).unwrap();
    writer
        .append(CheckpointDelta::from_report(&small, 0).unwrap())
        .unwrap();
    writer
        .append(CheckpointDelta::from_report(&small, 3).unwrap())
        .unwrap();
    drop(writer);
    // Воспроизводим старый формат записи до проверки места под прерывание.
    let path = working_dir(dir.path()).join("state.0");
    let mut data = fs::read(&path).unwrap();
    let json = serde_json::to_vec(&small).unwrap();
    let start = data.len() - json.len() - 32;
    assert!(data[start..].starts_with(&json));
    data.truncate(start);
    let full = near_limit(small, 2048, CheckStatus::Passed, 0);
    data.extend(serde_json::to_vec(&full).unwrap());
    data.extend(Sha256::digest(&data));
    fs::write(path, data).unwrap();
    let item = recover(dir.path()).unwrap().pop().unwrap();
    assert!(item.damaged_generation);
    assert_eq!(item.latest, Some(saved));
    assert_eq!(item.working.unwrap().generation, 1);
}

fn check_retained_baseline_budget(revision: u32, count: usize, status: CheckStatus, spare: usize) {
    let dir = tempdir().unwrap();
    let mut r = (*snapshot(1)).clone();
    let original = Baseline {
        report_id: uuid::uuid!("12ac347e-9fd9-45f1-b236-000000000002"),
        revision,
    };
    r.baseline = Some(original);
    let mut writer = CheckpointStore::new(dir.path(), ID).unwrap();
    let mut exact = near_limit(r, count, status, spare);
    writer
        .append(CheckpointDelta::from_report(&exact, 0).unwrap())
        .unwrap();
    exact.checks[0].note.push('a');
    assert_eq!(
        serde_json::to_vec(&exact).unwrap().len(),
        MAX_REPORT_BYTES - spare + 1
    );
    validate(&exact).unwrap();
    let next = CheckpointDelta::from_report(&exact, writer.rows()).unwrap();
    assert!(matches!(
        writer.append(next),
        Err(SaveError::Report(ReportError::Limit("report.json")))
    ));
    drop(writer);
    let item = recover(dir.path()).unwrap().pop().unwrap();
    assert!(item.latest.is_none());
    assert!(!item.damaged_generation);
    let restored = item.working.unwrap();
    assert_eq!(restored.generation, 1);
    assert_eq!(restored.report.baseline, Some(original));
    assert_ne!(restored.report.report_id, ID);
    assert_eq!(
        serde_json::to_vec(&*restored.report).unwrap().len(),
        MAX_REPORT_BYTES
    );
}

#[test]
fn retained_baseline_with_two_digits_fits_only_at_sixteen_spare_bytes() {
    check_retained_baseline_budget(10, 2048, CheckStatus::Passed, 16);
}

#[test]
fn retained_baseline_at_the_version_one_limit_fits_only_at_sixteen_spare_bytes() {
    check_retained_baseline_budget(i32::MAX as u32, 2048, CheckStatus::Passed, 16);
}

#[test]
fn retained_baseline_with_all_pending_attempts_needs_exactly_16400_bytes() {
    // 16 байт для прогона и по 4 на каждый переход pending → interrupted.
    check_retained_baseline_budget(i32::MAX as u32, 4096, CheckStatus::Pending, 16_400);
}

#[test]
fn retained_baseline_above_the_version_one_limit_is_rejected() {
    let dir = tempdir().unwrap();
    let mut writer = CheckpointStore::new(dir.path(), ID).unwrap();
    let mut r = (*snapshot(1)).clone();
    r.baseline = Some(Baseline {
        report_id: uuid::uuid!("12ac347e-9fd9-45f1-b236-000000000002"),
        revision: u32::MAX,
    });
    let delta = CheckpointDelta::from_report(&r, 0).unwrap();
    assert!(matches!(
        writer.append(delta),
        Err(SaveError::Report(ReportError::Invalid("baseline")))
    ));
    assert_eq!(writer.rows(), 0);
}

#[test]
fn same_length_corruption_cannot_be_acknowledged_on_next_append() {
    let dir = tempdir().unwrap();
    let mut r = active();
    let mut writer = CheckpointStore::new(dir.path(), ID).unwrap();
    writer
        .append(CheckpointDelta::from_report(&r, 0).unwrap())
        .unwrap();
    let path = working_dir(dir.path()).join("samples.ndjson");
    let original = fs::read_to_string(&path).unwrap();
    let changed = original.replace("55.0", "44.0");
    assert_ne!(original, changed);
    assert_eq!(original.len(), changed.len());
    let edit = fs::write(&path, changed);
    #[cfg(windows)]
    {
        assert_eq!(edit.unwrap_err().raw_os_error(), Some(32));
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        next_sample(&mut r, 3_000);
        writer
            .append(CheckpointDelta::from_report(&r, 2).unwrap())
            .unwrap();
    }
    #[cfg(not(windows))]
    {
        edit.unwrap();
        next_sample(&mut r, 3_000);
        assert!(matches!(
            writer.append(CheckpointDelta::from_report(&r, 2).unwrap()),
            Err(SaveError::Damaged)
        ));
        assert_eq!(writer.rows(), 2);
        assert!(!working_dir(dir.path()).join("state.0").exists());
    }
}
