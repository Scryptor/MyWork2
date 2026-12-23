#[allow(dead_code)]
mod support;
use pcd::{load::*, telemetry::Metric, *};
use support::*;

#[test]
fn gap_excluded_from_mean() {
    let mut rows: Vec<Sample> = include_str!("fixtures/v1/samples.ndjson")
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    for _ in 0..2 {
        let line = series(&rows, 0);
        assert_eq!(line.start_ms, 15_000);
        assert_eq!(line.mean, Some(55.5));
        assert_eq!(line.min, Some(54.5));
        assert_eq!(line.max, Some(56.5));
        assert_eq!(line.valid, 2);
        assert_eq!(line.gaps, 1);
        assert_eq!(line.segments.len(), 2);
        assert_eq!(line.segments[0][0].ms, 0);
        assert_eq!(line.segments[1][0].ms, 2000);
        rows.retain(|row| row.t_ms != 16_000);
    }
}

#[test]
fn isolated_extremes_gaps_and_empty_lines_survive_projection() {
    let rows: Vec<_> = (0..=14_400)
        .map(|i| Sample {
            t_ms: 15000 + i * 1000,
            values: vec![
                match i {
                    4237 => Some(95.),
                    4238 => Some(19.),
                    10000..=10300 => None,
                    _ => Some(55.),
                },
                None,
            ],
        })
        .collect();
    let line = series(&rows, 0);
    assert_eq!(line.valid, 14_100);
    assert_eq!(line.gaps, 301);
    let pixels = line.project(320);
    assert_eq!(pixels.len(), 2);
    let points: Vec<_> = pixels.iter().flatten().collect();
    assert!(points.len() <= 320 * 4 + 8);
    assert!(points.iter().any(|p| p.value == 95. && p.ms == 4_237_000));
    assert!(points.iter().any(|p| p.value == 19. && p.ms == 4_238_000));
    assert!(points.windows(2).all(|p| p[0].ms < p[1].ms));
    let missing = series(&rows, 1);
    assert_eq!(missing.mean, None);
    assert!(missing.project(80).is_empty());
}

#[test]
fn mandatory_and_selected_channels_precede_overview_and_cannot_be_substituted() {
    let mut s = Session::start(ID, at(0), CollectionMode::Selected);
    let mut channels = Vec::new();
    for i in 0..129 {
        let card = s.register_device("gpu", &format!("Карта {i}")).unwrap();
        channels.push(Metric::GpuTemperature.channel(&card));
    }
    let chosen = select_channels(&channels, &channels[128..], &channels[127..128]).unwrap();
    assert_eq!(chosen.channels.len(), 128);
    assert_eq!(chosen.excluded, 1);
    assert_eq!(chosen.channels[0], channels[128]);
    assert_eq!(chosen.channels[1], channels[127]);
    assert!(!chosen.channels.contains(&channels[126]));
    assert!(matches!(
        select_channels(&channels, &channels, &[]),
        Err(Refusal::TooManyRequired)
    ));
    let mut changed = channels[128].clone();
    changed.source = "other".into();
    assert!(select_channels(&channels, &[changed], &[]).is_err());
}

#[test]
fn recording_grid_is_relative_to_start_and_preserves_a_missing_second() {
    let mut session = Session::start(ID, at(0), CollectionMode::Selected);
    let cpu = session.register_device("cpu", "Процессор").unwrap();
    session.apply(Event::Tick(at(15000))).unwrap();
    session
        .apply(Event::RunStarted {
            profile: None,
            power: Power::Unknown,
            channels: vec![Metric::CpuUsage.channel(&cpu)],
        })
        .unwrap();
    session
        .record_sample(Sample {
            t_ms: 15000,
            values: vec![Some(10.)],
        })
        .unwrap();
    let earlier = session.snapshot(at(15000));
    let mut now = at(17001);
    now.utc = at(500).utc;
    session.apply(Event::Tick(now)).unwrap();
    assert!(
        session
            .record_sample(Sample {
                t_ms: 15000,
                values: vec![Some(99.)]
            })
            .is_err()
    );
    assert!(
        session
            .record_sample(Sample {
                t_ms: 16001,
                values: vec![Some(99.)]
            })
            .is_err()
    );
    session
        .record_sample(Sample {
            t_ms: 17000,
            values: vec![Some(20.)],
        })
        .unwrap();
    let current = session.snapshot(now);
    assert_eq!(earlier.samples.len(), 1);
    assert_eq!(current.revision, earlier.revision + 1);
    assert_eq!(series(&current.samples, 0).gaps, 1);
    report::encode(&current).unwrap();
    session.apply(Event::Tick(at(14_416_000))).unwrap();
    let finished = session.snapshot(at(14_416_000));
    assert_eq!(finished.run.phases[0].end_ms, Some(14_415_000));
    assert!(finished.events.iter().any(|e| e.kind == "recording_limit"));
    report::encode(&finished).unwrap();
}

#[test]
fn corrupt_readings_are_null_beside_valid_values_in_an_exported_row() {
    let mut s = Session::start(ID, at(0), CollectionMode::Selected);
    let gpu = s.register_device("gpu", "Карта").unwrap();
    let channels = [
        Metric::GpuPower,
        Metric::GpuMemoryFrequency,
        Metric::GpuTemperature,
        Metric::GpuFan,
    ]
    .map(|m| m.channel(&gpu));
    s.apply(Event::RunStarted {
        profile: None,
        power: Power::Ac,
        channels: channels.into(),
    })
    .unwrap();
    s.record_sample(Sample {
        t_ms: 0,
        values: vec![Some(100.1), Some(f64::INFINITY), Some(-400.), Some(850.)],
    })
    .unwrap();
    let raw = report::encode(&s.snapshot(at(0))).unwrap();
    let file = report::decode(std::io::Cursor::new(raw)).unwrap();
    assert_eq!(file.samples[0].values, [None, None, None, Some(850.)]);
}

#[test]
fn phase_window_includes_missing_head_tail_and_large_finite_mean() {
    let rows: Vec<_> = (1..=4)
        .map(|i| Sample {
            t_ms: 15000 + i * 1000,
            values: vec![Some(9.8e307)],
        })
        .collect();
    let line = series_between(&rows, 0, 15000, 20000);
    assert_eq!(line.gaps, 2);
    assert_eq!(line.segments[0][0].ms, 1000);
    assert_eq!(line.current, None);
    assert_eq!(line.mean, Some(9.8e307));
    let empty = series_between(&[], 0, 15000, 20000);
    assert_eq!(empty.gaps, 6);
    assert_eq!(empty.valid, 0);
}

#[test]
fn gpu_counters_and_disk_temperature_keep_distinct_units_and_sources() {
    let mut s = Session::start(ID, at(0), CollectionMode::Selected);
    let gpu = s.register_device("gpu", "Карта").unwrap();
    let disk = s.register_device("disk", "SSD").unwrap();
    let mut channels = vec![];
    for (metric, key, unit, source) in [
        (Metric::GpuUsage, "gpu_usage", Unit::Percent, "pdh"),
        (
            Metric::GpuDedicatedUsed,
            "gpu_dedicated_used",
            Unit::Bytes,
            "pdh",
        ),
        (Metric::GpuSharedUsed, "gpu_shared_used", Unit::Bytes, "pdh"),
        (
            Metric::GpuEngine0Frequency,
            "gpu_engine0_frequency",
            Unit::Mhz,
            "d3dkmt",
        ),
        (
            Metric::GpuEngine0Voltage,
            "gpu_engine0_voltage",
            Unit::Volts,
            "d3dkmt",
        ),
        (
            Metric::StorageTemperature,
            "storage_temperature",
            Unit::DegC,
            "storage",
        ),
    ] {
        let storage = unit == Unit::DegC;
        let channel = metric.channel(if storage { &disk } else { &gpu });
        assert_eq!(
            (
                channel.metric.as_str(),
                channel.unit,
                channel.source.as_str()
            ),
            (key, unit, source)
        );
        assert!(
            report::fields::channel_metric(&channel, if storage { "gpu" } else { "disk" })
                .is_none()
        );
        channels.push(channel);
    }
    s.apply(Event::RunStarted {
        profile: None,
        power: Power::Ac,
        channels,
    })
    .unwrap();
    s.record_sample(Sample {
        t_ms: 0,
        values: vec![
            Some(55.),
            Some(1048576.),
            Some(0.),
            Some(1500.),
            Some(0.955),
            Some(46.),
        ],
    })
    .unwrap();
    let r = s.snapshot(at(0));
    let bytes = report::encode(&r).unwrap();
    assert_eq!(report::decode(std::io::Cursor::new(bytes)).unwrap(), *r);
}
