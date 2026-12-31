#![allow(clippy::unwrap_used, clippy::expect_used)]
use super::{
    transport::{Target, identity, validate},
    worker::{sheets, transmit},
    *,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use mw_core::labels::{LabelClaim, LabelOutcome, LabelWork};
use mw_domain::labels::LabelProfile;
use mw_thermal::{
    Bitmap,
    device::{Configuration, Device, Transport},
};
use std::time::Duration;

#[derive(Default)]
struct Fake {
    jobs: Vec<Vec<u8>>,
    reply: Vec<u8>,
    released: bool,
}
impl Transport for &mut Fake {
    fn write(&mut self, data: &[u8]) -> mw_thermal::Result<()> {
        if data.starts_with(b"^Q") {
            self.jobs.push(data.to_vec());
            return Err("Связь пропала во время записи".into());
        }
        if data == b"~S,STATUS\r\n" {
            self.reply = b"00,00000\r\n".to_vec();
        }
        if data == b"^XSET,IMMEDIATE,0\r\n" {
            self.released = true;
        }
        Ok(())
    }
    fn read(&mut self, _: Duration, _: Duration) -> mw_thermal::Result<Vec<u8>> {
        Ok(std::mem::take(&mut self.reply))
    }
    fn pause(&self, _: Duration) {}
}

fn sample() -> LabelWork {
    let mut page = vec![0; 11264];
    page[0] = 0x80;
    LabelWork {
        claim: LabelClaim {
            job_id: 9,
            nonce: "sample".into(),
        },
        profile: LabelProfile::small(),
        pages: vec![STANDARD.encode(page)],
        copies: 2,
        probe: false,
    }
}

#[test]
fn thermal_one_write_on_disconnect() {
    let mut fake = Fake::default();
    let work = sample();
    let pages = sheets(&work).unwrap();
    let mut device = Device::connect(&mut fake).unwrap();
    assert_eq!(transmit(&mut device, &work, &pages), LabelOutcome::Unknown);
    drop(device);
    assert!(fake.released);
    assert_eq!(fake.jobs.len(), 1);
    assert!(fake.jobs[0].windows(4).any(|b| b == b"^P2\r"));
    assert!(Bitmap::from_bytes(&work.profile, vec![]).is_err());
}

#[test]
fn thermal_rejects_paths_and_replaced_devices() {
    for raw in [
        r#"{"kind":"usblp","path":"/tmp/not-a-printer"}"#,
        r#"{"kind":"usb","id":"bad","args":"anything"}"#,
        r#"{"kind":"tcp","ip":"localhost","port":9100}"#,
    ] {
        assert!(serde_json::from_str::<Target>(raw).is_err());
    }
    assert!(
        validate(&Target::Tcp {
            ip: "127.0.0.1".parse().unwrap(),
            port: 9100
        })
        .is_err()
    );
    assert!(
        validate(&Target::Tcp {
            ip: "192.168.1.12".parse().unwrap(),
            port: 9100
        })
        .is_ok()
    );
    let expected = Configuration::parse("GE330 V1\nUSB S/N: A001");
    let id = identity(&expected, None).unwrap();
    for wrong in [
        "GE330 V1\nUSB S/N: A002",
        "GE330 V1",
        "GE300 V1\nUSB S/N: A001",
    ] {
        assert!(identity(&Configuration::parse(wrong), Some(&id)).is_err());
    }
    assert!(identity(&expected, Some(&id)).is_ok());
}

#[test]
fn thermal_rejects_the_entire_batch_before_any_write() {
    let mut r = sample();
    r.pages.push(STANDARD.encode([1, 2, 3]));
    assert!(sheets(&r).is_err());
    r.pages.pop();
    r.copies = 1000;
    assert!(sheets(&r).is_err());
}

#[tokio::test]
async fn thermal_shared_emulator_runs_the_real_api_and_stops_after_revocation() {
    use mw_core::{Actor, Core, SystemClock, VersionedId, labels::*};
    use mw_domain::labels::LabelSpec;
    use serde_json::json;
    for (_, db) in mw_db::testing::all_backends().await {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(SystemClock), "UTC")
            .await
            .unwrap()
            .with_attachments_dir(dir.path().to_path_buf());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        // На границе HTTP меняем состояние уже после reserve и до start.
        enum Change {
            Cancel(i64),
            Edit(VersionedId),
        }
        let change = Arc::new(std::sync::Mutex::new(None));
        let on_start = change.clone();
        let server_core = core.clone();
        let app = mw_api::router(core.clone(), mw_api::ApiConfig::for_listen_addr(addr)).layer(
            axum::middleware::from_fn(
                move |req: axum::extract::Request, next: axum::middleware::Next| {
                    let c = server_core.clone();
                    let action = req
                        .uri()
                        .path()
                        .ends_with("/executor/start")
                        .then(|| crate::locked(&on_start).take())
                        .flatten();
                    async move {
                        let author = Actor::unrestricted("Без входа");
                        match action {
                            Some(Change::Cancel(id)) => {
                                c.cancel_label_job(&author, id, "").await.unwrap();
                            }
                            Some(Change::Edit(order)) => {
                                c.update_order(
                                    &author,
                                    order.id,
                                    order.version,
                                    mw_core::OrderPatch {
                                        model: Some("Плата B".into()),
                                        ..Default::default()
                                    },
                                )
                                .await
                                .unwrap();
                            }
                            None => {}
                        }
                        next.run(req).await
                    }
                },
            ),
        );
        let serving = tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
            .unwrap()
        });
        let a = Actor::unrestricted("Без входа");
        core.enable_labels(&a, true).await.unwrap();
        let p = core
            .save_label_printer(
                &a,
                LabelPrinterEdit {
                    id: None,
                    version: 0,
                    name: "Тест".into(),
                    station: "Стол".into(),
                    profile: LabelProfile::large(),
                    shared: true,
                    emulator: true,
                    system: false,
                },
            )
            .await
            .unwrap();
        let id = VersionedId {
            id: p.id,
            version: p.version,
        };
        let api = http::Local::new(&format!("http://{addr}/")).unwrap();
        let target = Target::Emulator;
        let secret = http::random_secret().unwrap();
        let ticket = core.label_pair_ticket(&a, id.clone(), false).await.unwrap();
        api.pair(&secret, &ticket, &http::random_secret().unwrap())
            .await
            .unwrap();
        let worker = worker::Worker::new(
            api,
            dir.path(),
            worker::Binding {
                printer: p.id,
                secret,
                target,
                identity: format!("emulator-{}", p.id),
            },
        );
        worker.tick().await.unwrap();
        let mut r = LabelRequest {
            printer: Some(id.clone()),
            profile: p.profile.clone(),
            copies: 2,
            source: LabelSource::Form {
                spec: LabelSpec::new("serial", json!({"start":1,"count":3})),
            },
        };
        for (index, expected) in [(0, (1, 6)), (1, (4, 9))] {
            let page = core.preview_label(&a, r.clone()).await.unwrap();
            let proof = if index == 1 {
                let nonce = core
                    .label_challenge(
                        &a,
                        p.id,
                        LabelPurpose::Print {
                            token: page.token.clone(),
                        },
                    )
                    .await
                    .unwrap();
                Some(worker.prove(&nonce).await.unwrap())
            } else {
                None
            };
            core.submit_label(
                &a,
                LabelSubmission {
                    token: page.token,
                    request_key: format!("job-{index}"),
                    proof,
                },
            )
            .await
            .unwrap();
            worker.tick().await.unwrap();
            assert_eq!(core.label_history(&a).await.unwrap()[0].status, "complete");
            assert_eq!(worker.emulated_counts(), Some(expected));
            r.source = LabelSource::Form {
                spec: LabelSpec::new("probe", json!({"count":3})),
            };
            r.copies = 1;
        }
        let order = core
            .create_order(
                &a,
                mw_core::NewOrder {
                    client: mw_core::ClientRef::New(mw_core::NewClient {
                        full_name: "Учебная мастерская".into(),
                        phones: vec![mw_core::ClientPhone {
                            phone: "79001111111".into(),
                            ..Default::default()
                        }],
                        ..Default::default()
                    }),
                    device_type: "Блок".into(),
                    brand: "Тест".into(),
                    model: "Плата A".into(),
                    malfunction: "Не включается".into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let mut results = Vec::new();
        for i in 0..2 {
            let mut ids = vec![];
            for j in 0..2 {
                r.source = if j == 0 {
                    LabelSource::Orders {
                        order_ids: vec![order.id],
                        pages: String::new(),
                        portrait: false,
                    }
                } else {
                    LabelSource::Form {
                        spec: LabelSpec::new("text", json!({"text":"Следующее задание"})),
                    }
                };
                let page = core.preview_label(&a, r.clone()).await.unwrap();
                let job = core
                    .submit_label(
                        &a,
                        LabelSubmission {
                            token: page.token,
                            request_key: format!("queued-{i}-{j}"),
                            proof: None,
                        },
                    )
                    .await
                    .unwrap();
                ids.push(job.id);
            }
            *crate::locked(&change) = Some(if i == 0 {
                Change::Cancel(ids[0])
            } else {
                Change::Edit(VersionedId {
                    id: order.id,
                    version: order.version,
                })
            });
            results.push(worker.tick().await);
            assert_eq!(worker.emulated_counts(), Some((4 + i, 9 + i)));
            let q = core.label_queue(&a, p.id).await.unwrap();
            assert_eq!(q.len(), 1);
            assert_eq!(q[0].id, ids[1]);
            worker.tick().await.unwrap();
            assert_eq!(worker.emulated_counts(), Some((5 + i, 10 + i)));
            assert!(core.label_queue(&a, p.id).await.unwrap().is_empty());
        }
        // Ошибки tick выключают всё рабочее место в run, отказ от одной этикетки локален.
        assert_eq!(results, vec![Ok(()), Ok(())]);
        let roll = LabelProfile::small();
        let ticket = core
            .label_service_ticket(
                &a,
                LabelServiceRequest {
                    printer: id,
                    action: LabelService::Apply {
                        profile: roll.clone(),
                        sense: true,
                    },
                },
            )
            .await
            .unwrap();
        let report = worker.service(&ticket).await.unwrap();
        assert_eq!(report.printer.profile, roll);
        assert!(!report.printer.pending);
        let changed = VersionedId {
            id: p.id,
            version: report.printer.version,
        };
        core.revoke_label_executor(&a, changed).await.unwrap();
        assert!(worker.tick().await.is_err());
        assert!(
            tokio::time::timeout(Duration::from_secs(5), worker.run())
                .await
                .unwrap()
        );
        worker.close().await;
        assert!(worker.emulated_counts().is_none());
        serving.abort();
    }
}
#[test]
fn thermal_registry_is_workshop_scoped_and_has_no_plaintext_secrets() {
    use keyring::{Entry, mock::MockCredential};
    let root = tempfile::tempdir().unwrap();
    let first = registry::Vault::new(root.path(), Some([1; 16]));
    let second = registry::Vault::new(root.path(), Some([2; 16]));
    let local = registry::Vault::new(root.path(), None);
    assert_ne!(first.account(1), second.account(1));
    assert_ne!(first.account(1), local.account(1));
    assert_ne!(first.account(1), first.account(2));
    let entry = Entry::new_with_credential(Box::new(MockCredential::default()));
    let binding = worker::Binding {
        printer: 1,
        target: Target::Emulator,
        identity: "emulator-1".into(),
        secret: http::random_secret().unwrap(),
    };
    first.store(&entry, &binding).unwrap();
    assert_eq!(first.list().unwrap(), [1]);
    assert!(second.list().unwrap().is_empty());
    assert!(std::fs::read(first.marker(1)).unwrap().is_empty());
    let restored = first.read(&entry, 1).unwrap();
    assert!(restored.secret == binding.secret);
    assert!(first.read(&entry, 2).is_err());
    first.remove(&entry, 1).unwrap();
    assert!(first.list().unwrap().is_empty());
    assert!(entry.get_secret().is_err());
}

#[test]
fn thermal_http_uses_only_the_selected_loopback_service() {
    for address in [
        "http://127.0.0.1:3333@printer.test/",
        "https://example.org/",
        "http://127.0.0.1:4000/api/",
        "http://127.0.0.1:8080/?data=forged",
    ] {
        assert!(http::Local::new(address).is_err());
    }
}

/// Проверяет весь путь до рабочего места по штатному адресу реле. Доступ к портам
/// требует действующего сеанса, а получение заданий имеет свою привязку.
pub(crate) async fn check_remote_worker(
    core: &mw_core::Core,
    dir: &std::path::Path,
    url: &str,
    manager: &str,
    operator: &str,
) {
    use mw_core::{VersionedId, labels::*};
    use mw_domain::labels::LabelSpec;
    let api = http::Local::new(url).unwrap();
    let owner = core.authenticate(manager).await.unwrap();
    let employee = core.authenticate(operator).await.unwrap();
    api.management(manager).await.unwrap();
    assert_eq!(
        api.management(operator).await.unwrap_err(),
        "Требуется право управления этикетками"
    );
    let station = Registry::start(url, dir, None);
    assert!(station.queues(operator).await.is_err());
    assert!(station.queues(manager).await.unwrap().is_empty());
    station.shutdown().await;
    core.enable_labels(&owner, false).await.unwrap();
    assert_eq!(
        api.management(manager).await.unwrap_err(),
        "Раздел «Этикетки» выключен"
    );
    core.enable_labels(&owner, true).await.unwrap();
    let printer = core
        .save_label_printer(
            &owner,
            LabelPrinterEdit {
                id: None,
                version: 0,
                name: "У входа".into(),
                station: "Мастерская".into(),
                profile: LabelProfile::small(),
                shared: true,
                emulator: true,
                system: false,
            },
        )
        .await
        .unwrap();
    let id = VersionedId {
        id: printer.id,
        version: printer.version,
    };
    assert!(api.pairing(operator, &id, &Target::Emulator).await.is_err());
    assert!(api.pairing(manager, &id, &queue("Офис")).await.is_err());
    let ticket = api.pairing(manager, &id, &Target::Emulator).await.unwrap();
    let secret = http::random_secret().unwrap();
    api.pair(&secret, &ticket, &http::random_secret().unwrap())
        .await
        .unwrap();
    core.logout(manager).await.unwrap();
    assert!(api.management(manager).await.is_err());
    let worker = worker::Worker::new(
        api,
        dir,
        worker::Binding {
            printer: id.id,
            identity: format!("emulator-{}", id.id),
            target: Target::Emulator,
            secret,
        },
    );
    worker.tick().await.unwrap();
    let request = LabelRequest {
        printer: Some(id),
        profile: printer.profile,
        copies: 1,
        source: LabelSource::Form {
            spec: LabelSpec::new("text", serde_json::json!({"text":"NE555P · DIP-8"})),
        },
    };
    let preview = core.preview_label(&employee, request).await.unwrap();
    let job = core
        .submit_label(
            &employee,
            LabelSubmission {
                token: preview.token,
                request_key: "workshop-relay".into(),
                proof: None,
            },
        )
        .await
        .unwrap();
    worker.tick().await.unwrap();
    let history = core.label_history(&employee).await.unwrap();
    assert_eq!(history[0].id, job.id);
    assert_eq!(history[0].status, "complete");
    assert_eq!(history[0].author_name, "operator");
    assert_eq!(worker.emulated_counts(), Some((1, 1)));
    worker.close().await;
}

#[test]
fn system_target_round_trips_the_exact_queue_name() {
    let target: Target =
        serde_json::from_str(r#"{"kind":"system","name":"Рулон B1 Pro"}"#).unwrap();
    assert_eq!(
        target,
        Target::System {
            name: "Рулон B1 Pro".into()
        }
    );
    assert_eq!(validate(&target), Ok(()));
    for name in ["", " ", "other\0queue", "name\nline"] {
        assert!(validate(&Target::System { name: name.into() }).is_err());
    }
}

#[test]
fn only_system_pair_requests_include_the_driver_flag_and_never_the_queue_name() {
    use serde_json::json;
    let id = VersionedId { id: 82, version: 7 };
    for (target, expected) in [
        (Target::Emulator, json!({"id":82, "version":7})),
        (
            Target::Usb { id: "a".repeat(64) },
            json!({"id":82, "version":7}),
        ),
        (
            queue("Локальное имя"),
            json!({"id":82, "version":7, "system":true}),
        ),
    ] {
        let body = http::pair_request(&id, &target).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            expected
        );
    }
}

#[derive(Default)]
struct FakeSpool {
    queues: std::sync::Mutex<Vec<crate::print::PrinterInfo>>,
    sent: std::sync::Mutex<Vec<(String, usize, u16)>>,
    lose_reply: std::sync::atomic::AtomicBool,
    remove_on_submit: std::sync::atomic::AtomicBool,
    wrong_media: std::sync::atomic::AtomicBool,
}

impl FakeSpool {
    fn set(&self, names: &[&str]) {
        *crate::locked(&self.queues) = names
            .iter()
            .enumerate()
            .map(|(i, &name)| crate::print::PrinterInfo {
                name: name.into(),
                is_default: i == 0,
            })
            .collect();
    }
}

impl system::Spool for FakeSpool {
    fn printers(&self) -> Result<Vec<crate::print::PrinterInfo>> {
        Ok(crate::locked(&self.queues).clone())
    }
    fn check_media(&self, name: &str, size: (f32, f32)) -> Result<()> {
        assert_eq!(name, "B1");
        assert_eq!(size, (58., 40.));
        if self.wrong_media.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("Установлен другой рулон".into());
        }
        Ok(())
    }

    fn submit(&self, name: &str, batch: &system::Batch<'_>) -> Result<()> {
        crate::locked(&self.sent).push((name.to_owned(), batch.pages().len(), batch.copies));
        if self
            .remove_on_submit
            .load(std::sync::atomic::Ordering::SeqCst)
        {
            self.set(&["Офис", "B1 2"]);
            return Err("Очередь пропала во время передачи".into());
        }
        if self.lose_reply.load(std::sync::atomic::Ordering::SeqCst) {
            Err("Нет подтверждения приёма".into())
        } else {
            Ok(())
        }
    }
}

fn queue(name: &str) -> Target {
    Target::System { name: name.into() }
}

#[test]
fn system_queue_is_bound_to_exact_name_and_station_even_after_restart() {
    use keyring::{Entry, mock::MockCredential};
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("first");
    let second = dir.path().join("second");
    let spool = Arc::new(FakeSpool::default());
    let open = |dir: &std::path::Path, target: &Target, expected: Option<&str>| {
        transport::Connected::open(dir, target, 1, expected, Default::default(), spool.clone())
    };
    let target = queue("Термо");
    spool.set(&["Офис", "Термо 2", "термо"]);
    assert!(open(&first, &target, None).is_err());
    spool.set(&["Офис", "Термо"]);
    let connected = open(&first, &target, None).unwrap();
    assert!(open(&first, &target, None).is_err());
    let other = open(&second, &target, None).unwrap();
    assert_ne!(connected.identity, other.identity);
    let binding = worker::Binding {
        printer: 1,
        target,
        identity: connected.identity.clone(),
        secret: http::random_secret().unwrap(),
    };
    drop(connected);
    let entry = Entry::new_with_credential(Box::new(MockCredential::default()));
    let vault = registry::Vault::new(dir.path(), None);
    vault.store(&entry, &binding).unwrap();
    let restored = vault.read(&entry, 1).unwrap();
    assert_eq!(restored.target, queue("Термо"));
    let expected = Some(restored.identity.as_str());
    assert!(open(&first, &queue("Офис"), expected).is_err());
    assert!(open(&first, &restored.target, expected).is_ok());
    spool.set(&["Офис", "Термо 2"]);
    assert!(open(&first, &restored.target, expected).is_err());
    assert!(crate::locked(&spool.sent).is_empty());
}

#[test]
fn physical_pixels_keep_shifts_and_refuse_black_dots_outside_the_roll() {
    for (dpi, width, height) in [(203, 41, 40), (300, 60, 59), (600, 120, 118)] {
        let profile = LabelProfile {
            dpi,
            width_mm: 5.1,
            height_mm: 5.,
            q_length: 5,
            x_shift: 9,
            y_shift: 2,
            ..LabelProfile::small()
        };
        let stride = (width + 9usize).div_ceil(8);
        let mut bits = vec![0; stride * (height - 1)];
        bits[2 * stride + 1] = 0x40;
        bits[2 * stride + (width - 1) / 8] = 0x80 >> ((width - 1) % 8);
        let frames = [Bitmap::from_bytes(&profile, bits.clone()).unwrap()];
        bits[2 * stride + width / 8] |= 0x80 >> (width % 8);
        let too_wide = [Bitmap::from_bytes(&profile, bits).unwrap()];
        assert!(system::Batch::new(&profile, &too_wide, 2).is_err());
        let batch = system::Batch::new(&profile, &frames, 2).unwrap();
        let page = batch.pages().next().unwrap();
        assert_eq!((page.width, page.height), (width, height));
        assert_eq!(batch.media, (5.1, 5.0));
        let line = width.div_ceil(8);
        assert_eq!(page.bits.len(), line * height);
        assert_eq!(page.bits[2 * line + 1], 0x40);
        assert_eq!(
            page.bits[3 * line - 1],
            match width {
                41 => 0x80,
                60 => 0x10,
                _ => 1,
            }
        );
        assert!(page.bits[(height - 1) * line..].iter().all(|&b| b == 0));
    }
}

#[tokio::test]
async fn system_worker_stops_at_missing_queue_and_never_retries_lost_reply() {
    use mw_core::{Actor, Core, SystemClock, labels::*};
    use mw_domain::labels::LabelSpec;
    use std::sync::atomic::{AtomicBool, Ordering};
    for (_, db) in mw_db::testing::all_backends().await {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(SystemClock), "UTC").await.unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let spool = Arc::new(FakeSpool::default());
        let driver = spool.clone();
        let remove = Arc::new(AtomicBool::new(false));
        let on_reserve = remove.clone();
        let remove_on_start = Arc::new(AtomicBool::new(false));
        let before_send = remove_on_start.clone();
        let reject_status = Arc::new(AtomicBool::new(false));
        let on_status = reject_status.clone();
        let starts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let on_start = starts.clone();
        let app = mw_api::router(core.clone(), mw_api::ApiConfig::for_listen_addr(addr)).layer(
            axum::middleware::from_fn(
                move |req: axum::extract::Request, next: axum::middleware::Next| {
                    if req.uri().path().ends_with("/executor/start") {
                        on_start.fetch_add(1, Ordering::SeqCst);
                        if before_send.swap(false, Ordering::SeqCst) {
                            driver.set(&["Офис", "B1 2"]);
                        }
                    }
                    if req.uri().path().ends_with("/executor/reserve")
                        && on_reserve.swap(false, Ordering::SeqCst)
                    {
                        driver.set(&["Офис", "B1 2"]);
                    }
                    let reject = req.uri().path().ends_with("/executor/heartbeat")
                        && on_status.swap(false, Ordering::SeqCst);
                    async move {
                        if reject {
                            return axum::response::Response::builder()
                                .status(503)
                                .body(axum::body::Body::empty())
                                .unwrap();
                        }
                        next.run(req).await
                    }
                },
            ),
        );
        let serving = tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
            .unwrap();
        });
        let actor = Actor::unrestricted("Без входа");
        core.enable_labels(&actor, true).await.unwrap();
        let printer = core
            .save_label_printer(
                &actor,
                LabelPrinterEdit {
                    id: None,
                    version: 0,
                    name: "Рулон".into(),
                    station: "Стол".into(),
                    profile: LabelProfile::large(),
                    shared: true,
                    emulator: false,
                    system: true,
                },
            )
            .await
            .unwrap();
        let mut id = VersionedId {
            id: printer.id,
            version: printer.version,
        };
        let api = http::Local::new(&format!("http://{addr}/")).unwrap();
        let target = queue("B1");
        assert!(api.pairing("", &id, &Target::Emulator).await.is_err());
        assert!(
            api.pairing("", &id, &Target::Usb { id: "a".repeat(64) })
                .await
                .is_err()
        );
        let ticket = api.pairing("", &id, &target).await.unwrap();
        let secret = http::random_secret().unwrap();
        spool.set(&["B1", "Офис"]);
        let identity = transport::Connected::open(
            dir.path(),
            &target,
            id.id,
            None,
            Default::default(),
            spool.clone(),
        )
        .unwrap()
        .identity;
        let paired = api
            .pair(&secret, &ticket, &transport::digest(&identity))
            .await
            .unwrap();
        assert_eq!(paired.version, id.version + 1);
        id.version = paired.version;

        let wrong = worker::Worker::new(
            api.clone(),
            dir.path(),
            worker::Binding {
                printer: id.id,
                target: Target::Emulator,
                identity: format!("emulator-{}", id.id),
                secret: secret.clone(),
            },
        );
        assert_eq!(wrong.tick().await, Err(http::REVOKED.into()));
        let worker = worker::Worker::using(
            api,
            dir.path(),
            worker::Binding {
                printer: id.id,
                target,
                identity,
                secret,
            },
            spool.clone(),
        );
        worker.tick().await.unwrap();
        let local = worker.local_queue().unwrap();
        assert_eq!(
            serde_json::to_value(local).unwrap(),
            serde_json::json!({"id": id.id, "name":"B1"})
        );
        assert!(wrong.local_queue().is_none());
        let profile = LabelProfile {
            dpi: 203,
            ..LabelProfile::large()
        };
        let service = core
            .label_service_ticket(
                &actor,
                LabelServiceRequest {
                    printer: id.clone(),
                    action: LabelService::Apply {
                        profile: profile.clone(),
                        sense: false,
                    },
                },
            )
            .await
            .unwrap();
        let report = worker.service(&service).await.unwrap();
        assert!(report.configuration.is_none());
        assert_eq!(report.printer.profile, profile);
        id.version = report.printer.version;
        let mut request = LabelRequest {
            printer: Some(id.clone()),
            profile,
            copies: 2,
            source: LabelSource::Form {
                spec: LabelSpec::new("serial", serde_json::json!({"start":1,"count":3})),
            },
        };
        let submit = async |request: LabelRequest, key: String| {
            let preview = core.preview_label(&actor, request).await.unwrap();
            core.submit_label(
                &actor,
                LabelSubmission {
                    token: preview.token,
                    request_key: key,
                    proof: None,
                },
            )
            .await
            .unwrap()
        };
        for (i, state) in ["cancelled", "spooled", "unknown"].into_iter().enumerate() {
            spool.set(&["Офис", "B1"]);
            worker.tick().await.unwrap();
            let job = submit(request.clone(), format!("system-{i}")).await;
            remove.store(i == 0, Ordering::SeqCst);
            spool.lose_reply.store(i == 2, Ordering::SeqCst);
            if i == 1 {
                spool.wrong_media.store(true, Ordering::SeqCst);
                worker.tick().await.unwrap();
                assert_eq!(starts.load(Ordering::SeqCst), 0);
                assert!(crate::locked(&spool.sent).is_empty());
                let queued = core.label_queue(&actor, id.id).await.unwrap();
                assert_eq!(queued[0].status, "blocked");
                assert!(
                    queued[0].reason.contains("рулон") || queued[0].reason.contains("размер"),
                    "{}",
                    queued[0].reason
                );
                spool.wrong_media.store(false, Ordering::SeqCst);
                worker.tick().await.unwrap();
                assert_eq!(starts.load(Ordering::SeqCst), 0);
                assert!(crate::locked(&spool.sent).is_empty());
                core.resume_label_job(&actor, job.id, None).await.unwrap();
            }
            worker.tick().await.unwrap();
            if i == 0 {
                // Очередь исчезла между резервом и отправкой. До следующего
                // опроса ОС может зарегистрировать то же имя для другого устройства.
                assert!(core.label_queue(&actor, id.id).await.unwrap().is_empty());
                let missing = core.label_printers(&actor).await.unwrap().remove(0);
                assert!(!missing.online);
                assert_eq!(missing.version, id.version + 1);
                request.printer = Some(VersionedId {
                    id: id.id,
                    version: missing.version,
                });
                spool.set(&["Офис", "B1"]);
            }
            worker.tick().await.unwrap();
            let history = core.label_history(&actor).await.unwrap();
            assert_eq!(history[0].id, job.id);
            assert_eq!(history[0].status, state);
            if i == 0 {
                let restored = core.label_printers(&actor).await.unwrap().remove(0);
                assert!(restored.online);
                assert_eq!(restored.version, id.version + 1);
                assert!(core.resume_label_job(&actor, job.id, None).await.is_err());
            }
            assert_eq!(starts.load(Ordering::SeqCst), i);
            assert_eq!(
                *crate::locked(&spool.sent),
                vec![(String::from("B1"), 3, 2); i]
            );
        }

        // Потеря ответа при доступной очереди ставит её на паузу без перепривязки.
        let inspect = async || {
            let ticket = core
                .label_challenge(&actor, id.id, LabelPurpose::Inspect)
                .await
                .unwrap();
            let proof = worker.prove(&ticket).await.unwrap();
            core.confirm_label_inspection(&actor, id.id, &proof)
                .await
                .unwrap()
        };
        let mut restored = inspect().await;
        assert_eq!(restored.version, id.version + 1);
        spool.lose_reply.store(false, Ordering::SeqCst);
        for service in [false, true] {
            // Даже при повторном выборе того же рулона или потере сообщения
            // о сбое не продолжаем печать на вернувшейся очереди молча.
            let current = VersionedId {
                id: id.id,
                version: restored.version,
            };
            request.printer = Some(current.clone());
            let job = submit(request.clone(), format!("missing-{service}")).await;
            let previous = crate::locked(&spool.sent).len();
            spool.set(&["Офис"]);
            if service {
                let ticket = core
                    .label_service_ticket(
                        &actor,
                        LabelServiceRequest {
                            printer: current,
                            action: LabelService::Apply {
                                profile: request.profile.clone(),
                                sense: false,
                            },
                        },
                    )
                    .await
                    .unwrap();
                assert!(worker.service(&ticket).await.is_err());
            } else {
                reject_status.store(true, Ordering::SeqCst);
                assert!(worker.tick().await.is_err());
            }
            spool.set(&["Офис", "B1"]);
            worker.tick().await.unwrap();
            worker.tick().await.unwrap();
            assert_eq!(crate::locked(&spool.sent).len(), previous);
            let history = core.label_history(&actor).await.unwrap();
            assert_eq!(history[0].id, job.id);
            assert_eq!(history[0].status, "cancelled");
            let printer = core.label_printers(&actor).await.unwrap().remove(0);
            assert!(printer.online && !printer.paused);
            assert_eq!(printer.version, restored.version + 1);
            restored = printer;
        }
        for during_submit in [false, true] {
            // После разрешения на отправку очередь исчезла. К следующему
            // опросу то же имя может быть уже у другого принтера.
            request.printer = Some(VersionedId {
                id: id.id,
                version: restored.version,
            });
            let first = submit(request.clone(), format!("first-{during_submit}")).await;
            let next = submit(request.clone(), format!("next-{during_submit}")).await;
            let previous = crate::locked(&spool.sent).len();
            remove_on_start.store(!during_submit, Ordering::SeqCst);
            spool
                .remove_on_submit
                .store(during_submit, Ordering::SeqCst);
            worker.tick().await.unwrap();
            let missing = core.label_printers(&actor).await.unwrap().remove(0);
            assert!(!missing.online && missing.paused);
            assert_eq!(missing.version, restored.version + 1);
            assert!(core.label_queue(&actor, id.id).await.unwrap().is_empty());
            let history = core.label_history(&actor).await.unwrap();
            assert_eq!(history[0].id, next.id);
            assert_eq!(history[0].status, "cancelled");
            assert_eq!(history[1].id, first.id);
            assert_eq!(history[1].status, "unknown");
            spool.set(&["Офис", "B1"]);
            spool.remove_on_submit.store(false, Ordering::SeqCst);
            worker.tick().await.unwrap();
            restored = inspect().await;
            worker.tick().await.unwrap();
            assert_eq!(
                crate::locked(&spool.sent).len(),
                previous + usize::from(during_submit)
            );
            assert_eq!(restored.version, missing.version);
        }
        worker.close().await;
        serving.abort();
    }
}
