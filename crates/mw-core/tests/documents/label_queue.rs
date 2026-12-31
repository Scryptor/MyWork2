#![allow(clippy::unwrap_used)]
use crate::{
    common::*,
    labels::{png, printer, template},
};
use chrono::Duration;
use mw_core::{
    Actor, Core, CoreError, NewStockItem, NewStockRack, StockItemPatch, VersionedId, labels::*,
};
use mw_db::entity::{label_job, role};
use mw_domain::{
    labels::LabelSpec,
    money::Money,
    permission::{Permission, PermissionSet},
};
use sea_orm::{ActiveModelTrait, EntityTrait, PaginatorTrait, Set};
use serde_json::json;

fn random_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
fn secret() -> String {
    format!("{}{}", random_id(), random_id())
}

async fn paired(c: &Core, a: &Actor, shared: bool) -> (LabelPrinter, String) {
    c.enable_labels(a, true).await.unwrap();
    let mut e = printer(true);
    e.shared = shared;
    pair_configured(c, a, e).await
}

async fn pair_configured(c: &Core, a: &Actor, e: LabelPrinterEdit) -> (LabelPrinter, String) {
    let p = c.save_label_printer(a, e).await.unwrap();
    let ticket = c
        .label_pair_ticket(
            a,
            VersionedId {
                id: p.id,
                version: p.version,
            },
            p.system,
        )
        .await
        .unwrap();
    let key = secret();
    let attached = c
        .pair_label_executor(&ticket, &secret(), &key)
        .await
        .unwrap();
    if p.system {
        assert_eq!(attached.version, p.version + 1);
    }
    assert!(
        c.pair_label_executor(&ticket, &secret(), &key)
            .await
            .is_err()
    );
    c.label_heartbeat(&key, LabelDeviceState::Ready)
        .await
        .unwrap();
    let p = c
        .label_printers(a)
        .await
        .unwrap()
        .into_iter()
        .find(|v| v.id == p.id)
        .unwrap();
    assert!(p.paired && p.online);
    (p, key)
}

fn request(p: &LabelPrinter) -> LabelRequest {
    LabelRequest {
        printer: Some(VersionedId {
            id: p.id,
            version: p.version,
        }),
        profile: p.profile.clone(),
        copies: 2,
        source: LabelSource::Form {
            spec: LabelSpec::new("serial", json!({"start":42,"count":2})),
        },
    }
}
fn submission(preview: &LabelPreview) -> LabelSubmission {
    LabelSubmission {
        request_key: random_id(),
        token: preview.token.clone(),
        proof: None,
    }
}

#[tokio::test]
async fn label_system_printer_uses_its_own_queue_and_never_claims_physical_completion() {
    for t in cores().await {
        let c = t.core;
        let a = admin();
        let mut edit = printer(false);
        edit.system = true;
        edit.shared = true;
        edit.profile.dpi = 203;
        let (p, key) = pair_configured(&c, &a, edit).await;
        assert!(!p.pending);
        assert_eq!(p.profile.dpi, 203);
        let id = VersionedId {
            id: p.id,
            version: p.version,
        };
        let service = |action| LabelServiceRequest {
            printer: id.clone(),
            action,
        };
        let mut roll = p.profile.clone();
        roll.dpi = 600;
        for action in [
            LabelService::Read,
            LabelService::Feed,
            LabelService::Setting {
                key: Setting::Darkness,
                value: 8,
            },
            LabelService::Apply {
                profile: roll.clone(),
                sense: true,
            },
        ] {
            assert!(matches!(
                c.label_service_ticket(&a, service(action)).await,
                Err(CoreError::InUse(reason)) if reason.contains("драйвер")
            ));
        }
        assert_eq!(c.label_printers(&a).await.unwrap()[0].profile, p.profile);
        let update = service(LabelService::Apply {
            profile: roll.clone(),
            sense: false,
        });
        let ticket = c.label_service_ticket(&a, update).await.unwrap();
        let work = c.begin_label_service(&key, &ticket).await.unwrap();
        assert!(!work.sense && !work.configure);
        let p = c
            .finish_label_service(&key, &work.nonce, true)
            .await
            .unwrap();
        assert_eq!(p.profile, roll);
        let v = c.preview_label(&a, request(&p)).await.unwrap();
        let input = submission(&v);
        let job = c.submit_label(&a, input.clone()).await.unwrap();
        // Подтверждение уже применённого рулона не должно сбрасывать очередь.
        let unchanged = LabelServiceRequest {
            printer: VersionedId {
                id: p.id,
                version: p.version,
            },
            action: LabelService::Apply {
                profile: p.profile.clone(),
                sense: false,
            },
        };
        let ticket = c.label_service_ticket(&a, unchanged).await.unwrap();
        let update = c.begin_label_service(&key, &ticket).await.unwrap();
        let same = c
            .finish_label_service(&key, &update.nonce, true)
            .await
            .unwrap();
        assert_eq!(same.version, p.version);
        let (_, other) = paired(&c, &a, true).await;
        assert!(c.reserve_label_job(&other).await.unwrap().is_none());
        let work = c.reserve_label_job(&key).await.unwrap().unwrap();
        c.start_label_job(&key, &work.claim).await.unwrap();
        let done = c
            .finish_label_job(&key, &work.claim, LabelOutcome::Complete)
            .await
            .unwrap();
        assert_eq!(done.id, job.id);
        assert_eq!(done.status, "spooled");
        assert!(done.reason.contains("очередь печати"));
        assert_eq!(
            done.printer_name,
            format!("Драйвер №{} · Приёмка · Стойка", p.id)
        );
        assert_eq!(c.submit_label(&a, input).await.unwrap().status, "spooled");
        assert!(c.reserve_label_job(&key).await.unwrap().is_none());

        let next = c.preview_label(&a, request(&p)).await.unwrap();
        let queued = c.submit_label(&a, submission(&next)).await.unwrap();
        let ready_to_send = c.preview_label(&a, request(&p)).await.unwrap();
        let missing = c
            .label_heartbeat(&key, LabelDeviceState::Error)
            .await
            .unwrap();
        assert!(!missing.online && missing.status.contains("очередь"));
        assert!(matches!(
            c.submit_label(&a, submission(&ready_to_send)).await,
            Err(CoreError::InUse(reason)) if reason == missing.status
        ));
        let returned = c
            .label_heartbeat(&key, LabelDeviceState::Ready)
            .await
            .unwrap();
        assert_eq!(returned.version, p.version + 1);
        assert!(matches!(
            c.submit_label(&a, submission(&ready_to_send)).await,
            Err(CoreError::InUse(reason)) if reason.contains("предпросмотр")
        ));
        assert!(c.reserve_label_job(&key).await.unwrap().is_none());
        assert!(c.reserve_label_job(&other).await.unwrap().is_none());
        let history = c.label_history(&a).await.unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].id, queued.id);
        assert_eq!(history[0].status, "cancelled");
    }
}

#[tokio::test]
async fn system_printer_blocks_shifted_ink_outside_the_driver_page() {
    for t in cores().await {
        let c = t.core;
        let a = admin();
        let mut edit = printer(false);
        edit.system = true;
        edit.shared = true;
        edit.profile.x_shift = 60;
        let (p, key) = pair_configured(&c, &a, edit).await;
        let mut r = request(&p);
        r.source = LabelSource::Form {
            spec: LabelSpec::new(
                "editor",
                json!({
                    "layout":{"width":58,"height":40,"layers":[{"kind":"rect","x":51,"y":8,"w":5,"h":4,"filled":true}]}
                }),
            ),
        };
        let v = c.preview_label(&a, r.clone()).await.unwrap();
        assert!(
            v.blockers.iter().any(|x| x.contains("правый край")),
            "{:?}",
            v.blockers
        );
        assert!(c.submit_label(&a, submission(&v)).await.is_err());
        assert!(c.reserve_label_job(&key).await.unwrap().is_none());
        assert!(c.label_history(&a).await.unwrap().is_empty());
        r.printer = None;
        assert!(c.preview_label(&a, r).await.unwrap().blockers.is_empty());
    }
}

#[tokio::test]
async fn system_printer_preflight_and_delivery_failures_need_different_actions() {
    for t in cores().await {
        let c = t.core;
        let a = admin();
        let mut edit = printer(false);
        edit.shared = true;
        edit.system = true;
        let (p, key) = pair_configured(&c, &a, edit).await;
        let v = c.preview_label(&a, request(&p)).await.unwrap();
        let job = c.submit_label(&a, submission(&v)).await.unwrap();
        let work = c.reserve_label_job(&key).await.unwrap().unwrap();
        let held = c
            .finish_label_job(&key, &work.claim, LabelOutcome::MediaMismatch)
            .await
            .unwrap();
        assert_eq!(held.status, "blocked");
        assert!(held.reason.contains("размер") && held.reason.contains("драйвер"));
        assert!(!c.label_printers(&a).await.unwrap()[0].paused);
        assert!(c.reserve_label_job(&key).await.unwrap().is_none());
        c.resume_label_job(&a, job.id, None).await.unwrap();
        let work = c.reserve_label_job(&key).await.unwrap().unwrap();
        c.start_label_job(&key, &work.claim).await.unwrap();
        let failed = c
            .finish_label_job(&key, &work.claim, LabelOutcome::Unknown)
            .await
            .unwrap();
        assert_eq!(failed.status, "unknown");
        assert!(failed.reason.contains("очередь") && failed.reason.contains("ленту"));
        let paused = c.label_printers(&a).await.unwrap().remove(0);
        assert!(paused.paused);
        assert_eq!(paused.status, failed.reason);
        assert!(c.reserve_label_job(&key).await.unwrap().is_none());
    }
}

#[tokio::test]
async fn label_queue_single_delivery() {
    for t in cores().await {
        let c = t.core;
        let a = admin();
        let (p, key) = paired(&c, &a, true).await;
        let r = request(&p);
        let v = c.preview_label(&a, r.clone()).await.unwrap();
        assert_eq!(v.codes, ["0042"]);
        assert_eq!(v.total, 2);
        assert_eq!(
            c.label_preview_page(&a, &v.token, 1).await.unwrap().codes,
            ["0043"]
        );
        assert!(c.label_preview_page(&a, &v.token, 2).await.is_err());
        let input = submission(&v);
        let (first, second) = tokio::join!(
            c.submit_label(&a, input.clone()),
            c.submit_label(&a, input.clone())
        );
        let first = first.unwrap();
        assert_eq!(first.id, second.unwrap().id);
        assert_eq!(first.count, 4);
        assert_eq!(first.printer_name, "Эмулятор · Приёмка · Стойка");
        assert_eq!(
            c.label_history(&a).await.unwrap()[0].printer_name,
            first.printer_name
        );
        let mut changed = input.clone();
        changed.token = c.preview_label(&a, r).await.unwrap().token;
        assert!(c.submit_label(&a, changed).await.is_err());
        assert_eq!(label_job::Entity::find().count(c.db()).await.unwrap(), 1);
        assert!(c.reserve_label_job(&secret()).await.is_err());
        let (x, y) = tokio::join!(c.reserve_label_job(&key), c.reserve_label_job(&key));
        let jobs: Vec<_> = [x.unwrap(), y.unwrap()].into_iter().flatten().collect();
        assert_eq!(jobs.len(), 1);
        let work = &jobs[0];
        assert_eq!(work.pages.len(), 2);
        assert_eq!(work.copies, 2);
        let (_other, bad) = paired(&c, &a, true).await;
        assert!(c.start_label_job(&bad, &work.claim).await.is_err());
        c.start_label_job(&key, &work.claim).await.unwrap();
        assert!(c.start_label_job(&key, &work.claim).await.is_err());
        assert!(c.cancel_label_job(&a, first.id, "").await.is_err());
        let end = c
            .finish_label_job(&key, &work.claim, LabelOutcome::Complete)
            .await
            .unwrap();
        assert_eq!(end.status, "complete");
        assert_eq!(c.submit_label(&a, input).await.unwrap().status, "complete");
        assert!(c.reserve_label_job(&key).await.unwrap().is_none());
        let repeat = c.repeat_label(&a, first.id).await.unwrap();
        assert_eq!(repeat.copies, 1);
        assert_eq!(repeat.source, request(&p).source);
        c.clear_label_history(&a).await.unwrap();
        assert!(c.label_history(&a).await.unwrap().is_empty());
        assert!(c.repeat_label(&a, first.id).await.is_err());
    }
}

#[tokio::test]
async fn legacy_replacement_does_not_carry_print_access_into_the_new_workshop() {
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let c = if t.core.database_kind() == mw_core::DatabaseKind::Sqlite {
            file_sqlite_core(&dir.path().join("mywork.db")).await
        } else {
            t.core
        };
        let c = c.with_attachments_dir(dir.path().into());
        let a = admin();
        assert!(c.is_open_mode().await.unwrap());
        let (p, key) = paired(&c, &a, true).await;
        c.save_label_template(&a, template(false)).await.unwrap();
        let image = c.upload_label_image(&a, png()).await.unwrap().id;
        let mut shared = template(true);
        shared.spec = LabelSpec::new("image", json!({"image": image}));
        c.save_label_template(&a, shared).await.unwrap();
        let preview = c.preview_label(&a, request(&p)).await.unwrap();
        let input = submission(&preview);
        let job = c.submit_label(&a, input.clone()).await.unwrap();
        let draft = c.preview_label(&a, request(&p)).await.unwrap();

        // Отказ до замены сохраняет доступ и черновик.
        assert_validation(
            c.import_bundle(&a, sample_bundle(), mw_core::ImportMode::IntoEmpty)
                .await,
            &[("database", "not_empty")],
        );
        assert!(c.label_executor_enabled(&key).await.unwrap());
        c.label_preview_page(&a, &draft.token, 1).await.unwrap();

        assert_eq!(c.label_templates(&a).await.unwrap().len(), 2);
        assert_eq!(c.label_history(&a).await.unwrap()[0].id, job.id);

        // В обеих мастерских «Без входа» получает один и тот же номер владельца.
        let mut bundle = sample_bundle();
        bundle.users.clear();
        bundle.legacy_rows.clear();
        let backup = dir.path().join("before");
        c.import_bundle(
            &a,
            bundle,
            mw_core::ImportMode::Replace {
                backup_dir: backup.clone(),
                attachments_dir: dir.path().join("attachments"),
            },
        )
        .await
        .unwrap();
        assert!(c.label_state(&a).await.unwrap().enabled);
        let printers = c.label_printers(&a).await.unwrap();
        assert_eq!(printers.len(), 1);
        assert_eq!(printers[0].profile, p.profile);
        assert!(!printers[0].shared && !printers[0].paired);
        assert!(matches!(
            c.label_executor_enabled(&key).await,
            Err(CoreError::Unauthenticated)
        ));
        assert!(c.is_open_mode().await.unwrap());
        let templates = c.label_templates(&a).await.unwrap();
        let history = c.label_history(&a).await.unwrap();
        assert_eq!(
            (
                templates.iter().filter(|t| !t.shared).count(),
                templates.iter().filter(|t| t.shared).count(),
                history.len()
            ),
            (0, 0, 0)
        );
        assert!(matches!(
            c.repeat_label(&a, job.id).await,
            Err(CoreError::NotFound { id, .. }) if id == job.id
        ));
        assert!(matches!(
            c.submit_label(&a, input).await,
            Err(CoreError::InUse(_))
        ));
        assert!(c.label_queue(&a, p.id).await.unwrap().is_empty());
        assert_eq!(label_job::Entity::find().count(c.db()).await.unwrap(), 0);
        c.save_label_template(&a, template(false)).await.unwrap();
        c.save_label_template(&a, template(true)).await.unwrap();

        let saved = file_sqlite_core(&backup.join("mywork.db"))
            .await
            .with_attachments_dir(backup);
        assert_eq!(saved.label_templates(&a).await.unwrap().len(), 2);
        assert_eq!(saved.label_history(&a).await.unwrap()[0].id, job.id);
        assert!(saved.label_image_bytes(&a, &image).await.is_ok());
        assert!(matches!(
            c.label_preview_page(&a, &draft.token, 1).await,
            Err(CoreError::InUse(_))
        ));
    }
}

#[tokio::test]
async fn label_queue_private_requires_single_use_presence_and_no_retry_after_disconnect() {
    for t in cores().await {
        let c = t.core;
        let a = admin();
        let (p, key) = paired(&c, &a, false).await;
        let view = c.preview_label(&a, request(&p)).await.unwrap();
        let mut job = submission(&view);
        assert!(c.submit_label(&a, job.clone()).await.is_err());
        let purpose = LabelPurpose::Print {
            token: view.token.clone(),
        };
        let ticket = c.label_challenge(&a, p.id, purpose).await.unwrap();
        let proof = c.prove_label_presence(&key, &ticket).await.unwrap();
        assert!(c.prove_label_presence(&key, &ticket).await.is_err());
        job.proof = Some(proof);
        c.submit_label(&a, job.clone()).await.unwrap();
        job.request_key = random_id();
        assert!(c.submit_label(&a, job).await.is_err());
        let work = c.reserve_label_job(&key).await.unwrap().unwrap();
        c.start_label_job(&key, &work.claim).await.unwrap();
        t.clock.advance(Duration::seconds(90));
        let replacing = c.reserve_replacement().unwrap();
        c.sweep_label_queue().await.unwrap();
        assert_eq!(c.label_history(&a).await.unwrap()[0].status, "sending");
        drop(replacing);
        c.sweep_label_queue().await.unwrap();
        assert_eq!(c.label_history(&a).await.unwrap()[0].status, "unknown");
        c.label_heartbeat(&key, LabelDeviceState::Ready)
            .await
            .unwrap();
        assert!(c.label_printers(&a).await.unwrap()[0].paused);
        assert!(c.reserve_label_job(&key).await.unwrap().is_none());
        assert!(c.start_label_job(&key, &work.claim).await.is_err());
    }
}

#[tokio::test]
async fn label_queue_checks_role_and_source_again_under_write_lock() {
    for t in cores().await {
        let c = t.core;
        let role_id = role_id_by_name(&c, "Администратор").await;
        let a = Actor::for_tests(
            Some(insert_user_row(&c, "owner", role_id, true).await),
            "Ответственный",
            PermissionSet::all(),
        );
        let limited = role::ActiveModel {
            name: Set("Печать".into()),
            permissions: Set(r#"["labels_print","stock_view"]"#.into()),
            version: Set(1),
            ..Default::default()
        }
        .insert(c.db())
        .await
        .unwrap();
        let author = Actor::for_tests(
            Some(insert_user_row(&c, "tech", limited.id, true).await),
            "Сотрудник",
            PermissionSet::from_codes(["labels_print", "stock_view"]),
        );
        let (p, key) = paired(&c, &a, true).await;
        let item = c
            .create_stock_item(
                &a,
                NewStockItem {
                    name: "Деталь".into(),
                    price: Money::from_rubles(4267),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let mut input = request(&p);
        input.source = LabelSource::Stock {
            item_id: item.id,
            place: None,
            price: None,
            portrait: false,
        };
        assert!(matches!(
            c.preview_label(&actor_with(&[Permission::LabelsPrint]), input.clone())
                .await,
            Err(CoreError::Forbidden(Permission::StockView))
        ));
        let v = c.preview_label(&author, input.clone()).await.unwrap();
        assert_eq!(v.codes, [item.id.to_string()]);
        assert!(!v.title.contains("4267"));
        let mut priced = input.clone();
        if let LabelSource::Stock { price, .. } = &mut priced.source {
            *price = Some(Money::from_rubles(249));
        }
        let tag = c.preview_label(&author, priced).await.unwrap();
        assert_eq!(tag.codes, [item.id.to_string()]);
        assert_ne!(v.png, tag.png);
        assert!(tag.blockers.is_empty(), "{:?}", tag.blockers);
        assert_eq!(
            c.get_stock_item(&a, item.id).await.unwrap().price,
            Money::from_rubles(4267)
        );
        let job = c.submit_label(&author, submission(&v)).await.unwrap();
        assert!(c.label_history(&a).await.unwrap().is_empty());
        assert!(c.repeat_label(&a, job.id).await.is_err());
        let work = c.reserve_label_job(&key).await.unwrap().unwrap();
        c.update_stock_item(
            &a,
            item.id,
            item.version,
            StockItemPatch {
                name: Some("Другая деталь".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert!(c.start_label_job(&key, &work.claim).await.is_err());
        assert_eq!(
            c.label_history(&author).await.unwrap()[0].status,
            "cancelled"
        );
        let v = c.preview_label(&author, input).await.unwrap();
        c.submit_label(&author, submission(&v)).await.unwrap();
        let work = c.reserve_label_job(&key).await.unwrap().unwrap();
        role::ActiveModel {
            id: Set(limited.id),
            permissions: Set("[]".into()),
            ..Default::default()
        }
        .update(c.db())
        .await
        .unwrap();
        assert!(c.start_label_job(&key, &work.claim).await.is_err());
        assert!(c.label_queue(&a, p.id).await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn label_queue_produces_selected_native_pages_and_stops_on_roll_or_order_change() {
    for t in cores().await {
        let c = t.core;
        let a = admin();
        let (p, key) = paired(&c, &a, true).await;
        let rack = c
            .create_stock_rack(
                &a,
                NewStockRack {
                    code: "B".into(),
                    label: "Стенд".into(),
                    shelves: 2,
                    cells_per_shelf: 2,
                    service_point_id: None,
                },
            )
            .await
            .unwrap();
        let mut r = request(&p);
        r.copies = 1;
        r.source = LabelSource::Cells {
            rack_id: rack.id,
            shelf: None,
            cell: None,
            pages: "1,3".into(),
            portrait: true,
        };
        let page = c.preview_label(&a, r.clone()).await.unwrap();
        assert_eq!(page.total, 2);
        assert_eq!((page.width, page.height), (472, 685));
        assert!(page.blockers.is_empty(), "{:?}", page.blockers);
        let order = c.create_order(&a, sample_new_order()).await.unwrap();
        let second = c.create_order(&a, sample_new_order()).await.unwrap();
        r.source = LabelSource::Orders {
            order_ids: vec![order.id, second.id, order.id],
            pages: "".into(),
            portrait: false,
        };
        let preview = c.preview_label(&a, r.clone()).await.unwrap();
        assert_eq!(preview.total, 2);
        assert_eq!((preview.width, preview.height), (685, 472));
        let item = c
            .create_stock_item(
                &a,
                NewStockItem {
                    name: "Деталь".into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let mut formats = vec![];
        for portrait in [false, true] {
            for source in [
                LabelSource::Orders {
                    order_ids: vec![order.id],
                    pages: String::new(),
                    portrait,
                },
                LabelSource::Cells {
                    rack_id: rack.id,
                    shelf: Some(1),
                    cell: Some(1),
                    pages: String::new(),
                    portrait,
                },
                LabelSource::Stock {
                    item_id: item.id,
                    place: None,
                    price: None,
                    portrait,
                },
            ] {
                let mut tall = r.clone();
                tall.printer = None;
                tall.profile.height_mm = 100.;
                tall.profile.q_length = 100;
                tall.source = source;
                let page = c.preview_label(&a, tall).await.unwrap();
                assert!(page.blockers.is_empty(), "{:?}", page.blockers);
                formats.push((page.width, page.height));
            }
        }
        assert_eq!(
            formats,
            [
                (1181, 685),
                (1181, 685),
                (1181, 685),
                (685, 1181),
                (685, 1181),
                (685, 1181)
            ]
        );
        assert!(preview.blockers.is_empty(), "{:?}", preview.blockers);
        c.submit_label(&a, submission(&preview)).await.unwrap();
        let work = c.reserve_label_job(&key).await.unwrap().unwrap();
        c.update_order(
            &a,
            order.id,
            order.version,
            mw_core::OrderPatch {
                model: Some("Rev. B".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        assert!(c.start_label_job(&key, &work.claim).await.is_err());
        let stale = c.preview_label(&a, r).await.unwrap();
        let mut edit = printer(true);
        edit.id = Some(p.id);
        edit.version = p.version;
        edit.shared = false;
        c.save_label_printer(&a, edit).await.unwrap();
        assert!(c.submit_label(&a, submission(&stale)).await.is_err());
        assert!(c.label_queue(&a, p.id).await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn label_queue_blocks_until_author_confirms_and_never_resumes_after_restart() {
    for t in cores().await {
        let c = t.core;
        let a = admin();
        let (p, key) = paired(&c, &a, true).await;
        let first = c.preview_label(&a, request(&p)).await.unwrap();
        let job = c.submit_label(&a, submission(&first)).await.unwrap();
        let work = c.reserve_label_job(&key).await.unwrap().unwrap();
        let blocked = c
            .finish_label_job(&key, &work.claim, LabelOutcome::NoPaper)
            .await
            .unwrap();
        assert_eq!(blocked.status, "blocked");
        assert!(c.reserve_label_job(&key).await.unwrap().is_none());
        c.label_heartbeat(&key, LabelDeviceState::Ready)
            .await
            .unwrap();
        assert!(c.reserve_label_job(&key).await.unwrap().is_none());
        c.resume_label_job(&a, job.id, None).await.unwrap();
        let work = c.reserve_label_job(&key).await.unwrap().unwrap();
        assert_eq!(work.claim.job_id, job.id);
        c.recover_label_queue().await.unwrap();
        c.label_heartbeat(&key, LabelDeviceState::Ready)
            .await
            .unwrap();
        // Разрешение задания истекло, сама привязка остаётся действительной.
        assert!(matches!(
            c.start_label_job(&key, &work.claim).await,
            Err(CoreError::InUse(_))
        ));
        assert!(matches!(
            c.finish_label_job(&key, &work.claim, LabelOutcome::Complete)
                .await,
            Err(CoreError::InUse(_))
        ));
        assert!(c.label_executor_enabled(&key).await.unwrap());
        assert!(c.reserve_label_job(&key).await.unwrap().is_none());
        assert_eq!(c.label_history(&a).await.unwrap()[0].status, "cancelled");
    }
}

#[tokio::test]
async fn label_queue_interruption_requires_local_inspection_and_revocation_stops_old_worker() {
    for t in cores().await {
        let c = t.core;
        let a = admin();
        let (p, key) = paired(&c, &a, true).await;
        let v = c.preview_label(&a, request(&p)).await.unwrap();
        c.submit_label(&a, submission(&v)).await.unwrap();
        let claim = c.reserve_label_job(&key).await.unwrap().unwrap().claim;
        c.start_label_job(&key, &claim).await.unwrap();
        c.finish_label_job(&key, &claim, LabelOutcome::Unknown)
            .await
            .unwrap();
        assert!(c.confirm_label_inspection(&a, p.id, "fake").await.is_err());
        let ticket = c
            .label_challenge(&a, p.id, LabelPurpose::Inspect)
            .await
            .unwrap();
        let proof = c.prove_label_presence(&key, &ticket).await.unwrap();
        let checked = c.confirm_label_inspection(&a, p.id, &proof).await.unwrap();
        assert!(!checked.paused);
        assert!(
            c.finish_label_job(&key, &claim, LabelOutcome::Complete)
                .await
                .is_err()
        );
        let v = c.preview_label(&a, request(&checked)).await.unwrap();
        c.submit_label(&a, submission(&v)).await.unwrap();
        c.revoke_label_executor(
            &a,
            VersionedId {
                id: p.id,
                version: checked.version,
            },
        )
        .await
        .unwrap();
        assert!(
            c.label_heartbeat(&key, LabelDeviceState::Ready)
                .await
                .is_err()
        );
        assert_eq!(c.label_history(&a).await.unwrap()[0].status, "cancelled");
        assert!(!c.label_printers(&a).await.unwrap()[0].paired);
    }
}

#[tokio::test]
async fn label_queue_waiting_expires_even_if_heartbeat_returns_before_sweep() {
    for t in cores().await {
        let c = t.core;
        let a = admin();
        let (p, key) = paired(&c, &a, true).await;
        let view = c.preview_label(&a, request(&p)).await.unwrap();
        c.submit_label(&a, submission(&view)).await.unwrap();
        t.clock.advance(Duration::seconds(26));
        c.label_heartbeat(&key, LabelDeviceState::Ready)
            .await
            .unwrap();
        assert!(c.reserve_label_job(&key).await.unwrap().is_none());
        assert_eq!(c.label_history(&a).await.unwrap()[0].status, "cancelled");

        // После начала передачи ответ на первый же опрос должен показывать остановку.
        let v = c.preview_label(&a, request(&p)).await.unwrap();
        c.submit_label(&a, submission(&v)).await.unwrap();
        let claim = c.reserve_label_job(&key).await.unwrap().unwrap().claim;
        c.start_label_job(&key, &claim).await.unwrap();
        t.clock.advance(Duration::seconds(26));
        let status = c
            .label_heartbeat(&key, LabelDeviceState::Ready)
            .await
            .unwrap();
        assert!(status.paused);
        assert_eq!(c.label_history(&a).await.unwrap()[0].status, "unknown");
        assert!(c.reserve_label_job(&key).await.unwrap().is_none());
    }
}

#[tokio::test]
async fn label_queue_manager_can_only_cancel_a_stopped_job_and_must_explain() {
    for t in cores().await {
        let c = t.core;
        let role = role_id_by_name(&c, "Администратор").await;
        let make = |id| Actor::for_tests(Some(id), "Сотрудник", PermissionSet::all());
        let owner = make(insert_user_row(&c, "owner", role, true).await);
        let employee = make(insert_user_row(&c, "worker", role, true).await);
        let (p, key) = paired(&c, &owner, true).await;
        let view = c.preview_label(&employee, request(&p)).await.unwrap();
        let job = c.submit_label(&employee, submission(&view)).await.unwrap();
        assert!(
            c.cancel_label_job(&owner, job.id, "Смена рулона")
                .await
                .is_err()
        );
        c.label_heartbeat(&key, LabelDeviceState::NoPaper)
            .await
            .unwrap();
        assert!(c.reserve_label_job(&key).await.unwrap().is_none());
        assert_eq!(
            c.label_queue(&owner, p.id).await.unwrap()[0].status,
            "blocked"
        );
        c.label_heartbeat(&key, LabelDeviceState::Ready)
            .await
            .unwrap();
        assert!(c.resume_label_job(&owner, job.id, None).await.is_err());
        assert!(c.cancel_label_job(&owner, job.id, "").await.is_err());
        c.cancel_label_job(&owner, job.id, "Смена рулона")
            .await
            .unwrap();
        let history = c.label_history(&employee).await.unwrap();
        assert!(history[0].reason.contains("Смена рулона"));
        assert_eq!(history[0].status, "cancelled");
        let started = c.preview_label(&employee, request(&p)).await.unwrap();
        c.submit_label(&employee, submission(&started))
            .await
            .unwrap();
        let work = c.reserve_label_job(&key).await.unwrap().unwrap();
        c.enable_labels(&owner, false).await.unwrap();
        c.enable_labels(&owner, true).await.unwrap();
        assert!(c.start_label_job(&key, &work.claim).await.is_err());
        assert!(c.reserve_label_job(&key).await.unwrap().is_none());
    }
}

#[tokio::test]
async fn label_queue_roll_change_persists_before_io_and_only_commits_after_confirmation() {
    for t in cores().await {
        let c = t.core;
        let a = admin();
        let (p, key) = paired(&c, &a, true).await;
        let desired = mw_domain::labels::LabelProfile::small();
        let change = |version| LabelServiceRequest {
            printer: VersionedId { id: p.id, version },
            action: LabelService::Apply {
                profile: desired.clone(),
                sense: true,
            },
        };
        let ticket = c.label_service_ticket(&a, change(p.version)).await.unwrap();
        assert!(c.begin_label_service(&secret(), &ticket).await.is_err());
        let work = c.begin_label_service(&key, &ticket).await.unwrap();
        assert!(work.configure && work.sense);
        assert!(c.begin_label_service(&key, &ticket).await.is_err());
        let staged = c.label_printers(&a).await.unwrap().remove(0);
        assert!(staged.pending);
        assert_eq!(staged.profile, p.profile);
        let view = c.preview_label(&a, request(&staged)).await.unwrap();
        assert!(c.submit_label(&a, submission(&view)).await.is_err());
        c.recover_label_queue().await.unwrap();
        assert!(
            c.finish_label_service(&key, &work.nonce, true)
                .await
                .is_err()
        );
        let staged = c
            .label_heartbeat(&key, LabelDeviceState::Ready)
            .await
            .unwrap();
        assert!(staged.pending);
        let ticket = c
            .label_service_ticket(&a, change(staged.version))
            .await
            .unwrap();
        let work = c.begin_label_service(&key, &ticket).await.unwrap();
        let installed = c
            .finish_label_service(&key, &work.nonce, true)
            .await
            .unwrap();
        assert_eq!(installed.profile, desired);
        assert!(!installed.pending);
        assert!(c.label_service_ticket(&a, change(p.version)).await.is_err());
        let mut fine = desired.clone();
        fine.x_shift = -2;
        let ticket = c
            .label_service_ticket(
                &a,
                LabelServiceRequest {
                    printer: VersionedId {
                        id: p.id,
                        version: installed.version,
                    },
                    action: LabelService::Apply {
                        profile: fine.clone(),
                        sense: false,
                    },
                },
            )
            .await
            .unwrap();
        let work = c.begin_label_service(&key, &ticket).await.unwrap();
        assert!(!work.configure && !work.sense);
        let complete = c
            .finish_label_service(&key, &work.nonce, true)
            .await
            .unwrap();
        assert_eq!(complete.profile.x_shift, -2);
    }
}
