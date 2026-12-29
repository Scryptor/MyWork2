#![allow(clippy::unwrap_used)]
use mw_thermal::{Bitmap, LabelProfile, device::*};
use std::{collections::VecDeque, time::Duration};

#[derive(Default)]
struct Port {
    log: Vec<Vec<u8>>,
    replies: VecDeque<&'static str>,
    response: Vec<u8>,
    bad_config: bool,
}
impl Transport for &mut Port {
    fn write(&mut self, data: &[u8]) -> Result<(), String> {
        self.log.push(data.to_vec());
        match data {
            b"~S,STATUS\r\n" => {
                self.response = self
                    .replies
                    .pop_front()
                    .unwrap_or("00,00000")
                    .as_bytes()
                    .to_vec()
            }
            b"^XGET,CONFIG\r\n" => {
                self.response = if self.bad_config {
                    b"^AD ^W58 ^Q39,2".to_vec()
                } else {
                    b"GE330 test\r\n^AD ^W58 ^Q40,2 ^H15 ^S4 ~Q-12\r\n".to_vec()
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn read(&mut self, _: Duration, _: Duration) -> Result<Vec<u8>, String> {
        Ok(std::mem::take(&mut self.response))
    }
    fn pause(&self, _: Duration) {}
}

#[test]
fn sensor_is_never_retried() {
    let mut port = Port {
        replies: [
            "03,00000", "00,00000", "00,00000", "", "50,00001", "00,00000", "00,00000",
        ]
        .into(),
        ..Port::default()
    };
    {
        let mut device = Device::connect(&mut port).unwrap();
        let config = device.configure(&LabelProfile::large(), true).unwrap();
        assert_eq!(config.vertical_offset, Some(-12));
        assert_eq!(config.speed, Some(4));
    }
    let sent = String::from_utf8(port.log.concat()).unwrap();
    assert_eq!(sent.matches("~S,SENSOR").count(), 1);
    assert_eq!(sent.matches("^Q40,2").count(), 2);
    assert_eq!(sent.matches("~S,CANCEL").count(), 1);
    assert_eq!(sent.matches("^XSET,IMMEDIATE,1").count(), 2);
    assert!(sent.ends_with("^XSET,IMMEDIATE,0\r\n"));
    assert!(!sent.contains("BUFCLR"));
}

#[test]
fn malformed_or_busy_never_moves_and_wrong_configuration_fails() {
    for value in [
        "01,00001",
        "01,0",
        "00,00002",
        "00,abcde",
        "00",
        "50,00000",
        "",
        "00,00000\r\n00,00000",
    ] {
        let mut port = Port {
            replies: [value].into(),
            ..Port::default()
        };
        assert!(
            Device::connect(&mut port)
                .unwrap()
                .configure(&LabelProfile::large(), true)
                .is_err()
        );
        let sent = String::from_utf8(port.log.concat()).unwrap();
        assert!(!sent.contains("^Q") && !sent.contains("SENSOR") && !sent.contains("CANCEL"));
    }
    let mut port = Port {
        bad_config: true,
        ..Port::default()
    };
    assert!(
        Device::connect(&mut port)
            .unwrap()
            .configure(&LabelProfile::large(), false)
            .is_err()
    );
    assert!(!port.log.iter().any(|s| s == b"~S,SENSOR\r\n"));
}

#[test]
fn print_only_after_ready_and_never_retries_ambiguous_writes() {
    let p = LabelProfile::large();
    let labels = [Bitmap::from_bytes(&p, vec![0; 40506]).unwrap()];
    for (states, expected, count) in [
        (vec!["04,00000"], Some(false), 0),
        (vec!["00,00000", "00,00001", "00,00000", ""], Some(true), 1),
        (
            vec!["00,00000", "50,00002", "00,00000", "00,00000"],
            None,
            1,
        ),
    ] {
        let mut port = Port {
            replies: states.into(),
            ..Port::default()
        };
        let result = Device::connect(&mut port).unwrap().print(&p, &labels, 2);
        assert_eq!(result.err().map(|e| e.uncertain), expected);
        assert_eq!(
            port.log.iter().filter(|v| v.starts_with(b"^Q")).count(),
            count
        );
    }
}

#[test]
fn emulator_understands_settings_and_a_continuous_roll() {
    let mut e = Emulator::default();
    let mut d = Device::connect(&mut e).unwrap();
    let mut p = LabelProfile::small();
    p.q_gap = 0;
    assert_eq!(d.configure(&p, true).unwrap().q_gap, Some(0));
    d.change_setting(Setting::Darkness, 12).unwrap();
    assert_eq!(d.config().unwrap().darkness, Some(12));
    for (key, v) in [
        (Setting::Speed, 1),
        (Setting::Darkness, 20),
        (Setting::FeedKey, 3),
        (Setting::Autosense, 4),
        (Setting::Buzzer, -1),
        (Setting::LeftMargin, 400),
        (Setting::Stop, 41),
        (Setting::VerticalOffset, -101),
    ] {
        assert!(d.change_setting(key, v).is_err());
    }
    d.feed().unwrap();
    drop(d);
    assert_eq!(e.feeds, 1);
    assert_eq!(e.senses, 0);
}
