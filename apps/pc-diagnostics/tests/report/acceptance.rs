use super::*;
use pcd::report::{
    compare,
    compare::{CheckChange, DeviceStatus, DriverChange, Issue, aligned_series, key},
    repeat_profile,
};

const BEFORE: &[u8] = include_bytes!("../fixtures/v1/01-before.mwdiag");
const AFTER: &[u8] = include_bytes!("../fixtures/v1/02-after.mwdiag");
const KEYS: &[u8] = include_bytes!("../fixtures/v1/03-keyboard.mwdiag");
const PARTIAL: &[u8] = include_bytes!("../fixtures/v1/04-partial.mwdiag");
const INSPECTION: &[u8] = include_bytes!("../fixtures/v1/05-inspection.mwdiag");
const PROTECTED: &[u8] = include_bytes!("../fixtures/v1/06-protected.mwdiag");
const NO_SENSORS: &[u8] = include_bytes!("../fixtures/v1/07-no-sensors.mwdiag");

fn read_sample(bytes: &[u8]) -> Report {
    let report = decode(Cursor::new(bytes)).unwrap();
    assert_eq!(encode(&report).unwrap(), bytes);
    report
}

#[test]
fn repair_pair_aligns_profiles_with_different_start_times() {
    let before = read_sample(BEFORE);
    let after = read_sample(AFTER);
    assert_eq!(before.order, Some(Order::Number("1050".into())));
    assert_eq!(after.order, before.order);
    assert_ne!(before.report_id, after.report_id);
    assert_eq!(after.baseline, Some(key(&before)));
    assert_eq!((before.stage, after.stage), (Stage::Before, Stage::After));
    let profile = repeat_profile(&after);
    assert_eq!(
        (profile.idle_s, profile.load_s, profile.cooldown_s),
        (120, 600, 180)
    );
    assert!(profile.targets.is_empty());
    let pair = compare(&before, &after);
    for (index, old, new, delta) in [(0, 96., 74., -22.), (1, 82., 67., -15.)] {
        let metric = &pair.metrics[index];
        let (a, b) = (metric.left.unwrap(), metric.right.unwrap());
        assert_eq!((a.start_ms, b.start_ms), (45_000, 95_000));
        assert_eq!((a.valid, b.valid), (901, 901));
        assert_eq!(
            (a.max, b.max, metric.delta),
            (Some(old), Some(new), Some(delta))
        );
    }
    assert!(
        pair.devices
            .iter()
            .any(|d| d.driver == DriverChange::Installed)
    );
}

#[test]
fn mid_load_snapshot_preserves_open_phase_when_the_wall_clock_moves_back() {
    let completed = read_sample(BEFORE);
    let mut snapshot = completed.clone();
    snapshot.revision -= 1;
    snapshot.state = State::Running;
    snapshot.elapsed_ms = 171_000;
    snapshot.captured_at = snapshot.started_at - chrono::TimeDelta::hours(1);
    snapshot.run.state = RunState::Running;
    snapshot.run.phases.truncate(2);
    snapshot.run.phases[1].end_ms = None;
    snapshot.events.clear();
    snapshot.samples.truncate(127);
    let restored = roundtrip(&snapshot);
    let line = aligned_series(&restored, 0);
    assert_eq!(
        (line.start_ms, line.duration_ms, line.valid),
        (45_000, 126_000, 127)
    );
    let pair = compare(&restored, &completed);
    assert!(pair.issues.contains(&Issue::EarlyStop));
    assert!(pair.metrics.iter().all(|m| m.delta.is_none()));
}

#[test]
fn replacement_card_and_missing_camera_are_not_improvements() {
    let before = read_sample(BEFORE);
    let mut after = read_sample(AFTER);
    let card = after.devices.iter_mut().find(|d| d.kind == "gpu").unwrap();
    card.hardware_ids = vec!["DEMO-GPU-9".into()];
    after.devices.retain(|d| d.kind != "camera");
    after.checks.retain(|c| c.id != CheckId::CameraPreview);
    let pair = compare(&before, &roundtrip(&after));
    assert!(pair.issues.contains(&Issue::Targets));
    assert!(pair.metrics.iter().all(|metric| metric.delta.is_none()));
    assert!(pair.devices.iter().any(|d| {
        d.status == DeviceStatus::Missing && before.devices[d.before.unwrap()].kind == "camera"
    }));
    assert!(!pair.checks.iter().any(|c| {
        c.change == CheckChange::Fixed
            && c.before
                .is_some_and(|i| before.checks[i].id == CheckId::CameraPreview)
    }));
}

#[test]
fn revisions_keep_barcode_and_failed_channel_when_retest_was_skipped() {
    let first = read_sample(PARTIAL);
    let last = read_sample(INSPECTION);
    assert_eq!(first.report_id, last.report_id);
    assert_eq!((first.revision, last.revision), (1, 2));
    assert_eq!(
        (first.state, last.state),
        (State::Running, State::Completed)
    );
    assert_eq!(last.order, Some(Order::Barcode("00001050".into())));
    assert_eq!(first.order, last.order);
    assert_eq!(first.checks.len(), 2);
    assert!(last.checks.starts_with(&first.checks));
    assert_eq!(first.checks[1].details.networks_seen, Some(4));
    let right: Vec<_> = last
        .checks
        .iter()
        .filter(|c| c.id == CheckId::AudioRight)
        .map(|c| (c.attempt, c.status))
        .collect();
    assert_eq!(right, [(1, CheckStatus::Failed), (2, CheckStatus::Skipped)]);
    assert!(
        compare(&first, &last)
            .issues
            .contains(&Issue::SameInspection)
    );
}

#[test]
fn sensor_loss_stops_the_run_before_the_final_camera_check() {
    let report = read_sample(PROTECTED);
    assert_eq!(report.state, State::Completed);
    assert_eq!(report.run.state, RunState::Protected);
    assert_eq!(report.run.stop_reason, Some(StopReason::SensorLost));
    assert_eq!(report.run.stopped_at_ms, Some(349_000));
    let cpu = aligned_series(&report, 0);
    assert_eq!((cpu.valid, cpu.gaps, cpu.segments.len()), (479, 6, 2));
    assert_eq!(aligned_series(&report, 1).valid, 485);
    assert!(report.checks.iter().any(|c| c.id == CheckId::CameraPreview
        && c.at_ms == 551_000
        && c.status == CheckStatus::Passed));
    let pair = compare(&read_sample(BEFORE), &report);
    assert!(pair.issues.contains(&Issue::EarlyStop));
    assert!(pair.metrics.iter().all(|m| m.delta.is_none()));
}

#[test]
fn no_order_keeps_unrequested_sensors_distinct_from_access_denied() {
    let keys = read_sample(KEYS);
    let full = read_sample(NO_SENSORS);
    for r in [&keys, &full] {
        assert_eq!(r.order, None);
        assert_eq!(r.run.mode, RunMode::None);
        assert!(r.channels.is_empty() && r.samples.is_empty());
    }
    assert_eq!(keys.collection.mode, CollectionMode::Selected);
    assert_eq!(
        keys.collection.groups[&Group::Sensors],
        GroupState::NotRequested
    );
    assert!(keys.devices.is_empty());
    assert_eq!(keys.checks[0].id, CheckId::KeyboardKeys);
    assert_eq!(keys.checks[0].details.unknown_seen, Some(true));
    assert_eq!(full.collection.mode, CollectionMode::Full);
    assert_eq!(full.collection.groups[&Group::Sensors], GroupState::Denied);
    assert!(full.devices.iter().any(|d| d.kind == "battery"));
    assert!(
        compare(&full, &keys)
            .devices
            .iter()
            .all(|p| p.status != DeviceStatus::Missing)
    );
}

#[test]
fn future_version_and_truncated_file_have_separate_errors() {
    let future = include_bytes!("../fixtures/v1/08-unknown.mwdiag");
    let torn = include_bytes!("../fixtures/v1/09-truncated.mwdiag");
    assert_eq!(
        decode(Cursor::new(future)).unwrap_err(),
        Error::UnknownVersion(12345)
    );
    assert_eq!(torn.as_slice(), &NO_SENSORS[..NO_SENSORS.len() - 5]);
    assert_eq!(decode(Cursor::new(torn)).unwrap_err(), Error::Archive);
}

#[test]
fn file_limit_errors_name_the_part_and_allowed_size_for_the_technician() {
    for (field, part, bound) in [
        ("archive", "файл", "64 МиБ"),
        ("report.json", "описание", "4 МиБ"),
        ("samples.ndjson", "измерения", "48 МиБ"),
        ("samples.line", "строка измерений", "16 КиБ"),
        ("samples.rows", "строк измерений", "14401"),
    ] {
        let message = Error::Limit(field).to_string();
        assert!(message.to_lowercase().contains(part), "{field} → {message}");
        assert!(message.contains(bound), "{field} → {message}");
    }
}
