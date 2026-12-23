use pcd::delivery::discovery::{Search, Workshop, parse_reply};
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

const REPLY: &[u8] = "MyWork/1 8443 Маяк".as_bytes();

fn addr(s: &str) -> SocketAddr {
    s.parse().unwrap()
}

#[test]
fn the_announced_service_port_is_not_the_udp_port() {
    let source = addr("192.168.10.2:37409");
    let row = parse_reply(REPLY, source).unwrap();
    assert_eq!(row.name, "Маяк");
    assert_eq!(row.address, addr("192.168.10.2:8443"));
    for invalid in [
        "192.168.10.2:8443",
        "203.0.113.2:37409",
        "127.0.0.1:37409",
        "[::1]:37409",
        "224.1.1.1:37409",
        "255.255.255.255:37409",
    ] {
        assert!(parse_reply(REPLY, addr(invalid)).is_none());
    }
    for bad in [
        &b"MyWork/1 8443 \xff"[..],
        b"MyWork/1 0 No",
        b"MyWork/1 65536 No",
        b"MyWork/1 +1 No",
        b"MyWork/1 8443",
        b"MyWork/1 8443 No\n",
        b"MyWork/2 8443 No",
        b"MyWork/1 8443 nul\0",
        "MyWork/1 8443 \u{202e}X".as_bytes(),
        format!("MyWork/1 8443 {}", "я".repeat(65)).as_bytes(),
    ] {
        assert!(parse_reply(bad, source).is_none());
    }
    let long = format!("MyWork/1 65535 {}", "я".repeat(64));
    let row = parse_reply(long.as_bytes(), addr("169.254.1.2:37409")).unwrap();
    assert_eq!(row.name.chars().count(), 64);
}

#[test]
fn only_private_active_subnets_and_first_64_distinct_endpoints_before_timeout() {
    let mut scan = Search::new([
        (Ipv4Addr::new(192, 168, 10, 1), 24),
        (Ipv4Addr::new(192, 168, 10, 1), 24),
        (Ipv4Addr::new(172, 16, 2, 3), 23),
        (Ipv4Addr::new(203, 0, 113, 1), 24),
        (Ipv4Addr::new(10, 0, 0, 1), 0),
        (Ipv4Addr::new(10, 0, 0, 2), 32),
    ]);
    assert_eq!(
        scan.targets(),
        [
            Ipv4Addr::new(172, 16, 3, 255),
            Ipv4Addr::new(192, 168, 10, 255)
        ]
    );
    let t = Duration::from_millis(1499);
    for other in [
        "192.168.10.255:37409",
        "192.168.10.0:37409",
        "192.168.11.3:37409",
    ] {
        scan.accept(t, REPLY, addr(other));
    }
    for host in [2, 3, 2, 3] {
        scan.accept(t, REPLY, addr(&format!("192.168.10.{host}:37409")));
    }
    scan.accept(t, b"MyWork/1 8444 Name", addr("192.168.10.2:37409"));
    scan.accept(
        Duration::from_millis(1500),
        REPLY,
        addr("192.168.10.4:37409"),
    );
    let entries = scan.into_results();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries.iter().filter(|w| w.name == "Маяк").count(), 2);
    let mut scan = Search::new([(Ipv4Addr::new(192, 168, 10, 1), 24)]);
    for n in 2..=250 {
        scan.accept(t, REPLY, addr(&format!("192.168.10.{n}:37409")));
    }
    assert_eq!(scan.into_results().len(), 64);
}

#[test]
fn manual_input_is_only_a_numeric_service_address() {
    assert_eq!(
        Workshop::manual("203.0.113.1:8443").unwrap().address,
        addr("203.0.113.1:8443")
    );
    for invalid in [
        "crm.example:443",
        "https://192.168.3.4:8443",
        "192.168.3.4:0",
        "127.0.0.1:443",
        "224.2.3.4:5000",
        "[::1]:8443",
        "0.0.0.0:23",
        "255.255.255.255:8443",
    ] {
        assert!(Workshop::manual(invalid).is_none());
    }
}

#[test]
fn blank_announcement_still_has_an_explicit_endpoint() {
    for name in ["", "  "] {
        let reply = format!("MyWork/1 8443 {name}");
        let row = parse_reply(reply.as_bytes(), addr("10.2.3.4:37409")).unwrap();
        assert_eq!(row.label(), "Без названия");
        assert_eq!(row.address, addr("10.2.3.4:8443"));
    }
}
