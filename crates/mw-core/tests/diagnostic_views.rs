#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;
#[path = "common/diagnostics.rs"]
mod fixtures;
use common::*;
use fixtures::{edited, file};
use mw_core::{Core, CoreError, DiagnosticDecision, DiagnosticReceipt, DiagnosticTone};
use mw_db::entity::diagnostic_chunk;
use mw_domain::permission::Permission;
use sea_orm::{ActiveModelTrait, Set};

async fn accept(c: &Core, id: i64, order_id: i64) -> Result<DiagnosticReceipt, CoreError> {
    let a = admin();
    let review = c.diagnostic_target(&a, id, Some(order_id)).await?;
    c.decide_diagnostic(
        &a,
        id,
        DiagnosticDecision::Accept {
            version: review.receipt.version,
            order_id,
            order_version: review.selected.unwrap().version,
            reviewed: review.warnings,
            note: String::new(),
        },
    )
    .await
}

#[tokio::test]
async fn diagnostic_views() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let card = c.create_order(&a, sample_new_order()).await?;
        let other = c.create_order(&a, sample_new_order()).await?;
        let first = c.import_diagnostic(&a, Some(card.id), file(1)).await?;
        let second = c.import_diagnostic(&a, Some(card.id), file(2)).await?;
        let view = c.diagnostic_view(&a, first.id).await?;
        assert_eq!(view.receipt, first);
        assert!(view.note.contains("До чистки"));
        assert_eq!(view.groups.len(), 7);
        assert_eq!(view.channels.len(), 4);
        assert_eq!(view.checks.len(), 2);
        assert!(
            view.checks
                .iter()
                .any(|e| e.details.iter().any(|d| d.value.contains("1280 × 720")))
        );
        let gpu = &view.devices[1];
        assert_eq!(gpu.name, "Demo Graphics 8");
        assert!(gpu.details.iter().any(|v| v.value == "demo.inf"));
        assert!(view.devices.iter().any(|d| d.status.contains("код 28")));
        assert!(view.properties.iter().any(|p| p.value == "Windows 11"));
        assert!(view.profile.iter().any(|p| p.value == "demo-1"));
        assert_eq!(view.events.len(), 1);
        assert_eq!(view.channels[0].max, Some(96.));
        assert_eq!(view.channels[0].unit, "°C");
        let chart = c.diagnostic_series(&a, first.id, 0).await?;
        let points = chart.points;
        assert_eq!(points.len(), 901);
        assert_eq!(points[0].ms, 0);
        assert_eq!(points.last().unwrap().ms, 900000);
        assert_eq!(chart.channel.start_ms, 45000);
        assert_eq!(chart.channel.gaps, 0);
        assert_eq!(chart.phases[1].label, "Нагрузка");
        assert_eq!(
            (chart.phases[1].start_ms, chart.phases[1].end_ms),
            (120000, 720000)
        );
        assert!(c.diagnostic_series(&a, first.id, u32::MAX).await.is_err());
        assert!(
            c.diagnostic_comparison(&a, first.id, second.id, card.id)
                .await
                .is_err()
        );
        let approved = accept(c, first.id, card.id).await?;
        let pair = c
            .diagnostic_comparison(&a, first.id, second.id, card.id)
            .await?;
        assert_eq!(pair.before, approved);
        assert_eq!(pair.after, second);
        assert!(!pair.needs_confirmation);
        assert!(pair.issues.is_empty());
        assert!(!pair.conditions.is_empty());
        assert!(
            pair.devices
                .iter()
                .any(|d| d.note.contains("Экземпляр не подтверждён"))
        );
        assert!(
            pair.devices
                .iter()
                .any(|d| d.note.contains("Драйвер установлен"))
        );
        let cpu = &pair.metrics[0];
        let gpu = &pair.metrics[1];
        assert_eq!(cpu.delta, Some(-22.0));
        assert_eq!(gpu.delta, Some(-15.0));
        assert_eq!(cpu.before.as_ref().unwrap().max, Some(96.0));
        assert_eq!(cpu.after.as_ref().unwrap().max, Some(74.0));
        assert_eq!(cpu.before.as_ref().unwrap().index, 0);
        assert!(
            c.diagnostic_comparison(&a, first.id, first.id, card.id)
                .await
                .is_err()
        );
        assert!(
            c.diagnostic_comparison(&a, first.id, second.id, other.id)
                .await
                .is_err()
        );
        let weak = actor_with(&[Permission::ClientsView]);
        assert!(c.diagnostic_view(&weak, first.id).await.is_err());
        assert!(c.diagnostic_series(&weak, first.id, 0).await.is_err());
        assert!(
            c.diagnostic_comparison(&weak, first.id, second.id, card.id)
                .await
                .is_err()
        );
        accept(c, second.id, other.id).await?;
        assert!(
            c.diagnostic_comparison(&a, first.id, second.id, card.id)
                .await
                .is_err()
        );
    }
    Ok(())
}

#[tokio::test]
async fn details_include_extra_keys_failed_attempts_and_missing_sensor_samples()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let keys = c.import_diagnostic(&a, None, file(3)).await?.id;
        let keyboard = c.diagnostic_view(&a, keys).await?;
        assert!(keyboard.channels.is_empty());
        assert!(keyboard.receipt.summary.as_ref().unwrap().demo);
        assert!(
            keyboard
                .highlights
                .iter()
                .any(|e| e.tone == DiagnosticTone::Problem)
        );
        assert!(c.diagnostic_series(&a, keys, 0).await.is_err());
        let check = &keyboard.checks[0];
        assert!(check.latest && check.confirmed);
        assert_eq!(check.tone, DiagnosticTone::Problem);
        for key in ["F13", "Неизвестная клавиша"] {
            assert!(check.details.iter().any(|row| row.label == key));
        }
        for status in ["Залипает", "Нет отклика"] {
            assert!(check.details.iter().any(|row| row.value == status));
        }
        let full = c.import_diagnostic(&a, None, file(5)).await?.id;
        let attempts = c.diagnostic_view(&a, full).await?;
        assert!(
            attempts
                .highlights
                .iter()
                .any(|h| h.label.contains("Звук справа") && h.value.contains("Не работает"))
        );
        let right = attempts
            .checks
            .iter()
            .filter(|c| c.title == "Звук справа")
            .collect::<Vec<_>>();
        assert_eq!(right.len(), 2);
        assert!(
            right
                .iter()
                .any(|c| c.latest && !c.confirmed && c.status == "Пропущено")
        );
        assert!(
            right
                .iter()
                .any(|c| !c.latest && c.confirmed && c.status == "Не работает")
        );
        let stop = c.import_diagnostic(&a, None, file(6)).await?.id;
        let view = c.diagnostic_view(&a, stop).await?;
        assert!(view.run.contains("потеря датчика"));
        assert!(
            view.events
                .iter()
                .any(|e| e.label.contains("защит") && e.at_ms == 349000)
        );
        let chart = c.diagnostic_series(&a, stop, 0).await?;
        assert!(chart.channel.gaps > 0);
        assert_eq!(
            chart.points.iter().filter(|p| p.value.is_none()).count(),
            chart.channel.gaps as usize
        );
        diagnostic_chunk::ActiveModel {
            diagnostic_id: Set(stop),
            part: Set(0),
            bytes: Set(vec![0; file(6).len()]),
        }
        .update(c.db())
        .await?;
        assert!(c.diagnostic_view(&a, stop).await.is_err());
        assert!(c.diagnostic_series(&a, stop, 0).await.is_err());
    }
    Ok(())
}

#[tokio::test]
async fn comparison_keeps_unmatched_data_and_never_computes_delta_for_different_sources_or_gaps()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let card = c.create_order(&a, sample_new_order()).await?;
        // Совпадения названия камеры недостаточно, чтобы считать дефект новым.
        let camera = |r: &mut pcd::Report| {
            r.devices[3].hardware_ids = vec!["DEMO-CAM".into()];
            r.devices[3].location = Some("camera-left".into());
        };
        let first = c
            .import_diagnostic(&a, Some(card.id), edited(1, camera))
            .await?;
        accept(c, first.id, card.id).await?;
        let changed = edited(2, |r| {
            camera(r);
            r.samples.remove(12);
            r.samples[15].values[0] = None;
            r.channels[3].source = "system_times".into();
            r.devices[1].hardware_ids = vec!["OTHER-GPU".into()];
            r.checks[0].status = pcd::CheckStatus::Failed;
            r.checks[0].details.moving_frames = Some(false);
        });
        let after = c.import_diagnostic(&a, Some(card.id), changed).await?.id;
        let pair = c
            .diagnostic_comparison(&a, first.id, after, card.id)
            .await?;
        assert!(
            pair.metrics
                .iter()
                .all(|m| m.delta.is_none() && m.reason.is_some())
        );
        assert!(
            pair.metrics[3]
                .reason
                .as_ref()
                .unwrap()
                .contains("источник")
        );
        assert!(pair.checks.iter().any(|c| c.note == "Новый дефект"));
        assert!(pair.metrics[1].after.is_some() && pair.metrics[1].before.is_some());
        assert_ne!(pair.metrics[1].reason, pair.metrics[0].reason);
        let line = c.diagnostic_series(&a, after, 0).await?;
        assert_eq!(line.channel.gaps, 2);
        assert_eq!(line.points[12].value, None);
        assert_eq!(line.points[16].value, None);
        assert_eq!(line.points[17].ms, 17000);
    }
    Ok(())
}
