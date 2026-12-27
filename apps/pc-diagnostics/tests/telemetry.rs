use chrono::DateTime;
use pcd::{Channel, CollectionMode, Device, Session, Timestamp, Unit, Uuid, telemetry::*};

const SESSION: Uuid = uuid::uuid!("b7a4decd-6a64-4904-8481-3a4b9f4f3d9b");

fn cards() -> Vec<Device> {
    let now = Timestamp {
        utc: DateTime::from_timestamp(1_798_366_500, 0).unwrap(),
        monotonic_ms: 60_000,
    };
    let mut session = Session::start(Uuid::new_v4(), now, CollectionMode::Selected);
    session.register_device("gpu", "Demo Radeon").unwrap();
    session.register_device("gpu", "Demo Radeon").unwrap();
    let mut cards = session.snapshot(now).devices.clone();
    for (card, bus) in cards.iter_mut().zip([3, 5]) {
        card.hardware_ids = vec![r"PCI\VEN_1002&DEV_BEEF&SUBSYS_00AA1234&REV_01".into()];
        card.location = Some(format!("pci:{bus}:0:0"));
    }
    cards
}

fn adapter(bus: u32) -> Adapter {
    Adapter {
        luid: 741,
        vendor_id: 0x1002,
        device_id: 0xbeef,
        subsystem_id: Some(0x00aa1234),
        location: PciAddress::new(bus, 0, 0),
    }
}

#[test]
fn reordered_same_vendor_adapters() {
    let mut cards = cards();
    let target = cards[1].id.clone();
    assert_eq!(
        match_adapter(&adapter(5), &cards),
        Match::Unique(target.clone())
    );
    cards.reverse();
    let mut after_restart = adapter(5);
    after_restart.luid = 2;
    assert_eq!(match_adapter(&after_restart, &cards), Match::Unique(target));
}

#[test]
fn duplicate_without_location_is_ambiguous() {
    let mut cards = cards();
    let mut gpu = adapter(5);
    gpu.location = None;
    assert_eq!(match_adapter(&gpu, &cards), Match::Ambiguous);
    for card in &mut cards {
        card.location = None;
    }
    assert_eq!(match_adapter(&adapter(5), &cards), Match::Ambiguous);
}

#[test]
fn conflicting_or_disconnected_device_is_not_a_match() {
    let mut cards = cards();
    assert_eq!(match_adapter(&adapter(7), &cards), Match::Missing);
    cards[0].hardware_ids.push(r"PCI\VEN_1002&DEV_BEEF".into());
    let mut gpu = adapter(3);
    gpu.subsystem_id = Some(0x00bb1234);
    assert_eq!(match_adapter(&gpu, &cards), Match::Missing);
    cards[0].present = Some(false);
    assert_eq!(match_adapter(&adapter(3), &cards), Match::Missing);
    cards[1].hardware_ids = vec![r"PCI\VEN_1002&DEV_BEEF0".into()];
    assert_eq!(match_adapter(&adapter(5), &cards), Match::Missing);
}

fn packet() -> SampleBatch {
    let id = cards()[0].id.clone();
    let reading = |metric: &str, unit, value, sample_id| Reading {
        channel: Channel {
            id: metric.to_owned(),
            device: id.clone(),
            metric: metric.to_owned(),
            unit,
            source: "demo".into(),
        },
        value: Some(value),
        sample_id: Some(sample_id),
        age_ms: Some(10),
        status: ReadingStatus::Measured,
    };
    SampleBatch {
        session: SESSION,
        seq: 1,
        readings: vec![
            reading("temperature", Unit::DegC, 42.0, 51),
            reading("fan", Unit::Rpm, 0.0, 72),
        ],
    }
}

#[test]
fn fresh_packet_with_cached_reading() {
    let mut tracker = SampleTracker::new(SESSION);
    let mut batch = packet();
    let first = tracker.accept(batch.clone(), 100, 120).unwrap();
    assert_eq!(first.readings[0].age_ms, Some(30));
    batch.seq += 1;
    batch.readings[1].sample_id = Some(73);
    let second = tracker.accept(batch, 1_100, 1_120).unwrap();
    assert_eq!(second.readings[0].status, ReadingStatus::Cached);
    assert_eq!(second.readings[0].age_ms, Some(1_030));
    assert_eq!(second.readings[1].age_ms, Some(30));
    assert_eq!(second.readings[1].value, Some(0.0));
    assert_eq!(tracker.age_ms("temperature", 3_090), Some(3_000));
    assert_eq!(tracker.age_ms("temperature", 3_091), Some(3_001));
    assert_eq!(tracker.age_ms("fan", 3_091), Some(2_001));
}

#[test]
fn equal_new_measurements_and_unknown_age_are_distinct() {
    let mut tracker = SampleTracker::new(SESSION);
    let mut batch = packet();
    tracker.accept(batch.clone(), 0, 10).unwrap();
    batch.seq += 1;
    batch.readings[0].sample_id = Some(52);
    batch.readings[1].age_ms = None;
    batch.readings[1].sample_id = None;
    batch.readings[1].status = ReadingStatus::DisplayOnly;
    let second = tracker.accept(batch, 1_000, 1_020).unwrap();
    assert_eq!(second.readings[0].status, ReadingStatus::Measured);
    assert_eq!(tracker.age_ms("temperature", 1_100), Some(110));
    assert_eq!(tracker.age_ms("fan", 1_100), Some(1_110));
}

#[test]
fn reject_replay_bad_packets_and_timeout_without_advancing_any_channel() {
    let mut tracker = SampleTracker::new(SESSION);
    let mut batch = packet();
    tracker.accept(batch.clone(), 0, 10).unwrap();
    assert_eq!(
        tracker.accept(batch.clone(), 100, 110),
        Err(ProbeError::Replay)
    );
    batch.seq = 2;
    batch.readings[0].sample_id = Some(52);
    let mut foreign = batch.clone();
    foreign.session = Uuid::new_v4();
    assert_eq!(tracker.accept(foreign, 100, 110), Err(ProbeError::Session));
    assert_eq!(
        tracker.accept(batch.clone(), 100, 9_000),
        Err(ProbeError::Timeout)
    );
    let mut duplicate = batch.clone();
    duplicate.readings.push(batch.readings[1].clone());
    assert_eq!(
        tracker.accept(duplicate, 100, 110),
        Err(ProbeError::Invalid)
    );
    let mut swapped = batch.clone();
    swapped.readings[1].channel.device = cards()[1].id.clone();
    assert_eq!(tracker.accept(swapped, 100, 110), Err(ProbeError::Invalid));
    batch.readings[1].value = None;
    assert_eq!(tracker.accept(batch, 100, 110), Err(ProbeError::Invalid));
    assert_eq!(tracker.age_ms("temperature", 200), Some(210));
}

#[test]
fn one_report_device_cannot_absorb_two_adapters() {
    let cards = cards();
    let mut other = adapter(3);
    other.luid = 2;
    other.location = None;
    assert_eq!(
        bind_adapters(&[adapter(3), other], &cards[..1]),
        vec![Match::Ambiguous, Match::Ambiguous]
    );
}

#[test]
fn cpu_counts_kernel_idle_once_and_ignores_counter_resets() {
    let start = CpuTimes {
        idle: 20,
        kernel: 50,
        user: 12,
    };
    let end = CpuTimes {
        idle: 40,
        kernel: 110,
        user: 32,
    };
    assert_eq!(end.usage_since(start), Some(75.0));
    assert_eq!(start.usage_since(start), None);
    assert_eq!(start.usage_since(end), None);
    let inconsistent = CpuTimes { idle: 150, ..end };
    assert_eq!(inconsistent.usage_since(start), None);
}

#[test]
fn gpu_units_and_fan_support_are_independent() {
    let sample = GpuData {
        temperature_tenths: 524,
        fan_rpm: 0,
        max_fan_rpm: Some(3000),
        memory_hz: 1_234_000_000,
        power_tenths_percent: 552,
    };
    let get = |data: GpuData, metric| {
        data.observations()
            .into_iter()
            .find(|o| o.metric == metric)
            .unwrap()
    };
    let fan = get(sample, Metric::GpuFan);
    assert_eq!(fan.value, Some(0.0));
    assert_eq!(fan.status, ReadingStatus::DisplayOnly);
    let unconfirmed = GpuData {
        max_fan_rpm: None,
        ..sample
    };
    assert_eq!(get(unconfirmed, Metric::GpuFan).value, None);
    let power = get(sample, Metric::GpuPower);
    assert_eq!(power.metric.unit(), Unit::Percent);
    assert_eq!(power.value, Some(55.2));
    assert_eq!(get(sample, Metric::GpuTemperature).value, Some(52.4));
    assert_eq!(get(sample, Metric::GpuMemoryFrequency).value, Some(1234.0));
    let unavailable = GpuData {
        temperature_tenths: 0,
        power_tenths_percent: u32::MAX,
        ..sample
    };
    assert_eq!(get(unavailable, Metric::GpuTemperature).value, None);
    assert_eq!(get(unavailable, Metric::GpuPower).value, None);
}

#[test]
fn memory_reports_used_bytes_and_percent_without_underflow() {
    let memory = memory_observations(8000, 2000);
    assert!(
        memory
            .iter()
            .any(|o| o.metric == Metric::MemoryUsed && o.value == Some(6000.0))
    );
    assert!(
        memory
            .iter()
            .any(|o| o.metric == Metric::MemoryUsage && o.value == Some(75.0))
    );
    assert!(
        memory_observations(10, 11)
            .iter()
            .all(|o| o.value.is_none())
    );
    assert!(memory_observations(0, 0).iter().all(|o| o.value.is_none()));
}

#[test]
fn csharp_protocol_binds_only_local_channel_metadata() {
    use serde_json::Value;
    let device = cards()[0].id.clone();
    let transcript: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/probe-session.json")).unwrap();
    for (i, command) in [Command::Capabilities, Command::Read, Command::Stop]
        .into_iter()
        .enumerate()
    {
        let seq = i as u64 + 1;
        let request = encode_command(SESSION, seq, command).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&request).unwrap(),
            transcript[i]["request"]
        );
        let bytes = serde_json::to_vec(&transcript[i]["response"]).unwrap();
        let reply = decode_response(&bytes, SESSION, seq, command, Some(&device)).unwrap();
        if command == Command::Read {
            assert_eq!(reply.readings.len(), 1);
            let reading = &reply.readings[0];
            assert_eq!(reading.status, ReadingStatus::DisplayOnly);
            assert_eq!(reading.value, Some(1800.0));
            assert_eq!(reading.channel.device, device);
            assert_eq!(reading.channel.unit, Unit::Mhz);
            assert_eq!(reading.channel.source, "processor_power");
            let exported = serde_json::to_string(&reading.channel).unwrap();
            assert!(!exported.contains("sample_id") && !exported.contains("session"));
            assert!(!exported.contains(&SESSION.to_string()));
        } else {
            assert!(reply.readings.is_empty());
        }
    }
}

#[test]
fn ipc_rejects_replayed_foreign_and_untrusted_measurements() {
    let transcript: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/probe-session.json")).unwrap();
    let valid = &transcript[1]["response"];
    let bytes = serde_json::to_vec(valid).unwrap();
    let device = cards()[0].id.clone();
    let check = |body: &[u8]| decode_response(body, SESSION, 2, Command::Read, Some(&device));
    assert_eq!(
        decode_response(&bytes, Uuid::new_v4(), 2, Command::Read, Some(&device)),
        Err(ProbeError::Session)
    );
    assert_eq!(
        decode_response(&bytes, SESSION, 3, Command::Read, Some(&device)),
        Err(ProbeError::Replay)
    );
    assert_eq!(
        decode_response(&bytes, SESSION, 2, Command::Stop, Some(&device)),
        Err(ProbeError::Invalid)
    );
    // Обе посылки содержат корректный JSON. Различается только размер.
    let mut padded = bytes;
    padded.resize(256 * 1024, b' ');
    assert!(check(&padded).is_ok());
    padded.push(b' ');
    assert_eq!(check(&padded), Err(ProbeError::Invalid));
    for (key, value) in [
        ("metric", "not_a_cpu_sensor"),
        ("path", "demo"),
        ("status", "measured"),
    ] {
        let mut tampered = valid.clone();
        tampered["readings"][0][key] = value.into();
        assert_eq!(
            check(&serde_json::to_vec(&tampered).unwrap()),
            Err(ProbeError::Invalid)
        );
    }
    let mut tampered = valid.clone();
    tampered["version"] = 2.into();
    assert_eq!(
        check(&serde_json::to_vec(&tampered).unwrap()),
        Err(ProbeError::Invalid)
    );
    let mut duplicate = valid.clone();
    duplicate["readings"]
        .as_array_mut()
        .unwrap()
        .push(valid["readings"][0].clone());
    assert_eq!(
        check(&serde_json::to_vec(&duplicate).unwrap()),
        Err(ProbeError::Invalid)
    );
}

#[test]
fn ipc_peer_requires_a_live_launch_and_matching_windows_session() {
    assert!(check_peer(105, true, 6, 105, 6).is_ok());
    assert_eq!(check_peer(105, false, 6, 105, 6), Err(ProbeError::Peer));
    assert_eq!(check_peer(105, true, 6, 205, 6), Err(ProbeError::Peer));
    assert_eq!(check_peer(105, true, 6, 105, 7), Err(ProbeError::Peer));
    assert_eq!(check_peer(0, true, 6, 0, 6), Err(ProbeError::Peer));
    assert_eq!(frame_size([0, 0, 4, 0]), Ok(262144));
    assert_eq!(frame_size([1, 0, 4, 0]), Err(ProbeError::Invalid));
    assert_eq!(frame_size([0; 4]), Err(ProbeError::Invalid));
}

#[cfg(windows)]
#[test]
fn separate_launches_have_separate_channels_and_no_device_access() {
    use pcd::win::sensors::ProbeLaunch;
    let first = ProbeLaunch::new().unwrap();
    let second = ProbeLaunch::new().unwrap();
    assert_ne!(first.arguments()[0], second.arguments()[0]);
    assert_eq!(first.arguments()[1], std::process::id().to_string());
}

#[test]
fn existing_wmi_cpu_sensor_must_belong_to_one_known_processor() {
    let path = "/intelcpu/0".to_owned();
    let mut reading = WmiTemperature {
        parent: path.clone(),
        identifier: "/intelcpu/0/temperature/1".into(),
        name: "CPU Package".into(),
        value: Some(51.5),
    };
    let get = |reading: &WmiTemperature| {
        wmi_cpu_temperature(std::slice::from_ref(&path), std::slice::from_ref(reading))
    };
    let observed = get(&reading);
    assert_eq!(observed.metric.key(), "package_temperature");
    assert_eq!(observed.metric.source(), "lhm_wmi");
    assert_eq!(observed.status, ReadingStatus::DisplayOnly);
    assert_eq!(observed.value, Some(51.5));
    let export = serde_json::to_string(&observed.bind(&cards()[0].id).channel).unwrap();
    assert!(!export.contains("intelcpu"));
    assert_eq!(
        wmi_cpu_temperature(&[path.clone(), "/intelcpu/1".into()], &[reading.clone()]).status,
        ReadingStatus::Ambiguous
    );
    assert_eq!(
        wmi_cpu_temperature(
            std::slice::from_ref(&path),
            &[reading.clone(), reading.clone()]
        )
        .status,
        ReadingStatus::Ambiguous
    );
    reading.name = "Distance to TjMax".into();
    assert_eq!(get(&reading).value, None);
    reading.name = "CPU Package".into();
    reading.identifier = "/intelcpu/1/temperature/1".into();
    assert_eq!(get(&reading).value, None);
    reading.parent = "/intelcpu/1".into();
    assert_eq!(get(&reading).value, None);
}

#[test]
fn wmi_tctl_and_tdie_are_not_interchangeable() {
    let mut reading = WmiTemperature {
        parent: "/amdcpu/0".into(),
        identifier: "/amdcpu/0/temperature/1".into(),
        name: "Core (Tctl)".into(),
        value: Some(45.0),
    };
    let get = |r: &WmiTemperature| {
        wmi_cpu_temperature(std::slice::from_ref(&r.parent), std::slice::from_ref(r))
    };
    assert_eq!(get(&reading).value, None);
    reading.name = "Core (Tdie)".into();
    assert_eq!(get(&reading).metric.key(), "tdie_temperature");
    reading.name = "Core (Tctl/Tdie)".into();
    assert_eq!(get(&reading).metric.key(), "tctl_tdie_temperature");
    reading.value = None;
    assert_eq!(get(&reading).status, ReadingStatus::Absent);
}

#[test]
fn linked_or_powered_down_gpu_is_not_sampled_as_single_adapter() {
    assert_eq!(gpu_available(2, 1), Err(ReadingStatus::Ambiguous));
    assert_eq!(gpu_available(1, 0), Err(ReadingStatus::Absent));
    assert_eq!(gpu_available(1, 1), Ok(()));
}

#[test]
fn display_labels_distinguish_thermal_sources_with_same_metric() {
    let device = cards()[0].id.clone();
    let mut local = Metric::WmiPackageTemperature.channel(&device);
    let helper = Metric::PackageTemperature.channel(&device);
    assert_ne!(local.id, helper.id);
    assert_eq!(
        Metric::from_channel(&local),
        Some(Metric::WmiPackageTemperature)
    );
    assert_eq!(
        Metric::from_channel(&helper),
        Some(Metric::PackageTemperature)
    );
    local.unit = Unit::Percent;
    assert_eq!(Metric::from_channel(&local), None);
}

#[cfg(windows)]
#[test]
fn separate_process_probe_uses_bounded_frames_and_stops() {
    probe_with_exit_code(0).unwrap();
}

#[cfg(windows)]
#[test]
fn stop_ack_does_not_hide_failed_shutdown() {
    assert_eq!(probe_with_exit_code(1), Err(ProbeError::Shutdown));
}

// Настоящие процессы, дескрипторы и локальный канал Windows. У второго процесса
// только вымышленные ответы из общего с C# сценария, без доступа к оборудованию.
#[cfg(windows)]
fn probe_with_exit_code(exit_code: i32) -> Result<(), ProbeError> {
    use pcd::win::sensors::ProbeLaunch;
    use std::{
        fs::OpenOptions,
        io::{Read, Write},
        os::windows::fs::OpenOptionsExt,
    };
    use windows_sys::Win32::Storage::FileSystem::SECURITY_IDENTIFICATION;

    const CHILD: &str = "PCD_SYNTHETIC_PROBE_SESSION";
    const EXIT_CODE: &str = "PCD_SYNTHETIC_EXIT_AFTER_STOP";
    if let Ok(session) = std::env::var(CHILD) {
        let session = Uuid::parse_str(&session).unwrap();
        let mut pipe = OpenOptions::new()
            .read(true)
            .write(true)
            .security_qos_flags(SECURITY_IDENTIFICATION)
            .open(format!(r"\\.\pipe\MyWorkDiagnostics-{}", session.simple()))
            .unwrap();
        let mut transcript: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("fixtures/probe-session.json")).unwrap();
        for row in &mut transcript {
            let mut header = [0; 4];
            pipe.read_exact(&mut header).unwrap();
            let mut body = vec![0; frame_size(header).unwrap()];
            pipe.read_exact(&mut body).unwrap();
            row["request"]["session"] = session.to_string().into();
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
                row["request"]
            );
            row["response"]["session"] = session.to_string().into();
            let response = serde_json::to_vec(&row["response"]).unwrap();
            pipe.write_all(&(response.len() as u32).to_le_bytes())
                .unwrap();
            for chunk in response.chunks(31) {
                pipe.write_all(chunk).unwrap();
            }
        }
        let code: i32 = std::env::var(EXIT_CODE).unwrap().parse().unwrap();
        if code != 0 {
            std::process::exit(code);
        }
        return Ok(());
    }
    let start = ProbeLaunch::new().unwrap();
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "separate_process_probe_uses_bounded_frames_and_stops",
        ])
        .env(CHILD, &start.arguments()[0])
        .env(EXIT_CODE, exit_code.to_string())
        .spawn()
        .unwrap();
    let mut client = start.connect(child.into()).unwrap();
    let cpu = cards()[0].id.clone();
    let batch = client.for_cpu(&cpu).read().unwrap();
    assert_eq!(batch.readings[0].value, Some(1800.0));
    assert_eq!(batch.readings[0].channel.device, cpu);
    assert_eq!(batch.readings[0].status, ReadingStatus::DisplayOnly);
    client.stop()
}

#[test]
fn driver_values_outside_the_domain_are_missing_without_losing_other_channels() {
    let gpu = GpuData {
        temperature_tenths: u32::MAX - 1,
        fan_rpm: 1200,
        max_fan_rpm: Some(2000),
        memory_hz: u64::MAX - 1,
        power_tenths_percent: 1001,
    };
    let data = gpu.observations();
    assert_eq!(data.map(|r| r.value), [None, Some(1200.), None, None]);
    assert_eq!(
        Metric::WmiPackageTemperature.display(-500.).status,
        ReadingStatus::Error
    );
    let mut tracker = SampleTracker::new(SESSION);
    let template = packet();
    for (i, bad) in [f64::NAN, -500., f64::MAX, f64::INFINITY]
        .into_iter()
        .enumerate()
    {
        let mut batch = template.clone();
        batch.seq += i as u64;
        batch.readings[0].value = Some(bad);
        let batch = tracker.accept(batch, i as u64, i as u64).unwrap();
        assert_eq!(batch.readings[0].status, ReadingStatus::Error);
        assert_eq!(batch.readings[0].value, None);
        assert_eq!(batch.readings[1].value, Some(0.));
        assert_eq!(tracker.age_ms("temperature", i as u64), None);
    }
}

#[test]
fn gpu_counters_use_complete_luid_physical_adapter_and_busiest_engine() {
    let a = 0x20304050_1234abcd;
    let mut c = GraphicsCounters::default();
    for (pid, engine, value) in [(7, 1, 25.), (8, 1, 35.), (7, 3, 50.)] {
        assert!(c.engine(
            &format!("pid_{pid}_luid_0x20304050_0x1234ABCD_phys_0_eng_{engine}_engtype_3D"),
            value
        ));
    }
    assert!(c.engine(
        "pid_8_luid_0x20304050_0x1234abcd_phys_1_eng_1_engtype_3D",
        90.
    ));
    assert!(c.engine(
        "pid_8_luid_0x00112233_0x1234abcd_phys_0_eng_1_engtype_3D",
        99.
    ));
    assert!(c.memory("luid_0x20304050_0x1234abcd_phys_0", false, 2_000_000.));
    assert!(c.memory("luid_0x20304050_0x1234abcd_phys_1", true, 1_000_000.));
    assert_eq!(
        c.observations(a, 0).map(|o| o.value),
        [Some(60.), Some(2_000_000.), None]
    );
    assert_eq!(
        c.observations(a, 1).map(|o| o.value),
        [Some(90.), None, Some(1_000_000.)]
    );
    for name in [
        "pid_2_luid_0x20304050_0x1234abc_phys_0_eng_1_engtype_3D",
        "pid_2_luid_0x20304050_0x1234abcd_phys_0_eng_1",
        "pid_A_luid_0x20304050_0x1234abcd_phys_0_eng_1_engtype_Copy",
        "pid_2_luid_0x20304050_0x1234abcd_phys_0_eng_1_engtype_Copy_phys_0",
    ] {
        assert!(!c.engine(name, 10.));
    }
    assert!(!c.memory("luid_0x20304050_0x1234abcd_phys_0_extra", false, 1.));
    assert!(c.engine(
        "pid_9_luid_0x20304050_0x1234abcd_phys_0_eng_1_engtype_3D",
        50.
    ));
    assert_eq!(c.observations(a, 0)[0].value, None);
    assert_eq!(c.observations(a, 1)[0].value, Some(90.));
}

#[test]
fn reported_engine_zero_uses_clock_in_hz_and_voltage_in_mv() {
    let readings = node_observations(0, 0, 1_325_000_000, 941);
    assert_eq!(readings[0].value, Some(1325.));
    assert_eq!(readings[1].value, Some(0.941));
    for (node, physical, freq, mv) in [
        (1, 0, 1_000_000, 900),
        (0, 1, 1_000_000, 900),
        (0, 0, 0, 0),
        (0, 0, u64::MAX, u32::MAX),
    ] {
        assert_eq!(
            node_observations(node, physical, freq, mv).map(|o| o.value),
            [None, None]
        );
    }
}
