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
        let ticket = core.label_pair_ticket(&a, id.clone()).await.unwrap();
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
            },
        )
        .await
        .unwrap();
    let id = VersionedId {
        id: printer.id,
        version: printer.version,
    };
    assert!(api.pairing(operator, &id, true).await.is_err());
    assert!(api.pairing(manager, &id, false).await.is_err());
    let ticket = api.pairing(manager, &id, true).await.unwrap();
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
