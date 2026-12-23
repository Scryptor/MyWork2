#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;
#[path = "common/diagnostics.rs"]
mod fixtures;

use chrono::Duration;
use common::*;
use fixtures::{edited, file};
use mw_core::{CoreError, DiagnosticState};
use mw_db::entity::{diagnostic, diagnostic_chunk};
use mw_domain::permission::Permission;
use sea_orm::{ActiveModelTrait, EntityTrait, PaginatorTrait, Set};

#[tokio::test]
async fn many_chunks_round_trip_but_same_content_repacked_conflicts() -> Result<(), CoreError> {
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;
    let mut old = zip::ZipArchive::new(Cursor::new(file(3))).unwrap();
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default()
        .last_modified_time(zip::DateTime::default())
        .compression_method(zip::CompressionMethod::Stored);
    for name in ["samples.ndjson", "report.json"] {
        output.start_file(name, options).unwrap();
        if name == "report.json" {
            output.write_all(&vec![b' '; 2 * 1024 * 1024]).unwrap();
        }
        std::io::copy(&mut old.by_name(name).unwrap(), &mut output).unwrap();
    }
    let repacked = output.finish().unwrap().into_inner();
    assert_eq!(
        pcd::report::decode(Cursor::new(file(3))).unwrap(),
        pcd::report::decode(Cursor::new(&repacked)).unwrap()
    );
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let got = c.import_diagnostic(&a, None, repacked.clone()).await?;
        assert_eq!(diagnostic_chunk::Entity::find().count(c.db()).await?, 9);
        assert_eq!(c.diagnostic_original(&a, got.id).await?, repacked);
        assert_validation(
            c.import_diagnostic(&a, None, file(3)).await,
            &[("report", "content_conflict")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn diagnostic_import() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let editor = actor_with(&[Permission::OrdersEdit]);
        let weak = actor_with(&[Permission::ClientsView]);
        assert!(matches!(
            c.import_diagnostic(&weak, None, file(1)).await,
            Err(CoreError::Forbidden(Permission::OrdersEdit))
        ));
        for n in 1..=7 {
            let bytes = file(n);
            let got = c.import_diagnostic(&editor, None, bytes.clone()).await?;
            assert_eq!(got.state, DiagnosticState::Pending);
            assert_eq!(got.order_id, None);
            let again = c.import_diagnostic(&editor, None, bytes.clone()).await?;
            assert_eq!(again.id, got.id);
            let original = c.diagnostic_original(&editor, got.id).await?;
            assert_eq!(original, bytes);
            assert!(matches!(
                c.diagnostic_original(&weak, got.id).await,
                Err(CoreError::Forbidden(_))
            ));
            if n == 1 {
                let info = got.summary.unwrap();
                assert_eq!(info.model.as_deref(), Some("Orion N15"));
                assert_eq!(info.serial.as_deref(), Some("DEMO-015"));
                assert_eq!(got.revision, 3);
                assert!(info.demo);
                assert_eq!(got.received_at, c.now());
            }
            if n == 3 {
                assert!(got.target.is_none());
            }
            let raw = diagnostic::Entity::find_by_id(got.id)
                .one(c.db())
                .await?
                .unwrap();
            assert!(
                !serde_json::to_string(&again)
                    .unwrap()
                    .contains(&raw.receipt)
            );
        }
        for (n, code) in [(8, "unsupported"), (9, "invalid")] {
            assert_validation(
                c.import_diagnostic(&editor, None, file(n)).await,
                &[("report", code)],
            );
        }
        let replaced = edited(1, |r| r.note = "Это уже другие байты".into());
        assert_validation(
            c.import_diagnostic(&editor, None, replaced).await,
            &[("report", "content_conflict")],
        );
        assert_eq!(diagnostic::Entity::find().count(c.db()).await?, 7);
    }
    Ok(())
}

#[tokio::test]
async fn concurrent_import_holds_one_target_and_one_original() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let order = c.create_order(&a, sample_new_order()).await?;
        let other = c.create_order(&a, sample_new_order()).await?;
        let (one, two) = tokio::join!(
            c.import_diagnostic(&a, Some(order.id), file(3)),
            c.import_diagnostic(&a, Some(order.id), file(3))
        );
        let id = one?.id;
        assert_eq!(two?.id, id);
        assert_eq!(c.import_diagnostic(&a, None, file(3)).await?.id, id);
        let other_order = c.import_diagnostic(&a, Some(other.id), file(3)).await;
        assert!(other_order.is_err());
        assert_validation(other_order, &[("order_id", "order_conflict")]);
        assert_eq!(diagnostic_chunk::Entity::find().count(c.db()).await?, 1);
        assert_eq!(c.diagnostic_original(&a, id).await?, file(3));
        assert_eq!(c.get_order(&a, order.id).await?.version, order.version);
        assert!(c.import_diagnostic(&a, Some(99999), file(4)).await.is_err());
    }
    Ok(())
}

#[tokio::test]
async fn expire_pending_keep_proof_then_purge() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let id = c.import_diagnostic(&a, None, file(1)).await?.id;
        t.clock.advance(Duration::days(14) - Duration::seconds(1));
        assert_eq!(c.prune_diagnostics().await?, 0);
        assert_eq!(c.diagnostic_original(&a, id).await?, file(1));
        t.clock.advance(Duration::seconds(1));
        assert!(c.diagnostic_original(&a, id).await.is_err());
        assert_eq!(c.prune_diagnostics().await?, 1);
        let row = diagnostic::Entity::find_by_id(id)
            .one(c.db())
            .await?
            .unwrap();
        assert!(row.target.is_none() && row.summary.is_none() && row.note.is_none());
        assert_eq!(row.size, 0);
        assert_eq!(diagnostic_chunk::Entity::find().count(c.db()).await?, 0);
        t.clock.advance(Duration::days(90) - Duration::seconds(1));
        let repeat = c.import_diagnostic(&a, None, file(1)).await?;
        assert_eq!((repeat.id, repeat.state), (id, DiagnosticState::Rejected));
        t.clock.advance(Duration::seconds(1));
        assert_eq!(c.prune_diagnostics().await?, 1);
        assert_ne!(c.import_diagnostic(&a, None, file(1)).await?.id, id);
    }
    Ok(())
}

#[tokio::test]
async fn accepted_files_outlive_expiry_but_follow_the_order() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let order = c.create_order(&a, sample_new_order()).await?;
        let id = c.import_diagnostic(&a, Some(order.id), file(3)).await?.id;
        diagnostic::ActiveModel {
            id: Set(id),
            state: Set("accepted".to_owned()),
            order_id: Set(Some(order.id)),
            ..Default::default()
        }
        .update(c.db())
        .await?;
        t.clock.advance(Duration::days(366));
        assert_eq!(c.prune_diagnostics().await?, 0);
        assert_eq!(c.diagnostic_original(&a, id).await?, file(3));
        mw_db::entity::order::ActiveModel {
            id: Set(order.id),
            deleted_at: Set(Some(c.now())),
            ..Default::default()
        }
        .update(c.db())
        .await?;
        assert!(c.diagnostic_original(&a, id).await.is_err());
    }
    Ok(())
}

#[tokio::test]
async fn damaged_or_reordered_original_is_not_served() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let id = c.import_diagnostic(&a, None, file(3)).await?.id;
        let mut bytes = file(3);
        bytes[11] ^= 1;
        diagnostic_chunk::ActiveModel {
            diagnostic_id: Set(id),
            part: Set(0),
            bytes: Set(bytes),
        }
        .update(c.db())
        .await?;
        assert!(c.diagnostic_original(&a, id).await.is_err());
        diagnostic_chunk::Entity::delete_by_id((id, 0))
            .exec(c.db())
            .await?;
        diagnostic_chunk::ActiveModel {
            diagnostic_id: Set(id),
            part: Set(1),
            bytes: Set(file(3)),
        }
        .insert(c.db())
        .await?;
        assert!(c.diagnostic_original(&a, id).await.is_err());
    }
    Ok(())
}

#[tokio::test]
async fn limits_apply_to_new_revisions_only() -> Result<(), CoreError> {
    use sea_orm::{IntoActiveModel, NotSet};
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let id = c.import_diagnostic(&a, None, file(3)).await?.id;
        let row = diagnostic::Entity::find_by_id(id)
            .one(c.db())
            .await?
            .unwrap();
        let entries = |start: i64, end: i64, size: i64| {
            (start..=end)
                .map(|rev| {
                    let mut item = row.clone().into_active_model();
                    item.id = NotSet;
                    item.receipt = Set(format!("учебный-{rev}"));
                    item.revision = Set(rev);
                    item.size = Set(size);
                    item
                })
                .collect::<Vec<_>>()
        };
        diagnostic::Entity::insert_many(entries(2, 9, 64 * 1024 * 1024))
            .exec_without_returning(c.db())
            .await?;
        assert_validation(
            c.import_diagnostic(&a, None, file(4)).await,
            &[("report", "no_room")],
        );
        assert_eq!(c.import_diagnostic(&a, None, file(3)).await?.id, id);
        diagnostic::Entity::delete_many().exec(c.db()).await?;
        diagnostic::Entity::insert_many(entries(1, 99, 1))
            .exec_without_returning(c.db())
            .await?;
        let last = c.import_diagnostic(&a, None, file(5)).await?;
        assert_validation(
            c.import_diagnostic(&a, None, file(4)).await,
            &[("report", "no_room")],
        );
        assert_eq!(c.import_diagnostic(&a, None, file(5)).await?.id, last.id);
    }
    Ok(())
}

use mw_core::{
    AuditFilter, Core, DiagnosticDecision as D, DiagnosticFilter, DiagnosticReceipt,
    DiagnosticTarget, DiagnosticWarning as W, NewOrder, OrderPatch,
};

fn laptop() -> NewOrder {
    NewOrder {
        device_type: "Ноутбук".into(),
        brand: "Orion".into(),
        model: "N15".into(),
        serial: "demo-015".into(),
        ..sample_new_order()
    }
}
fn card(id: i64) -> DiagnosticFilter {
    DiagnosticFilter {
        order_id: Some(id),
        ..Default::default()
    }
}
fn approve(t: &DiagnosticTarget) -> D {
    let selected = t.selected.as_ref().unwrap();
    D::Accept {
        version: t.receipt.version,
        order_id: selected.id,
        order_version: selected.version,
        reviewed: t.warnings.clone(),
        note: "Осмотр подтверждён".into(),
    }
}
fn reject(row: &DiagnosticReceipt) -> D {
    D::Reject {
        version: row.version,
    }
}

async fn history(c: &Core, id: i64) -> Vec<mw_core::AuditEntry> {
    c.list_audit(
        &admin(),
        &AuditFilter {
            order_id: Some(id),
            action_prefix: Some("order.diagnostic".into()),
            ..Default::default()
        },
        50,
        0,
    )
    .await
    .unwrap()
    .items
}

#[tokio::test]
async fn diagnostic_receipt_times_have_microsecond_precision() -> Result<(), CoreError> {
    use chrono::SubsecRound;

    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let order = c.create_order(&a, laptop()).await?;
        t.clock.advance(Duration::nanoseconds(123_456_700));
        let received = c.now_utc().naive_utc().trunc_subsecs(6);
        let first = c.import_diagnostic(&a, Some(order.id), file(1)).await?;
        let second = c.import_diagnostic(&a, None, file(3)).await?;
        let third = c.import_diagnostic(&a, None, file(4)).await?;
        t.clock.advance(Duration::nanoseconds(311_218_173));
        let decided = c.now_utc().naive_utc().trunc_subsecs(6);
        let target = c.diagnostic_target(&a, first.id, Some(order.id)).await?;
        c.decide_diagnostic(&a, first.id, approve(&target)).await?;
        c.decide_diagnostic(&a, second.id, reject(&second)).await?;
        t.clock.advance(Duration::days(14));
        assert_eq!(c.prune_diagnostics().await?, 1);
        for (id, when) in [
            (first.id, decided),
            (second.id, decided),
            (third.id, decided + Duration::days(14)),
        ] {
            let row = diagnostic::Entity::find_by_id(id)
                .one(c.db())
                .await?
                .unwrap();
            assert_eq!(row.received_utc, received, "{}", t.label);
            assert_eq!(row.decided_utc, Some(when), "{}", t.label);
        }
    }
    Ok(())
}

#[tokio::test]
async fn diagnostic_decisions() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let order = c.create_order(&a, laptop()).await?;
        let original = edited(1, |r| {
            r.order = Some(pcd::Order::Number(order.id.to_string()))
        });
        let pending = c.import_diagnostic(&a, None, original.clone()).await?;
        let inbox = c.diagnostics(&a, DiagnosticFilter::default()).await?;
        assert_eq!(inbox.total, 1);
        assert_eq!(inbox.items[0].suggested_order_id, Some(order.id));
        let page = c.diagnostics(&a, card(order.id)).await?;
        assert_eq!(page.total, 0);
        assert_eq!(page.waiting[0].receipt.id, pending.id);
        let target = c.diagnostic_target(&a, pending.id, None).await?;
        assert_eq!(target.selected.as_ref().unwrap().id, order.id);
        assert!(target.warnings.is_empty(), "{target:?}");
        let decision = approve(&target);
        let approved = c
            .decide_diagnostic(&a, pending.id, decision.clone())
            .await?;
        assert_eq!(approved.order_id, Some(order.id));
        assert_eq!(approved.decided_by.as_deref(), Some(a.name()));
        assert_eq!(approved.note.as_deref(), Some("Осмотр подтверждён"));
        let same = c.decide_diagnostic(&a, pending.id, decision).await?;
        assert_eq!(same, approved);
        assert!(
            c.decide_diagnostic(&a, pending.id, reject(&pending))
                .await
                .is_err()
        );
        assert_eq!(history(c, order.id).await.len(), 1);
        assert_eq!(c.diagnostic_original(&a, pending.id).await?, original);
        assert_eq!(
            c.diagnostics(&a, DiagnosticFilter::default()).await?.total,
            0
        );
        let page = c.diagnostics(&a, card(order.id)).await?;
        assert!(page.waiting.is_empty());
        assert_eq!(page.items[0].receipt.id, approved.id);
        assert_eq!(page.total, 1);

        let pending = c.import_diagnostic(&a, Some(order.id), file(3)).await?;
        let before = c.get_order(&a, order.id).await?;
        let rejected = c
            .decide_diagnostic(&a, pending.id, reject(&pending))
            .await?;
        assert_eq!(rejected.state, DiagnosticState::Rejected);
        assert!(
            rejected.summary.is_none() && rejected.target.is_none() && rejected.order_id.is_none()
        );
        assert_eq!(
            c.decide_diagnostic(&a, pending.id, reject(&pending))
                .await?,
            rejected
        );
        assert!(c.diagnostic_original(&a, pending.id).await.is_err());
        assert_eq!(
            c.import_diagnostic(&a, Some(order.id), file(3)).await?,
            rejected
        );
        let after_reject = c.get_order(&a, order.id).await?;
        assert_eq!(after_reject.version, before.version);
        assert_eq!(history(c, order.id).await.len(), 1);
        let weak = actor_with(&[Permission::ClientsView]);
        assert!(c.diagnostic_target(&weak, approved.id, None).await.is_err());
        assert!(c.diagnostics(&weak, card(order.id)).await.is_err());
        assert!(
            c.decide_diagnostic(&weak, pending.id, reject(&pending))
                .await
                .is_err()
        );
        assert!(
            c.diagnostics(
                &a,
                DiagnosticFilter {
                    limit: 0,
                    ..Default::default()
                }
            )
            .await
            .is_err()
        );
    }
    Ok(())
}

#[tokio::test]
async fn barcode_never_silently_selects_the_first_duplicate() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let first = c.create_order(&a, laptop()).await?;
        let second = c.create_order(&a, sample_new_order()).await?;
        let barcode = format!("0{}", first.barcode);
        let item = c
            .import_diagnostic(
                &a,
                None,
                edited(3, |r| r.order = Some(pcd::Order::Barcode(barcode))),
            )
            .await?;
        let target = c.diagnostic_target(&a, item.id, None).await?;
        assert_eq!(target.selected.unwrap().id, first.id);
        // Проверка одной клавиатуры не обязана содержать сведения об аппарате.
        assert!(target.warnings.is_empty());

        for id in [first.id, second.id] {
            mw_db::entity::order::ActiveModel {
                id: Set(id),
                barcode: Set("00001050".into()),
                ..Default::default()
            }
            .update(c.db())
            .await?;
        }
        let item = c.import_diagnostic(&a, None, file(4)).await?;
        let target = c.diagnostic_target(&a, item.id, None).await?;
        assert!(target.selected.is_none());
        assert_eq!(target.matches.len(), 2);
        let check = c.diagnostic_target(&a, item.id, Some(first.id)).await?;
        assert_eq!(check.warnings, [W::AmbiguousBarcode]);
        let mut unchecked = approve(&check);
        if let D::Accept { reviewed, .. } = &mut unchecked {
            reviewed.clear();
        }
        assert_validation(
            c.decide_diagnostic(&a, item.id, unchecked).await,
            &[("reviewed", "mismatch")],
        );
        c.decide_diagnostic(&a, item.id, approve(&check)).await?;
        let next = c.import_diagnostic(&a, None, file(5)).await?;
        let different = c.diagnostic_target(&a, next.id, Some(second.id)).await?;
        assert!(different.warnings.contains(&W::OtherRevisionOrder));
        assert!(different.warnings.contains(&W::ModelMismatch));
        c.decide_diagnostic(&a, next.id, approve(&different))
            .await?;
        let older = c.diagnostic_target(&a, item.id, None).await?;
        assert_eq!(older.latest_revision, 2);
        assert!(older.warnings.contains(&W::OlderRevision));
        let mut deleted = first.clone();
        deleted.version = c.get_order(&a, first.id).await?.version;
        c.delete_order(&a, first.id, deleted.version).await?;
        assert!(c.diagnostics(&a, card(first.id)).await.is_err());
        assert!(c.diagnostic_target(&a, item.id, None).await.is_err());
    }
    Ok(())
}

#[tokio::test]
async fn accept_requires_the_order_and_warnings_the_employee_reviewed() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let order = c
            .create_order(
                &a,
                NewOrder {
                    serial: "ДРУГОЙ".into(),
                    ..sample_new_order()
                },
            )
            .await?;
        let pending = c.import_diagnostic(&a, Some(order.id), file(1)).await?;
        let target = c.diagnostic_target(&a, pending.id, None).await?;
        for w in [W::DifferentOrder, W::ModelMismatch, W::SerialMismatch] {
            assert!(target.warnings.contains(&w), "{:?}", target.warnings);
        }
        let mut missing = approve(&target);
        if let D::Accept { reviewed, .. } = &mut missing {
            reviewed.pop();
        }
        assert!(c.decide_diagnostic(&a, pending.id, missing).await.is_err());
        c.update_order(
            &a,
            order.id,
            order.version,
            OrderPatch {
                serial: Some("DEMO-015".into()),
                ..Default::default()
            },
        )
        .await?;
        let stale = c.decide_diagnostic(&a, pending.id, approve(&target)).await;
        assert!(matches!(stale, Err(CoreError::Conflict { .. })));
        let fresh = c.diagnostic_target(&a, pending.id, None).await?;
        assert!(!fresh.warnings.contains(&W::SerialMismatch));
        t.clock.advance(Duration::days(14));
        assert!(
            c.decide_diagnostic(&a, pending.id, approve(&fresh))
                .await
                .is_err()
        );
        assert_eq!(history(c, order.id).await.len(), 0);
    }
    Ok(())
}

#[tokio::test]
async fn only_one_employee_decides_then_audited_move_requires_both_rights() -> Result<(), CoreError>
{
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let first = c.create_order(&a, laptop()).await?;
        let second = c.create_order(&a, laptop()).await?;
        let receipt = c.import_diagnostic(&a, None, file(3)).await?;
        let empty = c.diagnostic_target(&a, receipt.id, None).await?;
        assert!(empty.selected.is_none());
        let left = c.diagnostic_target(&a, receipt.id, Some(first.id)).await?;
        let right = c.diagnostic_target(&a, receipt.id, Some(second.id)).await?;
        let (one, two) = tokio::join!(
            c.decide_diagnostic(&a, receipt.id, approve(&left)),
            c.decide_diagnostic(&a, receipt.id, approve(&right))
        );
        assert_ne!(one.is_ok(), two.is_ok());
        let accepted = one.or(two)?;
        let from = accepted.order_id.unwrap();
        let to = if from == first.id {
            second.id
        } else {
            first.id
        };
        assert_eq!(history(c, from).await.len(), 1);
        assert!(history(c, to).await.is_empty());
        let target = c.diagnostic_target(&a, accepted.id, Some(to)).await?;
        let old_ver = c.get_order(&a, from).await?.version;
        let move_to = |version, reason: &str| D::Move {
            version: accepted.version,
            from_order_id: from,
            from_order_version: version,
            order_id: to,
            order_version: target.selected.as_ref().unwrap().version,
            reviewed: target.warnings.clone(),
            reason: reason.into(),
        };
        let request = move_to(old_ver, "Ошиблись при выборе карточки");
        let editor = actor_with(&[Permission::OrdersEdit]);
        assert!(matches!(
            c.decide_diagnostic(&editor, accepted.id, request.clone())
                .await,
            Err(CoreError::Forbidden(Permission::OrdersDelete))
        ));
        assert!(
            c.decide_diagnostic(&a, accepted.id, move_to(old_ver, " "))
                .await
                .is_err()
        );
        assert!(
            c.decide_diagnostic(&a, accepted.id, move_to(old_ver + 1, "Обмен"))
                .await
                .is_err()
        );
        assert!(
            c.decide_diagnostic(&a, accepted.id, approve(&target))
                .await
                .is_err()
        );
        let moved = c
            .decide_diagnostic(&a, accepted.id, request.clone())
            .await?;
        assert_eq!(moved.order_id, Some(to));
        assert_eq!(moved.note, accepted.note);
        assert_eq!(
            c.decide_diagnostic(&a, accepted.id, request.clone())
                .await?,
            moved
        );
        // Оба сотрудника видели одну версию до начала переноса.
        for wrong in [
            move_to(old_ver, "Перенос по просьбе клиента"),
            move_to(old_ver + 1, "Ошиблись при выборе карточки"),
        ] {
            assert!(matches!(
                c.decide_diagnostic(&a, accepted.id, wrong).await,
                Err(CoreError::Conflict { .. })
            ));
        }
        let colleague = mw_core::Actor::unrestricted("Другой мастер");
        assert!(matches!(
            c.decide_diagnostic(&colleague, accepted.id, request).await,
            Err(CoreError::Conflict { .. })
        ));
        assert_eq!(c.diagnostics(&a, card(from)).await?.total, 0);
        assert_eq!(c.diagnostics(&a, card(to)).await?.total, 1);
        assert_eq!(c.diagnostic_original(&a, moved.id).await?, file(3));
        assert_eq!(history(c, from).await.len(), 2);
        let audit = history(c, to).await;
        assert_eq!(audit.len(), 1);
        assert!(audit[0].summary.contains("Ошиблись при выборе карточки"));
        assert_eq!(
            c.import_diagnostic(&a, None, file(3)).await?.order_id,
            Some(to)
        );
        assert!(
            c.list_audit(
                &actor_with(&[]),
                &AuditFilter {
                    order_id: Some(from),
                    action_prefix: Some("order.diagnostic".into()),
                    ..Default::default()
                },
                50,
                0
            )
            .await?
            .items
            .is_empty()
        );
        let item = c.import_diagnostic(&a, Some(to), file(7)).await?;
        let check = c.diagnostic_target(&a, item.id, None).await?;
        let (accepted, rejected) = tokio::join!(
            c.decide_diagnostic(&a, item.id, approve(&check)),
            c.decide_diagnostic(&a, item.id, reject(&item))
        );
        assert_ne!(accepted.is_ok(), rejected.is_ok());
        assert_eq!(
            c.diagnostic_original(&a, item.id).await.is_ok(),
            accepted.is_ok()
        );
    }
    Ok(())
}

#[tokio::test]
async fn page_groups_revisions_and_limits_ambiguous_orders_without_loading_the_files()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let card_row = c.create_order(&a, laptop()).await?;
        for revision in 1..=25 {
            let item = edited(3, |r| {
                r.revision = revision;
                r.order = Some(pcd::Order::Barcode(card_row.barcode.clone()));
            });
            c.import_diagnostic(&a, None, item).await?;
        }
        let (logged, log) = logged_core(&t).await;
        log.take();
        let inbox = logged
            .diagnostics(
                &a,
                DiagnosticFilter {
                    order_id: None,
                    offset: 10,
                    limit: 10,
                },
            )
            .await?;
        let statements = log.take();
        assert!(
            statements
                .iter()
                .filter(|s| s.sql.starts_with("SELECT"))
                .count()
                <= 6
        );
        assert!(
            statements
                .iter()
                .all(|s| !s.sql.contains("diagnostic_chunks"))
        );
        assert_eq!(inbox.total, 25);
        assert_eq!(inbox.items.len(), 10);
        assert_eq!(inbox.items[0].receipt.revision, 15);
        assert!(
            inbox
                .items
                .iter()
                .all(|e| e.latest_revision == 25 && e.suggested_order_id == Some(card_row.id))
        );
        let id = inbox.items[0].receipt.id;
        let before = c.diagnostic_target(&a, id, None).await?;
        copy_orders(&t, card_row.id, 23).await;
        assert_validation(
            c.decide_diagnostic(&a, id, approve(&before)).await,
            &[("reviewed", "mismatch")],
        );
        let ambiguous = c.diagnostic_target(&a, id, None).await?;
        assert!(ambiguous.more_matches && ambiguous.selected.is_none());
        assert_eq!(ambiguous.matches.len(), 20);
        let waiting = c.diagnostics(&a, card(card_row.id)).await?.waiting;
        assert_eq!(waiting.len(), 25);
        assert!(waiting.iter().all(|e| e.suggested_order_id.is_none()));
        let explicit = c.diagnostic_target(&a, id, Some(card_row.id)).await?;
        assert_eq!(explicit.warnings, [W::AmbiguousBarcode, W::OlderRevision]);
        let accepted = c.decide_diagnostic(&a, id, approve(&explicit)).await?;
        let approved = c.diagnostics(&a, card(card_row.id)).await?;
        assert_eq!((approved.total, approved.waiting.len()), (1, 24));
        assert_eq!(approved.items[0].latest_revision, 25);
        t.clock.advance(Duration::days(14));
        assert_eq!(
            c.diagnostics(&a, DiagnosticFilter::default()).await?.total,
            0
        );
        let page = c.diagnostics(&a, card(card_row.id)).await?;
        assert!(page.waiting.is_empty());
        assert_eq!(page.items[0].latest_revision, accepted.revision);
    }
    Ok(())
}

#[tokio::test]
async fn idle_diagnostic_maintenance_does_not_compete_with_an_update() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let id = c.import_diagnostic(&admin(), None, file(3)).await?.id;
        let updating = c.reserve_replacement()?;
        assert_eq!(c.prune_diagnostics().await?, 0);
        t.clock.advance(Duration::days(14));
        assert!(matches!(
            c.prune_diagnostics().await,
            Err(CoreError::Unavailable(_))
        ));
        assert_eq!(
            diagnostic::Entity::find_by_id(id)
                .one(c.db())
                .await?
                .unwrap()
                .state,
            "pending"
        );
        drop(updating);
        assert_eq!(c.prune_diagnostics().await?, 1);
    }
    Ok(())
}
