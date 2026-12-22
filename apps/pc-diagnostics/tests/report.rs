mod support;

use std::io::{Cursor, Read, Write};

use pcd::report::{ReportError as Error, decode, encode, validate};
use pcd::*;
use serde_json::json;
use support::*;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const REPORT: &str = include_str!("fixtures/v1/report.json");
const SAMPLES: &str = include_str!("fixtures/v1/samples.ndjson");

fn example() -> Report {
    let mut report: Report = serde_json::from_str(REPORT).unwrap();
    report.samples = SAMPLES
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    report
}

fn archive(parts: &[(&str, &[u8])], method: CompressionMethod) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in parts {
        zip.start_file(
            *name,
            SimpleFileOptions::default().compression_method(method),
        )
        .unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn package(report: &[u8], samples: &[u8]) -> Vec<u8> {
    archive(
        &[("report.json", report), ("samples.ndjson", samples)],
        CompressionMethod::Stored,
    )
}

fn read_raw(report: &str, samples: &str) -> Result<Report, Error> {
    decode(Cursor::new(package(report.as_bytes(), samples.as_bytes())))
}

fn invalid(report: &Report, field: &'static str) {
    assert_eq!(validate(report), Err(Error::Invalid(field)));
    assert_eq!(encode(report), Err(Error::Invalid(field)));
}

fn invalid_both_ways(report: &Report, field: &'static str) {
    invalid(report, field);
    let raw = serde_json::to_string(report).unwrap();
    assert_eq!(read_raw(&raw, "").err(), Some(Error::Invalid(field)));
}

fn roundtrip(report: &Report) -> Report {
    let bytes = encode(report).unwrap();
    assert_eq!(encode(report).unwrap(), bytes);
    let restored = decode(Cursor::new(bytes)).unwrap();
    assert_eq!(&restored, report);
    restored
}

#[test]
fn v1_roundtrip_preserves_gaps() {
    let input = archive(
        &[
            ("samples.ndjson", SAMPLES.as_bytes()),
            ("report.json", REPORT.as_bytes()),
        ],
        CompressionMethod::Deflated,
    );
    let report = decode(Cursor::new(input)).unwrap();
    assert_eq!(report, example());
    assert_eq!(read_raw(REPORT, SAMPLES).unwrap(), report);
    let result = roundtrip(&report);
    let rows = result.samples;
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[1].values, vec![None]);
    assert_eq!(rows[2].t_ms, 17_000);
    assert_eq!(result.report_id, ID);
    assert_eq!(result.revision, 2);
    assert_eq!(result.checks[0].attempt, 1);
    assert_eq!(result.checks[1].status, CheckStatus::NoDriver);
    assert_eq!(result.devices[1].problem_code, Some(28));
    assert_eq!(result.devices[1].origin, Origin::Detected);
}

#[test]
fn cannot_close_with_running_attempt() {
    let mut report = example();
    report.state = State::Completed;
    report.run = Run::default();
    report.events.clear();
    report.channels.clear();
    report.samples.clear();
    report.checks[0].status = CheckStatus::Running;
    invalid(&report, "checks.status");
    report.checks[0].status = CheckStatus::Pending;
    roundtrip(&report);
}

#[test]
fn missing_target_and_shadow_channel_rejected() {
    let mut report = example();
    report.events[0].target = Some("foreign".into());
    invalid(&report, "events.target");
    let mut report = example();
    report.channels[0].id = "cpu0".into();
    invalid(&report, "channels.id");
    let mut report = example();
    report.channels[0].unit = Unit::Volts;
    invalid(&report, "channels.metric");
    let mut report = example();
    report.devices.remove(2);
    invalid(&report, "checks.device");
    let mut report = example();
    report.devices.remove(0);
    invalid(&report, "channels.device");
}

#[test]
fn wifi_zero_requires_finished_scan() {
    let mut report = example();
    report.devices[1].kind = "wifi".into();
    report.devices[1].problem_code = None;
    report.checks[1].id = CheckId::WifiConnection;
    report.checks[1].status = CheckStatus::Observed;
    report.checks[1].details.networks_seen = Some(0);
    report.checks[1].details.scan = Some(Scan::Denied);
    invalid(&report, "checks.details.networks_seen");
    report.checks[1].details.scan = Some(Scan::Complete);
    roundtrip(&report);
    report.checks[1].details = CheckDetails {
        connected: Some(true),
        reason: Some(CheckReason::Denied),
        ..Default::default()
    };
    assert_eq!(roundtrip(&report).checks[1].details.signal_percent, None);
}

fn keyboard() -> Report {
    let mut session = Session::start(ID, at(0), CollectionMode::Selected);
    let mut base: Vec<_> =
        include_str!("../../../docs/superpowers/specs/2026-12-22-pc-diagnostics-keys.csv")
            .lines()
            .filter(|row| row.split(',').nth(2) == Some("base"))
            .map(|row| row.split(',').next().unwrap().to_string())
            .collect();
    base.sort();
    assert_eq!(base.len(), 87);
    let mut event = check(CheckId::KeyboardKeys, None, CheckStatus::Observed);
    if let Event::RecordCheck { outcome, .. } = &mut event {
        outcome.details = CheckDetails {
            layout: Some(Layout::Compact87),
            passed: Some(vec![base.remove(0)]),
            stuck: Some(vec![]),
            failed: Some(vec![]),
            excluded: Some(vec![]),
            untested: Some(base),
            extra: Some(vec![ExtraKey {
                id: "AudioVolumeUp".into(),
                result: ExtraKeyResult::Observed,
            }]),
            unknown_seen: Some(true),
            ..Default::default()
        };
    }
    session.apply(event).unwrap();
    session.snapshot(at(100)).as_ref().clone()
}

#[test]
fn keyboard_only_roundtrip() {
    let mut report = keyboard();
    let result = roundtrip(&report);
    assert_eq!(result.report_id, ID);
    assert!(result.devices.is_empty());
    assert!(result.samples.is_empty());
    assert_eq!(result.checks[0].details.unknown_seen, Some(true));
    let mut zip = ZipArchive::new(Cursor::new(encode(&report).unwrap())).unwrap();
    assert_eq!(zip.len(), 2);
    let mut bytes = vec![];
    zip.by_name("samples.ndjson")
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    assert!(bytes.is_empty());
    let mut bad = serde_json::to_value(&report).unwrap();
    bad["checks"][0]["details"]["keystrokes"] = json!(["F13", "F14"]);
    assert_eq!(
        read_raw(&bad.to_string(), ""),
        Err(Error::Json("report.json"))
    );
    let d = &mut report.checks[0].details;
    d.failed = d.passed.clone();
    invalid(&report, "checks.details.keyboard");
}

#[test]
fn stopped_session_keeps_reason_and_unchanged_channel_ids() {
    let mut session = Session::start(ID, at(0), CollectionMode::Full);
    let start = stress(&mut session);
    session.apply(start).unwrap();
    session.apply(Event::Tick(at(3001))).unwrap();
    session
        .apply(Event::RunStopped(StopReason::SensorLost))
        .unwrap();
    session.apply(Event::Complete).unwrap();
    let report = roundtrip(&session.snapshot(at(3001)));
    assert_eq!(report.run.stop_reason, Some(StopReason::SensorLost));
    assert_eq!(report.run.stopped_at_ms, Some(3001));
    assert_eq!(report.channels[0].id, "cpu_temp");
}

#[test]
fn acquired_channels_do_not_expose_driver_identifiers() {
    use pcd::telemetry::{GPU_METRICS, MEMORY_METRICS, Metric};
    let mut session = Session::start(ID, at(0), CollectionMode::Selected);
    let cpu = session.register_device("cpu", "Demo CPU").unwrap();
    let memory = session.register_device("memory", "Demo RAM").unwrap();
    let gpu = session.register_device("gpu", "Demo GPU").unwrap();
    let mut channels = vec![
        Metric::CpuUsage.channel(&cpu),
        Metric::CpuMeanFrequency.channel(&cpu),
        Metric::CpuTemperature.channel(&cpu),
        Metric::WmiTctlTdieTemperature.channel(&cpu),
    ];
    channels.extend(MEMORY_METRICS.map(|m| m.channel(&memory)));
    channels.extend(GPU_METRICS.map(|m| m.channel(&gpu)));
    session
        .apply(Event::RunStarted {
            profile: None,
            power: Power::Ac,
            channels,
        })
        .unwrap();
    let mut report = session.snapshot(at(1000)).as_ref().clone();
    report.devices[2]
        .hardware_ids
        .push(r"PCI\VEN_1234&DEV_5678".into());
    report.devices[2].location = Some("pci:1:0:0".into());
    roundtrip(&report);
    report.channels[1].device = gpu;
    invalid(&report, "channels.metric");
    report.channels[1].device = cpu;
    report.channels[1].source = "/intelcpu/0/temperature/1".into();
    invalid(&report, "channels.metric");
}

#[test]
fn only_known_keyboard_positions_and_extras() {
    let bad = |mut report: Report, change: fn(&mut CheckDetails)| {
        change(&mut report.checks[0].details);
        invalid(&report, "checks.details.keyboard");
    };
    bad(keyboard(), |d| {
        d.extra.as_mut().unwrap()[0].id = "Scan42".into()
    });
    bad(keyboard(), |d| {
        d.extra.as_mut().unwrap()[0].id = "Escape".into()
    });
    bad(keyboard(), |d| d.untested.as_mut().unwrap().swap(0, 1));
    bad(keyboard(), |d| d.passed = Some(vec![]));
    bad(keyboard(), |d| d.unknown_seen = None);
    bad(keyboard(), |d| d.layout = Some(Layout::Full104));
    let mut report = keyboard();
    report.checks[0].method = Method::Assisted;
    invalid(&report, "checks.method");
    report.checks[0].method = Method::Manual;
    report.machine.serial = Some("DEMO".into());
    invalid(&report, "collection.selected");
}

fn rejected(bytes: &[u8], expected: Error) {
    assert_eq!(decode(Cursor::new(bytes)).err(), Some(expected));
}

fn offsets(bytes: &[u8], index: usize) -> (usize, usize) {
    let zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let part = zip.by_index_data(index).unwrap();
    (
        part.header_start() as usize,
        part.central_header_start() as usize,
    )
}

// Вторая запись последняя в обеих частях ZIP, смещения локальных заголовков не меняются.
fn zip_extras(local: &[u8], central: &[u8]) -> Vec<u8> {
    let mut bytes = package(REPORT.as_bytes(), SAMPLES.as_bytes());
    let (header, entry) = offsets(&bytes, 1);
    let end = bytes.len() - 22;
    for (offset, extra) in [(end + 12, central), (end + 16, local)] {
        let size = u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
        bytes[offset..offset + 4].copy_from_slice(&(size + extra.len() as u32).to_le_bytes());
    }
    for (offset, start, extra) in [
        (entry + 30, entry + 46 + 14, central),
        (header + 28, header + 30 + 14, local),
    ] {
        bytes[offset..offset + 2].copy_from_slice(&(extra.len() as u16).to_le_bytes());
        bytes.splice(start..start, extra.iter().copied());
    }
    bytes
}

#[test]
fn a16_rejects_private_zip_fields_in_either_header() {
    let opaque = b"\x11\x77\x08\0DEMOssid";
    for bytes in [
        zip_extras(opaque, &[]),
        zip_extras(&[], opaque),
        zip_extras(opaque, opaque),
    ] {
        assert!(bytes.windows(8).any(|s| s == b"DEMOssid"));
        rejected(&bytes, Error::Entries);
    }
}

#[test]
fn zip_timestamps_have_exact_structure_and_no_extra_payload() {
    let local = b"UT\x09\0\x03\x10\x20\x30\x40\x50\x60\x70\x40";
    let central = b"UT\x05\0\x03\x10\x20\x30\x40";
    let timestamp = zip_extras(local, central);
    assert_eq!(decode(Cursor::new(timestamp)).unwrap(), example());
    let mut ntfs = b"\x0a\0\x20\0\0\0\0\0\x01\0\x18\0".to_vec();
    ntfs.extend([0; 24]);
    assert_eq!(
        decode(Cursor::new(zip_extras(&ntfs, &ntfs))).unwrap(),
        example()
    );
    ntfs[8] = 2;
    for malformed in [
        b"UT\x09\0\x01DEMOssid".as_slice(),
        b"UT\x05\0\x81\x10\x20\x30\x40",
        b"UT\x07\0\x01\x10\x20\x30\x40",
        b"UT\x05",
        &ntfs,
        &[central.as_slice(), central].concat(),
    ] {
        rejected(&zip_extras(malformed, &[]), Error::Archive);
        rejected(&zip_extras(&[], malformed), Error::Archive);
    }
    rejected(&zip_extras(local, local), Error::Archive);
    rejected(&zip_extras(central, central), Error::Archive);
}

#[test]
fn a15_entries_and_duplicate_central_names() {
    let report = ("report.json", REPORT.as_bytes());
    let samples = ("samples.ndjson", SAMPLES.as_bytes());
    let store = CompressionMethod::Stored;
    for extra in ["photo.jpg", "aux/", "../report.json", "other.zip"] {
        rejected(
            &archive(&[report, samples, (extra, b"")], store),
            Error::Entries,
        );
    }
    for name in [
        "../report.json",
        "folder/report.json",
        "REPORT.json",
        "report.json/",
    ] {
        rejected(
            &archive(&[(name, report.1), samples], store),
            Error::Entries,
        );
    }
    let mut dup = archive(&[report, samples, ("repeat.json", report.1)], store);
    let (header, central) = offsets(&dup, 2);
    for start in [header + 30, central + 46] {
        dup[start..start + 11].copy_from_slice(b"report.json");
    }
    rejected(&dup, Error::Entries);
    let mut disguised = package(report.1, samples.1);
    disguised[30..41].copy_from_slice(b"../bad.json");
    rejected(&disguised, Error::Archive);
    let mut disguised = package(report.1, samples.1);
    let (_, central) = offsets(&disguised, 0);
    for flags in [0o120777_u32 << 16, 0o040755_u32 << 16, 0x10, 0x400] {
        disguised[central + 38..central + 42].copy_from_slice(&flags.to_le_bytes());
        rejected(&disguised, Error::Entries);
    }
}

#[test]
fn a15_bad_header_sizes_crc_and_compression() {
    let bytes = package(REPORT.as_bytes(), SAMPLES.as_bytes());
    rejected(&bytes[..bytes.len() - 1], Error::Archive);
    let mut trailing = bytes.clone();
    trailing.push(0);
    rejected(&trailing, Error::Archive);
    let mut prefixed = b"junk".to_vec();
    prefixed.extend(&bytes);
    rejected(&prefixed, Error::Archive);
    for (offset, value) in [(6, 1_u16), (6, 0x40), (8, 99)] {
        let mut bad = bytes.clone();
        let (_, central) = offsets(&bad, 0);
        for start in [offset, central + offset + 2] {
            bad[start..start + 2].copy_from_slice(&value.to_le_bytes());
        }
        rejected(&bad, Error::Unsupported);
    }
    for i in [0, 1] {
        let (header, central) = offsets(&bytes, i);
        let mut bad = bytes.clone();
        bad[header + 14] ^= 0x20;
        bad[central + 16] ^= 0x20;
        rejected(&bad, Error::Integrity);
        let mut bad = archive(
            &[
                ("report.json", REPORT.as_bytes()),
                ("samples.ndjson", SAMPLES.as_bytes()),
            ],
            CompressionMethod::Deflated,
        );
        let (header, central) = offsets(&bad, i);
        let size = u32::from_le_bytes(bad[header + 22..header + 26].try_into().unwrap());
        for lie in [size - 1, size + 1] {
            for start in [header + 22, central + 24] {
                bad[start..start + 4].copy_from_slice(&lie.to_le_bytes());
            }
            rejected(&bad, Error::Integrity);
        }
    }
}

#[test]
fn a15_duplicate_keys_invalid_json_and_unknown_version() {
    for (field, replacement) in [
        (r#""revision": 2"#, r#""revision": 2, "revision": 3"#),
        (
            r#""system": "complete""#,
            r#""system":"timeout","sy\u0073tem":"complete""#,
        ),
        (
            r#""moving_frames": true"#,
            r#""moving_frames":true,"moving_frames":false"#,
        ),
    ] {
        let bytes = package(
            REPORT.replacen(field, replacement, 1).as_bytes(),
            SAMPLES.as_bytes(),
        );
        rejected(&bytes, Error::DuplicateKey);
    }
    rejected(
        &package(
            REPORT.as_bytes(),
            br#"{"t_ms":15000,"t_ms":16000,"values":[1]}"#,
        ),
        Error::DuplicateKey,
    );
    rejected(
        &package(br#"{"format_version":77,"future":true}"#, b""),
        Error::UnknownVersion(77),
    );
    for raw in [b"\xEF\xBB\xBF".as_slice(), b"\xFF", b"PK\x03\x04"] {
        rejected(
            &package(&[raw, REPORT.as_bytes()].concat(), b""),
            Error::Json("report.json"),
        );
        rejected(
            &package(REPORT.as_bytes(), &[raw, SAMPLES.as_bytes()].concat()),
            Error::Json("samples.ndjson"),
        );
    }
    for raw in [
        "{\"t_ms\":15000,\"values\":[",
        "{\"t_ms\":15000,\"values\":[NaN]}\n",
        "{\"t_ms\":15000,\"values\":[1e402]}\n",
        "\n",
        "[15000,[54.5]]\n",
        "{\"t_ms\":15000,\n\"values\":[1]}\n",
        "{\"t_ms\":15000,\"values\":[1]}\r\n",
    ] {
        rejected(
            &package(REPORT.as_bytes(), raw.as_bytes()),
            Error::Json("samples.ndjson"),
        );
    }
}

#[test]
fn lexical_types_unknown_fields_and_privacy() {
    let original: serde_json::Value = serde_json::from_str(REPORT).unwrap();
    for (path, value) in [
        ("/order/value", json!(1050)),
        ("/run/profile", json!([])),
        ("/machine", json!(["ПК", null])),
        ("/devices/2/driver/date", json!("2026-1-2")),
        ("/started_at", json!("2026-12-22T10:15:00+00:00")),
        ("/captured_at", json!("2026-12-22 10:15:00Z")),
        ("/report_id", json!(ID.simple().to_string())),
        (
            "/checks/0/details",
            json!({"moving_frames":true,"signal_percent":null}),
        ),
        ("/checks/0/details", json!({"frame":"DEMO"})),
        ("/checks/0/details", json!({"ssid":"DEMO"})),
        ("/checks/0/details", json!({"password":"DEMO"})),
        (
            "/history",
            json!([{"period":"prior","kind":"disk","code":1,"last_at":"2026-12-22T10:00:00Z","count":1,"message":"DEMO"}]),
        ),
    ] {
        let mut changed = original.clone();
        *changed.pointer_mut(path).unwrap() = value;
        assert_eq!(
            read_raw(&changed.to_string(), SAMPLES).err(),
            Some(Error::Json("report.json")),
            "{path}"
        );
    }
    for key in ["baseline", "order", "stop_reason", "note", "inventory"] {
        let mut changed = original.clone();
        changed.as_object_mut().unwrap().remove(key).unwrap();
        rejected(
            &package(changed.to_string().as_bytes(), b""),
            Error::Json("report.json"),
        );
    }
    let mut changed = original;
    changed["samples"] = json!([]);
    rejected(
        &package(changed.to_string().as_bytes(), b""),
        Error::Json("report.json"),
    );
}

#[test]
fn bound_json_depth_and_record_lengths() {
    for (depth, expected) in [
        (32, Error::Json("report.json")),
        (33, Error::Limit("json.depth")),
    ] {
        let raw = format!(
            r#"{{"format_version":1,"x":{}0{}}}"#,
            "[".repeat(depth - 1),
            "]".repeat(depth - 1)
        );
        rejected(&package(raw.as_bytes(), b""), expected);
    }
    let mut bytes = REPORT.as_bytes().to_vec();
    bytes.resize(4 * 1024 * 1024, b' ');
    assert_eq!(
        decode(Cursor::new(package(&bytes, SAMPLES.as_bytes()))).unwrap(),
        example()
    );
    bytes.push(b' ');
    rejected(&package(&bytes, b""), Error::Limit("report.json"));
    let mut lie = archive(
        &[("report.json", &bytes), ("samples.ndjson", b"")],
        CompressionMethod::Deflated,
    );
    let (header, central) = offsets(&lie, 0);
    for start in [header + 22, central + 24] {
        lie[start..start + 4].copy_from_slice(&1_u32.to_le_bytes());
    }
    rejected(&lie, Error::Integrity);
    let mut line = SAMPLES.lines().next().unwrap().as_bytes().to_vec();
    line.resize(16 * 1024, b' ');
    line.push(b'\n');
    assert_eq!(
        decode(Cursor::new(package(REPORT.as_bytes(), &line)))
            .unwrap()
            .samples
            .len(),
        1
    );
    line.insert(0, b' ');
    rejected(
        &package(REPORT.as_bytes(), &line),
        Error::Limit("samples.line"),
    );
}

fn id(value: &str) -> DeviceId {
    serde_json::from_value(json!(value)).unwrap()
}

fn changed(change: impl FnOnce(&mut Report), field: &'static str) {
    let mut report = example();
    change(&mut report);
    invalid(&report, field);
}

#[test]
fn version_identity_orders_and_clock_correction() {
    rejected(
        &package(br#"{"future":{"parts":[]},"format_version":12345}"#, b""),
        Error::UnknownVersion(12345),
    );
    let mut report = example();
    report.format_version = 3;
    assert_eq!(validate(&report), Err(Error::UnknownVersion(3)));
    for invalid_id in [
        "12ac347e-9fd9-55f1-b236-000000000001",
        "12ac347e-9fd9-45f1-0236-000000000001",
    ] {
        changed(
            |r| r.report_id = Uuid::parse_str(invalid_id).unwrap(),
            "report_id",
        );
    }
    for revision in [0, i32::MAX as u32 + 1] {
        changed(|r| r.revision = revision, "revision");
        changed(
            |r| {
                r.baseline = Some(Baseline {
                    report_id: uuid::uuid!("12ac347e-9fd9-45f1-b236-000000000002"),
                    revision,
                })
            },
            "baseline",
        );
    }
    changed(
        |r| {
            r.baseline = Some(Baseline {
                report_id: ID,
                revision: 1,
            })
        },
        "baseline",
    );
    for number in ["0", "01", "9223372036854775808", "1.0", "+1", "-1", ""] {
        changed(|r| r.order = Some(Order::Number(number.into())), "order");
    }
    for code in ["".into(), "1234\n".into(), "0".repeat(129)] {
        changed(|r| r.order = Some(Order::Barcode(code)), "order");
    }
    let mut report = example();
    report.revision = 2_147_483_647;
    report.captured_at = report.started_at - chrono::TimeDelta::hours(2);
    report.order = Some(Order::Barcode("0".repeat(128)));
    roundtrip(&report);
    report.order = Some(Order::Number("9223372036854775807".into()));
    roundtrip(&report);
}

#[test]
fn complete_groups_clock_and_interrupted_state() {
    changed(
        |r| r.collection.auto_at_ms = Some(17001),
        "collection.auto_at_ms",
    );
    changed(|r| r.collection.auto_at_ms = None, "collection.auto_at_ms");
    changed(
        |r| r.collection.mode = CollectionMode::Selected,
        "collection.auto_at_ms",
    );
    changed(
        |r| {
            r.collection.groups.remove(&Group::Network);
        },
        "collection.groups",
    );
    changed(
        |r| {
            r.collection
                .groups
                .insert(Group::Pnp, GroupState::NotRequested);
        },
        "collection.groups",
    );
    changed(
        |r| r.stop_reason = Some(InterruptReason::Manual),
        "stop_reason",
    );
    changed(|r| r.state = State::Interrupted, "stop_reason");
    changed(|r| r.state = State::Completed, "run.state");
    let mut report = example();
    report
        .collection
        .groups
        .insert(Group::Network, GroupState::Running);
    roundtrip(&report);
    report.state = State::Completed;
    report.run.phases[0].end_ms = Some(17000);
    report.run.state = RunState::Completed;
    invalid(&report, "collection.groups");
    report
        .collection
        .groups
        .insert(Group::Network, GroupState::Interrupted);
    report.collection.auto_at_ms = None;
    roundtrip(&report);
}

#[test]
fn private_identifiers_and_cyclic_parents() {
    changed(|r| r.devices[0].id = id("system"), "devices.id");
    changed(|r| r.devices[0].id = id("bt0"), "devices.id");
    changed(|r| r.devices[0].id = id(r"USB\VID_1234\DEMO"), "devices.id");
    changed(
        |r| r.devices[0].parent = Some(id("unknown")),
        "devices.parent",
    );
    changed(
        |r| {
            r.devices[0].parent = Some(id("cam0"));
            r.devices[2].parent = Some(id("bt0"));
            r.devices[1].parent = Some(id("cpu0"));
        },
        "devices.parent",
    );
    changed(|r| r.devices[2].origin = Origin::Manual, "devices.origin");
    changed(
        |r| r.devices[2].driver.as_mut().unwrap().inf = Some(r"C:\Users\DEMO\demo.inf".into()),
        "devices.driver.inf",
    );
    for hardware in [
        r"PCI\VEN_1234&DEV_5678\1&DEMO",
        r"USB\VID_1234\DEMO",
        "192.0.2.1",
        "00:11:22:33:44:55",
        "00-11-22-33-44-55",
    ] {
        changed(
            |r| r.devices[0].hardware_ids.push(hardware.into()),
            "devices.hardware_ids",
        );
    }
    let mut report = example();
    let mut device = report.devices[0].clone();
    device.id = id("port_left_1");
    device.origin = Origin::Manual;
    device.kind = "port".into();
    device.present = None;
    device.name = "USB-C слева".into();
    device.parent = Some(id("cpu0"));
    report.devices.push(device);
    roundtrip(&report);
}

#[test]
fn inventory_has_a_unique_typed_unit_and_missing_reason() {
    changed(
        |r| r.inventory[0].scope = "foreign".into(),
        "inventory.scope",
    );
    changed(
        |r| r.inventory.push(r.inventory[0].clone()),
        "inventory.key",
    );
    changed(|r| r.inventory[0].key = "ssid".into(), "inventory.key");
    changed(
        |r| r.inventory[0].source = "message from OS".into(),
        "inventory.source",
    );
    changed(
        |r| r.inventory[0].unit = Some("mWh".into()),
        "inventory.unit",
    );
    changed(
        |r| r.inventory[0].reason = Some(MissingReason::Denied),
        "inventory.reason",
    );
    changed(|r| r.inventory[0].value = None, "inventory.reason");
    changed(
        |r| r.inventory[0].value = Some(Scalar::Flag(true)),
        "inventory.value",
    );
    let mut report = example();
    report.devices[1].kind = "battery".into();
    report.checks.pop();
    let battery = InventoryEntry {
        scope: "bt0".into(),
        key: "design_capacity".into(),
        unit: Some("mWh".into()),
        source: "battery".into(),
        value: Some(Scalar::Unsigned(60000)),
        reason: None,
    };
    report.inventory.push(battery.clone());
    report.inventory.push(InventoryEntry {
        key: "full_capacity".into(),
        value: None,
        reason: Some(MissingReason::Unsupported),
        ..battery
    });
    roundtrip(&report);
    report.inventory[1].value = Some(Scalar::Number(f64::INFINITY));
    invalid(&report, "inventory.value");
    report.inventory[1].value = Some(Scalar::Text("60000".into()));
    invalid(&report, "inventory.value");
}

#[test]
fn grouped_history_and_local_events() {
    let mut report = example();
    let prior = HistoryEntry {
        period: Period::Prior,
        kind: HistoryKind::Whea,
        code: 17,
        last_at: report.started_at - chrono::TimeDelta::days(7),
        count: 2,
    };
    let current = HistoryEntry {
        period: Period::Current,
        last_at: report.started_at,
        ..prior.clone()
    };
    report.history = vec![prior.clone(), current];
    let added = ReportEvent {
        kind: "device_added".into(),
        target: Some("cam0".into()),
        at_ms: 1000,
        code: None,
        cause: None,
        value: None,
    };
    report.events.push(added);
    roundtrip(&report);
    report.history.push(prior);
    invalid(&report, "history");
    report.history.pop();
    report.history[1].count = 0;
    invalid(&report, "history.count");
    report.history[1].count = 1;
    report.history[0].last_at -= chrono::TimeDelta::milliseconds(1);
    invalid(&report, "history.last_at");
    changed(|r| r.events[0].at_ms = 17001, "events.at_ms");
    changed(|r| r.events[0].kind = "raw_error".into(), "events.kind");
    changed(
        |r| r.events[0].cause = Some("message from OS".into()),
        "events.cause",
    );
    changed(
        |r| r.events[0].target = Some("cpu0".into()),
        "events.target",
    );
    changed(
        |r| r.events[0].value = Some(Scalar::Text("message from OS".into())),
        "events.value",
    );
}

#[test]
fn current_history_is_bounded_even_when_the_clock_moves_backwards() {
    let mut report = example();
    let start = report.started_at;
    let ms = chrono::TimeDelta::milliseconds;
    report.history.push(HistoryEntry {
        period: Period::Current,
        kind: HistoryKind::Whea,
        code: 17,
        last_at: start + ms(15000),
        count: 1,
    });
    report.captured_at = start + ms(10000);
    roundtrip(&report);
    for (capture, lower, upper) in [
        (10000, -7000, 17000),
        (-1000, -18000, 17000),
        (20000, 0, 20000),
    ] {
        report.captured_at = start + ms(capture);
        for offset in [lower, upper] {
            report.history[0].last_at = start + ms(offset);
            roundtrip(&report);
        }
        for offset in [lower - 1, upper + 1] {
            report.history[0].last_at = start + ms(offset);
            invalid_both_ways(&report, "history.last_at");
        }
    }
    report.captured_at = start - ms(1000);
    report.history[0].last_at = "2099-01-01T00:00:00Z".parse().unwrap();
    invalid_both_ways(&report, "history.last_at");
}

#[test]
fn check_identity_and_result_dictionary() {
    changed(|r| r.checks[0].attempt = 0, "checks.attempt");
    changed(|r| r.checks.push(r.checks[1].clone()), "checks.attempt");
    changed(|r| r.checks[0].at_ms = 17001, "checks.at_ms");
    changed(|r| r.checks[0].device = Some(id("cpu0")), "checks.device");
    changed(|r| r.checks[0].device = None, "checks.device");
    changed(
        |r| r.checks[0].details.scan = Some(Scan::Complete),
        "checks.details",
    );
    changed(
        |r| r.checks[0].details.fps = Some(-1.0),
        "checks.details.fps",
    );
    changed(
        |r| r.checks[0].details.moving_frames = None,
        "checks.status",
    );
    changed(
        |r| r.checks[1].details.speed_mbps = Some(f64::NAN),
        "checks.details.speed_mbps",
    );
    let mut report = example();
    let check = &mut report.checks[0];
    check.id = CheckId::MicrophoneLevel;
    check.details = CheckDetails {
        reacts: Some(true),
        peak_percent: Some(100.0),
        ..Default::default()
    };
    report.devices[2].kind = "microphone".into();
    roundtrip(&report);
    report.checks[0].details.peak_percent = Some(100.01);
    invalid(&report, "checks.details.peak_percent");
}

fn limit(report: &Report, field: &'static str) {
    assert_eq!(validate(report).err(), Some(Error::Limit(field)));
    assert_eq!(encode(report).err(), Some(Error::Limit(field)));
}

#[test]
fn structural_limits_and_parent_depth() {
    let mut report = example();
    let mut device = report.devices[0].clone();
    device.id = id("device_2047");
    report.devices.push(device.clone());
    for i in 4..2048 {
        device.parent = Some(device.id.clone());
        device.id = id(&format!("device_{}", 2047 - i));
        report.devices.push(device.clone());
    }
    let check = report.checks[0].clone();
    report.checks = (1..=4096)
        .map(|attempt| Check {
            attempt,
            ..check.clone()
        })
        .collect();
    report.events.resize(4096, report.events[0].clone());
    report.history = (0..512)
        .map(|code| HistoryEntry {
            period: Period::Current,
            kind: HistoryKind::Whea,
            code,
            last_at: report.started_at,
            count: 1,
        })
        .collect();
    roundtrip(&report);
    report.checks.push(check);
    limit(&report, "checks");
    report.checks.pop();
    report.history.push(report.history[0].clone());
    limit(&report, "history");
    report.history.pop();
    report.events.push(report.events[0].clone());
    limit(&report, "events");
    report.events.pop();
    report.devices.push(device);
    limit(&report, "devices");
}

#[test]
fn text_limits_count_characters_and_not_bytes() {
    let mut report = example();
    report.note = "Я".repeat(2000);
    report.checks[0].note = "О".repeat(2000);
    report.checks[1].details.location = Some("Э".repeat(1024));
    report.devices[0].name = "Н".repeat(256);
    report.devices[0].hardware_ids.push("G".repeat(512));
    roundtrip(&report);
    report.note.push('я');
    limit(&report, "note");
    report.note.pop();
    report.checks[0].note.push('я');
    limit(&report, "checks.note");
    report.checks[0].note.pop();
    report.checks[1]
        .details
        .location
        .as_mut()
        .unwrap()
        .push('я');
    limit(&report, "checks.details.location");
    report.checks[1].details.location = None;
    report.devices[0].name.push('я');
    invalid(&report, "devices.name");
    report.devices[0].name.pop();
    report.devices[0].hardware_ids[0].push('H');
    invalid(&report, "devices.hardware_ids");
}

#[test]
fn canonical_json_budget_applies_before_export() {
    let mut report = example();
    let check = report.checks[0].clone();
    report.checks = (1..=2100)
        .map(|attempt| Check {
            attempt,
            ..check.clone()
        })
        .collect();
    let mut remaining = 4 * 1024 * 1024 - serde_json::to_vec(&report).unwrap().len();
    for check in &mut report.checks {
        let size = remaining.min(2000);
        check.note = "N".repeat(size);
        remaining -= size;
    }
    assert_eq!(serde_json::to_vec(&report).unwrap().len(), 4 * 1024 * 1024);
    validate(&report).unwrap();
    let bytes = encode(&report).unwrap();
    assert_eq!(decode(Cursor::new(bytes)).unwrap().checks.len(), 2100);
    report.note.push('1');
    limit(&report, "report.json");
}

#[test]
fn archive_and_sample_stream_budgets() {
    let out = vec![0_u8; 64 * 1024 * 1024 + 1];
    rejected(&out[..64 * 1024 * 1024], Error::Archive);
    rejected(&out, Error::Limit("archive"));
    drop(out);
    let mut report = example();
    report.elapsed_ms = 4_000_000;
    for extra in [false, true] {
        let mut zip = ZipWriter::new(Cursor::new(Vec::with_capacity(48 * 1024 * 1024 + 4096)));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        zip.start_file("report.json", options).unwrap();
        serde_json::to_writer(&mut zip, &report).unwrap();
        zip.start_file("samples.ndjson", options).unwrap();
        for row in 0..3072 {
            let mut line =
                format!("{{\"t_ms\":{},\"values\":[null]}}", 15000 + 1000 * row).into_bytes();
            line.resize(16383 + usize::from(extra && row == 0), b' ');
            line.push(b'\n');
            zip.write_all(&line).unwrap();
        }
        let bytes = zip.finish().unwrap();
        if extra {
            assert_eq!(decode(bytes).err(), Some(Error::Limit("samples.ndjson")));
        } else {
            assert_eq!(decode(bytes).unwrap().samples.len(), 3072);
        }
    }
}

#[test]
fn samples_on_the_recording_grid_keep_sparse_rows_and_precision() {
    let mut report = example();
    report.samples.remove(1);
    report.samples[0].values[0] = Some(0.10000000000000002);
    roundtrip(&report);
    for value in [14999, 15000, 16001, 18000] {
        changed(|r| r.samples[1].t_ms = value, "samples.t_ms");
    }
    changed(|r| r.samples[0].values.clear(), "samples.values");
    changed(
        |r| r.samples[1].values[0] = Some(f64::NAN),
        "samples.values",
    );
    changed(
        |r| r.samples[1].values[0] = Some(f64::NEG_INFINITY),
        "samples.values",
    );
    changed(
        |r| {
            r.channels[0].metric = "cpu_usage".into();
            r.channels[0].unit = Unit::Percent;
            r.samples[1].values[0] = Some(101.0);
        },
        "samples.values",
    );
    let last = 15_000 + 14_400_000;
    report.elapsed_ms = last;
    report.samples = (0..=14400)
        .map(|i| Sample {
            t_ms: 15000 + i * 1000,
            values: vec![None],
        })
        .collect();
    roundtrip(&report);
    report.samples.push(Sample {
        t_ms: last + 1000,
        values: vec![None],
    });
    limit(&report, "samples.rows");
    report.samples.pop();
    report.elapsed_ms += 1;
    limit(&report, "run.window");
    report.run.phases[0].end_ms = Some(last);
    report.run.state = RunState::Completed;
    validate(&report).unwrap();
}

#[test]
fn channels_at_maximum_width() {
    let mut report = example();
    for i in 1..128 {
        report.channels.push(Channel {
            id: format!("c{i}"),
            ..report.channels[0].clone()
        });
    }
    for sample in &mut report.samples {
        sample.values.resize(128, None);
    }
    roundtrip(&report);
    report.channels.push(Channel {
        id: "c128".into(),
        ..report.channels[0].clone()
    });
    limit(&report, "channels");
}

fn active_profile() -> Report {
    let mut session = Session::start(ID, at(0), CollectionMode::Full);
    let start = stress(&mut session);
    session.apply(start).unwrap();
    session.snapshot(at(1000)).as_ref().clone()
}

#[test]
fn run_mode_order_and_stop_reason_are_independent() {
    changed(|r| r.run.mode = RunMode::None, "run.mode");
    changed(|r| r.run.mode = RunMode::Stress, "run.profile");
    changed(|r| r.run.state = RunState::Protected, "run.stop_reason");
    changed(|r| r.run.stopped_at_ms = Some(15000), "run.stopped_at_ms");
    changed(
        |r| r.run.phases[0].phase = PhaseKind::Cooldown,
        "run.phases",
    );
    changed(|r| r.run.phases[0].start_ms = 18000, "run.phases");
    changed(|r| r.run.phases[0].end_ms = Some(14000), "run.phases");
    changed(|r| r.run.state = RunState::Completed, "run.phases");
    let mut report = active_profile();
    report.run.state = RunState::Protected;
    report.run.stop_reason = Some(StopReason::Temperature);
    report.run.stopped_at_ms = Some(950);
    report.run.phases[0].end_ms = Some(950);
    report.run.phases.push(Phase {
        phase: PhaseKind::Cooldown,
        start_ms: 950,
        end_ms: None,
    });
    roundtrip(&report);
    report.run.phases[1].start_ms = 949;
    invalid(&report, "run.phases");
    report.run.phases[1].start_ms = 950;
    report.run.stop_reason = Some(StopReason::Manual);
    invalid(&report, "run.stop_reason");
    report.run.state = RunState::Stopped;
    report.run.stopped_at_ms = Some(1001);
    invalid(&report, "run.stopped_at_ms");
}

#[test]
fn revoking_permission_ends_the_active_phase_even_with_cooldown() {
    let mut report = active_profile();
    report.elapsed_ms = 17000;
    report.run.phases[0].start_ms = 15000;
    report.run.phases[0].end_ms = Some(16100);
    report.run.state = RunState::Protected;
    report.run.stop_reason = Some(StopReason::Temperature);
    report.run.stopped_at_ms = Some(15001);
    invalid_both_ways(&report, "run.stopped_at_ms");
    report.run.phases.push(Phase {
        phase: PhaseKind::Cooldown,
        start_ms: 16100,
        end_ms: None,
    });
    invalid_both_ways(&report, "run.stopped_at_ms");
    report.run.phases[0].end_ms = Some(15001);
    roundtrip(&report);
    report.run.stopped_at_ms = Some(15900);
    invalid_both_ways(&report, "run.stopped_at_ms");
    report.run.stopped_at_ms = Some(16500);
    report.run.phases[1].end_ms = Some(16500);
    roundtrip(&report);
}

#[test]
fn protection_during_idle_or_monitor_keeps_the_stop_time() {
    for idle in [true, false] {
        let mut session = Session::start(ID, at(0), CollectionMode::Full);
        let mut start = stress(&mut session);
        let Event::RunStarted { profile, .. } = &mut start else {
            unreachable!()
        };
        if idle {
            let p = profile.as_mut().unwrap();
            p.idle_s = 120;
            p.started.clear();
            p.threads = 0;
        } else {
            *profile = None;
        }
        session.apply(start).unwrap();
        session.apply(Event::Tick(at(500))).unwrap();
        session.apply(Event::RunStopped(StopReason::Sleep)).unwrap();
        session.apply(Event::Tick(at(1000))).unwrap();
        session
            .apply(Event::SetNote("После остановки".into()))
            .unwrap();
        let mut report = roundtrip(&session.snapshot(at(1000)));
        assert_eq!(report.run.stopped_at_ms, Some(500));
        if idle {
            report.run.phases.push(Phase {
                phase: PhaseKind::Cooldown,
                start_ms: 600,
                end_ms: None,
            });
            roundtrip(&report);
        }
        report.run.phases[0].end_ms = Some(501);
        invalid_both_ways(&report, "run.stopped_at_ms");
    }
}

#[test]
fn completed_stress_requires_actual_work_and_a_load_interval() {
    let mut report = active_profile();
    report.run.state = RunState::Completed;
    report.run.phases[0].end_ms = Some(1000);
    roundtrip(&report);
    let profile = report.run.profile.as_mut().unwrap();
    profile.idle_s = 120;
    profile.started.clear();
    profile.threads = 0;
    report.run.phases[0].phase = PhaseKind::Idle;
    invalid_both_ways(&report, "run.profile.started");
    report.run.phases[0].phase = PhaseKind::Load;
    invalid_both_ways(&report, "run.profile.started");
    report
        .run
        .profile
        .as_mut()
        .unwrap()
        .started
        .push(Workload::Cpu);
    report.run.phases[0].end_ms = Some(0);
    invalid_both_ways(&report, "run.profile.started");
}

#[test]
fn profile_duration_and_control_lines() {
    let mut report = active_profile();
    let change = |f: fn(&mut Profile), name| {
        let mut bad = active_profile();
        f(bad.run.profile.as_mut().unwrap());
        invalid(&bad, name);
    };
    change(|p| p.load_s = 0, "run.profile.duration");
    change(|p| p.load_s = u32::MAX, "run.profile.duration");
    change(|p| p.started.push(Workload::Gpu), "run.profile.started");
    change(|p| p.requested.push(Workload::Cpu), "run.profile.requested");
    change(|p| p.targets[0] = id("foreign"), "run.profile.targets");
    change(|p| p.limits.clear(), "run.profile.limits");
    change(
        |p| p.limits[0].channel = "other".into(),
        "run.profile.limits",
    );
    change(
        |p| p.limits[0].max_degc = f64::INFINITY,
        "run.profile.limits",
    );
    change(
        |p| p.limits[0].source = LimitSource::ManufacturerSpec,
        "run.profile.limits",
    );
    report.run.profile.as_mut().unwrap().load_s = 14400 - 180;
    roundtrip(&report);
    report.run.profile.as_mut().unwrap().load_s += 1;
    invalid(&report, "run.profile.duration");
    report.run.profile.as_mut().unwrap().load_s -= 1;
    report.run.phases[0].start_ms = 1000;
    report.run.phases.insert(
        0,
        Phase {
            phase: PhaseKind::Observe,
            start_ms: 0,
            end_ms: Some(1000),
        },
    );
    invalid(&report, "run.profile.duration");
}

#[test]
fn no_data_may_follow_a_deflate_stream_or_hide_between_parts() {
    let parts = [
        ("report.json", REPORT.as_bytes()),
        ("samples.ndjson", SAMPLES.as_bytes()),
    ];
    for hidden in [false, true] {
        let mut bytes = archive(&parts, CompressionMethod::Deflated);
        let (second, central) = offsets(&bytes, 1);
        let directory = offsets(&bytes, 0).1;
        let end = bytes.len() - 22;
        // Перед каталогом оставлен один байт. Во втором случае он приписан к потоку Deflate.
        bytes[end + 16..end + 20].copy_from_slice(&((directory + 1) as u32).to_le_bytes());
        if hidden {
            let compressed =
                u32::from_le_bytes(bytes[second + 18..second + 22].try_into().unwrap());
            for offset in [second + 18, central + 20] {
                bytes[offset..offset + 4].copy_from_slice(&(compressed + 1).to_le_bytes());
            }
        }
        bytes.insert(directory, b'!');
        rejected(
            &bytes,
            if hidden {
                Error::Integrity
            } else {
                Error::Archive
            },
        );
    }
}

#[test]
fn valid_streaming_zip_checks_the_data_descriptor() {
    let mut zip = ZipWriter::new_stream(Vec::new());
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    zip.start_file("report.json", options).unwrap();
    zip.write_all(REPORT.as_bytes()).unwrap();
    zip.start_file("samples.ndjson", options).unwrap();
    zip.write_all(SAMPLES.as_bytes()).unwrap();
    let mut bytes = zip.finish().unwrap().into_inner();
    assert_eq!(decode(Cursor::new(&bytes)).unwrap(), example());
    let descriptor = bytes.windows(4).position(|w| w == b"PK\x07\x08").unwrap();
    bytes[descriptor + 4] ^= 0x20;
    rejected(&bytes, Error::Integrity);
}

#[test]
fn reject_too_many_values_before_reading_the_next_row() {
    let rows = "{\"t_ms\":15000,\"values\":[1,2]}\ninvalid\n";
    rejected(
        &package(REPORT.as_bytes(), rows.as_bytes()),
        Error::Invalid("samples.values"),
    );
    let rows = format!(
        "{{\"t_ms\":15000,\"values\":[{}1]}}\ninvalid\n",
        "0,".repeat(128)
    );
    rejected(
        &package(REPORT.as_bytes(), rows.as_bytes()),
        Error::Invalid("samples.values"),
    );
}

#[test]
fn no_alternative_enum_or_version_encodings() {
    rejected(&package(b"[700]", b""), Error::Json("report.json"));
    let bad = REPORT.replace(r#""events": "complete""#, r#""events":{"complete":null}"#);
    rejected(
        &package(bad.as_bytes(), SAMPLES.as_bytes()),
        Error::Json("report.json"),
    );
}

#[test]
fn valid_numeric_serial_and_normalized_locations() {
    let mut report = example();
    report.machine.serial = Some("000012345678".into());
    roundtrip(&report);
    for location in [
        "pci:300:0:1",
        "pci:0:31:8",
        "pci:1:0",
        "pci:0:-1:0",
        "pci:000:01:0",
        "C:/Users/DEMO",
    ] {
        changed(
            |r| r.devices[0].location = Some(location.into()),
            "devices.location",
        );
    }
    for hardware in [
        r"DEMO\file",
        r"USB\DEV_AABBCCDDEEFF",
        r"BTHENUM\Dev_AABBCCDDEEFF",
    ] {
        changed(
            |r| r.devices[1].compatible_ids.push(hardware.into()),
            "devices.hardware_ids",
        );
    }
}

#[test]
fn attempts_without_started_keyboard_have_no_fictional_layout() {
    let mut session = Session::start(ID, at(0), CollectionMode::Selected);
    session
        .apply(check(CheckId::KeyboardKeys, None, CheckStatus::Pending))
        .unwrap();
    session.apply(Event::Complete).unwrap();
    let report = roundtrip(&session.snapshot(at(0)));
    assert_eq!(report.checks[0].details.layout, None);
    let mut invalid_report = report;
    invalid_report.checks[0].status = CheckStatus::Passed;
    invalid(&invalid_report, "checks.details.keyboard");
}

#[test]
fn media_and_manual_checks_keep_only_verified_results() {
    let mut report = example();
    report.devices[2].kind = "speaker".into();
    report.checks[0].id = CheckId::AudioLeft;
    report.checks[0].details = CheckDetails {
        heard: Some(Heard::Left),
        ..Default::default()
    };
    roundtrip(&report);
    report.checks[0].details.mono = Some(true);
    invalid(&report, "checks.status");
    report.devices[2].kind = "display".into();
    report.checks[0].id = CheckId::DisplayColors;
    report.checks[0].details = CheckDetails {
        passed: Some(vec!["red".into()]),
        failed: Some(vec!["white".into()]),
        ..Default::default()
    };
    report.checks[0].status = CheckStatus::Failed;
    roundtrip(&report);
    report.checks[0].details.passed = Some(vec!["white".into()]);
    invalid(&report, "checks.details");
    report.checks[0].details.passed = Some(vec!["raw_error".into()]);
    invalid(&report, "checks.details");
}

#[test]
fn same_zip_metadata_on_windows_and_other_hosts() {
    let zip = ZipArchive::new(Cursor::new(encode(&example()).unwrap())).unwrap();
    for index in 0..2 {
        let file = zip.by_index_data(index).unwrap();
        assert_eq!(file.system(), zip::System::Dos);
        assert_eq!(file.last_modified(), Some(zip::DateTime::default()));
        assert_eq!(file.external_attributes(), 0o100644 << 16);
    }
}

#[test]
fn dotted_package_versions_are_not_device_addresses() {
    let mut report = example();
    report.devices[2].driver.as_mut().unwrap().version = Some("1.2.3.4".into());
    roundtrip(&report);
    report.devices[2].driver.as_mut().unwrap().version = Some("v1.2.3.4".into());
    roundtrip(&report);
    report.inventory.push(InventoryEntry {
        key: "bios_version".into(),
        value: Some(Scalar::Text("2.0.1.9".into())),
        ..report.inventory[0].clone()
    });
    report.app_version = "0.1.0.2".into();
    roundtrip(&report);
    report.devices[2].name = "192.0.2.1".into();
    invalid(&report, "devices.name");
    changed(
        |r| r.devices[2].driver.as_mut().unwrap().version = Some("C:/Users/DEMO".into()),
        "devices.driver.version",
    );
}

#[test]
fn network_addresses_are_rejected_inside_names_and_identifiers() {
    for value in [
        r"USB\DEV_192.0.2.1",
        r"USB\DEMO-00-11-22-33-44-55",
        r"USB\DEV_AABBCCDDEEFF-DEMO",
    ] {
        let mut report = example();
        report.devices[0].hardware_ids.push(value.into());
        invalid_both_ways(&report, "devices.hardware_ids");
    }
    for value in [
        "Demo 192.0.2.1",
        "Demo [2001:db8::1]",
        "Demo IP:2001:db8::1",
        "Demo-00:11:22:33:44:55-ok",
        "Demo 0011.2233.4455",
        "Demo AABBCCDDEEFF",
    ] {
        let mut report = example();
        report.devices[0].name = value.into();
        invalid_both_ways(&report, "devices.name");
    }
    for value in ["demo-192.0.2.1", "demo-00-11-22-33-44-55"] {
        let mut report = example();
        report.devices[0].id = id(value);
        invalid_both_ways(&report, "devices.id");
    }
    let mut report = example();
    report.devices[0]
        .hardware_ids
        .push(r"PCI\VEN_1234&DEV_5678&SUBSYS_00112233&REV_01".into());
    report.devices[0].location = Some("pci:1:0:0".into());
    report.devices[2]
        .hardware_ids
        .push(r"USB\VID_1234&PID_5678&REV_0200&MI_01".into());
    report.devices[2]
        .compatible_ids
        .push(r"HID\{0000110B-0000-1000-8000-00805F9B34FB}".into());
    report.devices[2].driver.as_mut().unwrap().version = Some("10.0.22621.1".into());
    report.devices[1].kind = "port".into();
    report.checks[1].id = CheckId::UsbData;
    report.checks[1].method = Method::Assisted;
    report.checks[1].status = CheckStatus::Passed;
    report.checks[1].details.location = Some("Левая сторона, USB-C №1".into());
    report.checks[1].details.transfer_ok = Some(true);
    roundtrip(&report);
}

#[test]
fn dotted_addresses_after_hardware_id_components() {
    for value in [
        r"USB\DEV_AA.0011.2233.4455",
        r"USB\DEV_AA.0011.2233.4455.FF",
        r"PCI\DEV_7.192.0.2.1.8",
        r"USB\DEV_D192.0.2.1",
        r"HID\DEV_AA.001122334455.FF",
        r"USB\DEV_AA-00-11-22-33-44-55-BB",
    ] {
        let mut report = example();
        report.devices[0].hardware_ids.push(value.into());
        invalid_both_ways(&report, "devices.hardware_ids");
    }
}

#[test]
fn mac_addresses_at_name_component_boundaries() {
    for value in [
        "Demo MAC:0011.2233.4455",
        "Demo MAC:0011.2233.4455:AA",
        "Demo MAC:001122334455:AA",
        "Demo MAC:00:11:22:33:44:55:AA",
        "Demo MAC:00-11-22-33-44-55-AA",
    ] {
        let mut report = example();
        report.devices[0].name = value.into();
        invalid_both_ways(&report, "devices.name");
    }
}

#[test]
fn ipv6_addresses_at_name_component_boundaries() {
    for value in [
        "Demo IPv6:2001:0db8:0000:0000:0000:0000:0000:0001",
        "Demo IPv6:2001:0db8:0000:0000:0000:0000:0000:0001:AA",
        "Demo IPv6:2001:db8::1.AA",
        "Demo IPv6:2001:db8::1:FFFF:12345",
        "Demo IPv6:::ffff:192.0.2.1",
    ] {
        let mut report = example();
        report.devices[0].name = value.into();
        invalid_both_ways(&report, "devices.name");
    }
}

#[test]
fn component_checks_preserve_guids_versions_and_pci_locations() {
    let mut report = example();
    report.devices[0].name = "Demo ID:0000110B-0000-1000-8000-00805F9B34FB".into();
    report.devices[0].location = Some("pci:255:31:7".into());
    report.devices[2].driver.as_mut().unwrap().version = Some("31.0.101.5333".into());
    roundtrip(&report);
    report.devices[0].name = "A1234:".repeat(42);
    roundtrip(&report);
}

#[test]
fn gpu_availability_is_a_flag_on_the_gpu_or_system_only() {
    let mut session = Session::start(ID, at(0), CollectionMode::Selected);
    let gpu = session.register_device("gpu", "Видеоадаптер").unwrap();
    let camera = session.register_device("camera", "Камера").unwrap();
    let mut report = (*session.snapshot(at(50))).clone();
    report.inventory.push(InventoryEntry {
        scope: gpu.as_str().into(),
        key: "gpu_temperature_available".into(),
        source: "win32".into(),
        value: Some(Scalar::Flag(true)),
        unit: None,
        reason: None,
    });
    let bytes = encode(&report).unwrap();
    assert_eq!(decode(Cursor::new(bytes)).unwrap(), report);
    report.inventory[0].value = None;
    report.inventory[0].reason = Some(MissingReason::Denied);
    validate(&report).unwrap();
    report.inventory[0].scope = camera.as_str().into();
    invalid(&report, "inventory.key");
}
