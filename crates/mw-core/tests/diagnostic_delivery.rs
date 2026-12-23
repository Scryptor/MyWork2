#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;
#[path = "common/diagnostics.rs"]
mod fixtures;

use chrono::Duration;
use common::*;
use fixtures::{edited, file};
use mw_core::{
    Core, CoreError, DiagnosticDecision, DiagnosticFilter, DiagnosticSource, DiagnosticState,
    diagnostic_rejection,
};
use mw_db::entity::{diagnostic as d, diagnostic_chunk};
use pcd::{
    Order, Stage, Uuid,
    delivery::{
        ReceiptStatus as Status,
        wire::{Descriptor, Offer, Rejection, Submission},
    },
};
use sea_orm::{EntityTrait, IntoActiveModel, NotSet, PaginatorTrait, Set};
use sha2::{Digest, Sha256};
use std::io::Cursor;

fn number(id: i64) -> Order {
    Order::Number(id.to_string())
}
fn intent(bytes: &[u8], target: Option<Order>) -> Submission {
    let report = pcd::report::decode(Cursor::new(bytes)).unwrap();
    let target_order = target
        .or_else(|| report.order.clone())
        .unwrap_or_else(|| number(1050));
    Submission {
        offer: Offer::current(),
        report: Descriptor {
            key: pcd::report::compare::key(&report),
            stage: report.stage,
            target_order,
            sha256: Sha256::digest(bytes).into(),
        },
        size: bytes.len() as u64,
    }
}
fn error<T: std::fmt::Debug>(r: Result<T, CoreError>) -> Rejection {
    diagnostic_rejection(&r.unwrap_err())
}

async fn decide(c: &Core, id: i64, order_id: i64) -> Result<(), CoreError> {
    let a = admin();
    let check = c.diagnostic_target(&a, id, Some(order_id)).await?;
    c.decide_diagnostic(
        &a,
        id,
        DiagnosticDecision::Accept {
            order_id,
            order_version: check.selected.unwrap().version,
            version: check.receipt.version,
            note: "Внутренняя заметка".into(),
            reviewed: check.warnings,
        },
    )
    .await?;
    Ok(())
}

#[tokio::test]
async fn delivery_is_idempotent() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let card = c.create_order(&a, sample_new_order()).await?;
        let bytes = file(3);
        let sent = intent(&bytes, Some(number(card.id)));
        // Квитанция от первой передачи потеряна. Повтор идёт одновременно с импортом.
        let first = c.receive_diagnostic(sent.clone(), bytes.clone()).await?;
        let (reply, manual) = tokio::join!(
            c.receive_diagnostic(sent.clone(), bytes.clone()),
            c.import_diagnostic(&a, Some(card.id), bytes.clone()),
        );
        let reply = reply?;
        let from_file = manual?;
        let inbox = c.diagnostics(&a, DiagnosticFilter::default()).await?;
        let from_network = &inbox.items[0].receipt;
        assert_eq!(inbox.total, 1);
        assert_eq!(from_file.id, from_network.id);
        assert_eq!(from_network.source, DiagnosticSource::Lan);
        assert!(from_network.summary.as_ref().unwrap().order.is_none());
        assert_eq!(first, reply);
        assert_eq!(reply.status, Status::PendingReview);
        assert_eq!(reply.report, sent.report);
        assert_ne!(reply.id, sent.report.key.report_id);
        assert!(reply.id.get_version_num() == 4);
        assert_eq!(c.diagnostic_status(reply.proof()).await?, reply);
        assert_eq!(diagnostic_chunk::Entity::find().count(c.db()).await?, 1);
        assert_eq!(c.diagnostic_original(&a, from_file.id).await?, bytes);
        decide(c, from_file.id, card.id).await?;
        let delivered = c.diagnostic_status(reply.proof()).await?;
        assert_eq!(delivered.status, Status::Accepted);
        assert_eq!(delivered.id, first.id);
        assert_eq!(
            c.receive_diagnostic(sent.clone(), file(3)).await?,
            delivered
        );
        let transport = serde_json::to_string(&delivered).unwrap();
        for field in [
            "order_id",
            "Внутренняя заметка",
            "received_at",
            "decided_by",
            "summary",
            "serial",
            "client",
            "audit",
            "barcode",
            "model",
        ] {
            assert!(!transport.contains(field));
        }
        let staff = serde_json::to_string(&from_file).unwrap();
        assert!(!staff.contains(&delivered.id.to_string()));
        let mut other = sent.clone();
        other.report.target_order = number(card.id + 1);
        assert_eq!(
            error(c.receive_diagnostic(other, file(3)).await),
            Rejection::OrderConflict
        );
        let changed = edited(3, |r| r.note = "Другая запись".into());
        assert_eq!(
            error(
                c.receive_diagnostic(intent(&changed, Some(number(card.id))), changed)
                    .await
            ),
            Rejection::ContentConflict
        );
        let _busy = c.reserve_replacement()?;
        assert_eq!(
            error(c.receive_diagnostic(sent, file(3)).await),
            Rejection::Busy
        );
        assert_eq!(
            error(c.diagnostic_status(delivered.proof()).await),
            Rejection::Busy
        );
    }
    Ok(())
}

#[tokio::test]
async fn proof_requires_the_complete_binding_after_rejection_and_expires() -> Result<(), CoreError>
{
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let item = c.import_diagnostic(&a, None, file(1)).await?;
        let sent = intent(&file(1), None);
        let first = c.receive_diagnostic(sent.clone(), file(1)).await?;
        assert_eq!(first.status, Status::PendingReview);
        let another = c
            .receive_diagnostic(intent(&file(2), None), file(2))
            .await?;
        let rejected = c
            .decide_diagnostic(
                &a,
                item.id,
                DiagnosticDecision::Reject {
                    version: item.version,
                },
            )
            .await?;
        assert_eq!(rejected.state, DiagnosticState::Rejected);
        assert!(rejected.summary.is_none());
        assert_eq!(
            c.diagnostic_status(first.proof()).await?.status,
            Status::Rejected
        );
        assert_eq!(
            c.receive_diagnostic(sent, file(1)).await?.status,
            Status::Rejected
        );
        for n in 0..7 {
            let mut proof = first.proof();
            match n {
                0 => proof.id = another.id,
                1 => proof.id = Uuid::new_v4(),
                2 => proof.report.sha256[0] ^= 1,
                3 => proof.report.target_order = number(9384),
                4 => proof.report.stage = Stage::After,
                5 => proof.report.key.report_id = another.report.key.report_id,
                _ => proof.report.key.revision += 1,
            }
            assert_eq!(error(c.diagnostic_status(proof).await), Rejection::Unknown);
        }
        assert_eq!(d::Entity::find().count(c.db()).await?, 2);
        t.clock.advance(Duration::days(14));
        assert_eq!(
            c.diagnostic_status(another.proof()).await?.status,
            Status::Rejected
        );
        assert_eq!(c.prune_diagnostics().await?, 1);
        assert_eq!(diagnostic_chunk::Entity::find().count(c.db()).await?, 0);
        t.clock.advance(Duration::days(76));
        assert_eq!(
            error(c.diagnostic_status(first.proof()).await),
            Rejection::Unknown
        );
        assert_eq!(
            c.diagnostic_status(another.proof()).await?.status,
            Status::Rejected
        );
    }
    Ok(())
}

#[tokio::test]
async fn validation_checks_network_envelope_against_actual_report_before_inserting()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let bytes = file(1);
        let sent = intent(&bytes, None);
        for n in 0..13 {
            let mut input = sent.clone();
            match n {
                0 => input.offer.protocol += 1,
                1 => input.offer.format += 1,
                2 => input.size -= 1,
                3 => input.report.sha256[31] ^= 1,
                4 => input.report.key.revision += 1,
                5 => input.report.key.report_id = Uuid::new_v4(),
                6 => input.report.stage = Stage::Standalone,
                7 => input.report.target_order = number(8844),
                8 => input.report.target_order = Order::Barcode("  ".into()),
                9 => {
                    input.report.target_order = Order::Barcode("https://example.invalid/act".into())
                }
                10 => input.report.target_order = Order::Number("0".into()),
                11 => input.report.target_order = Order::Number("042".into()),
                _ => input.report.target_order = Order::Barcode("1050".into()),
            }
            assert_eq!(
                error(c.receive_diagnostic(input, bytes.clone()).await),
                if n < 2 {
                    Rejection::Version
                } else {
                    Rejection::Intent
                },
                "{n}"
            );
        }
        let mut bad = sent.clone();
        let data = file(9);
        bad.report.sha256 = Sha256::digest(&data).into();
        bad.size = data.len() as u64;
        assert_eq!(
            error(c.receive_diagnostic(bad, data).await),
            Rejection::Archive
        );
        assert_eq!(d::Entity::find().count(c.db()).await?, 0);
        // Заказа №1050 нет. Внешнему ПК не сообщаем результат поиска.
        let (logged, log) = logged_core(&t).await;
        log.take();
        let reply = logged.receive_diagnostic(sent, bytes).await?;
        assert_eq!(reply.status, Status::PendingReview);
        assert_eq!(logged.diagnostic_status(reply.proof()).await?, reply);
        let statements = log.take();
        assert!(
            !statements
                .iter()
                .any(|q| q.sql.contains("\"orders\"") || q.sql.contains("\"clients\""))
        );
        let page = c.diagnostics(&admin(), DiagnosticFilter::default()).await?;
        assert_eq!(page.total, 1);
        assert!(page.items[0].suggested_order_id.is_none());
    }
    Ok(())
}

#[tokio::test]
async fn network_and_file_race_and_an_unambiguous_scanner_code_use_the_same_receipt()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let card = c.create_order(&a, sample_new_order()).await?;
        let encoded = Order::Barcode(format!("0{}", card.barcode));
        let code = edited(4, |r| r.order = Some(encoded.clone()));
        let sent = intent(&code, None);
        let (network, manual) = tokio::join!(
            c.receive_diagnostic(sent.clone(), code.clone()),
            c.import_diagnostic(&a, Some(card.id), code.clone()),
        );
        let network = network?;
        let manual = manual?;
        assert_eq!(network.report.target_order, encoded);
        let row = d::Entity::find_by_id(manual.id).one(c.db()).await?.unwrap();
        assert_eq!(row.receipt, network.id.to_string());
        assert_eq!(d::Entity::find().count(c.db()).await?, 1);
        assert_eq!(c.receive_diagnostic(sent, code).await?, network);
        let bare = file(3);
        let by_code = intent(&bare, Some(encoded));
        let delivered = c.receive_diagnostic(by_code.clone(), bare.clone()).await?;
        let via_card = c.import_diagnostic(&a, Some(card.id), bare.clone()).await?;
        assert_eq!(
            d::Entity::find_by_id(via_card.id)
                .one(c.db())
                .await?
                .unwrap()
                .receipt,
            delivered.id.to_string()
        );
        assert_eq!(c.diagnostic_status(delivered.proof()).await?, delivered);
        copy_orders(&t, card.id, 1).await;
        assert_eq!(
            error(c.import_diagnostic(&a, Some(card.id), bare.clone()).await),
            Rejection::OrderConflict
        );
        assert_eq!(c.receive_diagnostic(by_code, bare).await?, delivered);
        assert_eq!(d::Entity::find().count(c.db()).await?, 2);
    }
    Ok(())
}

#[tokio::test]
async fn quotas_leave_space_for_staff_and_allow_delivery_retries() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let first = intent(&file(3), None);
        let delivered = c.receive_diagnostic(first.clone(), file(3)).await?;
        let row = d::Entity::find().one(c.db()).await?.unwrap();
        let entries = |start: i64, end: i64, size: i64| {
            (start..=end)
                .map(|rev| {
                    let mut fake = row.clone().into_active_model();
                    fake.id = NotSet;
                    fake.receipt = Set(Uuid::new_v4().to_string());
                    fake.revision = Set(rev + 100);
                    fake.size = Set(size);
                    fake
                })
                .collect::<Vec<_>>()
        };
        d::Entity::insert_many(entries(1, 7, 64 * 1024 * 1024))
            .exec_without_returning(c.db())
            .await?;
        let next = intent(&file(4), None);
        assert_eq!(
            error(c.receive_diagnostic(next.clone(), file(4)).await),
            Rejection::Full
        );
        assert_eq!(c.receive_diagnostic(first, file(3)).await?, delivered);
        c.import_diagnostic(&a, None, file(1)).await?;
        d::Entity::delete_many().exec(c.db()).await?;
        d::Entity::insert_many(entries(1, 89, 1))
            .exec_without_returning(c.db())
            .await?;
        let saved = c.receive_diagnostic(next.clone(), file(4)).await?;
        assert_eq!(saved.status, Status::PendingReview);
        assert_eq!(
            error(c.receive_diagnostic(intent(&file(5), None), file(5)).await),
            Rejection::Full
        );
        assert_eq!(c.receive_diagnostic(next, file(4)).await?, saved);
        c.import_diagnostic(&a, None, file(5)).await?;
        assert_eq!(d::Entity::find().count(c.db()).await?, 91);
    }
    Ok(())
}
