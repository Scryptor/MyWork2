//! Цепочка от команды окна до проверки байтов на настоящем TLS-соединении.
#[path = "support/transport.rs"]
mod host;
#[allow(dead_code)]
mod support;

use host::*;
use pcd::{
    Milestone, Order, Stage, Uuid,
    delivery::{
        self, DeliveryError, Destination, PendingSend, ReceiptStatus, Workshop, inspect_loopback,
        wire::*,
    },
    report::SavedRevision,
    ui::*,
};
use std::{collections::VecDeque, fs, net::SocketAddr, path::Path, sync::Arc, thread};
use support::at;

const ORIGINAL: &[u8] = include_bytes!("fixtures/v1/03-keyboard.mwdiag");

fn act(v: &mut ViewState, a: Action) -> Vec<Effect> {
    reduce(v, UiEvent::Action(a))
}
fn send(v: &mut ViewState, a: SendAction) -> Vec<Effect> {
    act(v, Action::Delivery(a))
}
fn work(v: &mut ViewState, jobs: Vec<Effect>, files: &mut Files) -> Vec<NetworkJob> {
    let mut tasks: VecDeque<_> = jobs.into();
    let mut network = vec![];
    while let Some(task) = tasks.pop_front() {
        match task {
            Effect::File(file) => tasks.extend(reduce(v, files.execute(file))),
            Effect::Network(job) => network.push(*job),
            Effect::FindWorkshop | Effect::StartInventory | Effect::SuggestFolder => {}
            _ => panic!("Лишняя команда"),
        }
    }
    network
}
fn finish(v: &mut ViewState, jobs: Vec<Effect>) -> Vec<NetworkJob> {
    let mut files = Files::default();
    let jobs = work(v, jobs, &mut files);
    files.finish().unwrap();
    jobs
}
fn view(path: &Path) -> ViewState {
    let mut v = ViewState::new(LaunchMode::View(Some(path.into())), at(0));
    let jobs = reduce(&mut v, UiEvent::Start);
    assert!(finish(&mut v, jobs).is_empty());
    assert!(act(&mut v, Action::Send).is_empty());
    v
}
fn start() -> ViewState {
    let mut v = ViewState::new(LaunchMode::Inspect, at(0));
    act(&mut v, Action::Full);
    act(&mut v, Action::Send);
    v
}
fn manual(v: &mut ViewState, address: &str) -> NetworkJob {
    send(v, SendAction::Address);
    v.input = address.into();
    let jobs = act(v, Action::Apply);
    assert_eq!(v.panel, Some(Panel::Send));
    let mut jobs = finish(v, jobs);
    assert_eq!(jobs.len(), 1);
    let task = jobs.pop().unwrap();
    assert_eq!(task.kind(), NetworkAction::Inspect);
    assert_eq!(task.address().to_string(), address);
    task
}
fn order(v: &mut ViewState, value: &str) {
    send(v, SendAction::Order);
    v.input = value.into();
    let jobs = act(v, Action::Apply);
    assert!(finish(v, jobs).is_empty());
    assert!(v.error.is_none(), "{:?}", v.error);
}
fn folder(v: &mut ViewState, path: &Path) -> Vec<Effect> {
    assert_eq!(v.panel, Some(Panel::SendFolder), "{:?}", v.error);
    v.input = path.to_string_lossy().to_string();
    act(v, Action::Apply)
}
fn inspected(job: &NetworkJob, at: SocketAddr) -> UiEvent {
    UiEvent::Inspected(job.token(), inspect_loopback(job.address(), at))
}
fn check(v: &mut ViewState, task: &NetworkJob, endpoint: SocketAddr, hash: &str) {
    let panel = v.panel;
    assert!(reduce(v, inspected(task, endpoint)).is_empty());
    assert!(send(v, SendAction::Verify).is_empty());
    assert_eq!(v.panel, Some(Panel::VerifyWorkshop));
    for (width, height) in [(760, 360), (910, 500), (1366, 768)] {
        let scene = compose(v, width, height);
        let text = scene.text();
        assert!(
            text.contains(ADDRESS) && text.contains(&hash[..32]) && text.contains(&hash[32..]),
            "{text}"
        );
        assert!(text.contains("Код совпадает"));
        for (i, b) in scene.buttons.iter().enumerate() {
            assert!(b.bounds.inside(width, height));
            for other in &scene.buttons[..i] {
                assert!(!b.bounds.overlaps(other.bounds));
            }
        }
    }
    assert!(send(v, SendAction::Confirm).is_empty());
    assert_eq!(v.panel, panel);
}

fn transfer(
    listener: &std::net::TcpListener,
    config: &Arc<rustls::ServerConfig>,
    id: Uuid,
) -> (Reply, Vec<u8>) {
    let grant = offer(accept(listener, config));
    let mut channel = accept(listener, config);
    let bytes = read(&mut channel, UPLOAD, Some(grant));
    let (meta, body) = unpack(&bytes).unwrap();
    let remote = Reply {
        offer: Offer::current(),
        id,
        report: meta.report,
        status: ReceiptStatus::PendingReview,
    };
    reply(&mut channel, 200, &remote);
    (remote, body.to_vec())
}

fn ask(listener: &std::net::TcpListener, config: &Arc<rustls::ServerConfig>, mut received: Reply) {
    let mut tls = accept(listener, config);
    let proof: Proof = serde_json::from_slice(&read(&mut tls, STATUS, None)).unwrap();
    assert_eq!(proof, received.proof());
    received.status = ReceiptStatus::Accepted;
    reply(&mut tls, 200, &received);
}

#[test]
fn connected_ui_manual_then_status_survives_restart_without_a_second_upload() {
    let source = tempfile::tempdir().unwrap();
    let target = tempfile::tempdir().unwrap();
    let path = source.path().join("клавиатура.mwdiag");
    fs::write(&path, ORIGINAL).unwrap();
    let (hash, config) = identity("localhost", false);
    let (listener, endpoint) = socket();
    let server = thread::spawn(move || {
        probe(accept(&listener, &config));
        let (received, body) = transfer(&listener, &config, Uuid::new_v4());
        assert_eq!(body, ORIGINAL);
        assert_eq!(received.report.target_order, Order::Number("1050".into()));
        probe(accept(&listener, &config));
        ask(&listener, &config, received);
    });
    let mut v = view(&path);
    let inspect = manual(&mut v, ADDRESS);
    order(&mut v, "1050");
    check(&mut v, &inspect, endpoint, &hash);
    send(&mut v, SendAction::Preview);
    assert!(compose(&v, 760, 360).text().contains("Отправить сейчас"));
    send(&mut v, SendAction::Now);
    let jobs = folder(&mut v, target.path());
    let mut jobs = finish(&mut v, jobs);
    assert_eq!(jobs.len(), 1);
    let upload = jobs.pop().unwrap();
    assert_eq!(upload.kind(), NetworkAction::Send);
    assert!(compose(&v, 760, 360).text().contains("Отправляем"));
    assert!(send(&mut v, SendAction::Preview).is_empty());
    let jobs = send(&mut v, SendAction::Now);
    assert!(finish(&mut v, jobs).is_empty());
    assert!(reduce(&mut v, upload.execute()).is_empty());
    let saved = v.saved().unwrap().clone();
    assert_eq!(saved.read_verified().unwrap(), ORIGINAL);
    assert_eq!(fs::read(&path).unwrap(), ORIGINAL);
    assert!(
        compose(&v, 760, 360)
            .text()
            .contains("Доставлен, ждёт проверки")
    );
    let mut v = view(&saved.path);
    let jobs = send(&mut v, SendAction::Queue);
    assert!(finish(&mut v, jobs).is_empty());
    let text = compose(&v, 760, 360).text();
    assert!(
        !text.contains("Принят в заказ") && !text.contains("Доставлен"),
        "{text}"
    );
    assert!(text.contains("квитанц"), "{text}");
    let jobs = send(&mut v, SendAction::Verify);
    let mut probe = finish(&mut v, jobs);
    assert_eq!(probe.len(), 1);
    let request = probe.pop().unwrap();
    assert_eq!(request.kind(), NetworkAction::Inspect);
    assert!(reduce(&mut v, inspected(&request, endpoint)).is_empty());
    assert!(send(&mut v, SendAction::Confirm).is_empty());
    assert_eq!(v.panel, Some(Panel::Queue));
    let jobs = send(&mut v, SendAction::RefreshStatus);
    let mut network = finish(&mut v, jobs);
    assert_eq!(network.len(), 1);
    let query = network.pop().unwrap();
    assert_eq!(query.kind(), NetworkAction::Status);
    assert!(reduce(&mut v, query.execute()).is_empty());
    let text = compose(&v, 760, 360).text();
    assert!(text.contains("Принят в заказ"), "{text}");
    assert!(send(&mut v, SendAction::Retry).is_empty());
    assert!(send(&mut v, SendAction::RefreshStatus).is_empty());
    server.join().unwrap();
}

#[test]
fn connected_ui_one_confirmed_upload_at_selected_milestone_only() {
    for milestone in [Milestone::InventoryReady, Milestone::InspectionCompleted] {
        let dir = tempfile::tempdir().unwrap();
        let mut files = Files::default();
        let (hash, config) = identity("localhost", false);
        let (listener, at_socket) = socket();
        let server = thread::spawn(move || {
            probe(accept(&listener, &config));
            transfer(&listener, &config, Uuid::new_v4())
        });
        let mut v = start();
        order(&mut v, "1050");
        let probe = manual(&mut v, ADDRESS);
        check(&mut v, &probe, at_socket, &hash);
        send(&mut v, SendAction::Preview);
        send(&mut v, SendAction::Auto(milestone));
        let jobs = folder(&mut v, dir.path());
        assert!(work(&mut v, jobs, &mut files).is_empty());
        assert_eq!(v.session().unwrap().consent(), Some(milestone));
        let mut uploads = 0;
        for (at_event, event) in [
            (Milestone::InventoryReady, UiEvent::Tick(at(15000))),
            (
                Milestone::InspectionCompleted,
                UiEvent::Action(Action::Finish),
            ),
        ] {
            let jobs = reduce(&mut v, event);
            for job in work(&mut v, jobs, &mut files) {
                assert_eq!(at_event, milestone);
                assert_eq!(job.kind(), NetworkAction::Send);
                uploads += 1;
                let saved = v.saved().unwrap().clone();
                assert!(PendingSend::open(saved).is_ok());
                assert!(reduce(&mut v, job.execute()).is_empty());
            }
        }
        assert_eq!(uploads, 1);
        assert_eq!(v.session().unwrap().consent(), None);
        files.finish().unwrap();
        let (reply, bytes) = server.join().unwrap();
        assert_eq!(reply.report.target_order, Order::Number("1050".into()));
        let report = pcd::report::decode(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(report.revision, reply.report.key.revision);
        assert_eq!(report.collection.auto_at_ms, Some(15000));
    }
}

fn authorize(v: &mut ViewState) {
    let (hash, config) = identity("localhost", false);
    let (listener, endpoint) = socket();
    let task = manual(v, ADDRESS);
    let server = thread::spawn(move || probe(accept(&listener, &config)));
    check(v, &task, endpoint, &hash);
    server.join().unwrap();
}

#[test]
fn no_upload_after_binding_change_or_unconfirmed_certificate() {
    for change in 0..6 {
        let dir = tempfile::tempdir().unwrap();
        let mut v = start();
        order(&mut v, "1050");
        let probe = if change < 4 {
            authorize(&mut v);
            None
        } else {
            Some(manual(&mut v, ADDRESS))
        };
        send(&mut v, SendAction::Preview);
        send(&mut v, SendAction::Auto(Milestone::InventoryReady));
        let jobs = folder(&mut v, dir.path());
        let mut files = Files::default();
        assert!(work(&mut v, jobs, &mut files).is_empty());
        let mut effects = vec![];
        if change == 3 {
            effects.extend(reduce(&mut v, UiEvent::Tick(at(15000))));
        }
        match change {
            0 | 3 => {
                send(&mut v, SendAction::Order);
                v.input = "1051".into();
                effects.extend(act(&mut v, Action::Apply));
            }
            1 => {
                send(&mut v, SendAction::Order);
                act(&mut v, Action::Stage(Stage::After));
                effects.extend(act(&mut v, Action::Apply));
            }
            2 => {
                send(&mut v, SendAction::Address);
                v.input = "192.168.248.21:19095".into();
                let _ = act(&mut v, Action::Apply);
            }
            4 => {
                let token = probe.unwrap().token();
                assert!(
                    reduce(
                        &mut v,
                        UiEvent::Inspected(token, Err(DeliveryError::Offline))
                    )
                    .is_empty()
                );
            }
            _ => {
                let (hash, config) = identity("localhost", false);
                let (listener, endpoint) = socket();
                let server = thread::spawn(move || host::probe(accept(&listener, &config)));
                check(&mut v, &probe.unwrap(), endpoint, &hash);
                server.join().unwrap();
            }
        }
        if change != 3 {
            effects.extend(reduce(&mut v, UiEvent::Tick(at(15000))));
        }
        let jobs = work(&mut v, effects, &mut files);
        let uploads = jobs
            .iter()
            .filter(|j| j.kind() == NetworkAction::Send)
            .count();
        assert_eq!(uploads, 0, "{change}");
        if change >= 3 {
            let pending = PendingSend::open(v.saved().unwrap().clone()).unwrap();
            assert_eq!(pending.target.target_order, Order::Number("1050".into()));
        }
        files.finish().unwrap();
    }
}

#[test]
fn legacy_queue_requires_confirmation_and_lost_ack_is_not_success() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("клавиатура.mwdiag");
    fs::write(&path, ORIGINAL).unwrap();
    let item = delivery::prepare(
        SavedRevision::open(&path).unwrap(),
        Destination {
            workshop: Workshop::manual(ADDRESS).unwrap(),
            target_order: Order::Number("1050".into()),
        },
    )
    .unwrap();
    let v1 = fs::read(delivery::queue::record_path(&item.snapshot).unwrap()).unwrap();
    let mut v = view(&path);
    let jobs = send(&mut v, SendAction::Queue);
    assert!(finish(&mut v, jobs).is_empty());
    assert!(send(&mut v, SendAction::Confirm).is_empty());
    assert!(send(&mut v, SendAction::RefreshStatus).is_empty());
    let jobs = send(&mut v, SendAction::Retry);
    let uploads = finish(&mut v, jobs)
        .into_iter()
        .filter(|j| j.kind() == NetworkAction::Send)
        .count();
    assert_eq!(uploads, 0);
    let (listener, endpoint) = socket();
    let (_, config) = identity("localhost", false);
    let server = thread::spawn(move || {
        probe(accept(&listener, &config));
        let grant = offer(accept(&listener, &config));
        let bytes = read(&mut accept(&listener, &config), UPLOAD, Some(grant));
        assert_eq!(unpack(&bytes).unwrap().1, ORIGINAL);
        let _ = transfer(&listener, &config, Uuid::new_v4());
    });
    let jobs = send(&mut v, SendAction::Verify);
    let check = finish(&mut v, jobs).pop().unwrap();
    reduce(&mut v, inspected(&check, endpoint));
    assert!(send(&mut v, SendAction::Confirm).is_empty());
    for expected in ["Доставка не подтверждена", "Доставлен, ждёт проверки"]
    {
        let jobs = send(&mut v, SendAction::Retry);
        let mut jobs = finish(&mut v, jobs);
        assert_eq!(jobs.len(), 1);
        let task = jobs.pop().unwrap();
        assert_eq!(task.kind(), NetworkAction::Send);
        assert!(send(&mut v, SendAction::Retry).is_empty());
        reduce(&mut v, task.execute());
        let text = compose(&v, 760, 360).text();
        assert!(text.contains(expected), "{text}");
    }
    assert_eq!(
        fs::read(delivery::queue::record_path(&item.snapshot).unwrap()).unwrap(),
        v1
    );
    server.join().unwrap();
}

#[test]
fn new_address_ignores_old_probe_and_storage_failure_blocks_upload() {
    let mut v = start();
    let first = manual(&mut v, ADDRESS);
    let second = manual(&mut v, "192.168.248.21:19095");
    let (hash, config) = identity("localhost", false);
    let (listener, endpoint) = socket();
    let server = thread::spawn(move || probe(accept(&listener, &config)));
    assert!(reduce(&mut v, inspected(&first, endpoint)).is_empty());
    server.join().unwrap();
    assert!(
        reduce(
            &mut v,
            UiEvent::Inspected(second.token(), Err(DeliveryError::Offline))
        )
        .is_empty()
    );
    assert!(!compose(&v, 760, 360).text().contains(&hash[..32]));
    order(&mut v, "1050");
    authorize(&mut v);
    let dir = tempfile::tempdir().unwrap();
    send(&mut v, SendAction::Preview);
    send(&mut v, SendAction::Now);
    let path = dir.path().join("папка");
    fs::create_dir(&path).unwrap();
    let jobs = folder(&mut v, &path);
    fs::remove_dir(&path).unwrap();
    fs::write(&path, b"file").unwrap();
    assert!(finish(&mut v, jobs).is_empty());
    assert!(v.saved().is_none());
    assert!(v.error.is_some());
}

#[test]
fn revoked_while_an_upload_is_waiting_never_starts_an_offer() {
    let dir = tempfile::tempdir().unwrap();
    let mut v = start();
    order(&mut v, "1050");
    let (listener, endpoint) = socket();
    let (hash, config) = identity("localhost", false);
    let server = thread::spawn(move || {
        probe(accept(&listener, &config));
        listener
    });
    let task = manual(&mut v, ADDRESS);
    check(&mut v, &task, endpoint, &hash);
    let listener = server.join().unwrap();
    send(&mut v, SendAction::Preview);
    send(&mut v, SendAction::Now);
    let jobs = folder(&mut v, dir.path());
    let upload = finish(&mut v, jobs).pop().unwrap();
    assert_eq!(upload.kind(), NetworkAction::Send);
    order(&mut v, "1051");
    assert!(reduce(&mut v, upload.execute()).is_empty());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert!(!compose(&v, 760, 360).text().contains("Доставлен"));
}

#[test]
fn no_receipt_from_a_changed_reference_or_foreign_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("клавиатура.mwdiag");
    fs::write(&path, ORIGINAL).unwrap();
    let item = delivery::prepare(
        SavedRevision::open(&path).unwrap(),
        Destination {
            workshop: Workshop::manual(ADDRESS).unwrap(),
            target_order: Order::Number("1050".into()),
        },
    )
    .unwrap();
    let mut receipt = delivery::Receipt {
        id: Uuid::new_v4(),
        key: item.snapshot.key,
        sha256: item.snapshot.sha256,
        address: item.target.workshop.address,
        target_order: Order::Number("1051".into()),
        stage: item.stage,
        status: ReceiptStatus::Accepted,
    };
    assert!(item.save_reference(&receipt).is_err());
    receipt.target_order = item.target.target_order.clone();
    item.save_reference(&receipt).unwrap();
    item.save_reference(&receipt).unwrap();
    assert_eq!(item.reference().unwrap(), Some(receipt.id));
    let name = dir.path().join(format!(
        ".mwdiag-{}-r{}.receipt.json",
        receipt.key.report_id, receipt.key.revision
    ));
    let data = fs::read_to_string(&name).unwrap();
    let fields = serde_json::from_str::<serde_json::Value>(&data).unwrap();
    assert_eq!(fields.as_object().unwrap().len(), 2);
    assert_eq!(fields["id"], receipt.id.to_string());
    assert!(fields["checksum"].is_string());
    fs::write(
        &name,
        data.replace(&receipt.id.to_string(), &Uuid::new_v4().to_string()),
    )
    .unwrap();
    assert!(item.reference().is_err());
    assert!(item.save_reference(&receipt).is_err());
    assert_eq!(item.read_verified().unwrap(), ORIGINAL);
}

#[test]
fn address_form_explains_the_certificate_probe() {
    let mut v = start();
    send(&mut v, SendAction::Address);
    let text = compose(&v, 760, 360).text();
    assert!(
        text.contains("сертификат") && text.contains("отчёт"),
        "{text}"
    );
    assert!(!text.contains("только для локальной очереди"));
}

#[test]
fn after_an_expired_reference_only_an_explicit_retry_can_send() {
    expired_reference(false);
    expired_reference(true);
}

fn expired_reference(verified_this_session: bool) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("клавиатура.mwdiag");
    fs::write(&path, ORIGINAL).unwrap();
    let item = delivery::prepare(
        SavedRevision::open(&path).unwrap(),
        Destination {
            workshop: Workshop::manual(ADDRESS).unwrap(),
            target_order: Order::Number("1050".into()),
        },
    )
    .unwrap();
    let old = delivery::Receipt {
        id: Uuid::new_v4(),
        key: item.snapshot.key,
        sha256: item.snapshot.sha256,
        address: item.target.workshop.address,
        target_order: item.target.target_order.clone(),
        stage: item.stage,
        status: ReceiptStatus::PendingReview,
    };
    if !verified_this_session {
        item.save_reference(&old).unwrap();
    }
    let mut v = view(&path);
    let jobs = send(&mut v, SendAction::Queue);
    assert!(finish(&mut v, jobs).is_empty());
    let (listener, endpoint) = socket();
    let (_, config) = identity("localhost", false);
    let server = thread::spawn(move || {
        probe(accept(&listener, &config));
        if verified_this_session {
            let _ = transfer(&listener, &config, old.id);
        }
        let mut channel = accept(&listener, &config);
        read(&mut channel, STATUS, None);
        reply(
            &mut channel,
            404,
            &Failure {
                error: Rejection::Unknown,
            },
        );
        listener
    });
    let jobs = send(&mut v, SendAction::Verify);
    let job = finish(&mut v, jobs).pop().unwrap();
    reduce(&mut v, inspected(&job, endpoint));
    assert!(send(&mut v, SendAction::Confirm).is_empty());
    if verified_this_session {
        let jobs = send(&mut v, SendAction::Retry);
        let job = finish(&mut v, jobs).pop().unwrap();
        assert!(reduce(&mut v, job.execute()).is_empty());
        assert!(
            compose(&v, 760, 360)
                .text()
                .contains("Доставлен, ждёт проверки")
        );
    }
    let jobs = send(&mut v, SendAction::RefreshStatus);
    let job = finish(&mut v, jobs).pop().unwrap();
    assert_eq!(job.kind(), NetworkAction::Status);
    assert!(reduce(&mut v, job.execute()).is_empty());
    let listener = server.join().unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert!(
        compose(&v, 760, 360)
            .text()
            .contains("Квитанция не найдена")
    );
    let jobs = send(&mut v, SendAction::Retry);
    let jobs = finish(&mut v, jobs);
    assert!(matches!(jobs.as_slice(), [job] if job.kind() == NetworkAction::Send));
}

#[test]
fn certificate_change_clears_future_auto_delivery_but_retains_local_queue() {
    let dir = tempfile::tempdir().unwrap();
    let mut files = Files::default();
    let mut v = start();
    order(&mut v, "1050");
    let (listener, endpoint) = socket();
    let (hash, config) = identity("localhost", false);
    let (_, changed) = identity("localhost", false);
    let server = thread::spawn(move || {
        probe(accept(&listener, &config));
        probe(accept(&listener, &changed));
    });
    let job = manual(&mut v, ADDRESS);
    check(&mut v, &job, endpoint, &hash);
    send(&mut v, SendAction::Preview);
    send(&mut v, SendAction::Auto(Milestone::InspectionCompleted));
    let jobs = folder(&mut v, dir.path());
    assert!(work(&mut v, jobs, &mut files).is_empty());
    send(&mut v, SendAction::Preview);
    let jobs = send(&mut v, SendAction::Now);
    let job = work(&mut v, jobs, &mut files).pop().unwrap();
    assert!(reduce(&mut v, job.execute()).is_empty());
    assert!(v.session().unwrap().consent().is_none());
    let saved = v.saved().unwrap();
    assert!(PendingSend::open(saved.clone()).is_ok());
    let text = compose(&v, 760, 360).text();
    assert!(
        !text.contains("Код сверен") && !text.contains("Доставлен"),
        "{text}"
    );
    let jobs = act(&mut v, Action::Finish);
    assert!(work(&mut v, jobs, &mut files).is_empty());
    server.join().unwrap();
    files.finish().unwrap();
}
