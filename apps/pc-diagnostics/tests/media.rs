mod support;

use pcd::{
    checks::{connectivity::*, media::*, *},
    *,
};
use std::{io::Cursor, net::Ipv4Addr, sync::Arc};
use support::*;

#[test]
fn connected_wifi_skips_scan() {
    let state = RadioState::Connected(Ok(Signal {
        quality: 78,
        rx_kbps: 300_000,
        tx_kbps: 144_000,
    }));
    assert_eq!(wifi_action(state), WifiAction::Skip);
    let check = wifi_result(state, ScanResult::Complete(12));
    assert_eq!(check.status, CheckStatus::Observed);
    assert_eq!(check.details.connected, Some(true));
    assert_eq!(check.details.signal_percent, Some(78.0));
    assert_eq!(check.details.rx_kbps, Some(300_000));
    assert_eq!(check.details.tx_kbps, Some(144_000));
    assert_eq!(check.details.scan, Some(Scan::NotNeeded));
    assert_eq!(check.details.networks_seen, None);
}

#[test]
fn connected_without_signal_permission() {
    let state = RadioState::Connected(Err(CheckReason::Denied));
    let check = wifi_result(state, ScanResult::Denied);
    assert_eq!(check.details.connected, Some(true));
    assert_eq!(check.details.reason, Some(CheckReason::Denied));
    assert_eq!(check.details.signal_percent, None);
    assert_eq!(check.details.scan, Some(Scan::NotNeeded));
}

#[test]
fn location_denied_is_not_empty_scan() {
    assert_eq!(wifi_action(RadioState::On), WifiAction::Scan);
    let check = wifi_result(RadioState::On, ScanResult::Denied);
    assert_eq!(check.status, CheckStatus::Denied);
    assert_eq!(check.details.scan, Some(Scan::Denied));
    assert_eq!(check.details.networks_seen, None);
    let empty = wifi_result(RadioState::On, ScanResult::Complete(0));
    assert_eq!(empty.status, CheckStatus::Observed);
    assert_eq!(empty.details.networks_seen, Some(0));
    assert_eq!(empty.details.scan, Some(Scan::Complete));
    for state in [
        RadioState::Off,
        RadioState::Changing,
        RadioState::Unavailable(CheckReason::Error),
    ] {
        assert_eq!(wifi_action(state), WifiAction::Skip);
        assert_eq!(
            wifi_result(state, ScanResult::Complete(1))
                .details
                .networks_seen,
            None
        );
    }
    assert_eq!(
        wifi_result(RadioState::Off, ScanResult::Unavailable).status,
        CheckStatus::Disabled
    );
}

#[test]
fn late_scan_is_not_zero_networks() {
    let start = std::time::Instant::now();
    let mut scan = ScanWait::new(3, start + std::time::Duration::from_secs(5));
    assert!(scan.notice(2, true, start).is_none());
    assert_eq!(
        scan.notice(3, true, start + std::time::Duration::from_secs(6)),
        Some(Err(ScanResult::Timeout))
    );
    for result in [
        ScanResult::Timeout,
        ScanResult::Failed,
        ScanResult::Unavailable,
    ] {
        let c = wifi_result(RadioState::On, result);
        assert_ne!(c.details.scan, Some(Scan::Complete));
        assert_eq!(c.details.networks_seen, None);
    }
}

#[test]
fn local_peer_is_single_unicast_on_selected_private_subnet() {
    let local = Ipv4Addr::new(10, 44, 0, 9);
    assert!(allowed_peer(local, 24, Ipv4Addr::new(10, 44, 0, 10)));
    for bad in [
        "10.44.0.9",
        "10.44.0.0",
        "10.44.0.255",
        "10.44.1.1",
        "127.0.0.1",
        "8.8.8.8",
        "224.0.0.1",
        "255.255.255.255",
    ] {
        assert!(!allowed_peer(local, 24, bad.parse().unwrap()));
    }
    assert!(!allowed_peer(local, 0, Ipv4Addr::new(10, 44, 0, 10)));
    assert!(peer_reply("MyWork/1 37410 Испытательный стенд".as_bytes()));
    for invalid in [
        "MyWork/2 4 Стенд",
        "MyWork/1 37410 ",
        "MyWork/1 65536 Имя",
        "MyWork/1 0 Имя",
        "MyWork/1 +1 Имя",
        "MyWork/1 1 X\n",
        "MyWork/1 discover",
    ] {
        assert!(!peer_reply(invalid.as_bytes()), "{invalid:?}");
    }
    assert!(!peer_reply(
        format!("MyWork/1 1 {}", "a".repeat(65)).as_bytes()
    ));
}

#[test]
fn left_channel_is_silent_on_right() {
    let samples = channel_signal(Side::Left, 4800);
    assert_eq!(samples.len(), 4800);
    assert!(samples.iter().all(|s| s[1] == 0.0));
    assert!(samples.iter().any(|s| s[0].abs() > 0.01));
    assert!(samples.iter().all(|s| s[0].abs() < 0.2));
    assert_eq!(samples[0], [0., 0.]);
    assert_eq!(samples[4799], [0., 0.]);
}
#[test]
fn right_channel_is_silent_on_left() {
    let samples = channel_signal(Side::Right, 4410);
    assert!(samples.iter().all(|s| s[0] == 0.0));
    assert!(samples.iter().any(|s| s[1].abs() > 0.01));
}

#[test]
fn removed_output_does_not_switch_speakers() {
    let (mut owner, output) = MediaSession::open();
    output.publish(Update::Playing {
        side: Some(Side::Left),
        peak: 8.0,
    });
    owner.close();
    assert!(output.closed());
    assert!(!output.publish(Update::Playing {
        side: Some(Side::Right),
        peak: 8.0
    }));
    assert!(owner.take().is_none());
    let (new_owner, new_output) = MediaSession::open();
    assert!(!new_output.closed());
    assert!(new_owner.take().is_none());
    drop(new_owner);
    assert!(new_output.closed());
}

#[test]
fn format_requires_a_real_front_pair_and_leaves_other_channels_at_rest() {
    assert_eq!(
        Mix::new(1, 48000, Format::Float32, Some(4))
            .unwrap()
            .stereo(),
        Err(Failure::Mono)
    );
    assert_eq!(
        Mix::new(2, 48000, Format::Float32, Some(12))
            .unwrap()
            .stereo(),
        Err(Failure::Unsupported)
    );
    assert!(
        Mix::new(2, 48000, Format::Float32, Some(0))
            .unwrap()
            .stereo()
            .is_err()
    );
    assert!(
        Mix::new(2, 48000, Format::Float32, None)
            .unwrap()
            .stereo()
            .is_ok()
    );
    let mix = Mix::new(6, 48000, Format::Pcm16, Some(63)).unwrap();
    let mut packet = vec![255; 24];
    mix.render(&[[0.5, 0.0], [0., -0.5]], &mut packet).unwrap();
    assert_eq!(
        packet,
        [
            0, 64, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 192, 0, 0, 0, 0, 0, 0, 0, 0
        ]
    );
    assert_eq!(mix.peak(&packet).unwrap(), 50.0);
    assert!(mix.render(&[[0., 0.]], &mut packet).is_err());
    assert!(mix.peak(&packet[..21]).is_err());
}

#[test]
fn capture_pcm_and_float_detect_silence_and_signed_minimum() {
    for fmt in [
        Format::Float32,
        Format::Pcm16,
        Format::Pcm24,
        Format::Pcm32,
        Format::Pcm8,
    ] {
        let mix = Mix::new(2, 44100, fmt, Some(3)).unwrap();
        let mut bytes = vec![0; mix.frame_size() * 2];
        mix.render(&[[0., 0.], [0., -1.]], &mut bytes).unwrap();
        assert_eq!(mix.peak(&bytes[..mix.frame_size()]).unwrap(), 0.);
        assert_eq!(mix.peak(&bytes).unwrap(), 100.);
    }
    let mono = Mix::new(1, 48000, Format::Float32, Some(4)).unwrap();
    assert!((mono.peak(&(-0.3f32).to_le_bytes()).unwrap() - 30.0).abs() < 0.001);
    assert!(mono.peak(&f32::NAN.to_le_bytes()).is_err());
}

#[test]
fn bottom_up_video_with_stride_is_reoriented_and_only_latest_frame_is_retained() {
    let frame = Preview::rgb32(1, 2, -8, &[1, 2, 3, 4, 0, 0, 0, 0, 5, 6, 7, 8]).unwrap();
    assert_eq!(frame.pixels(), [5, 6, 7, 8, 1, 2, 3, 4]);
    assert!(Preview::rgb32(2, 2, 4, &[0; 16]).is_err());
    assert!(Preview::rgb32(2, 2, 8, &[0; 15]).is_err());
    assert!(Preview::rgb32(u32::MAX, u32::MAX, i32::MIN, &[]).is_err());
    let (mut owner, pipe) = MediaSession::open();
    let first = Arc::new(frame);
    pipe.publish(Update::Preview(first.clone(), None));
    let second = Arc::new(Preview::rgb32(1, 1, 4, &[1, 2, 3, 4]).unwrap());
    pipe.publish(Update::Preview(second.clone(), Some(25.0)));
    assert_eq!(Arc::strong_count(&first), 1);
    owner.close();
    assert_eq!(Arc::strong_count(&second), 1);
}

#[test]
fn swapped_sides_and_distortion_are_not_stereo_success() {
    for (side, heard) in [
        (Side::Left, Heard::Right),
        (Side::Right, Heard::Left),
        (Side::Right, Heard::Both),
        (Side::Left, Heard::None),
    ] {
        assert_eq!(speaker_result(side, heard, false).0, CheckStatus::Failed);
    }
    assert_eq!(
        speaker_result(Side::Left, Heard::Left, true).0,
        CheckStatus::Failed
    );
    assert_eq!(
        speaker_result(Side::Right, Heard::Right, false).0,
        CheckStatus::Passed
    );
}

#[test]
fn wireless_report_round_trip_contains_only_available_values() {
    let mut session = Session::start(ID, at(0), CollectionMode::Selected);
    let device = session
        .register_instance(FoundDevice::new("LOCAL-MARKER", "wifi", "Wi-Fi"))
        .unwrap();
    let check = wifi_result(RadioState::On, ScanResult::Complete(3));
    session
        .apply(Event::RecordCheck {
            id: check.id,
            device: Some(device),
            method: check.method,
            outcome: Outcome {
                status: check.status,
                details: check.details,
                note: String::new(),
            },
        })
        .unwrap();
    let archive = report::encode(&session.snapshot(at(100))).unwrap();
    let decoded = report::decode(Cursor::new(archive)).unwrap();
    assert_eq!(decoded.checks[0].details.networks_seen, Some(3));
    assert!(
        !serde_json::to_string(&decoded)
            .unwrap()
            .contains("LOCAL-MARKER")
    );
}

use pcd::ui::*;

fn act(v: &mut ViewState, a: Action) {
    reduce(v, UiEvent::Action(a));
}
fn control(v: &mut ViewState, c: Control) {
    act(v, Action::Control(c));
}
fn task(v: &mut ViewState, expected: Task) -> Publisher {
    let (request, pipe) = v.take_probe().expect("ожидалась ровно одна команда");
    assert_eq!(request.task, expected);
    assert!(v.take_probe().is_none());
    pipe
}
fn reply(v: &mut ViewState, pipe: &Publisher, update: Update) {
    assert!(pipe.publish(update));
    reduce(v, UiEvent::PollProbe);
    assert!(v.error.is_none(), "{:?}", v.error);
}
fn confirm_pair(v: &mut ViewState) {
    control(v, Control::Done);
    let p = task(v, Task::VerifyOutput);
    reply(v, &p, Update::OutputVerified);
}
fn start(id: CheckId, count: usize) -> ViewState {
    let mut v = ViewState::new(LaunchMode::Inspect, at(0));
    reduce(&mut v, UiEvent::Start);
    reduce(&mut v, UiEvent::Access(Access::Declined));
    assert!(reduce(&mut v, UiEvent::Action(Action::Check(id))).is_empty());
    let p = task(&mut v, Task::Enumerate(id));
    let sources = (0..count)
        .map(|i| {
            Source::new(
                id,
                &format!("LOCAL-{i}"),
                format!("ROUTE-{i}"),
                format!("PRIVATE-{i}"),
            )
        })
        .collect();
    reply(&mut v, &p, Update::Sources(sources));
    assert!(p.closed());
    v
}
fn saved(v: &mut ViewState) -> Report {
    let bytes = report::encode(&v.session_mut().unwrap().snapshot(at(50_000))).unwrap();
    let r = report::decode(Cursor::new(bytes)).unwrap();
    let data = serde_json::to_string(&r).unwrap();
    for marker in ["LOCAL-", "ROUTE-", "PRIVATE-", "10.33.0.2"] {
        assert!(!data.contains(marker));
    }
    r
}

#[test]
fn one_tool_at_a_time_and_no_media_on_open_file() {
    for id in [
        CheckId::CameraPreview,
        CheckId::AudioLeft,
        CheckId::MicrophoneLevel,
    ] {
        let mut v = start(id, 1);
        assert!(v.take_probe().is_none());
        assert_eq!(
            v.report().unwrap().collection.groups[&Group::Pnp],
            GroupState::Partial
        );
        assert_eq!(
            v.report().unwrap().collection.groups[&Group::Network],
            GroupState::NotRequested
        );
        assert_eq!(v.report().unwrap().checks[0].method, Method::Assisted);
        let report = saved(&mut v);
        let mut viewer = ViewState::new(LaunchMode::View(None), at(0));
        reduce(
            &mut viewer,
            UiEvent::Opened(Ok(Opened {
                report: Arc::new(report),
                file: None,
            })),
        );
        act(&mut viewer, Action::Check(id));
        control(&mut viewer, Control::Start);
        assert!(viewer.take_probe().is_none());
    }
}

#[test]
fn two_outputs_do_not_share_feedback_or_continue_playing() {
    let mut v = start(CheckId::AudioLeft, 2);
    control(&mut v, Control::Select(0));
    control(&mut v, Control::Play(None));
    let old = task(&mut v, Task::Play(None));
    reply(
        &mut v,
        &old,
        Update::Playing {
            side: Some(Side::Left),
            peak: 10.0,
        },
    );
    assert!(v.reflow(760, 360).text().contains("10 %"));
    control(&mut v, Control::Choose);
    assert!(old.closed());
    control(&mut v, Control::Select(1));
    assert!(v.take_probe().is_none());
    assert!(!old.publish(Update::Played));
    control(&mut v, Control::Heard(Side::Right, Heard::Right));
    control(&mut v, Control::Play(None));
    let (request, current) = v.take_probe().unwrap();
    assert_eq!(request.source.unwrap().route, "ROUTE-1");
    reply(&mut v, &current, Update::Played);
    control(&mut v, Control::Heard(Side::Left, Heard::Right));
    control(&mut v, Control::Heard(Side::Right, Heard::Left));
    assert!(v.reflow(900, 480).text().contains("перепутаны"));
    confirm_pair(&mut v);
    assert_eq!(v.page, Page::Result(2));
    let r = saved(&mut v);
    assert_eq!(r.checks.len(), 4);
    for c in &r.checks[..2] {
        assert_eq!(c.status, CheckStatus::Interrupted);
    }
    for c in &r.checks[2..] {
        assert_eq!(c.status, CheckStatus::Failed);
    }
    assert_ne!(r.checks[0].device, r.checks[2].device);
    assert_eq!(r.checks[2].device, r.checks[3].device);
    assert_eq!(r.checks[3].id, CheckId::AudioRight);
}

#[test]
fn one_side_repeat_resets_only_that_answer_and_requires_completed_submission() {
    let mut v = start(CheckId::AudioLeft, 1);
    control(&mut v, Control::Play(None));
    let pair = task(&mut v, Task::Play(None));
    reply(&mut v, &pair, Update::Played);
    for side in [Side::Left, Side::Right] {
        control(&mut v, Control::Heard(side, Heard::Left));
    }
    control(&mut v, Control::Play(Some(Side::Right)));
    let right = task(&mut v, Task::Play(Some(Side::Right)));
    control(&mut v, Control::Done);
    assert!(!right.closed());
    reply(&mut v, &right, Update::Played);
    control(&mut v, Control::Heard(Side::Right, Heard::Right));
    control(&mut v, Control::Distortion(Side::Right));
    confirm_pair(&mut v);
    let r = saved(&mut v);
    assert_eq!(r.checks[0].status, CheckStatus::Passed);
    assert_eq!(r.checks[1].status, CheckStatus::Failed);
    assert_eq!(r.checks[1].details.distortion, Some(true));
}

#[test]
fn output_failure_never_confirms_or_assumes_physical_loss() {
    for failure in [
        Failure::Mono,
        Failure::Muted,
        Failure::Invalidated,
        Failure::Disconnected,
    ] {
        let mut v = start(CheckId::AudioLeft, 1);
        control(&mut v, Control::Play(None));
        let p = task(&mut v, Task::Play(None));
        reply(&mut v, &p, Update::Failed(failure));
        assert!(p.closed());
        control(&mut v, Control::Done);
        let r = saved(&mut v);
        assert!(
            r.checks
                .iter()
                .all(|c| !c.status.unfinished() && c.status != CheckStatus::Passed)
        );
        assert_eq!(r.devices[0].present, Some(failure != Failure::Disconnected));
        if failure == Failure::Mono {
            assert_eq!(r.checks[0].details.mono, Some(true));
        }
    }
}

#[test]
fn microphone_needs_a_voice_and_an_operator_confirmation() {
    for (level, muted, passed) in [
        (0., Some(false), false),
        (30., Some(false), true),
        (30., Some(true), false),
    ] {
        let mut v = start(CheckId::MicrophoneLevel, 1);
        control(&mut v, Control::Start);
        let p = task(&mut v, Task::Microphone);
        reply(
            &mut v,
            &p,
            Update::Level {
                current: level,
                peak: level,
                muted,
            },
        );
        control(&mut v, Control::Confirm(true));
        control(&mut v, Control::Done);
        let r = saved(&mut v);
        assert_eq!(r.checks[0].status == CheckStatus::Passed, passed);
        assert_eq!(r.checks[0].details.peak_percent, Some(level as f64));
        assert!(p.closed());
    }
}

#[test]
fn camera_requires_new_frames_and_opinion_before_pass() {
    let mut v = start(CheckId::CameraPreview, 1);
    control(&mut v, Control::Start);
    let p = task(&mut v, Task::Camera);
    let frame = Arc::new(Preview::rgb32(2, 1, 8, &[0; 8]).unwrap());
    reply(&mut v, &p, Update::Preview(frame.clone(), None));
    control(&mut v, Control::Confirm(true));
    assert!(v.report().unwrap().checks[0].status.unfinished());
    reply(&mut v, &p, Update::Preview(frame.clone(), Some(25.0)));
    assert!(v.reflow(760, 360).text().contains("2 × 1"));
    control(&mut v, Control::Confirm(true));
    control(&mut v, Control::Done);
    assert!(p.closed());
    assert_eq!(Arc::strong_count(&frame), 1);
    let r = saved(&mut v);
    assert_eq!(r.checks[0].status, CheckStatus::Passed);
    assert_eq!(r.checks[0].details.fps, Some(25.0));
    assert_eq!(r.checks[0].details.moving_frames, Some(true));
}
#[test]
fn busy_denied_timeout_and_camera_loss_remain_distinct() {
    for (failure, status) in [
        (Failure::Busy, CheckStatus::Busy),
        (Failure::Denied, CheckStatus::Denied),
        (Failure::Timeout, CheckStatus::Unavailable),
        (Failure::Disconnected, CheckStatus::Interrupted),
    ] {
        let mut v = start(CheckId::CameraPreview, 1);
        control(&mut v, Control::Start);
        let p = task(&mut v, Task::Camera);
        let frame = Arc::new(Preview::rgb32(1, 1, 4, &[0; 4]).unwrap());
        reply(&mut v, &p, Update::Preview(frame.clone(), Some(15.)));
        reply(&mut v, &p, Update::Failed(failure));
        assert_eq!(Arc::strong_count(&frame), 1);
        assert!(p.closed());
        control(&mut v, Control::Confirm(true));
        control(&mut v, Control::Done);
        assert_eq!(saved(&mut v).checks[0].status, status);
    }
}

#[test]
fn saving_focus_loss_and_exit_cancel_capture_without_stopping_load() {
    for action in [
        Action::Save,
        Action::Send,
        Action::CheckNote,
        Action::Skip,
        Action::Control(Control::Stop),
    ] {
        let mut v = start(CheckId::CameraPreview, 1);
        let run = stress(v.session_mut().unwrap());
        v.session_mut().unwrap().apply(run).unwrap();
        control(&mut v, Control::Start);
        let p = task(&mut v, Task::Camera);
        act(&mut v, action);
        assert!(p.closed());
        assert_eq!(v.report().unwrap().run.state, RunState::Running);
        act(&mut v, Action::Back);
        assert!(v.take_probe().is_none());
    }
    let mut v = start(CheckId::MicrophoneLevel, 1);
    control(&mut v, Control::Start);
    let p = task(&mut v, Task::Microphone);
    reduce(&mut v, UiEvent::Inactive);
    assert!(p.closed());
    assert!(v.take_probe().is_none());
}

#[test]
fn selected_camera_cannot_be_substituted_by_same_name_or_late_reply() {
    let mut v = start(CheckId::CameraPreview, 2);
    control(&mut v, Control::Select(1));
    control(&mut v, Control::Start);
    let p = task(&mut v, Task::Camera);
    let device = v.report().unwrap().checks[0].device.clone();
    v.session_mut()
        .unwrap()
        .disconnect_instances([DeviceKey::new("LOCAL-1")], |_| {})
        .unwrap();
    reduce(&mut v, UiEvent::Tick(at(10)));
    assert!(p.closed());
    assert_eq!(
        v.report().unwrap().checks[0].status,
        CheckStatus::Interrupted
    );
    act(&mut v, Action::Repeat);
    assert!(v.take_probe().is_none());
    assert_eq!(v.report().unwrap().checks[0].device, device);
}

#[test]
fn selected_network_checks_report_only_verified_exchange() {
    for id in [CheckId::EthernetLink, CheckId::WifiConnection] {
        for result in [None, Some(Ok(())), Some(Err(Failure::Timeout))] {
            let mut v = start(id, 1);
            if id == CheckId::EthernetLink {
                let p = task(&mut v, Task::Ethernet);
                reply(
                    &mut v,
                    &p,
                    Update::Ethernet(Link {
                        connected: Some(true),
                        speed_mbps: Some(1000.),
                        errors: Some((3, 4)),
                    }),
                );
                let screen = v.reflow(760, 360).text();
                assert!(
                    screen.contains("1000") && screen.contains('3') && screen.contains('4'),
                    "{screen}"
                );
            } else {
                let p = task(&mut v, Task::Wifi);
                reply(
                    &mut v,
                    &p,
                    Update::Wifi(
                        RadioState::Connected(Err(CheckReason::Denied)),
                        ScanResult::Unavailable,
                    ),
                );
            }
            if let Some(result) = result {
                control(&mut v, Control::Exchange);
                v.input = "10.33.0.2".into();
                act(&mut v, Action::Apply);
                let p = task(&mut v, Task::Exchange("10.33.0.2".parse().unwrap()));
                reply(&mut v, &p, Update::Exchange(result));
            }
            control(&mut v, Control::Done);
            let r = saved(&mut v);
            let c = &r.checks[0];
            assert_eq!(r.collection.groups[&Group::Network], GroupState::Partial);
            assert_eq!(
                c.status,
                if result == Some(Ok(())) {
                    CheckStatus::Passed
                } else {
                    CheckStatus::Observed
                }
            );
            assert_eq!(
                c.details.transfer_ok,
                if id == CheckId::EthernetLink {
                    result.map(|r| r.is_ok())
                } else {
                    None
                }
            );
            if result == Some(Err(Failure::Timeout)) {
                assert_eq!(c.details.reason, Some(CheckReason::Timeout));
            }
        }
    }
}

#[test]
fn bluetooth_detection_is_not_a_function_check() {
    for (response, expected) in [
        (None, CheckStatus::Observed),
        (Some(false), CheckStatus::Failed),
        (Some(true), CheckStatus::Passed),
    ] {
        let mut v = start(CheckId::BluetoothConnection, 1);
        if let Some(answer) = response {
            control(&mut v, Control::Confirm(answer));
        }
        control(&mut v, Control::Done);
        let r = saved(&mut v);
        assert_eq!(r.checks[0].status, expected);
        assert_eq!(r.checks[0].details.transfer_ok, response);
    }
}

#[test]
fn refresh_after_selection_reenumerates_each_type_without_auto_switch() {
    for id in [
        CheckId::WifiConnection,
        CheckId::EthernetLink,
        CheckId::BluetoothConnection,
        CheckId::AudioLeft,
        CheckId::MicrophoneLevel,
        CheckId::CameraPreview,
    ] {
        let mut v = start(id, 2);
        control(&mut v, Control::Select(0));
        let old = v.report().unwrap().checks[0].device.clone();
        let pending = v.take_probe();
        control(&mut v, Control::Choose);
        if let Some((_, pipe)) = pending {
            assert!(pipe.closed());
        }
        control(&mut v, Control::Reload);
        let (r, p) = v.take_probe().expect("кнопка должна обновить список");
        assert_eq!(r.task, Task::Enumerate(id));
        assert!(r.source.is_none());
        reply(
            &mut v,
            &p,
            Update::Sources(vec![Source::new(
                id,
                "LOCAL-3",
                "ROUTE-3".into(),
                "Новая модель".into(),
            )]),
        );
        assert!(v.reflow(760, 360).text().contains("Новая модель"));
        assert_eq!(v.report().unwrap().checks[0].device, old);
        assert!(v.take_probe().is_none());
        control(&mut v, Control::Select(0));
        let r = saved(&mut v);
        assert_eq!(r.checks[0].status, CheckStatus::Interrupted);
        assert_ne!(r.checks[1].device, old);
        assert_eq!(r.checks[1].status, CheckStatus::Running);
    }
}

#[test]
fn reordered_choice_keeps_pair_and_existing_answers_on_same_endpoint() {
    let mut v = start(CheckId::AudioLeft, 1);
    control(&mut v, Control::Play(None));
    let p = task(&mut v, Task::Play(None));
    reply(&mut v, &p, Update::Played);
    control(&mut v, Control::Heard(Side::Right, Heard::Right));
    control(&mut v, Control::Choose);
    control(&mut v, Control::Reload);
    let list = task(&mut v, Task::Enumerate(CheckId::AudioLeft));
    let rows = [1, 0]
        .into_iter()
        .map(|i| {
            Source::new(
                CheckId::AudioLeft,
                &format!("LOCAL-{i}"),
                format!("ROUTE-{i}"),
                "Выход".into(),
            )
        })
        .collect();
    reply(&mut v, &list, Update::Sources(rows));
    control(&mut v, Control::Select(1));
    control(&mut v, Control::Heard(Side::Left, Heard::Left));
    confirm_pair(&mut v);
    let r = saved(&mut v);
    assert_eq!(r.checks.len(), 2);
    assert!(r.checks.iter().all(|c| c.status == CheckStatus::Passed));
}

#[test]
fn late_result_for_another_device_does_not_replace_selected_camera() {
    let mut v = start(CheckId::CameraPreview, 2);
    control(&mut v, Control::Select(0));
    let s = v.session_mut().unwrap();
    let other = s.register_device("camera", "Запасная камера").unwrap();
    s.apply(check(
        CheckId::CameraPreview,
        Some(&other),
        CheckStatus::Busy,
    ))
    .unwrap();
    control(&mut v, Control::Start);
    let p = task(&mut v, Task::Camera);
    reply(&mut v, &p, Update::Failed(Failure::Denied));
    control(&mut v, Control::Done);
    let r = saved(&mut v);
    assert_eq!(r.checks[0].status, CheckStatus::Denied);
    assert_eq!(r.checks[1].status, CheckStatus::Busy);
}

#[test]
fn stereo_result_shows_both_outcomes_and_repeat_keeps_the_selected_output() {
    let mut v = start(CheckId::AudioLeft, 1);
    let initial = v.report().unwrap().checks[0].device.clone();
    for (n, left, right) in [
        (1, Heard::Left, Heard::None),
        (2, Heard::Right, Heard::Left),
        (3, Heard::Left, Heard::Right),
    ] {
        if n > 1 {
            act(&mut v, Action::Repeat);
            let p = task(&mut v, Task::Enumerate(CheckId::AudioLeft));
            let rows = [1, 0]
                .into_iter()
                .map(|i| {
                    Source::new(
                        CheckId::AudioLeft,
                        &format!("LOCAL-{i}"),
                        format!("ROUTE-{i}"),
                        "Выход".into(),
                    )
                })
                .collect();
            reply(&mut v, &p, Update::Sources(rows));
        }
        let title = v.reflow(760, 360).text();
        assert!(!title.contains("Звук слева"), "{title}");
        control(&mut v, Control::Play(None));
        let p = task(&mut v, Task::Play(None));
        reply(&mut v, &p, Update::Played);
        control(&mut v, Control::Heard(Side::Left, left));
        control(&mut v, Control::Heard(Side::Right, right));
        confirm_pair(&mut v);
        let text = v.reflow(760, 360).text();
        assert!(text.contains("Левый") && text.contains("Правый"), "{text}");
        assert_eq!(text.contains("Не работает"), n != 3, "{text}");
        assert_eq!(text.contains("Не слышно"), n == 1, "{text}");
        assert_eq!(text.contains("перепутаны"), n == 2, "{text}");
        let report = v.report().unwrap();
        assert_eq!(report.checks.len(), 2 * n);
        assert!(report.checks.iter().all(|c| c.device == initial));
    }
}

#[test]
fn queued_camera_loss_wins_over_confirmation_before_the_next_tick() {
    let mut v = start(CheckId::CameraPreview, 1);
    control(&mut v, Control::Start);
    let p = task(&mut v, Task::Camera);
    reply(
        &mut v,
        &p,
        Update::Preview(
            Arc::new(Preview::rgb32(1, 1, 4, &[0; 4]).unwrap()),
            Some(30.),
        ),
    );
    assert!(p.publish(Update::Failed(Failure::Invalidated)));
    control(&mut v, Control::Confirm(true));
    control(&mut v, Control::Done);
    assert_eq!(saved(&mut v).checks[0].status, CheckStatus::Interrupted);
}

#[test]
fn microphone_cannot_be_confirmed_after_the_stream_was_revoked() {
    let mut v = start(CheckId::MicrophoneLevel, 1);
    control(&mut v, Control::Start);
    let p = task(&mut v, Task::Microphone);
    reply(
        &mut v,
        &p,
        Update::Level {
            current: 20.,
            peak: 45.,
            muted: Some(false),
        },
    );
    reduce(&mut v, UiEvent::Inactive);
    control(&mut v, Control::Confirm(true));
    control(&mut v, Control::Done);
    assert_eq!(saved(&mut v).checks[0].status, CheckStatus::Observed);
}

#[test]
fn preexisting_pnp_class_preserves_identity_when_repeating_the_input() {
    let mut v = ViewState::new(LaunchMode::Inspect, at(0));
    act(&mut v, Action::Full);
    let mic = CheckId::MicrophoneLevel;
    let physical = v
        .session_mut()
        .unwrap()
        .register_instance(FoundDevice::new("LOCAL-X", "audio", "Звук"))
        .unwrap();
    // Уже есть наблюдение о другой функции исходного узла.
    v.session_mut()
        .unwrap()
        .apply(check(
            CheckId::AudioLeft,
            Some(&physical),
            CheckStatus::Observed,
        ))
        .unwrap();
    let mut input = None;
    for n in 1..=2 {
        act(
            &mut v,
            if n == 1 {
                Action::Check(mic)
            } else {
                Action::Repeat
            },
        );
        let p = task(&mut v, Task::Enumerate(mic));
        reply(
            &mut v,
            &p,
            Update::Sources(vec![Source::new(
                mic,
                "LOCAL-X",
                "ROUTE-X".into(),
                "Вход".into(),
            )]),
        );
        control(&mut v, Control::Start);
        let stream = task(&mut v, Task::Microphone);
        reply(
            &mut v,
            &stream,
            Update::Level {
                current: 40.,
                peak: 40.,
                muted: None,
            },
        );
        control(&mut v, Control::Confirm(true));
        control(&mut v, Control::Done);
        let check = &v.report().unwrap().checks[n];
        assert_eq!(check.attempt, n as u32);
        if n == 1 {
            input = check.device.clone();
        }
        assert_eq!(input, check.device);
    }
    let report = saved(&mut v);
    assert_ne!(input, Some(physical));
    assert_eq!(report.devices.len(), 2);
}

#[test]
fn network_result_and_opened_card_show_whether_a_reply_was_received() {
    for (response, label) in [
        (None, "не проверен"),
        (Some(Ok(())), "подтверждён"),
        (Some(Err(Failure::Timeout)), "Нет ответа"),
    ] {
        for id in [CheckId::EthernetLink, CheckId::WifiConnection] {
            let mut v = start(id, 1);
            if id == CheckId::EthernetLink {
                let p = task(&mut v, Task::Ethernet);
                reply(
                    &mut v,
                    &p,
                    Update::Ethernet(Link {
                        connected: Some(true),
                        speed_mbps: Some(10.),
                        errors: None,
                    }),
                );
            } else {
                let p = task(&mut v, Task::Wifi);
                reply(
                    &mut v,
                    &p,
                    Update::Wifi(
                        RadioState::Connected(Err(CheckReason::Denied)),
                        ScanResult::Unavailable,
                    ),
                );
            }
            if let Some(result) = response {
                control(&mut v, Control::Exchange);
                v.input = "10.33.0.2".into();
                act(&mut v, Action::Apply);
                let p = task(&mut v, Task::Exchange("10.33.0.2".parse().unwrap()));
                reply(&mut v, &p, Update::Exchange(result));
            }
            control(&mut v, Control::Done);
            let text = v.reflow(760, 360).text();
            assert!(text.contains(label), "{text}");
            let report = saved(&mut v);
            let mut viewed = ViewState::new(LaunchMode::View(None), at(0));
            reduce(
                &mut viewed,
                UiEvent::Opened(Ok(Opened {
                    report: Arc::new(report),
                    file: None,
                })),
            );
            act(&mut viewed, Action::Detail(Detail::Check(0)));
            let text = viewed.reflow(1100, 720).text();
            assert!(text.contains(label), "{text}");
        }
    }
}

#[test]
fn a_new_exchange_does_not_remove_the_limit_on_wireless_details() {
    let mut v = start(CheckId::WifiConnection, 1);
    let p = task(&mut v, Task::Wifi);
    reply(
        &mut v,
        &p,
        Update::Wifi(
            RadioState::Connected(Err(CheckReason::Denied)),
            ScanResult::Unavailable,
        ),
    );
    for result in [Err(Failure::Timeout), Ok(())] {
        control(&mut v, Control::Exchange);
        v.input = "10.33.0.2".into();
        act(&mut v, Action::Apply);
        let p = task(&mut v, Task::Exchange("10.33.0.2".parse().unwrap()));
        reply(&mut v, &p, Update::Exchange(result));
        assert!(v.reflow(760, 360).text().contains("Нет доступа к деталям"));
    }
    control(&mut v, Control::Done);
    let r = saved(&mut v);
    assert_eq!(r.checks[0].details.reason, Some(CheckReason::Denied));
    assert_eq!(r.checks[0].status, CheckStatus::Passed);
}

#[test]
fn unavailable_probe_and_stale_device_have_an_explicit_exit() {
    let mut v = ViewState::new(LaunchMode::Inspect, at(0));
    act(&mut v, Action::Check(CheckId::CameraPreview));
    let p = task(&mut v, Task::Enumerate(CheckId::CameraPreview));
    reduce(&mut v, UiEvent::Tick(at(15_000)));
    assert!(p.closed());
    let text = v.reflow(760, 360).text();
    assert!(text.contains("Время ожидания"), "{text}");
    control(&mut v, Control::Done);
    let r = saved(&mut v);
    assert_eq!(r.checks[0].details.reason, Some(CheckReason::Timeout));
}

#[test]
fn inactive_releases_pixels_even_with_the_last_scene_still_cached() {
    let mut v = start(CheckId::CameraPreview, 1);
    control(&mut v, Control::Start);
    let p = task(&mut v, Task::Camera);
    let image = Arc::new(Preview::rgb32(1, 1, 4, &[1; 4]).unwrap());
    let saved_ref = Arc::downgrade(&image);
    reply(&mut v, &p, Update::Preview(image, Some(25.0)));
    let cache = v.reflow(760, 360);
    assert!(saved_ref.upgrade().is_some());
    reduce(&mut v, UiEvent::Inactive);
    assert!(p.closed());
    assert!(saved_ref.upgrade().is_none());
    drop(cache);
}

#[test]
fn wireless_search_can_be_repeated_without_confusing_results() {
    for scan in [
        ScanResult::Timeout,
        ScanResult::Denied,
        ScanResult::Complete(0),
        ScanResult::Complete(5),
    ] {
        let id = CheckId::WifiConnection;
        let mut v = start(id, 1);
        let p = task(&mut v, Task::Wifi);
        reply(&mut v, &p, Update::Wifi(RadioState::On, scan));
        let screen = v.reflow(760, 360);
        assert!(
            screen.text().lines().any(|line| line == "Повторить поиск"),
            "{}",
            screen.text()
        );
        let again=screen.buttons.iter().find(|b|b.enabled && matches!(b.action,Action::Control(c) if c!=Control::Done && c!=Control::Choose)).unwrap();
        act(&mut v, again.action);
        let prior = &v.report().unwrap().checks[0];
        let first = wifi_result(RadioState::On, scan);
        assert_eq!(prior.status, first.status);
        assert_eq!(prior.details, first.details);
        let p = task(&mut v, Task::Enumerate(id));
        reply(
            &mut v,
            &p,
            Update::Sources(vec![Source::new(
                id,
                "LOCAL-0",
                "ROUTE-0".into(),
                "Второй опрос".into(),
            )]),
        );
        let p = task(&mut v, Task::Wifi);
        reply(
            &mut v,
            &p,
            Update::Wifi(RadioState::On, ScanResult::Complete(3)),
        );
        control(&mut v, Control::Done);
        let r = saved(&mut v);
        assert_eq!(r.checks.len(), 2);
        assert_eq!(r.checks[1].attempt, 2);
        assert_eq!(r.checks[1].device, r.checks[0].device);
        assert_eq!(r.checks[1].details.networks_seen, Some(3));
    }
}

#[test]
fn incomplete_wireless_report_never_invents_zero_networks() {
    let mut v = start(CheckId::WifiConnection, 1);
    let p = task(&mut v, Task::Wifi);
    reply(
        &mut v,
        &p,
        Update::Wifi(RadioState::On, ScanResult::Complete(1)),
    );
    control(&mut v, Control::Done);
    let mut report = saved(&mut v);
    report.checks[0].details.networks_seen = None;
    report::encode(&report).unwrap();
    let mut viewed = ViewState::new(LaunchMode::View(None), at(0));
    reduce(
        &mut viewed,
        UiEvent::Opened(Ok(Opened {
            report: Arc::new(report),
            file: None,
        })),
    );
    act(&mut viewed, Action::Detail(Detail::Check(0)));
    let text = viewed.reflow(1100, 720).text();
    assert!(text.contains("Число сетей неизвестно"), "{text}");
}

#[test]
fn bluetooth_result_distinguishes_connection_and_function() {
    for (worked, label) in [
        (None, "Функция не проверена"),
        (Some(true), "Функция проверена"),
        (Some(false), "Функция не работает"),
    ] {
        let mut v = start(CheckId::BluetoothConnection, 1);
        control(&mut v, Control::Connected);
        if let Some(ok) = worked {
            control(&mut v, Control::Confirm(ok));
        }
        control(&mut v, Control::Done);
        let text = v.reflow(760, 360).text();
        assert!(text.contains(label), "{text}");
    }
}

#[test]
fn format_change_invalidates_camera_until_two_new_frames() {
    let mut v = start(CheckId::CameraPreview, 1);
    control(&mut v, Control::Start);
    let p = task(&mut v, Task::Camera);
    let prior = Arc::new(Preview::rgb32(1, 1, 4, &[1; 4]).unwrap());
    let saved_ref = Arc::downgrade(&prior);
    reply(&mut v, &p, Update::Preview(prior, Some(25.0)));
    reply(&mut v, &p, Update::VideoReset);
    assert!(saved_ref.upgrade().is_none());
    assert_eq!(
        v.report().unwrap().checks[0].details,
        CheckDetails::default()
    );
    control(&mut v, Control::Confirm(true));
    assert!(!p.closed());
    let next = Arc::new(Preview::rgb32(2, 1, 8, &[1; 8]).unwrap());
    for fps in [None, Some(20.0)] {
        reply(&mut v, &p, Update::Preview(next.clone(), fps));
        control(&mut v, Control::Confirm(true));
        assert_eq!(p.closed(), fps.is_some());
    }
    control(&mut v, Control::Done);
    let r = saved(&mut v);
    assert_eq!(r.checks[0].details.width, Some(2));
    assert_eq!(r.checks[0].status, CheckStatus::Passed);
}

#[test]
fn camera_distinguishes_frozen_image_from_distorted_moving_video() {
    for (issue, moving, text) in [
        (Control::Confirm(false), false, "Зависание"),
        (Control::VideoDistortion, true, "Искажения"),
    ] {
        let mut v = start(CheckId::CameraPreview, 1);
        control(&mut v, Control::Start);
        let p = task(&mut v, Task::Camera);
        let image = Arc::new(Preview::rgb32(2, 1, 8, &[1; 8]).unwrap());
        reply(&mut v, &p, Update::Preview(image, Some(25.0)));
        assert!(v.reflow(760, 360).find(Action::Control(issue)).is_some());
        control(&mut v, issue);
        assert!(p.closed());
        control(&mut v, Control::Done);
        let r = saved(&mut v);
        assert_eq!(r.checks[0].details.moving_frames, Some(moving));
        assert_eq!(r.checks[0].status, CheckStatus::Failed);
        let result = v.reflow(760, 360).text();
        assert!(result.contains(text), "{result}");
    }
}

fn composite_sources(id: CheckId, indices: &[u32]) -> Vec<Source> {
    indices
        .iter()
        .map(|n| Source::new(id, "LOCAL-SHARED", format!("ROUTE-{n}"), "Выход".into()))
        .collect()
}

#[test]
fn separate_endpoints_of_same_node_do_not_share_feedback_on_switch_or_repeat() {
    let id = CheckId::AudioLeft;
    let mut v = ViewState::new(LaunchMode::Inspect, at(0));
    act(&mut v, Action::Check(id));
    let p = task(&mut v, Task::Enumerate(id));
    reply(&mut v, &p, Update::Sources(composite_sources(id, &[1, 2])));
    control(&mut v, Control::Select(0));
    control(&mut v, Control::Play(None));
    let p = task(&mut v, Task::Play(None));
    reply(&mut v, &p, Update::Played);
    control(&mut v, Control::Heard(Side::Right, Heard::Left));
    control(&mut v, Control::Choose);
    control(&mut v, Control::Select(1));
    let r = v.report().unwrap();
    assert_eq!(r.checks.len(), 3);
    assert_ne!(r.checks[0].device, r.checks[2].device);
    assert_eq!(r.checks[1].details.heard, Some(Heard::Left));
    assert_eq!(r.checks[1].status, CheckStatus::Interrupted);
    act(&mut v, Action::Skip);
    act(&mut v, Action::Repeat);
    let list = task(&mut v, Task::Enumerate(id));
    reply(
        &mut v,
        &list,
        Update::Sources(composite_sources(id, &[2, 1])),
    );
    control(&mut v, Control::Play(None));
    let (request, p) = v.take_probe().unwrap();
    assert_eq!(request.source.unwrap().route, "ROUTE-2");
    reply(&mut v, &p, Update::Played);
    control(&mut v, Control::Heard(Side::Right, Heard::Right));
    control(&mut v, Control::Heard(Side::Left, Heard::Left));
    confirm_pair(&mut v);
    let r = saved(&mut v);
    assert_eq!(r.devices.len(), 2);
    assert_eq!(r.checks[3].device, r.checks[2].device);
    assert_eq!(r.checks[3].status, CheckStatus::Passed);
    assert_eq!(r.checks[4].status, CheckStatus::Passed);
}

#[test]
fn first_choice_from_device_card_never_guesses_between_two_video_functions() {
    let id = CheckId::CameraPreview;
    let mut v = ViewState::new(LaunchMode::Inspect, at(0));
    act(&mut v, Action::Full);
    let target = v
        .session_mut()
        .unwrap()
        .register_instance(FoundDevice::new("LOCAL-SHARED", "camera", "Камера"))
        .unwrap();
    act(&mut v, Action::Detail(Detail::Device(0)));
    act(&mut v, Action::Check(id));
    let p = task(&mut v, Task::Enumerate(id));
    reply(&mut v, &p, Update::Sources(composite_sources(id, &[1, 2])));
    let screen = v.reflow(760, 360);
    assert!(
        screen.find(Action::Control(Control::Select(1))).is_some(),
        "{}",
        screen.text()
    );
    control(&mut v, Control::Select(1));
    assert_eq!(v.report().unwrap().checks[0].device.as_ref(), Some(&target));
    act(&mut v, Action::Skip);
    act(&mut v, Action::Repeat);
    let p = task(&mut v, Task::Enumerate(id));
    reply(&mut v, &p, Update::Sources(composite_sources(id, &[1])));
    control(&mut v, Control::Start);
    assert!(
        v.take_probe().is_none(),
        "нельзя открыть оставшуюся другую функцию"
    );
    control(&mut v, Control::Done);
    let r = saved(&mut v);
    assert_eq!(r.checks[1].status, CheckStatus::NotDetected);
}

#[test]
fn wireless_summary_keeps_metrics_and_exchange_despite_manual_comment() {
    let mut v = start(CheckId::WifiConnection, 1);
    let p = task(&mut v, Task::Wifi);
    let signal = Signal {
        quality: 78,
        rx_kbps: 300_000,
        tx_kbps: 144_000,
    };
    reply(
        &mut v,
        &p,
        Update::Wifi(RadioState::Connected(Ok(signal)), ScanResult::Unavailable),
    );
    act(&mut v, Action::CheckNote);
    v.input = "Проверено в мастерской".into();
    act(&mut v, Action::Apply);
    control(&mut v, Control::Done);
    let result = v.reflow(760, 360).text();
    assert!(
        result.contains("не проверен") && result.contains("Проверено в мастерской"),
        "{result}"
    );
    act(&mut v, Action::Detail(Detail::Check(0)));
    let detail = v.reflow(1100, 900).text();
    for label in [
        "78 %",
        "300.0",
        "144.0",
        "не проверен",
        "Проверено в мастерской",
    ] {
        assert!(detail.contains(label), "{detail}");
    }
}

#[test]
fn pcm_data_stays_aligned_when_valid_bits_are_less_than_container() {
    for (format, bits) in [
        (Format::Pcm16, 12),
        (Format::Pcm24, 20),
        (Format::Pcm32, 24),
        (Format::Pcm32, 20),
    ] {
        let full = Mix::new(2, 48000, format, Some(3)).unwrap();
        let mix = full.with_valid_bits(bits).unwrap();
        let size = mix.frame_size() / 2;
        let mut bytes = vec![0; mix.frame_size()];
        mix.render(&[[0.12345, -0.23456]], &mut bytes).unwrap();
        let unused = size * 8 - usize::from(bits);
        for sample in bytes.chunks_exact(size) {
            let mut word = [0; 4];
            word[..size].copy_from_slice(sample);
            assert_eq!(u32::from_le_bytes(word) & ((1 << unused) - 1), 0);
        }
        assert!((mix.peak(&bytes).unwrap() - 23.456).abs() < 0.1);
        assert!(full.with_valid_bits(40).is_err());
    }
    assert!(
        Mix::new(2, 48000, Format::Float32, Some(3))
            .unwrap()
            .with_valid_bits(24)
            .is_err()
    );
}

#[test]
fn wrong_local_endpoint_does_not_replace_a_completed_exchange() {
    for prior in [Ok(()), Err(Failure::Timeout)] {
        let mut v = start(CheckId::EthernetLink, 1);
        let p = task(&mut v, Task::Ethernet);
        reply(
            &mut v,
            &p,
            Update::Ethernet(Link {
                connected: Some(true),
                speed_mbps: None,
                errors: None,
            }),
        );
        for result in [prior, Err(Failure::WrongPeer)] {
            control(&mut v, Control::Exchange);
            v.input = "10.33.0.2".into();
            act(&mut v, Action::Apply);
            let p = task(&mut v, Task::Exchange("10.33.0.2".parse().unwrap()));
            reply(&mut v, &p, Update::Exchange(result));
        }
        control(&mut v, Control::Done);
        let report = saved(&mut v);
        assert_eq!(report.checks[0].details.transfer_ok, Some(prior.is_ok()));
        assert_eq!(
            report.checks[0].status == CheckStatus::Passed,
            prior.is_ok()
        );
    }
}

fn played_then_answered() -> ViewState {
    let mut v = start(CheckId::AudioLeft, 2);
    control(&mut v, Control::Select(1));
    control(&mut v, Control::Play(None));
    let p = task(&mut v, Task::Play(None));
    reply(&mut v, &p, Update::Played);
    assert!(p.closed());
    control(&mut v, Control::Heard(Side::Left, Heard::Left));
    control(&mut v, Control::Heard(Side::Right, Heard::Right));
    control(&mut v, Control::Done);
    v
}

#[test]
fn removed_output_after_playback_is_checked_before_both_verdicts() {
    for loss in [Failure::Invalidated, Failure::Disconnected] {
        let mut v = played_then_answered();
        assert!(
            v.report()
                .unwrap()
                .checks
                .iter()
                .all(|c| c.status == CheckStatus::Running)
        );
        let (request, p) = v
            .take_probe()
            .expect("перед записью результата нужен повторный запрос состояния выхода");
        assert_eq!(request.source.unwrap().route, "ROUTE-1");
        assert!(
            v.reflow(760, 360)
                .text()
                .contains("Проверяем выбранный выход")
        );
        reply(&mut v, &p, Update::Failed(loss));
        assert!(p.closed());
        let r = saved(&mut v);
        assert!(r.checks.iter().all(|c| c.status == CheckStatus::Interrupted
            && c.details.reason == Some(CheckReason::DeviceLost)));
        assert_eq!(r.devices[0].present, Some(loss != Failure::Disconnected));
        assert_eq!(r.checks[0].details.heard, Some(Heard::Left));
        assert_eq!(r.checks[1].details.heard, Some(Heard::Right));
        assert_eq!(r.devices.len(), 1);
    }
}

#[test]
fn any_failed_output_recheck_interrupts_both_answers_immediately() {
    for failure in [
        Failure::Busy,
        Failure::Denied,
        Failure::Absent,
        Failure::Disabled,
        Failure::NoDriver,
        Failure::Unsupported,
        Failure::Mono,
        Failure::Muted,
        Failure::Timeout,
        Failure::Service,
        Failure::WrongPeer,
        Failure::Error,
    ] {
        let mut v = played_then_answered();
        let p = task(&mut v, Task::VerifyOutput);
        reply(&mut v, &p, Update::Failed(failure));
        assert!(p.closed());
        let r = saved(&mut v);
        assert_eq!(r.checks.len(), 2);
        for check in &r.checks {
            assert_eq!(check.status, CheckStatus::Interrupted, "{failure:?}");
            assert_eq!(
                check.details.reason,
                failure.result().1.or(Some(CheckReason::Error))
            );
            assert!(check.details.heard.is_some());
        }
        assert_eq!(r.devices[0].present, Some(true));
        assert!(v.reflow(760, 360).text().contains("Выход не подтверждён"));
    }
}

#[test]
fn muted_input_blocks_both_verdicts_even_with_an_earlier_peak() {
    for confirm in [false, true] {
        let mut v = start(CheckId::MicrophoneLevel, 1);
        control(&mut v, Control::Start);
        let p = task(&mut v, Task::Microphone);
        reply(
            &mut v,
            &p,
            Update::Level {
                current: 0.,
                peak: 45.,
                muted: Some(true),
            },
        );
        let scene = v.reflow(760, 360);
        let button = scene
            .buttons
            .iter()
            .find(|b| b.action == Action::Control(Control::Confirm(confirm)))
            .unwrap();
        assert!(!button.enabled);
        control(&mut v, Control::Confirm(confirm));
        assert!(!p.closed());
        control(&mut v, Control::Done);
        let r = saved(&mut v);
        assert_eq!(r.checks[0].status, CheckStatus::Observed);
        assert_eq!(r.checks[0].details.muted, Some(true));
        assert_eq!(r.checks[0].details.reacts, None);
    }
}

#[test]
fn a_mute_update_waiting_at_the_click_cannot_be_a_failed_microphone() {
    let mut v = start(CheckId::MicrophoneLevel, 1);
    control(&mut v, Control::Start);
    let p = task(&mut v, Task::Microphone);
    reply(
        &mut v,
        &p,
        Update::Level {
            current: 37.,
            peak: 43.,
            muted: Some(false),
        },
    );
    assert!(p.publish(Update::Level {
        current: 0.,
        peak: 43.,
        muted: Some(true)
    }));
    control(&mut v, Control::Confirm(false));
    assert!(!p.closed());
    reply(
        &mut v,
        &p,
        Update::Level {
            current: 55.,
            peak: 55.,
            muted: Some(false),
        },
    );
    control(&mut v, Control::Confirm(true));
    control(&mut v, Control::Done);
    let r = saved(&mut v);
    assert_eq!(r.checks[0].status, CheckStatus::Passed);
    assert_eq!(r.checks[0].details.muted, Some(false));
}

#[test]
fn stale_or_slow_final_output_probe_cannot_confirm_any_attempt() {
    for cancel in [Control::Stop, Control::Choose] {
        let mut v = played_then_answered();
        let p = task(&mut v, Task::VerifyOutput);
        control(&mut v, cancel);
        assert!(p.closed());
        assert!(!p.publish(Update::OutputVerified));
        if cancel == Control::Choose {
            control(&mut v, Control::Select(0));
            let r = saved(&mut v);
            assert_eq!(r.checks.len(), 3);
            assert_ne!(r.checks[0].device, r.checks[2].device);
            assert!(
                r.checks[..2]
                    .iter()
                    .all(|c| c.status == CheckStatus::Interrupted)
            );
        } else {
            control(&mut v, Control::Done);
            let retry = task(&mut v, Task::VerifyOutput);
            reduce(&mut v, UiEvent::Tick(at(15_000)));
            assert!(retry.closed());
            let r = saved(&mut v);
            assert_eq!(r.checks.len(), 2);
            assert!(r.checks.iter().all(|c| c.status == CheckStatus::Interrupted
                && c.details.reason == Some(CheckReason::Timeout)));
        }
    }
}

#[test]
fn verification_does_not_mutate_feedback_or_restart_playback() {
    let mut v = played_then_answered();
    let p = task(&mut v, Task::VerifyOutput);
    for c in [
        Control::Play(None),
        Control::Heard(Side::Right, Heard::None),
        Control::Distortion(Side::Left),
        Control::Done,
    ] {
        control(&mut v, c);
    }
    assert!(v.take_probe().is_none());
    reply(&mut v, &p, Update::OutputVerified);
    let r = saved(&mut v);
    assert_eq!(r.checks.len(), 2);
    assert_eq!(r.checks[0].details.heard, Some(Heard::Left));
    assert_eq!(r.checks[0].details.distortion, Some(false));
    assert_eq!(r.checks[1].details.heard, Some(Heard::Right));
    assert!(r.checks.iter().all(|c| c.status == CheckStatus::Passed));
    assert!(v.take_probe().is_none());
}

#[test]
fn failed_network_mapping_preserves_selected_target_and_previous_history() {
    for id in [CheckId::WifiConnection, CheckId::EthernetLink] {
        for failure in [Failure::Denied, Failure::Error, Failure::Timeout] {
            let mut v = start(id, 1);
            if id == CheckId::WifiConnection {
                let p = task(&mut v, Task::Wifi);
                reply(
                    &mut v,
                    &p,
                    Update::Wifi(RadioState::On, ScanResult::Complete(4)),
                );
            } else {
                let p = task(&mut v, Task::Ethernet);
                reply(
                    &mut v,
                    &p,
                    Update::Ethernet(Link {
                        connected: Some(true),
                        speed_mbps: Some(100.),
                        errors: None,
                    }),
                );
            }
            control(&mut v, Control::Done);
            let old = v.report().unwrap().checks[0].clone();
            act(&mut v, Action::Repeat);
            let p = task(&mut v, Task::Enumerate(id));
            reply(&mut v, &p, Update::Failed(failure));
            control(&mut v, Control::Done);
            let r = saved(&mut v);
            assert_eq!(r.checks[0], old);
            assert_eq!(r.checks[1].device, old.device);
            assert_eq!(r.checks[1].status, failure.result().0);
            assert_eq!(r.devices.len(), 1);
            assert_eq!(r.devices[0].present, Some(true));
        }
    }
}
