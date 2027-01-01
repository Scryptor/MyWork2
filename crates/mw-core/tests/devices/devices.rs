//! Связь фиксирует выбор сотрудника. Совпадение строки номера не связывает заказы.
#![allow(clippy::unwrap_used)]
use crate::common::{admin, cores, sample_bundle, sample_new_order};
use mw_core::{ClientRef, CoreError, DeviceSelection, ImportMode, NewOrder, Order};

fn again(o: &Order) -> NewOrder {
    let source = o.device.as_ref().unwrap();
    NewOrder {
        client: ClientRef::Existing(o.client_id),
        device: Some(DeviceSelection {
            device_id: source.device_id.clone(),
            device_version: source.device_version,
            confirm_open: false,
            related_order_id: None,
            related_version: None,
            warranty: false,
        }),
        malfunction: "Выключается".into(),
        ..sample_new_order()
    }
}

#[tokio::test]
async fn repeat_intake_keeps_the_selected_number_and_kind_and_rejects_a_stale_choice()
-> Result<(), CoreError> {
    use mw_core::SerialKind::{Imei, Sn};
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let first = c
            .create_order(
                a,
                NewOrder {
                    serial: "001234567890123".into(),
                    serial_kind: Some(Sn),
                    ..sample_new_order()
                },
            )
            .await?;
        let filter = DeviceFilter {
            client_id: Some(first.client_id),
            query: first.serial.clone(),
            serial_only: true,
        };
        let list = c.list_devices(a, &filter, PageRequest::default()).await?;
        assert_eq!(list.total, 1);
        let selected = &list.items[0];
        assert_eq!(selected.serial_kind, Some(Sn));
        assert_eq!(selected.serial, first.serial);
        let mut next = again(&first);
        next.serial = selected.serial.clone();
        next.serial_kind = selected.serial_kind;
        next.device.as_mut().unwrap().confirm_open = true;
        let second = c.create_order(a, next).await?;
        assert_eq!(second.serial_kind, Some(Sn));
        let mut stale = again(&second);
        stale.device.as_mut().unwrap().confirm_open = true;
        c.update_order(
            a,
            second.id,
            second.version,
            OrderPatch {
                serial_kind: Some(Some(Imei)),
                ..Default::default()
            },
        )
        .await?;
        assert!(matches!(
            c.create_order(a, stale).await,
            Err(CoreError::Conflict { .. })
        ));
        let history = c.device_history(a, first.id).await?;
        assert_eq!(history.device.serial_kind, Some(Imei));
        assert_eq!(history.device.serial, first.serial);
        assert!(history.device.previous_serials.is_empty());
        assert_eq!(c.get_order(a, first.id).await?.serial_kind, Some(Sn));
    }
    Ok(())
}

#[tokio::test]
async fn separate_without_number_reuse_is_explicit_and_idempotent() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let first = c
            .create_order(
                a,
                NewOrder {
                    device_password: "Только здесь".into(),
                    internal_comment: "Заметка".into(),
                    ..sample_new_order()
                },
            )
            .await?;
        let other = c
            .create_order(
                a,
                NewOrder {
                    client: ClientRef::Existing(first.client_id),
                    ..sample_new_order()
                },
            )
            .await?;
        let key = &first.device.as_ref().unwrap().device_id;
        assert_ne!(&other.device.unwrap().device_id, key);
        let mut next = again(&first);
        next.request_key = Some("intake-2".into());
        assert!(matches!(
            c.create_order(a, next.clone()).await,
            Err(CoreError::Validation(_))
        ));
        next.device.as_mut().unwrap().confirm_open = true;
        let (second, replay) = c.create_order_marked(a, next.clone()).await?;
        assert!(!replay);
        assert_ne!(second.id, first.id);
        assert_eq!(&second.device.as_ref().unwrap().device_id, key);
        assert_eq!(
            (
                second.device_password.as_str(),
                second.internal_comment.as_str()
            ),
            ("", "")
        );
        assert_ne!(second.barcode, first.barcode);
        assert_eq!(
            c.create_order_marked(a, next.clone()).await?,
            (second, true)
        );
        next.request_key = Some("intake-3".into());
        assert!(matches!(
            c.create_order(a, next).await,
            Err(CoreError::Conflict { .. })
        ));
        let mut wrong = again(&c.get_order(a, first.id).await?);
        let link = wrong.device.as_mut().unwrap();
        link.confirm_open = true;
        link.related_order_id = Some(other.id);
        assert!(matches!(
            c.create_order(a, wrong).await,
            Err(CoreError::Validation(_))
        ));
    }
    Ok(())
}

#[tokio::test]
async fn imported_orders_receive_independent_devices() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let mut bundle = sample_bundle();
        for order in &mut bundle.orders {
            order.client_id = 7;
            order.serial = if order.id == 10 {
                "тр-000123"
            } else {
                "ТР-000123"
            }
            .into();
        }
        bundle.orders[0].work_done = "Заменён дисплей".into();
        bundle.orders[0].internal_comment = "Только для внутреннего журнала".into();
        c.import_bundle(a, bundle, ImportMode::IntoEmpty).await?;
        let before = c.get_order(a, 5).await?;
        let after = c.get_order(a, 10).await?;
        let history = c.device_history(a, 10).await?;
        assert_ne!(before.device.as_ref().unwrap().device_id, history.device.id);
        assert_eq!(history.device.visit_count, 1);
        assert_eq!(history.visits.len(), 1);
        let matches = &history.serial_matches;
        assert_eq!(matches.len(), 1, "Удалённый заказ скрыт");
        assert_eq!(matches[0].order_id, 5);
        assert_eq!(matches[0].work_done, "Заменён дисплей");
        assert_eq!(matches[0].version, before.version);
        assert_eq!(
            matches[0].device_id,
            before.device.as_ref().unwrap().device_id
        );
        assert!(
            !serde_json::to_string(&history)
                .unwrap()
                .contains("Только для внутреннего журнала")
        );
        assert_eq!(c.get_order(a, 10).await?, after);
        assert_eq!(c.get_order(a, 5).await?, before);
        c.change_device(a, after.id, after.version, target(&after, &before, true))
            .await?;
        let joined = c.device_history(a, 10).await?;
        assert_eq!(joined.visits.len(), 2);
        assert!(joined.serial_matches.is_empty());
    }
    Ok(())
}

use mw_core::{DeviceFilter, OrderPatch, PageRequest};

#[tokio::test]
async fn serial_matches_use_current_order_number_and_only_this_client() -> Result<(), CoreError> {
    use mw_core::SerialKind::{Imei, Sn};
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let number = "001234567890123";
        let first = c
            .create_order(
                a,
                NewOrder {
                    serial: number.into(),
                    serial_kind: Some(Sn),
                    ..sample_new_order()
                },
            )
            .await?;
        let own = |serial: &str, kind| NewOrder {
            serial: serial.into(),
            serial_kind: kind,
            client: ClientRef::Existing(first.client_id),
            ..sample_new_order()
        };
        let matched = c.create_order(a, own(number, None)).await?;
        let mut next = again(&matched);
        next.device.as_mut().unwrap().confirm_open = true;
        next.serial = number.into();
        let repeated = c.create_order(a, next).await?;
        let mut new_number = again(&repeated);
        new_number.device.as_mut().unwrap().confirm_open = true;
        new_number.serial = "SN-12345".into();
        let changed = c.create_order(a, new_number).await?;
        let unrelated = c
            .create_order(
                a,
                NewOrder {
                    serial: number.into(),
                    malfunction: "Другая заявка".into(),
                    ..sample_new_order()
                },
            )
            .await?;
        assert_ne!(first.client_id, unrelated.client_id);
        c.create_order(a, own(number, Some(Imei))).await?;
        c.create_order(a, own(&number[1..], None)).await?;
        c.create_order(a, own("00-1234567890123", None)).await?;
        let corrected = c.create_order(a, own(number, None)).await?;
        c.update_order(
            a,
            corrected.id,
            corrected.version,
            OrderPatch {
                serial: Some("SN-45678".into()),
                ..Default::default()
            },
        )
        .await?;

        let history = c
            .device_history_for(a, first.id, Some(first.client_id))
            .await?;
        let rows = &history.serial_matches;
        assert_eq!(
            rows.iter().map(|r| r.order_id).collect::<Vec<_>>(),
            [repeated.id, matched.id]
        );
        assert!(
            !serde_json::to_string(&history)
                .unwrap()
                .contains("Другая заявка")
        );
        for (order, client) in [
            (first.id, 0),
            (first.id, unrelated.client_id),
            (unrelated.id, first.client_id),
            (changed.id, first.client_id),
        ] {
            let history = c.device_history_for(a, order, Some(client)).await?;
            assert!(history.serial_matches.is_empty());
        }
    }
    Ok(())
}

#[tokio::test]
async fn old_serial_matches_first_private_history_and_deleted_orders() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let first = c
            .create_order(
                a,
                NewOrder {
                    serial: "мЫ-123456789012345".into(),
                    device_password: "ПинА".into(),
                    internal_comment: "СекретА".into(),
                    malfunction: "ЖалобаА".into(),
                    warranty: "УсловияА".into(),
                    ..sample_new_order()
                },
            )
            .await?;
        let first = c
            .update_order(
                a,
                first.id,
                first.version,
                OrderPatch {
                    serial: Some("Другой".into()),
                    work_done: Some("РаботаА".into()),
                    ..Default::default()
                },
            )
            .await?;
        c.update_settings(
            a,
            mw_core::SettingsPatch {
                issue_required: Some(vec![]),
                ..Default::default()
            },
        )
        .await?;
        let first = c.issue_order(a, first.id, first.version).await?;
        t.clock.advance(chrono::Duration::days(2));
        let mut next = again(&first);
        next.client = sample_new_order().client;
        next.serial = "Теперь".into();
        next.device.as_mut().unwrap().related_order_id = Some(first.id);
        let last = c.create_order(a, next).await?;
        let partial = c
            .create_order(
                a,
                NewOrder {
                    serial: "МЫ-1234567890123456".into(),
                    ..sample_new_order()
                },
            )
            .await?;
        let by_serial = DeviceFilter {
            query: " Мы-123456789012345 ".into(),
            serial_only: true,
            ..Default::default()
        };
        let result = c
            .list_devices(
                a,
                &by_serial,
                PageRequest {
                    limit: 1,
                    offset: 0,
                },
            )
            .await?;
        assert_eq!((result.total, result.items.len()), (2, 1));
        let best = &result.items[0];
        assert_eq!(
            (best.anchor_id, best.visit_count, best.open_order_id),
            (last.id, 2, Some(last.id))
        );
        assert_eq!(best.serial, "Теперь");
        assert!(best.previous_serials.contains(&first.serial));
        assert_eq!(
            c.list_devices(
                a,
                &by_serial,
                PageRequest {
                    limit: 1,
                    offset: 1
                }
            )
            .await?
            .items[0]
                .anchor_id,
            partial.id
        );
        let owned = c
            .list_devices(
                a,
                &DeviceFilter {
                    client_id: Some(first.client_id),
                    query: "samsung a52".into(),
                    ..Default::default()
                },
                PageRequest::default(),
            )
            .await?;
        assert_eq!(owned.items.len(), 1);
        assert_eq!(owned.items[0].anchor_id, first.id);
        assert_eq!(
            owned.items[0].received_at, first.received_at,
            "В списке клиента у номера его заказа — дата этого же приёма"
        );
        assert_eq!(best.received_at, last.received_at);
        let history = c.device_history(a, last.id).await?;
        assert_eq!(history.visits.len(), 2);
        assert_eq!(history.visits[0].related_order_id, Some(first.id));
        assert!(history.visits[1].other_client);
        assert!(history.visits[1].can_reference);
        assert!(history.device.active_warranties.is_empty());
        let anonymous = c.device_history_for(a, last.id, Some(0)).await?;
        assert_eq!(anonymous.visits.len(), history.visits.len());
        for (hidden, visit) in anonymous.visits.iter().zip(&history.visits) {
            assert_eq!(hidden.order_id, visit.order_id);
            assert!(hidden.other_client);
            assert!(hidden.details.is_none());
        }
        let json = serde_json::to_string(&history).unwrap();
        for secret in ["ПинА", "СекретА", "ЖалобаА", "УсловияА", "РаботаА"]
        {
            assert!(!json.contains(secret));
        }
        let own = serde_json::to_string(&c.device_history(a, first.id).await?).unwrap();
        assert!(own.contains("ЖалобаА") && own.contains("РаботаА"));
        assert!(!own.contains("СекретА") && !own.contains("ПинА"));
        c.delete_order(a, first.id, first.version).await?;
        assert_eq!(c.device_history(a, last.id).await?.visits.len(), 1);
        assert_eq!(
            c.list_devices(a, &by_serial, PageRequest::default())
                .await?
                .total,
            1
        );
        assert!(c.device_history(a, first.id).await.is_err());
    }
    Ok(())
}

#[tokio::test]
async fn imei_uses_all_digits_and_warranty_expires_per_visit() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        c.update_settings(
            a,
            mw_core::SettingsPatch {
                issue_required: Some(vec![]),
                ..Default::default()
            },
        )
        .await?;
        let first = c
            .create_order(
                a,
                NewOrder {
                    serial: "100001234567890".to_string(),
                    ..sample_new_order()
                },
            )
            .await?;
        let first = c.issue_order(a, first.id, first.version).await?;
        c.create_order(
            a,
            NewOrder {
                serial: "300001234567890".to_string(),
                ..sample_new_order()
            },
        )
        .await?;
        let filter = DeviceFilter {
            query: first.serial.clone(),
            ..Default::default()
        };
        let result = c.list_devices(a, &filter, PageRequest::default()).await?;
        assert_eq!(result.total, 1);
        assert_eq!(result.items[0].active_warranties[0].order_id, first.id);
        t.clock.advance(chrono::Duration::days(31));
        let history = c.device_history(a, first.id).await?;
        assert!(history.device.active_warranties.is_empty());
        assert!(history.visits[0].warranty_until.is_some());
    }
    Ok(())
}

use crate::common::actor_with;
use mw_core::{DeviceAction, DeviceChange};
use mw_domain::permission::Permission;

fn change(order: &Order, action: DeviceAction) -> DeviceChange {
    let r = order.device.as_ref().unwrap();
    DeviceChange {
        device_id: r.device_id.clone(),
        device_version: r.device_version,
        action,
    }
}
fn note(order: &Order, text: &str) -> DeviceChange {
    change(order, DeviceAction::Note { text: text.into() })
}
fn target(order: &Order, other: &Order, merge: bool) -> DeviceChange {
    let r = other.device.as_ref().unwrap();
    let target_id = r.device_id.clone();
    let target_version = r.device_version;
    change(
        order,
        if merge {
            DeviceAction::Merge {
                target_id,
                target_version,
            }
        } else {
            DeviceAction::Move {
                target_id,
                target_version,
            }
        },
    )
}

#[tokio::test]
async fn merge_keeps_notes_and_audit_and_requires_both_versions_and_permission()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let first = c.create_order(a, sample_new_order()).await?;
        let second = c.create_order(a, sample_new_order()).await?;
        let edit = &actor_with(&[Permission::OrdersEdit]);
        assert!(matches!(
            c.change_device(&actor_with(&[]), first.id, first.version, note(&first, "1"))
                .await,
            Err(CoreError::Forbidden(_))
        ));
        let orig = c
            .change_device(
                edit,
                first.id,
                first.version,
                note(&first, "  Новый корпус "),
            )
            .await?;
        assert!(matches!(
            c.change_device(a, first.id, first.version, note(&first, "Другое"))
                .await,
            Err(CoreError::Conflict { .. })
        ));
        let count = c
            .order_history(a, first.id, PageRequest::default())
            .await?
            .total;
        assert_eq!(
            c.change_device(a, first.id, first.version, note(&first, "Новый корпус"))
                .await?,
            orig
        );
        assert_eq!(
            c.order_history(a, first.id, PageRequest::default())
                .await?
                .total,
            count
        );
        let dest = c
            .change_device(a, second.id, second.version, note(&second, "Нет наклейки"))
            .await?;
        assert!(matches!(
            c.change_device(edit, orig.id, orig.version, target(&orig, &dest, true))
                .await,
            Err(CoreError::Forbidden(Permission::ClientsMerge))
        ));
        assert!(matches!(
            c.change_device(a, orig.id, orig.version, target(&orig, &second, true))
                .await,
            Err(CoreError::Conflict { .. })
        ));
        let joined = c
            .change_device(a, orig.id, orig.version, target(&orig, &dest, true))
            .await?;
        assert_eq!(
            joined.device.unwrap().device_id,
            dest.device.unwrap().device_id
        );
        let history = c.device_history(a, orig.id).await?;
        assert_eq!(history.visits.len(), 2);
        assert!(history.note.contains("Новый корпус") && history.note.contains("Нет наклейки"));
        assert_eq!(
            c.order_history(a, orig.id, PageRequest::default())
                .await?
                .items[0]
                .action,
            "order.device_merged"
        );
        assert_eq!(
            c.order_history(a, dest.id, PageRequest::default())
                .await?
                .items[0]
                .action,
            "order.device_merged"
        );
    }
    Ok(())
}

#[tokio::test]
async fn split_and_move_follow_their_serials_but_keep_the_related_pair_together()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let first = c.create_order(a, sample_new_order()).await?;
        let mut next = again(&first);
        next.device.as_mut().unwrap().confirm_open = true;
        next.serial = "A123456".into();
        let second = c.create_order(a, next).await?;
        let split = c
            .change_device(
                a,
                second.id,
                second.version,
                change(&second, DeviceAction::Detach),
            )
            .await?;
        assert!(
            c.device_history(a, first.id)
                .await?
                .device
                .previous_serials
                .is_empty()
        );
        assert_ne!(
            split.device.as_ref().unwrap().device_id,
            first.device.as_ref().unwrap().device_id
        );
        let dest = c.get_order(a, first.id).await?;
        let moved = c
            .change_device(a, split.id, split.version, target(&split, &dest, false))
            .await?;
        c.update_settings(
            a,
            mw_core::SettingsPatch {
                issue_required: Some(vec![]),
                ..Default::default()
            },
        )
        .await?;
        let first = c.issue_order(a, first.id, first.version).await?;
        let mut next = again(&c.get_order(a, moved.id).await?);
        let link = next.device.as_mut().unwrap();
        link.confirm_open = true;
        link.related_order_id = Some(first.id);
        let third = c.create_order(a, next).await?;
        for o in [c.get_order(a, first.id).await?, third] {
            assert!(matches!(
                c.change_device(a, o.id, o.version, change(&o, DeviceAction::Detach))
                    .await,
                Err(CoreError::Validation(_))
            ));
        }
        let history = c.device_history(a, first.id).await?;
        assert_eq!(history.visits.len(), 3);
        assert!(
            history
                .device
                .previous_serials
                .contains(&"A123456".to_string())
        );
    }
    Ok(())
}

#[tokio::test]
async fn stale_consent_cannot_follow_a_reopened_or_reclassified_order() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        c.update_settings(
            a,
            mw_core::SettingsPatch {
                issue_required: Some(vec![]),
                ..Default::default()
            },
        )
        .await?;
        let first = c.create_order(a, sample_new_order()).await?;
        let mut intake = again(&first);
        intake.device.as_mut().unwrap().confirm_open = true;
        let issued = c.issue_order(a, first.id, first.version).await?;
        let open = c
            .change_status(a, first.id, issued.version, first.status_id)
            .await?;
        assert!(
            matches!(
                c.create_order(a, intake).await,
                Err(CoreError::Conflict { .. })
            ),
            "{}: подтверждение устарело при повторном открытии",
            t.label
        );
        let mut intake = again(&open);
        intake.device.as_mut().unwrap().confirm_open = true;
        c.update_status(
            a,
            open.status_id,
            mw_core::StatusPatch {
                kind: Some(mw_domain::status::StatusKind::Issued),
                ..Default::default()
            },
        )
        .await?;
        assert!(
            matches!(
                c.create_order(a, intake).await,
                Err(CoreError::Conflict { .. })
            ),
            "{}: смена вида статуса",
            t.label
        );
    }
    Ok(())
}

#[tokio::test]
async fn repeat_refers_to_an_issued_repair_and_checks_the_selected_revision()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = &admin();
        let first = c.create_order(a, sample_new_order()).await?;
        let mut intake = again(&first);
        let link = intake.device.as_mut().unwrap();
        link.confirm_open = true;
        link.related_order_id = Some(first.id);
        link.related_version = Some(first.version);
        assert!(
            matches!(
                c.create_order(a, intake).await,
                Err(CoreError::Validation(_))
            ),
            "{}: текущий ремонт ещё не выдан",
            t.label
        );
        c.update_settings(
            a,
            mw_core::SettingsPatch {
                issue_required: Some(vec![]),
                ..Default::default()
            },
        )
        .await?;
        let issued = c.issue_order(a, first.id, first.version).await?;
        let mut intake = again(&issued);
        let link = intake.device.as_mut().unwrap();
        link.related_order_id = Some(issued.id);
        link.related_version = Some(first.version);
        assert!(
            matches!(
                c.create_order(a, intake.clone()).await,
                Err(CoreError::Conflict { .. })
            ),
            "{}: версия ремонта",
            t.label
        );
        intake.device.as_mut().unwrap().related_version = Some(issued.version);
        let child = c.create_order(a, intake).await?;
        assert_eq!(child.device.unwrap().related_order_id, Some(first.id));
        t.clock.advance(chrono::Duration::days(3));
        assert!(
            c.update_order(
                a,
                child.id,
                child.version,
                OrderPatch {
                    received_at: Some(first.received_at - chrono::Duration::days(1)),
                    ..Default::default()
                }
            )
            .await
            .is_err(),
            "Новый дефект нельзя датировать раньше выдачи"
        );
        assert!(
            c.update_order(
                a,
                issued.id,
                issued.version,
                OrderPatch {
                    issued_at: Some(Some(c.now())),
                    ..Default::default()
                }
            )
            .await
            .is_err(),
            "Первый заказ нельзя выдать позже повторного обращения"
        );
    }
    Ok(())
}
