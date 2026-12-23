use super::*;

#[test]
fn one_use_exact_peer_and_no_clock_rollback() {
    let now: DateTime<Utc> = "2026-12-23T12:00:00Z".parse().unwrap();
    let mut limits = Limits::default();
    let sender = Ipv4Addr::new(192, 168, 248, 7);
    let other = Ipv4Addr::new(192, 168, 248, 8);
    let grant = limits.issue(sender, now).unwrap();
    assert!(limits.take(other, grant.id, now).is_err());
    assert!(limits.take(sender, grant.id, now).is_ok());
    assert!(limits.take(sender, grant.id, now).is_err());
    let grant = limits.issue(sender, now).unwrap();
    assert!(
        limits
            .take(sender, grant.id, now - chrono::Duration::seconds(1))
            .is_err()
    );
    assert!(limits.take(sender, grant.id, now).is_err());
}

#[test]
fn attempts_and_grants_are_bounded_and_expire() {
    let now: DateTime<Utc> = "2026-12-23T12:00:00Z".parse().unwrap();
    let mut limits = Limits::default();
    let sender = Ipv4Addr::new(192, 168, 248, 7);
    for _ in 0..ATTEMPTS {
        limits.charge(sender, now).unwrap();
    }
    assert_eq!(limits.charge(sender, now), Err(Rejection::Busy));
    limits
        .charge(sender, now + chrono::Duration::minutes(1))
        .unwrap();
    for _ in 0..PER_PEER {
        limits.issue(sender, now).unwrap();
    }
    assert_eq!(limits.issue(sender, now), Err(Rejection::Busy));
    let mut limits = Limits::default();
    for i in 0..CAPACITY {
        let ip = Ipv4Addr::from(u32::from(sender) + i as u32);
        limits.charge(ip, now).unwrap();
        limits.issue(ip, now).unwrap();
    }
    let next = Ipv4Addr::new(10, 1, 1, 4);
    assert_eq!(limits.charge(next, now), Err(Rejection::Busy));
    assert_eq!(limits.issue(next, now), Err(Rejection::Busy));
    let later = now + chrono::Duration::seconds(120);
    limits.charge(next, later).unwrap();
    limits.issue(next, later).unwrap();
}
