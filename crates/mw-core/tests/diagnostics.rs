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
