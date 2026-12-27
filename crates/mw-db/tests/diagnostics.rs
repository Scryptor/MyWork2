//! Исходный ZIP и квитанция должны переноситься без потери нулей и границ частей.
mod common;
use crate::common::assert_constraint;
use chrono::{Duration, SubsecRound};
use mw_db::entity::{diagnostic, diagnostic_chunk};
use mw_db::testing::{all_backends, all_backends_up_to};
use mw_db::transfer::{check_schema, copy_records};
use sea_orm::{ActiveModelTrait, DbBackend, DbErr, EntityTrait, QueryOrder, Set, TransactionTrait};
use sqlx::error::ErrorKind::{CheckViolation, ForeignKeyViolation, UniqueViolation};

fn receipt(ticket: &str, revision: i64) -> diagnostic::ActiveModel {
    let at = chrono::DateTime::UNIX_EPOCH.naive_utc();
    diagnostic::ActiveModel {
        receipt: Set(ticket.to_owned()),
        report_id: Set("12ac347e-9fd9-45f1-b236-000000000001".to_owned()),
        revision: Set(revision),
        sha256: Set("7d".repeat(32)),
        target_hash: Set("08".repeat(32)),
        source: Set("file".to_owned()),
        state: Set("pending".to_owned()),
        size: Set(524),
        summary: Set(Some("{}".to_owned())),
        received_at: Set(at),
        received_utc: Set(at),
        ..Default::default()
    }
}

fn chunk(diagnostic_id: i64, part: i32) -> diagnostic_chunk::ActiveModel {
    diagnostic_chunk::ActiveModel {
        diagnostic_id: Set(diagnostic_id),
        part: Set(part),
        bytes: Set(vec![0, part as u8, 255, 0]),
    }
}

#[tokio::test]
async fn diagnostics_schema() -> Result<(), DbErr> {
    for (backend, db) in all_backends().await {
        let first = receipt("first", 1).insert(&db).await?;
        let duplicate = receipt("second", 1).insert(&db).await;
        assert_constraint(backend, UniqueViolation, duplicate);
        assert_constraint(
            backend,
            UniqueViolation,
            receipt("first", 2).insert(&db).await,
        );
        let other = receipt("another", 2).insert(&db).await?;
        let orphan = chunk(other.id + 1, 0).insert(&db).await;
        assert_constraint(backend, ForeignKeyViolation, orphan);

        let mut missing_order = receipt("missing", 3);
        missing_order.order_id = Set(Some(7));
        missing_order.state = Set("accepted".to_owned());
        assert_constraint(
            backend,
            ForeignKeyViolation,
            missing_order.insert(&db).await,
        );
        let mut forgotten_target = receipt("forgotten", 4);
        forgotten_target.state = Set("accepted".to_owned());
        assert_constraint(backend, CheckViolation, forgotten_target.insert(&db).await);

        let bytes = vec![0, 0, 255, 0];
        let restored = chunk(first.id, 0).insert(&db).await?;
        assert_eq!(restored.bytes, bytes);
        assert_constraint(
            backend,
            UniqueViolation,
            chunk(first.id, 0).insert(&db).await,
        );
        chunk(other.id, 0).insert(&db).await?;
        diagnostic::Entity::delete_by_id(first.id).exec(&db).await?;
        let kept = diagnostic_chunk::Entity::find().all(&db).await?;
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].diagnostic_id, other.id);
    }
    Ok(())
}

#[tokio::test]
async fn diagnostics_transfer() -> Result<(), DbErr> {
    for (source, db) in all_backends().await {
        check_schema(&db).await?;
        // SQLite сохраняет и остаток наносекунд, полученный с системных часов.
        let utc = chrono::DateTime::UNIX_EPOCH.naive_utc()
            + Duration::days(20463)
            + Duration::nanoseconds(123_456_700);
        let mut active = receipt("first", 1);
        active.received_utc = Set(utc);
        let original = active.insert(&db).await?;
        let mut rejected = receipt("old", 3);
        rejected.state = Set("rejected".into());
        rejected.size = Set(0);
        rejected.summary = Set(None);
        rejected.decided_utc = Set(Some(utc + Duration::nanoseconds(98)));
        let old = rejected.insert(&db).await?;
        diagnostic_chunk::Entity::insert_many((0..131).map(|i| chunk(original.id, i)))
            .exec_without_returning(&db)
            .await?;
        let expected = (0..131_u8).flat_map(|i| [0, i, 255, 0]).collect::<Vec<_>>();
        for (target, other) in all_backends_up_to(0).await {
            let tx = other.begin().await?;
            copy_records(&db, &tx).await?;
            tx.commit().await?;
            let got = diagnostic::Entity::find_by_id(original.id)
                .one(&other)
                .await?;
            let mut active = original.clone();
            let mut expired = old.clone();
            if other.get_database_backend() == DbBackend::Postgres {
                active.received_utc = active.received_utc.trunc_subsecs(6);
                expired.decided_utc = expired.decided_utc.map(|v| v.trunc_subsecs(6));
            }
            assert_eq!(got.as_ref(), Some(&active), "{source} → {target}");
            assert_eq!(
                diagnostic::Entity::find_by_id(old.id)
                    .one(&other)
                    .await?
                    .as_ref(),
                Some(&expired),
                "{source} → {target}"
            );
            let rows = diagnostic_chunk::Entity::find()
                .order_by_asc(diagnostic_chunk::Column::Part)
                .all(&other)
                .await?;
            let actual = rows
                .into_iter()
                .flat_map(|row| row.bytes)
                .collect::<Vec<_>>();
            assert_eq!(actual, expected, "{source} → {target}");
            assert!(receipt("next", 2).insert(&other).await?.id > original.id);
        }
    }
    Ok(())
}
