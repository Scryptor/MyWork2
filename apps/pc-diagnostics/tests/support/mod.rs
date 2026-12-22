use chrono::{DateTime, TimeDelta};
use pcd::*;

pub const ID: Uuid = uuid::uuid!("12ac347e-9fd9-45f1-b236-000000000001");

pub fn at(ms: u64) -> Timestamp {
    Timestamp {
        utc: DateTime::from_timestamp(1_798_366_500, 0).unwrap()
            + TimeDelta::milliseconds(ms as i64),
        monotonic_ms: 60_000 + ms,
    }
}

pub fn check(id: CheckId, device: Option<&DeviceId>, status: CheckStatus) -> Event {
    Event::RecordCheck {
        id,
        device: device.cloned(),
        method: Method::Manual,
        outcome: Outcome {
            status,
            details: CheckDetails::default(),
            note: String::new(),
        },
    }
}

pub fn stress(session: &mut Session) -> Event {
    let cpu = session.register_device("cpu", "Demo CPU").unwrap();
    let mut profile = ProfileRequest {
        algorithm: "demo-1".into(),
        requested: vec![Workload::Cpu],
        targets: vec![cpu.clone()],
        idle_s: 0,
        load_s: 600,
        cooldown_s: 180,
    }
    .into_profile();
    profile.started.push(Workload::Cpu);
    profile.threads = 4;
    profile.limits.push(Limit {
        channel: "cpu_temp".into(),
        max_degc: 99.0,
        source: LimitSource::Simulator,
        rule: "demo-cpu-1".into(),
    });
    Event::RunStarted {
        profile: Some(profile),
        power: Power::Ac,
        channels: vec![Channel {
            id: "cpu_temp".into(),
            device: cpu,
            metric: "package_temperature".into(),
            unit: Unit::DegC,
            source: "demo".into(),
        }],
    }
}
