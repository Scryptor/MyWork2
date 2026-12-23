#[path = "support/receiver.rs"]
mod receiver;

use pcd::{
    Order, Stage, Timestamp, Uuid,
    delivery::*,
    report::{MAX_ARCHIVE_BYTES, MAX_REPORT_BYTES, ReportError, SavedRevision, decode, encode},
    ui::{FileOp, Files, LaunchMode, ViewState, reduce},
};
use receiver::{Intent, Receiver};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Cursor, Write},
    path::Path,
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

fn workshop() -> Workshop {
    Workshop::manual("192.168.248.19:19095").unwrap()
}

fn order(number: &str) -> Order {
    Order::Number(number.into())
}

fn archive(json: &str) -> Vec<u8> {
    package(json, "report.json", CompressionMethod::Stored)
}

fn package(json: &str, name: &str, method: CompressionMethod) -> Vec<u8> {
    // Порядок частей и сжатие отличаются от обычного экспорта программы.
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(method);
    zip.start_file("samples.ndjson", options).unwrap();
    zip.write_all(include_bytes!("fixtures/v1/samples.ndjson"))
        .unwrap();
    zip.start_file(name, options).unwrap();
    zip.write_all(json.as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

fn without_order() -> Vec<u8> {
    let mut report: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/v1/report.json")).unwrap();
    report["order"] = serde_json::Value::Null;
    archive(&report.to_string())
}

fn queued(dir: &Path, bytes: &[u8], target_order: Order) -> PendingSend {
    let path = dir.join("осмотр.mwdiag");
    fs::write(&path, bytes).unwrap();
    let saved = SavedRevision::open(&path).unwrap();
    prepare(
        saved,
        Destination {
            workshop: workshop(),
            target_order,
        },
    )
    .unwrap()
}

#[test]
fn lost_ack_then_file_import_is_one_receipt() {
    let from = tempfile::tempdir().unwrap();
    let to = tempfile::tempdir().unwrap();
    let original = from.path().join("без номера.mwdiag");
    let bytes = without_order();
    fs::write(&original, &bytes).unwrap();
    let report = decode(Cursor::new(&bytes)).unwrap();
    assert_eq!(report.order, None);
    let item = queued(to.path(), &fs::read(&original).unwrap(), order("1050"));
    let receiver = Receiver::new(workshop());
    let client = receiver.transport();
    receiver.lose_next_reply();
    let error = client.send(&item).unwrap_err();
    assert!(matches!(error, DeliveryError::Unconfirmed));
    let unknown = DeliveryState::pending(&item).after_error(&error);
    assert_eq!(unknown.label(), "Доставка не подтверждена");
    assert_eq!(receiver.unique_count(), 1);
    let initial = receiver.receipt(item.snapshot.key).unwrap();
    assert_eq!(initial.status, ReceiptStatus::PendingReview);
    assert_eq!(initial.sha256, item.snapshot.sha256);
    assert_eq!(initial.target_order, order("1050"));
    assert_eq!(receiver.stored_bytes(item.snapshot.key).unwrap(), bytes);

    let reopened = PendingSend::open(item.snapshot.clone()).unwrap();
    let retry = client.send(&reopened).unwrap();
    assert_eq!(retry, initial);
    assert_eq!(
        reconcile(&unknown, retry).label(),
        "Доставлен, ждёт проверки"
    );
    assert_eq!(receiver.import(&original, &order("1050")).unwrap(), initial);
    assert_eq!(fs::read(&original).unwrap(), bytes);
    assert_eq!(reopened.read_verified().unwrap(), bytes);
    let repacked = encode(&report).unwrap();
    assert_ne!(repacked, bytes);
    assert!(matches!(
        receiver.import_bytes(&repacked, &order("1050")),
        Err(DeliveryError::ContentConflict)
    ));
    let repacked_dir = tempfile::tempdir().unwrap();
    let changed = queued(repacked_dir.path(), &repacked, order("1050"));
    assert!(matches!(
        client.send(&changed),
        Err(DeliveryError::ContentConflict)
    ));
    assert!(matches!(
        receiver.import(&original, &order("1051")),
        Err(DeliveryError::OrderConflict)
    ));
    let other = tempfile::tempdir().unwrap();
    let changed = queued(other.path(), &bytes, order("1051"));
    assert!(matches!(
        client.send(&changed),
        Err(DeliveryError::OrderConflict)
    ));
    assert_eq!(receiver.receipt(item.snapshot.key).unwrap(), initial);
    assert_eq!(receiver.unique_count(), 1);
}

#[test]
fn replies_are_bound_to_the_exact_intent_and_terminal_decisions_survive_retries() {
    let dir = tempfile::tempdir().unwrap();
    let item = queued(
        dir.path(),
        &without_order(),
        Order::Barcode("0001050".into()),
    );
    let saved = DeliveryState::Saved;
    let pending = DeliveryState::pending(&item);
    assert_eq!(saved.label(), "Сохранён");
    assert_eq!(pending.label(), "Ждёт отправки");
    for (status, label) in [
        (ReceiptStatus::Accepted, "Принят в заказ"),
        (ReceiptStatus::Rejected, "Отклонён"),
    ] {
        let receiver = Receiver::new(workshop());
        let client = receiver.transport();
        let reply = client.send(&item).unwrap();
        assert_eq!(reply.target_order, Order::Barcode("0001050".into()));
        assert_eq!(reconcile(&saved, reply.clone()), saved);
        for edit in 0..7 {
            let mut foreign = reply.clone();
            match edit {
                0 => foreign.key.revision += 1,
                1 => foreign.key.report_id = Uuid::new_v4(),
                2 => foreign.sha256[0] ^= 1,
                3 => foreign.address.set_port(19096),
                4 => foreign.target_order = order("1050"),
                5 => foreign.stage = Stage::After,
                _ => foreign.id = Uuid::nil(),
            }
            assert_eq!(reconcile(&pending, foreign), pending, "{edit}");
        }
        let waiting = reconcile(&pending, reply.clone());
        assert_eq!(waiting.label(), "Доставлен, ждёт проверки");
        assert_eq!(waiting.after_error(&DeliveryError::Unconfirmed), waiting);
        receiver.decide(reply.id, status);
        let decision = client.send(&item).unwrap();
        assert_eq!(decision.id, reply.id);
        let mut wrong_id = decision.clone();
        wrong_id.id = Uuid::new_v4();
        assert_eq!(reconcile(&waiting, wrong_id), waiting);
        let terminal = reconcile(&waiting, decision.clone());
        assert_eq!(terminal.label(), label);
        assert_eq!(terminal.after_error(&DeliveryError::Unconfirmed), terminal);
        assert_eq!(reconcile(&terminal, reply), terminal);
        assert_eq!(
            receiver
                .import(&item.snapshot.path, &item.target.target_order)
                .unwrap(),
            decision
        );
        let mut opposite = decision;
        opposite.status = if status == ReceiptStatus::Accepted {
            ReceiptStatus::Rejected
        } else {
            ReceiptStatus::Accepted
        };
        assert_eq!(reconcile(&terminal, opposite), terminal);
        assert_eq!(receiver.unique_count(), 1);
    }
}

#[test]
fn no_upload_after_certificate_change_wrong_name_unknown_authority_or_missing_permit() {
    let dir = tempfile::tempdir().unwrap();
    let item = queued(dir.path(), &without_order(), order("1050"));
    let receiver = Receiver::new(workshop());
    let pinned = receiver.transport();
    receiver.replace_certificate();
    assert!(matches!(pinned.send(&item), Err(DeliveryError::Untrusted)));
    let mut wrong_host = receiver.transport();
    wrong_host.server_name = "another.example.invalid".into();
    assert!(matches!(
        wrong_host.send(&item),
        Err(DeliveryError::Untrusted)
    ));
    let unrelated = Receiver::new(workshop());
    let mut unknown_ca = receiver.transport();
    unknown_ca.config = unrelated.transport().config;
    assert!(matches!(
        unknown_ca.send(&item),
        Err(DeliveryError::Untrusted)
    ));
    let mut denied = receiver.transport();
    denied.without_permit();
    assert!(matches!(denied.send(&item), Err(DeliveryError::Untrusted)));
    assert_eq!(receiver.uploads(), 0);
    assert_eq!(receiver.unique_count(), 0);
    // Новая сверка сертификата делается явно.
    receiver.transport().send(&item).unwrap();
    assert_eq!(receiver.unique_count(), 1);
}

#[test]
fn wrong_workshop_and_incompatible_receiver_get_no_reports() {
    let dir = tempfile::tempdir().unwrap();
    let item = queued(dir.path(), &without_order(), order("1050"));
    let mut other = workshop();
    other.address.set_port(19096);
    let wrong = Receiver::new(other);
    assert!(matches!(
        wrong.transport().send(&item),
        Err(DeliveryError::WrongRecipient)
    ));
    assert_eq!(wrong.uploads(), 0);
    let mut old = Receiver::new(workshop());
    old.version = 2;
    let error = old.transport().send(&item).unwrap_err();
    assert!(matches!(error, DeliveryError::Incompatible));
    assert_eq!(
        DeliveryState::pending(&item).after_error(&error).label(),
        "Ждёт отправки"
    );
    assert_eq!(old.uploads(), 0);
    assert_eq!(old.unique_count(), 0);
}

#[test]
fn damaged_queue_or_replaced_revision_blocks_even_a_previously_checked_send() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = without_order();
    let item = queued(dir.path(), &bytes, order("1050"));
    let receiver = Receiver::new(workshop());
    let client = receiver.transport();
    let mut report = item.snapshot.read_report().unwrap();
    report.revision += 1;
    fs::write(&item.snapshot.path, encode(&report).unwrap()).unwrap();
    assert!(matches!(
        client.send(&item),
        Err(DeliveryError::Queue(QueueError::ChangedFile))
    ));
    fs::write(&item.snapshot.path, &bytes).unwrap();
    fs::write(queue::record_path(&item.snapshot).unwrap(), b"{").unwrap();
    assert!(matches!(
        client.send(&item),
        Err(DeliveryError::Queue(QueueError::InvalidRecord))
    ));
    assert_eq!(item.snapshot.read_verified().unwrap(), bytes);
    assert_eq!(receiver.uploads(), 0);
    assert_eq!(receiver.unique_count(), 0);
}

#[test]
fn file_and_network_can_race_and_an_older_revision_remains_available() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = without_order();
    let item = queued(dir.path(), &bytes, order("1050"));
    let receiver = Receiver::new(workshop());
    let client = receiver.transport();
    let first = std::thread::scope(|scope| {
        let network = scope.spawn(|| client.send(&item).unwrap());
        let file = receiver.import_bytes(&bytes, &order("1050")).unwrap();
        assert_eq!(network.join().unwrap(), file);
        file
    });
    receiver.decide(first.id, ReceiptStatus::Accepted);
    let mut report = item.snapshot.read_report().unwrap();
    report.revision += 1;
    let next = queued(dir.path(), &encode(&report).unwrap(), order("1050"));
    let second = client.send(&next).unwrap();
    assert_ne!(first.id, second.id);
    let accepted = receiver.import_bytes(&bytes, &order("1050")).unwrap();
    assert_eq!(first.id, accepted.id);
    assert_eq!(accepted.status, ReceiptStatus::Accepted);
    let pending = DeliveryState::pending(&next);
    assert_eq!(reconcile(&pending, accepted), pending);
    assert_eq!(receiver.unique_count(), 2);
}

#[test]
fn receiver_checks_claimed_key_hash_target_stage_and_version_itself() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = without_order();
    let item = queued(dir.path(), &bytes, order("1050"));
    let receiver = Receiver::new(workshop());
    let client = receiver.transport();
    for edit in 0..7 {
        let mut claim = Intent::from(&item);
        match edit {
            0 => claim.key.revision += 1,
            1 => claim.key.report_id = Uuid::new_v4(),
            2 => claim.sha256[0] ^= 1,
            3 => claim.stage = Stage::After,
            4 => claim.target_order = order("0"),
            5 => claim.address.set_port(19096),
            _ => claim.version += 1,
        }
        assert!(
            matches!(
                client.submit(&claim, &bytes),
                Err(DeliveryError::InvalidIntent)
            ),
            "{edit}"
        );
        assert_eq!(receiver.unique_count(), 0);
    }
    let qr = Order::Barcode("https://example.invalid/status".into());
    assert!(matches!(
        receiver.import_bytes(&bytes, &qr),
        Err(DeliveryError::InvalidIntent)
    ));
    let fixed = archive(include_str!("fixtures/v1/report.json"));
    assert!(matches!(
        receiver.import_bytes(&fixed, &order("1051")),
        Err(DeliveryError::OrderConflict)
    ));
    let mut claim = Intent::from(&item);
    claim.sha256 = Sha256::digest(&fixed).into();
    claim.target_order = order("1051");
    assert!(matches!(
        client.submit(&claim, &fixed),
        Err(DeliveryError::OrderConflict)
    ));
    assert_eq!(receiver.unique_count(), 0);
}

#[test]
fn malformed_archives_never_displace_the_verified_file_or_create_a_receipt() {
    let parent = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir_in(parent.path()).unwrap();
    let item = queued(dir.path(), &without_order(), order("1050"));
    let receiver = Receiver::new(workshop());
    let client = receiver.transport();
    let original = include_str!("fixtures/v1/report.json");
    let good = item.snapshot.read_report().unwrap();
    let mut viewer = ViewState::new(
        LaunchMode::View(None),
        Timestamp {
            utc: good.captured_at,
            monotonic_ms: 0,
        },
    );
    let mut files = Files::default();
    let opened = files.execute(FileOp::Read(item.snapshot.path.clone()));
    assert!(reduce(&mut viewer, opened).is_empty());
    assert_eq!(viewer.report(), Some(&good));
    let bad_path = dir.path().join("ошибка.mwdiag");
    let mut corrupt = archive(original);
    let content = corrupt.windows(5).position(|w| w == b"Orion").unwrap();
    corrupt[content] ^= 1;
    let mut duplicate = package(original, "samples2ndjson", CompressionMethod::Stored);
    while let Some(offset) = duplicate.windows(14).position(|w| w == b"samples2ndjson") {
        duplicate[offset + 7] = b'.';
    }
    for bytes in [
        corrupt,
        duplicate,
        package(original, "../bad.json", CompressionMethod::Stored),
        package(
            &" ".repeat(MAX_REPORT_BYTES + 1),
            "report.json",
            CompressionMethod::Deflated,
        ),
        vec![0; 10],
        archive(&original.replace("\"format_version\": 1", "\"format_version\": 2")),
        archive(&original.replacen("\"revision\": 2", "\"revision\": 2, \"revision\": 3", 1)),
        archive(&original.replace("\"target\": \"cpu_temp\"", "\"target\": \"unknown\"")),
    ] {
        fs::write(&bad_path, &bytes).unwrap();
        let opened = files.execute(FileOp::Read(bad_path.clone()));
        assert!(reduce(&mut viewer, opened).is_empty());
        assert_eq!(viewer.report(), Some(&good));
        assert!(
            viewer
                .error
                .as_ref()
                .is_some_and(|message| !message.is_empty())
        );
        assert_eq!(fs::read(&bad_path).unwrap(), bytes);
        let mut claim = Intent::from(&item);
        claim.sha256 = Sha256::digest(&bytes).into();
        assert!(matches!(
            receiver.import_bytes(&bytes, &order("1050")),
            Err(DeliveryError::InvalidReport(_))
        ));
        assert!(matches!(
            client.submit(&claim, &bytes),
            Err(DeliveryError::InvalidPayload)
        ));
        assert_eq!(receiver.unique_count(), 0);
        for folder in [parent.path(), dir.path()] {
            assert!(!folder.join("bad.json").try_exists().unwrap());
        }
    }
    let oversized = dir.path().join("большой.mwdiag");
    fs::File::create(&oversized)
        .unwrap()
        .set_len(MAX_ARCHIVE_BYTES as u64 + 1)
        .unwrap();
    assert!(matches!(
        receiver.import(&oversized, &order("1050")),
        Err(DeliveryError::InvalidReport(ReportError::Limit("archive")))
    ));
    let opened = files.execute(FileOp::Read(oversized));
    assert!(reduce(&mut viewer, opened).is_empty());
    assert_eq!(viewer.report(), Some(&good));
    assert!(
        viewer.error.as_deref().unwrap().contains("64 МиБ"),
        "{:?}",
        viewer.error
    );
    assert_eq!(receiver.unique_count(), 0);
    assert_eq!(item.read_verified().unwrap(), without_order());
}

#[test]
fn only_the_status_of_this_request_is_returned_and_frames_are_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = without_order();
    let item = queued(dir.path(), &bytes, order("1050"));
    let receiver = Receiver::new(workshop());
    let client = receiver.transport();
    let mut claim = Intent::from(&item);
    let answer = client.exchange(&claim, &bytes).unwrap();
    let mut fields: serde_json::Value = serde_json::from_slice(&answer).unwrap();
    let mut names: Vec<_> = fields
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    names.sort();
    assert_eq!(names, ["binding", "id", "result", "status"]);
    assert_eq!(fields["status"], "pending_review");
    fields["orders"] = serde_json::json!([]);
    assert!(matches!(
        claim.verify(&serde_json::to_vec(&fields).unwrap()),
        Err(DeliveryError::Unconfirmed)
    ));
    for kind in [
        "order_conflict",
        "content_conflict",
        "invalid_payload",
        "invalid_intent",
    ] {
        let extra = serde_json::json!({"result": kind, "orders": []});
        assert!(
            matches!(
                claim.verify(&serde_json::to_vec(&extra).unwrap()),
                Err(DeliveryError::Unconfirmed)
            ),
            "{kind}"
        );
    }
    claim.target_order = order("1051");
    assert!(matches!(
        claim.verify(&answer),
        Err(DeliveryError::Unconfirmed)
    ));
    for max in [4096, MAX_ARCHIVE_BYTES] {
        let length = ((max + 1) as u32).to_be_bytes();
        assert_eq!(
            receiver::read_frame(&mut length.as_slice(), max)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::InvalidData
        );
    }
}
