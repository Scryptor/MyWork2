use pcd::{
    Uuid,
    checks::disk::{DiskError, DiskTarget, choose_disk},
    load::*,
    telemetry::{Adapter, PciAddress},
};

#[test]
fn permit_can_be_renewed_until_it_expires() {
    let mut slot = Permit::default();
    assert!(!slot.accept(1000, 0));
    assert!(!slot.ended());
    assert!(slot.accept(1010, 1600));
    assert!(slot.accept(1250, 1800));
    assert!(slot.accept(1799, 1800));
    assert!(!slot.ended());
    assert!(!slot.accept(1800, 1800));
    assert!(slot.ended());
    assert!(!slot.accept(1801, 2400));
    assert!(slot.ended());
}

#[test]
fn a_delayed_grant_cannot_reset_the_lease_or_restart_a_worker() {
    let mut slot = Permit::default();
    assert!(slot.accept(1599, 1600));
    assert!(!slot.accept(1600, 2000));
    assert!(!slot.accept(1601, 2000));
    for (now, invalid) in [(900, 0), (901, 1502), (999, 999), (800, 1400)] {
        let mut slot = Permit::default();
        assert!(slot.accept(900, 1100));
        assert!(!slot.accept(now, invalid));
        assert!(!slot.accept(1000, 1600));
    }
    let mut stale = Permit::default();
    assert!(!stale.accept(1601, 1600));
    assert!(!stale.accept(1602, 2200));
}

#[test]
fn selected_adapter_must_match() {
    let original = Adapter {
        luid: 0x200000001,
        vendor_id: 0x1234,
        device_id: 0x5678,
        subsystem_id: Some(5),
        location: PciAddress::new(1, 2, 3),
    };
    let other = Adapter {
        luid: 0x300000001,
        ..original
    };
    assert!(selected_adapter(original, original, false, false));
    assert!(!selected_adapter(original, other, false, false));
    assert!(!selected_adapter(original, original, true, false));
    assert!(!selected_adapter(original, original, false, true));
    assert!(!selected_adapter(
        original,
        Adapter {
            location: None,
            ..original
        },
        false,
        false
    ));
    assert!(!selected_adapter(
        original,
        Adapter {
            location: PciAddress::new(1, 3, 3),
            ..original
        },
        false,
        false
    ));
}

#[test]
fn every_kernel_detects_corrupt_readback() {
    assert_eq!(
        verify_block(&Block::Cpu {
            start: 1,
            checksum: 2896867328
        }),
        BlockResult::Verified
    );
    assert_eq!(
        verify_block(&Block::Cpu {
            start: 1,
            checksum: 2896867329
        }),
        BlockResult::Mismatch
    );
    let mut values = (1u32..=4096)
        .map(|start| (start..start + 256).fold(0u32, |s, x| s.wrapping_add(x * x)))
        .collect::<Vec<_>>();
    assert_eq!(values[0], 5625216);
    assert_eq!(verify_block(&Block::Gpu(&values)), BlockResult::Verified);
    assert_eq!(
        verify_block(&Block::Gpu(&values[..4095])),
        BlockResult::Mismatch
    );
    values[4095] ^= 0x100;
    assert_eq!(verify_block(&Block::Gpu(&values)), BlockResult::Mismatch);
    let words = [0xaaaa_u64, 0xaaab, 0xaaa8, 0xaaa9];
    assert_eq!(
        verify_block(&Block::Memory {
            offset: 0,
            pattern: 0xaaaa,
            words: &words
        }),
        BlockResult::Verified
    );
    assert_eq!(
        verify_block(&Block::Memory {
            offset: 4,
            pattern: 0xaaaa,
            words: &words
        }),
        BlockResult::Mismatch
    );
    assert_eq!(
        verify_block(&Block::Memory {
            offset: 0,
            pattern: 0xaaaa,
            words: &[]
        }),
        BlockResult::Mismatch
    );
}

#[test]
fn a_failed_reservation_or_too_little_headroom_refuses_the_memory_test() {
    const GIB: u64 = 1 << 30;
    assert_eq!(memory_budget(100 * GIB), Some(GIB));
    assert_eq!(memory_budget(3 * GIB), Some(3 * GIB / 4));
    assert_eq!(memory_budget(2 * GIB + 8193), Some(8192));
    assert_eq!(memory_budget(2 * GIB + 4095), None);
    assert_eq!(memory_budget(GIB), None);
    let mut asked = 0;
    assert_eq!(
        reserve_memory(4 * GIB, |size| {
            asked = size;
            None::<()>
        }),
        Err(LaunchError::Memory)
    );
    assert_eq!(asked, GIB);
    assert_eq!(
        reserve_memory(2 * GIB, |_| Some(())),
        Err(LaunchError::Memory)
    );
}

#[test]
fn disk_probe_refuses_uncertain_target() {
    let id = Uuid::new_v4();
    let good = DiskTarget {
        id,
        number: 7,
        serial: "DEMO123".into(),
        healthy: Some(true),
        program: false,
    };
    let list = [good.clone()];
    assert_eq!(choose_disk(&list, id, Some(&[1, 2]), false).unwrap(), &good);
    assert_eq!(
        choose_disk(&list, Uuid::new_v4(), Some(&[]), false),
        Err(DiskError::Changed)
    );
    assert_eq!(
        choose_disk(&list, id, Some(&[]), true),
        Err(DiskError::Busy)
    );
    assert_eq!(choose_disk(&list, id, None, false), Err(DiskError::Medium));
    assert_eq!(
        choose_disk(&list, id, Some(&[1, 7]), false),
        Err(DiskError::Medium)
    );
    for (danger, error) in [
        (
            DiskTarget {
                healthy: Some(false),
                ..good.clone()
            },
            DiskError::Health,
        ),
        (
            DiskTarget {
                healthy: None,
                ..good.clone()
            },
            DiskError::Health,
        ),
        (
            DiskTarget {
                program: true,
                ..good.clone()
            },
            DiskError::Medium,
        ),
        (
            DiskTarget {
                serial: String::new(),
                ..good.clone()
            },
            DiskError::Changed,
        ),
    ] {
        assert_eq!(choose_disk(&[danger], id, Some(&[]), false), Err(error));
    }
    for serial in [
        "00000000",
        "FF-FF FF FF",
        "UNKNOWN",
        "N/A",
        "To Be Filled By O.E.M.",
        " . ",
        "Default String",
        "Serial Number",
    ] {
        let target = DiskTarget {
            serial: serial.into(),
            ..good.clone()
        };
        assert_eq!(
            choose_disk(&[target], id, Some(&[]), false),
            Err(DiskError::Changed),
            "{serial}"
        );
    }
    let other = DiskTarget {
        number: 8,
        id: Uuid::new_v4(),
        serial: "OTHER456".into(),
        ..good.clone()
    };
    assert_eq!(
        choose_disk(&[good.clone(), other.clone()], id, Some(&[]), false).unwrap(),
        &good
    );
    for alias in [
        DiskTarget {
            id,
            ..other.clone()
        },
        DiskTarget {
            number: good.number,
            ..other.clone()
        },
        DiskTarget {
            serial: "demo-123".into(),
            ..other
        },
    ] {
        assert_eq!(
            choose_disk(&[good.clone(), alias], id, Some(&[]), false),
            Err(DiskError::Changed)
        );
    }
}

#[test]
fn the_disk_protocol_is_bound_to_session_sequence_and_opaque_identity() {
    use pcd::{checks::disk::*, telemetry::ProbeError};
    use serde_json::json;
    let session = Uuid::new_v4();
    let id = Uuid::new_v4();
    let request = DiskCommand::Begin(id);
    let bytes = request.encode(session, 5).unwrap();
    let expected = json!({"version":1,"session":session,"seq":5,"command":"disk_begin","disk":id});
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
        expected
    );
    let good = json!({"version":1,"session":session,"seq":5,"command":"disk_begin","result":{
        "id":id,"code":"running","bytes":262144,"duration_ms":60}});
    let decode =
        |body: &serde_json::Value| request.result(session, 5, &serde_json::to_vec(body).unwrap());
    assert_eq!(decode(&good).unwrap().bytes, 262144);
    let mut bad = good.clone();
    bad["session"] = json!(Uuid::new_v4());
    assert_eq!(decode(&bad), Err(ProbeError::Session));
    bad = good.clone();
    bad["seq"] = json!(6);
    assert_eq!(decode(&bad), Err(ProbeError::Replay));
    for (field, v) in [
        ("id", json!(Uuid::new_v4())),
        ("bytes", json!(16777217)),
        ("code", json!("complete")),
        ("raw", json!(true)),
        ("disk", json!(7)),
    ] {
        let mut bad = good.clone();
        bad["result"][field] = v;
        assert!(decode(&bad).is_err());
    }
    let mut list = json!({"version":1,"session":session,"seq":4,"command":"disk_list","targets":[{
        "id":id,"number":7,"serial":"DEMO123","healthy":true,"program":false}]});
    assert_eq!(
        disk_list(session, 4, &serde_json::to_vec(&list).unwrap()).unwrap()[0].id,
        id
    );
    list["targets"][0]["path"] = json!("DEMO");
    assert!(disk_list(session, 4, &serde_json::to_vec(&list).unwrap()).is_err());
}

#[test]
fn disk_sequence_waits_for_confirmed_cancellation_and_checks_each_sample() {
    use pcd::checks::disk::*;
    let id = Uuid::new_v4();
    let mut op = DiskOperation::new(id);
    assert_eq!(op.next(false, 0), Ok(Some(DiskCommand::Begin(id))));
    let mut last = DiskResult {
        id,
        code: DiskCode::Running,
        bytes: 1024,
        duration_ms: 50,
    };
    op.update(last).unwrap();
    assert_eq!(op.next(true, 50), Ok(Some(DiskCommand::Cancel(id))));
    op.update(last).unwrap();
    assert_eq!(op.next(true, 100), Ok(Some(DiskCommand::Progress(id))));
    for stale in [
        DiskResult { bytes: 0, ..last },
        DiskResult {
            duration_ms: 25,
            ..last
        },
        DiskResult {
            id: Uuid::new_v4(),
            ..last
        },
    ] {
        assert!(op.update(stale).is_err());
    }
    assert_eq!(op.next(false, 8000), Err(DiskError::Unconfirmed));
    last.code = DiskCode::Cancelled;
    // Снимок длительности берётся до закрытия дескриптора. Последний запрос
    // прогресса мог прийти уже во время закрытия.
    last.duration_ms = 49;
    op.update(last).unwrap();
    assert_eq!(op.next(false, 8100), Ok(None));
    let mut op = DiskOperation::new(id);
    assert_eq!(op.next(true, 0), Ok(None));
    assert_eq!(op.next(false, 2000), Err(DiskError::Changed));
}

#[test]
fn volume_extents_use_all_disks_or_fail_closed() {
    use pcd::checks::disk::volume_disks;
    let mut bytes = [0u8; 56];
    bytes[0] = 2;
    bytes[8] = 4;
    bytes[32] = 11;
    bytes[24] = 128;
    bytes[48] = 128;
    assert_eq!(volume_disks(&bytes), Some(vec![4, 11]));
    assert_eq!(volume_disks(&bytes[..55]), None);
    bytes[47] = 0x80;
    assert_eq!(volume_disks(&bytes), None);
    bytes[40..48].copy_from_slice(&i64::MAX.to_le_bytes());
    assert_eq!(volume_disks(&bytes), None);
    bytes[0] = 0;
    assert_eq!(volume_disks(&bytes), None);
}

#[test]
fn the_previous_gpu_block_is_not_an_acknowledgement_of_a_clean_exit() {
    use pcd::{CheckStatus, Workload};
    let mut progress = WorkerProgress {
        phase: WorkerPhase::Stopping,
        error: None,
        stats: vec![WorkerStats {
            work: Workload::Gpu,
            started_ms: Some(0),
            threads: 1,
            allocated: 0,
            tested: 0,
            verified: 1,
            error: None,
        }],
    };
    let status = |p: &WorkerProgress| p.check_status(&p.stats[0], false);
    assert_eq!(status(&progress), CheckStatus::Running);
    progress.phase = WorkerPhase::Unconfirmed;
    assert_eq!(status(&progress), CheckStatus::Interrupted);
    progress.phase = WorkerPhase::Stopped;
    progress.error = Some(LaunchError::Worker);
    assert_eq!(status(&progress), CheckStatus::Interrupted);
    progress.stats[0].error = Some(LaunchError::Worker);
    assert_eq!(status(&progress), CheckStatus::Error);
    progress.error = None;
    progress.stats[0].error = None;
    assert_eq!(status(&progress), CheckStatus::Observed);
}
