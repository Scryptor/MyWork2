//! Приём и выдача — по времени и автору каждого действия.
#![allow(clippy::unwrap_used)]
mod common;

use chrono::{Duration, TimeZone, Utc};
use common::*;
use mw_core::{
    Actor, CoreError, HandoffActor, HandoffFilter, HandoffKind, HandoffSelection, HandoffSide,
    IssueRequest, LegacyWarrantyCase, OrderFilter, OrderPatch, OrderSort, PageRequest,
    SettingsPatch,
};
use mw_domain::permission::{Permission, PermissionSet};

async fn prepare(t: &TestCore) -> Result<(), CoreError> {
    t.core
        .update_settings(
            &admin(),
            SettingsPatch {
                issue_required: Some(vec![]),
                ..Default::default()
            },
        )
        .await?;
    Ok(())
}

#[tokio::test]
async fn handoffs_use_event_day_and_point() -> Result<(), CoreError> {
    for t in cores().await {
        prepare(&t).await?;
        let core = &t.core;
        let a = core.create_service_point(&admin(), "Приём").await?.id;
        let b = core.create_service_point(&admin(), "Выдача").await?.id;
        let first = make_master(core, "Анна").await;
        let second = make_master(core, "Игорь").await;
        let receiver = Actor::for_tests(Some(first), "Анна", PermissionSet::all());
        let issuer = Actor::for_tests(Some(second), "Игорь", PermissionSet::all());
        t.clock
            .set(Utc.with_ymd_and_hms(2026, 11, 30, 23, 59, 59).unwrap());
        let mut new = sample_new_order();
        new.service_point_id = Some(a);
        new.request_key = Some("ab".repeat(16));
        let o = core.create_order(&receiver, new.clone()).await?;
        let replay = core.create_order(&issuer, new).await?;
        assert_eq!(replay.received_by, o.received_by);
        assert_eq!(o.received_by.as_ref().unwrap().user_id, Some(first));
        let o = core
            .update_order(
                &issuer,
                o.id,
                o.version,
                OrderPatch {
                    pickup_point_id: Some(Some(b)),
                    ..Default::default()
                },
            )
            .await?;
        t.clock.advance(Duration::seconds(1));
        let o = core
            .issue_order_with(
                &issuer,
                o.id,
                o.version,
                IssueRequest {
                    stamp_issued_at: Some(false),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(o.issued_at, None);
        assert_eq!(o.issued_by.as_ref().unwrap().user_id, Some(second));
        let november = HandoffFilter {
            to: Some(o.received_at.date()),
            point_id: Some(a),
            device_type: Some("тЕлЕфОн".into()),
            ..Default::default()
        };
        let report = core.handoff_report(&admin(), &november).await?;
        assert_eq!((report.received, report.issued), (1, 0));
        assert_eq!(report.rows[0].person.user_id, Some(first));
        let december = HandoffFilter {
            from: Some(core.now().date()),
            point_id: Some(b),
            ..Default::default()
        };
        let report = core.handoff_report(&admin(), &december).await?;
        assert_eq!((report.received, report.issued), (0, 1));
        assert_eq!(report.rows[0].person.user_id, Some(second));
        let filter = OrderFilter {
            receiver: Some(HandoffActor::User(first)),
            issuer: Some(HandoffActor::User(second)),
            ..Default::default()
        };
        let listed = core
            .list_orders(&receiver, &filter, OrderSort::default(), 5, 0)
            .await?;
        assert_eq!(listed.total, 1);
        assert_eq!(listed.items[0].received_by, o.received_by);
        assert_eq!(listed.items[0].issued_by, o.issued_by);
        let unchanged = core
            .update_order(&receiver, o.id, 1, OrderPatch::default())
            .await?;
        assert_eq!(unchanged, o);
        assert_eq!(
            core.find_orders_by_barcode(&receiver, &o.barcode).await?[0].issued_by,
            o.issued_by
        );
        t.clock.advance(Duration::days(2));
        let at = core.now() - Duration::days(1);
        let reopened = core
            .accept_legacy_warranty_case(
                &issuer,
                o.id,
                o.version,
                LegacyWarrantyCase {
                    complaint: "Повтор".into(),
                    at: Some(at),
                },
            )
            .await?;
        assert_eq!(reopened.received_by.as_ref().unwrap().at, at);
        assert_eq!(reopened.issued_by, None);
        assert!(list_ids(&t, filter).await.is_empty());
        assert!(
            list_ids(
                &t,
                OrderFilter {
                    issuer: Some(HandoffActor::User(second)),
                    ..Default::default()
                }
            )
            .await
            .is_empty()
        );
        assert_eq!(
            list_ids(
                &t,
                OrderFilter {
                    receiver: Some(HandoffActor::User(second)),
                    ..Default::default()
                }
            )
            .await,
            [o.id]
        );
        let user = core
            .list_users(&admin())
            .await?
            .into_iter()
            .find(|u| u.id == first)
            .unwrap();
        core.update_user(
            &admin(),
            first,
            user.version,
            mw_core::UserPatch {
                active: Some(false),
                ..Default::default()
            },
        )
        .await?;
        assert_eq!(
            core.handoff_report(&admin(), &november).await?.rows[0]
                .person
                .user_id,
            Some(first)
        );
        let selection = HandoffSelection {
            filter: Default::default(),
            actor: HandoffActor::User(second),
            side: None,
        };
        let page = core
            .handoff_details(&admin(), &selection, PageRequest::default())
            .await?;
        assert_eq!(page.total, 2);
        assert_eq!(page.items[0].kind, HandoffKind::Warranty);
        assert_eq!(page.items[1].kind, HandoffKind::Issue);
        let filter = OrderFilter {
            handoff: Some(selection),
            ..Default::default()
        };
        assert_eq!(list_ids(&t, filter.clone()).await, [o.id]);
        assert!(matches!(
            core.list_orders(&user_actor(first), &filter, OrderSort::default(), 5, 0)
                .await,
            Err(CoreError::Forbidden(Permission::ReportsView))
        ));
        assert_eq!(core.handoff_people(&user_actor(first)).await?.len(), 2);
        core.delete_order(&issuer, o.id, reopened.version).await?;
        assert!(
            core.handoff_report(&admin(), &Default::default())
                .await?
                .rows
                .is_empty()
        );
        assert!(core.handoff_people(&issuer).await?.is_empty());
    }
    Ok(())
}

#[tokio::test]
async fn handoffs_group_by_user_id_and_link_distinct_orders() -> Result<(), CoreError> {
    for t in cores().await {
        prepare(&t).await?;
        let a = make_master(&t.core, "Первый").await;
        let b = make_master(&t.core, "Второй").await;
        let user = |id, name| Actor::for_tests(Some(id), name, PermissionSet::all());
        let mut ids = Vec::new();
        for n in 0..3 {
            let actor = user(a, if n == 0 { "Старое" } else { "Саша" });
            let o = t.core.create_order(&actor, sample_new_order()).await?;
            ids.push(o.id);
            t.core.issue_order(&actor, o.id, o.version).await?;
        }
        let o = t
            .core
            .create_order(&user(b, "Саша"), sample_new_order())
            .await?;
        t.core
            .issue_order(&Actor::unrestricted("Без входа"), o.id, o.version)
            .await?;
        let report = t.core.handoff_report(&admin(), &Default::default()).await?;
        assert_eq!(report.rows.len(), 3);
        assert_eq!((report.received, report.issued), (4, 4));
        let row = report
            .rows
            .iter()
            .find(|r| r.person.user_id == Some(a))
            .unwrap();
        assert_eq!((row.received, row.issued), (3, 3));
        assert_eq!(row.person.name, "Саша");
        let mut selection = HandoffSelection {
            filter: Default::default(),
            actor: HandoffActor::User(a),
            side: None,
        };
        let page = |offset| PageRequest { limit: 5, offset };
        let first = t
            .core
            .handoff_details(&admin(), &selection, page(0))
            .await?;
        let second = t
            .core
            .handoff_details(&admin(), &selection, page(5))
            .await?;
        assert_eq!(first.total, 6);
        assert_eq!(first.items.len(), 5);
        assert_eq!(second.items.len(), 1);
        assert!(first.items[4].id > second.items[0].id);
        assert_eq!(
            list_ids(
                &t,
                OrderFilter {
                    handoff: Some(selection.clone()),
                    ..Default::default()
                }
            )
            .await,
            ids.into_iter().rev().collect::<Vec<_>>()
        );
        selection.side = Some(HandoffSide::Intake);
        assert_eq!(
            t.core
                .handoff_details(&admin(), &selection, page(0))
                .await?
                .total,
            3
        );
        selection.actor = HandoffActor::Open;
        selection.side = Some(HandoffSide::Issue);
        assert_eq!(
            t.core
                .handoff_details(&admin(), &selection, page(0))
                .await?
                .items[0]
                .order_id,
            o.id
        );
        assert_eq!(
            list_ids(
                &t,
                OrderFilter {
                    issuer: Some(HandoffActor::Open),
                    ..Default::default()
                }
            )
            .await,
            [o.id]
        );
    }
    Ok(())
}
