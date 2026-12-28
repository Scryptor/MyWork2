use crate::common::{self, *};
use chrono::Duration;
use mw_core::{CoreError, IssueRequest, NewOrder, OrderPatch};
use mw_db::entity::order_handoff;
use mw_domain::money::Money;
use mw_domain::permission::Permission;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::json;

#[tokio::test]
async fn serial_kind_can_change_alone_survives_omission_and_clears_with_number()
-> Result<(), CoreError> {
    use mw_core::SerialKind::{Imei, Sn};
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let order = c
            .create_order(
                &a,
                NewOrder {
                    serial: "001234567890123".into(),
                    serial_kind: Some(Imei),
                    ..sample_new_order()
                },
            )
            .await?;
        let edit = async |version, data| {
            c.update_order(&a, order.id, version, serde_json::from_value(data).unwrap())
                .await
        };
        let sn = edit(order.version, json!({"serial_kind":"sn"})).await?;
        assert_eq!((sn.version, sn.serial_kind), (order.version + 1, Some(Sn)));
        assert_eq!(sn.serial, order.serial);
        assert!(sn.device.as_ref().unwrap().device_version > order.device.unwrap().device_version);
        assert_eq!(
            last_audit(c, order.id).await.details.unwrap()["changes"],
            json!({"serial_kind":["imei","sn"]})
        );
        assert_eq!(sn, edit(order.version, json!({"serial_kind":"sn"})).await?);
        let changed = edit(sn.version, json!({"serial":"000123456789012"})).await?;
        assert_eq!(changed.serial_kind, Some(Sn));
        let automatic = edit(changed.version, json!({"serial_kind":null})).await?;
        assert_eq!(automatic.serial_kind, None);
        assert_eq!(automatic.serial, changed.serial);
        let imei = edit(automatic.version, json!({"serial_kind":"imei"})).await?;
        assert_eq!(imei.serial_kind, Some(Imei));
        let cleared = edit(imei.version, json!({"serial":"  "})).await?;
        assert_eq!(cleared.serial, "");
        assert_eq!(cleared.serial_kind, None);
        assert_eq!(
            cleared,
            edit(cleared.version, json!({"serial_kind":"sn"})).await?
        );
        assert_eq!(cleared, c.get_order(&a, order.id).await?);
    }
    Ok(())
}

#[tokio::test]
async fn visibility_requires_both_rights_a_later_transition_and_an_exclusive_patch()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let order = c.create_order(&a, sample_new_order()).await?;
        let id = order.id;
        t.clock.advance(Duration::minutes(20));
        let second = c
            .change_status(
                &a,
                id,
                order.version,
                status_id_by_name(c, "Согласовано").await,
            )
            .await?;
        let audit_id = c.order_history(&a, id, Default::default()).await?.items[0].id;
        let patch = OrderPatch {
            status_visibility: Some(mw_core::StatusVisibilityPatch {
                audit_id,
                hidden: true,
            }),
            ..Default::default()
        };
        let other = c.create_order(&a, sample_new_order()).await?;
        let ready = status_id_by_name(c, "Готов").await;
        let other = c.change_status(&a, other.id, other.version, ready).await?;
        for card in [&second, &other] {
            assert_validation(
                c.update_order(&a, card.id, card.version, patch.clone())
                    .await,
                &[("status_visibility", "invalid")],
            );
        }
        // Перевод часов не меняет порядок переходов.
        t.clock.advance(Duration::minutes(-10));
        let third = c.change_status(&a, id, second.version, ready).await?;
        for (have, missing) in [
            (Permission::OrdersEdit, Permission::OrderDatesEdit),
            (Permission::OrderDatesEdit, Permission::OrdersEdit),
        ] {
            assert!(
                matches!(c.update_order(&actor_with(&[have]), id, third.version, patch.clone()).await,
                Err(CoreError::Forbidden(p)) if p == missing)
            );
        }
        let mixed = OrderPatch {
            brand: Some(third.brand.clone()),
            ..patch.clone()
        };
        assert_validation(
            c.update_order(&a, id, third.version, mixed).await,
            &[("status_visibility", "invalid")],
        );
        assert!(
            matches!(c.update_order(&a, id, second.version, patch.clone()).await,
            Err(CoreError::Conflict {current_version, ..}) if current_version == third.version)
        );
        assert_eq!(third, c.get_order(&a, id).await?);
        assert_eq!(count_audit(c, "order.status_visibility").await, 0);
        let hidden = c.update_order(&a, id, third.version, patch).await?;
        assert!(hidden.status_dates.is_empty());
        assert_eq!(hidden.version, third.version + 1);
    }
    Ok(())
}

#[tokio::test]
async fn card_and_status_times_are_read_from_one_version() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let o = c.create_order(&a, sample_new_order()).await?;
        let ready = status_id_by_name(c, "Готов").await;
        t.clock.advance(Duration::hours(2));
        let original = c.change_status(&a, o.id, o.version, ready).await?;
        let audit_id = c
            .order_history(&a, o.id, mw_core::PageRequest::default())
            .await?
            .items[0]
            .id;
        let at = |version| o.received_at + Duration::minutes(version);
        let edit = async {
            for version in original.version..original.version + 12 {
                c.update_order(
                    &a,
                    o.id,
                    version,
                    OrderPatch {
                        status_date: Some(mw_core::StatusDatePatch {
                            audit_id,
                            at: at(version + 1),
                        }),
                        ..Default::default()
                    },
                )
                .await?;
            }
            Ok::<_, CoreError>(())
        };
        let read = async {
            for _ in 0..24 {
                let card = c.get_order(&a, o.id).await?;
                assert_eq!(
                    card.status_dates.first().map(|d| d.at),
                    (card.version > original.version).then(|| at(card.version)),
                    "{}: версия {}",
                    t.label,
                    card.version
                );
            }
            Ok::<_, CoreError>(())
        };
        tokio::try_join!(edit, read)?;
    }
    Ok(())
}

#[tokio::test]
async fn patch_bumps_version_audits_diff_and_masks_password() -> Result<(), CoreError> {
    for t in cores().await {
        let o = t.core.create_order(&admin(), sample_new_order()).await?;
        let u = t
            .core
            .update_order(
                &admin(),
                o.id,
                1,
                OrderPatch {
                    brand: Some("Apple".into()),
                    device_password: Some("1234".into()),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!((u.brand.as_str(), u.version), ("Apple", 2));
        let last = last_audit(&t.core, o.id).await;
        assert_eq!(last.action, "order.updated");
        assert_eq!(last.summary, "Изменено: бренд, пароль устройства");
        assert_eq!(
            last.details.clone().unwrap()["changes"]["brand"],
            json!(["Samsung", "Apple"])
        );
        assert_eq!(
            last.details.unwrap()["changes"]["device_password"],
            json!(["***", "***"])
        );
        assert!(
            !serde_json::to_string(&last_audit(&t.core, o.id).await.details)
                .unwrap()
                .contains("1234")
        );
        assert_eq!(
            t.core
                .update_order(&admin(), o.id, 2, OrderPatch::default())
                .await?
                .version,
            2
        );

        // stale_version_is_conflict_and_first_edit_survives
        let stale = t
            .core
            .update_order(
                &admin(),
                o.id,
                1,
                OrderPatch {
                    model: Some("A53".into()),
                    ..Default::default()
                },
            )
            .await;
        assert!(matches!(
            stale,
            Err(CoreError::Conflict {
                current_version: 2,
                ..
            })
        ));
        assert_eq!(t.core.get_order(&admin(), o.id).await?.model, "A52");

        // dates_need_extra_permission
        let editor = actor_with(&[Permission::OrdersEdit]);
        let patch = OrderPatch {
            received_at: Some(o.received_at - Duration::days(1)),
            ..Default::default()
        };
        assert!(matches!(
            t.core.update_order(&editor, o.id, 2, patch.clone()).await,
            Err(CoreError::Forbidden(Permission::OrderDatesEdit))
        ));
        assert!(t.core.update_order(&admin(), o.id, 2, patch).await.is_ok());
    }
    Ok(())
}

#[tokio::test]
async fn large_patterns_survive_create_update_and_reload_without_exposing_points_in_audit()
-> Result<(), CoreError> {
    for t in cores().await {
        let order = t
            .core
            .create_order(
                &admin(),
                NewOrder {
                    device_pattern: "4:1,6,11,16".into(),
                    ..sample_new_order()
                },
            )
            .await?;
        assert_eq!(
            t.core.get_order(&admin(), order.id).await?.device_pattern,
            "4:1,6,11,16",
            "{}",
            t.label
        );
        t.core
            .update_order(
                &admin(),
                order.id,
                order.version,
                OrderPatch {
                    device_pattern: Some("5:1,7,13,19,25".into()),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(
            t.core.get_order(&admin(), order.id).await?.device_pattern,
            "5:1,7,13,19,25",
            "{}",
            t.label
        );
        let details = last_audit(&t.core, order.id).await.details.unwrap();
        assert_eq!(details["changes"]["device_pattern"], json!(["***", "***"]));
    }
    Ok(())
}

#[tokio::test]
async fn the_pattern_key_is_saved_and_masked_in_history() -> Result<(), CoreError> {
    for t in cores().await {
        let o = t.core.create_order(&admin(), sample_new_order()).await?;
        let u = t
            .core
            .update_order(
                &admin(),
                o.id,
                o.version,
                OrderPatch {
                    device_pattern: Some("15963".into()),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(u.device_pattern, "15963", "{}", t.label);
        assert_eq!(
            t.core.get_order(&admin(), o.id).await?.device_pattern,
            "15963"
        );
        let last = last_audit(&t.core, o.id).await;
        assert_eq!(last.action, "order.updated", "{}", t.label);
        assert_eq!(last.summary, "Изменено: графический ключ", "{}", t.label);
        let details = last.details.unwrap();
        assert_eq!(details["changes"]["device_pattern"], json!(["***", "***"]));
        assert!(
            !serde_json::to_string(&details).unwrap().contains("15963"),
            "{}: {details}",
            t.label
        );

        // Тот же ключ — правки нет; очистка — снова запись с маской.
        let same = t
            .core
            .update_order(
                &admin(),
                o.id,
                u.version,
                OrderPatch {
                    device_pattern: Some("15963".into()),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(same.version, u.version, "{}", t.label);
        let cleared = t
            .core
            .update_order(
                &admin(),
                o.id,
                u.version,
                OrderPatch {
                    device_pattern: Some(String::new()),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(cleared.device_pattern, "", "{}", t.label);
        let last = last_audit(&t.core, o.id).await;
        assert_eq!(last.summary, "Изменено: графический ключ", "{}", t.label);
        assert_eq!(
            last.details.unwrap()["changes"]["device_pattern"],
            json!(["***", "***"])
        );
    }
    Ok(())
}

#[tokio::test]
async fn a_short_pattern_is_rejected() -> Result<(), CoreError> {
    for t in cores().await {
        let o = t.core.create_order(&admin(), sample_new_order()).await?;
        assert_validation(
            t.core
                .update_order(
                    &admin(),
                    o.id,
                    o.version,
                    OrderPatch {
                        device_pattern: Some("158".into()),
                        ..Default::default()
                    },
                )
                .await,
            &[("device_pattern", "invalid")],
        );
        assert_eq!(t.core.get_order(&admin(), o.id).await?, o, "{}", t.label);
        assert_validation(
            t.core
                .create_order(
                    &admin(),
                    NewOrder {
                        device_pattern: "158".into(),
                        ..sample_new_order()
                    },
                )
                .await,
            &[("device_pattern", "invalid")],
        );
        assert_eq!(
            count_audit(&t.core, "order.created").await,
            1,
            "{}",
            t.label
        );
    }
    Ok(())
}

#[tokio::test]
async fn issue_requires_the_default_set_and_keeps_first_issue_date() -> Result<(), CoreError> {
    for t in cores().await {
        let o = t.core.create_order(&admin(), sample_new_order()).await?;
        assert_validation(
            t.core.issue_order(&admin(), o.id, 1).await,
            &[
                ("final_price", "required_for_issue"),
                ("master", "required_for_issue"),
                ("work_done", "required_for_issue"),
            ],
        );
        let o = t
            .core
            .update_order(
                &admin(),
                o.id,
                1,
                OrderPatch {
                    master_user_id: Some(Some(make_master(&t.core, "Антон").await)),
                    work_done: Some("Замена дисплея".into()),
                    final_price: Some(Some(mw_domain::money::Money::from_kopecks(100_000))),
                    ..Default::default()
                },
            )
            .await?;
        let first =
            common::settlements::issue_on_credit(&t.core, &admin(), o.id, o.version).await?;
        assert_eq!(first.issued_at.unwrap().to_string(), "2026-11-11 09:00:00");
        t.clock.advance(Duration::days(10));
        let warranty = status_id_by_name(&t.core, "Принят по гарантии").await;
        assert!(
            t.core
                .change_status(&admin(), o.id, first.version, warranty)
                .await
                .is_err()
        );
        let diagnostics = status_id_by_name(&t.core, "Диагностика").await;
        let back = t
            .core
            .change_status(&admin(), o.id, first.version, diagnostics)
            .await?;
        assert_eq!(back.issued_at, first.issued_at);
        t.clock.advance(Duration::days(2));
        let again =
            common::settlements::issue_on_credit(&t.core, &admin(), o.id, back.version).await?;
        assert_eq!(again.issued_at, first.issued_at);
        assert_eq!(
            last_audit(&t.core, o.id).await.summary,
            "Статус: «Диагностика» → «Выдан» · остаток в долг"
        );
        let same = t
            .core
            .change_status(&admin(), o.id, again.version, again.status_id)
            .await?;
        assert_eq!(same.version, again.version);
    }
    Ok(())
}

#[tokio::test]
async fn an_edit_after_a_payment_keeps_the_recounted_prepayment() -> Result<(), CoreError> {
    use mw_domain::money::Money;

    for t in cores().await {
        let o = t.core.create_order(&admin(), sample_new_order()).await?;
        let amount = Money::from_rubles(700);
        let payments = t
            .core
            .add_order_payment(
                &admin(),
                o.id,
                mw_core::NewOrderPayment {
                    payment_point_id: None,
                    expected_version: None,
                    expected_paid: None,
                    expected_decision: None,
                    payment_method: None,
                    payment_time: None,
                    day: o.received_at.date(),
                    amount,
                    received_by: String::new(),
                    request_key: "card-edit".into(),
                },
            )
            .await?;
        let edited = t
            .core
            .update_order(
                &admin(),
                o.id,
                o.version,
                OrderPatch {
                    model: Some("A53".into()),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(edited.version, o.version + 1, "{}", t.label);
        assert_eq!(edited.prepayment, amount);
        assert_eq!(t.core.get_order(&admin(), o.id).await?.prepayment, amount);
        assert_eq!(
            t.core.list_order_payments(&admin(), o.id).await?,
            mw_core::OrderPayments {
                order_version: edited.version,
                ..payments
            }
        );
    }
    Ok(())
}

#[tokio::test]
async fn clearing_rules() -> Result<(), CoreError> {
    use mw_domain::money::Money;
    for t in cores().await {
        let o = t.core.create_order(&admin(), sample_new_order()).await?;
        let u = t
            .core
            .update_order(
                &admin(),
                o.id,
                1,
                OrderPatch {
                    final_price: Some(Some(Money::from_rubles(3000))),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(u.final_price, Some(Money::from_rubles(3000)));
        let u = t
            .core
            .update_order(
                &admin(),
                o.id,
                2,
                OrderPatch {
                    final_price: Some(None),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(u.final_price, None);
        assert_validation(
            t.core
                .update_order(
                    &admin(),
                    o.id,
                    3,
                    OrderPatch {
                        estimate_from: Some(Some(Money::from_rubles(9))),
                        estimate_to: Some(Some(Money::from_rubles(1))),
                        client_id: Some(9999),
                        ..Default::default()
                    },
                )
                .await,
            &[("client_id", "invalid"), ("estimate_to", "estimate_range")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn delete_is_soft_and_blocks_edits() -> Result<(), CoreError> {
    for t in cores().await {
        let o = t.core.create_order(&admin(), sample_new_order()).await?;
        assert!(matches!(
            t.core
                .delete_order(&actor_with(&[Permission::OrdersEdit]), o.id, 1)
                .await,
            Err(CoreError::Forbidden(Permission::OrdersDelete))
        ));
        t.core.delete_order(&admin(), o.id, 1).await?;
        assert!(t.core.get_order(&admin(), o.id).await?.deleted_at.is_some());
        assert_eq!(last_audit(&t.core, o.id).await.action, "order.deleted");
        assert_validation(
            t.core
                .update_order(
                    &admin(),
                    o.id,
                    2,
                    OrderPatch {
                        model: Some("X".into()),
                        ..Default::default()
                    },
                )
                .await,
            &[("id", "deleted")],
        );
        assert_validation(
            t.core.issue_order(&admin(), o.id, 2).await,
            &[("id", "deleted")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn negative_money_is_rejected_on_update() -> Result<(), CoreError> {
    use mw_domain::money::Money;
    for t in cores().await {
        let o = t.core.create_order(&admin(), sample_new_order()).await?;
        let a = admin();
        let patch = |p: OrderPatch| t.core.update_order(&a, o.id, 1, p);
        assert_validation(
            patch(OrderPatch {
                discount: Some(Money::from_kopecks(-1)),
                ..Default::default()
            })
            .await,
            &[("discount", "out_of_range")],
        );
        assert_validation(
            patch(OrderPatch {
                extra_costs: Some(Money::from_kopecks(-1)),
                final_price: Some(Some(Money::from_kopecks(-5))),
                ..Default::default()
            })
            .await,
            &[
                ("extra_costs", "out_of_range"),
                ("final_price", "out_of_range"),
            ],
        );
    }
    Ok(())
}

#[tokio::test]
async fn caller_supplied_dates_are_truncated_to_whole_seconds() -> Result<(), CoreError> {
    use chrono::{NaiveDate, Timelike};
    for t in cores().await {
        let o = t.core.create_order(&admin(), sample_new_order()).await?;
        let at = NaiveDate::from_ymd_opt(2026, 3, 4)
            .unwrap()
            .and_hms_nano_opt(10, 11, 12, 123_456_789)
            .unwrap();
        let u = t
            .core
            .update_order(
                &admin(),
                o.id,
                1,
                OrderPatch {
                    received_at: Some(at),
                    issued_at: Some(Some(at)),
                    ..Default::default()
                },
            )
            .await?;
        let read = t.core.get_order(&admin(), o.id).await?;
        for v in [
            u.received_at,
            u.issued_at.unwrap(),
            read.received_at,
            read.issued_at.unwrap(),
        ] {
            assert_eq!(v.nanosecond(), 0, "{}", t.label);
            assert_eq!(v.second(), 12);
        }
    }
    Ok(())
}

#[tokio::test]
async fn warranty_text_is_kept_and_term_is_derived() -> Result<(), CoreError> {
    use mw_domain::warranty::WarrantyTerm;
    for t in cores().await {
        let o = t
            .core
            .create_order(
                &admin(),
                NewOrder {
                    warranty: " 3 мес ".into(),
                    ..sample_new_order()
                },
            )
            .await?;
        assert_eq!(
            (o.warranty.as_str(), o.warranty_term),
            ("3 мес", Some(WarrantyTerm::months(3))),
            "{}",
            t.label
        );
        let o = t
            .core
            .update_order(
                &admin(),
                o.id,
                o.version,
                OrderPatch {
                    warranty: Some("Без гарантии".into()),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(o.warranty_term, Some(WarrantyTerm::days(0)));
        assert_eq!(
            last_audit(&t.core, o.id).await.details.unwrap()["changes"]["warranty"],
            json!(["3 мес", "Без гарантии"])
        );
        let o = t
            .core
            .update_order(
                &admin(),
                o.id,
                o.version,
                OrderPatch {
                    warranty: Some("30 дней — чистка, 6 мес блок питания".into()),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(o.warranty_term, None);
        assert_eq!(
            t.core.get_order(&admin(), o.id).await?.warranty,
            "30 дней — чистка, 6 мес блок питания"
        );
        // Та же запись другими пробелами — не правка.
        let same = t
            .core
            .update_order(
                &admin(),
                o.id,
                o.version,
                OrderPatch {
                    warranty: Some(format!(" {} ", o.warranty)),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(same.version, o.version);
    }
    Ok(())
}

#[tokio::test]
async fn status_change_can_skip_the_issue_date() -> Result<(), CoreError> {
    for t in cores().await {
        let o = t.core.create_order(&admin(), sample_new_order()).await?;
        let o = t
            .core
            .update_order(
                &admin(),
                o.id,
                1,
                OrderPatch {
                    master_user_id: Some(Some(make_master(&t.core, "Антон").await)),
                    work_done: Some("Замена дисплея".into()),
                    final_price: Some(Some(Money::ZERO)),
                    ..Default::default()
                },
            )
            .await?;
        t.clock.advance(Duration::hours(2));
        let issued = status_id_by_kind(&t.core, mw_domain::status::StatusKind::Issued).await;
        let done = t
            .core
            .change_status_with(&admin(), o.id, o.version, issued, false)
            .await?;
        assert_eq!(done.status_id, issued, "{}", t.label);
        assert_eq!(done.issued_at, None, "{}", t.label);
        assert_eq!(
            status_changed_at(&t.core, done.id).await,
            Some("2026-11-11 11:00:00".to_owned()),
            "{}",
            t.label
        );
    }
    Ok(())
}

/// Заказ в статусе «Готов» с заданными полями; цена, мастер, работы и гарантия — по флажкам.
async fn order_with(
    t: &TestCore,
    price: bool,
    master: bool,
    work: bool,
    warranty: bool,
) -> Result<mw_core::Order, CoreError> {
    use mw_domain::money::Money;
    let anton = if master {
        Some(make_master(&t.core, "Антон").await)
    } else {
        None
    };
    let o = t.core.create_order(&admin(), sample_new_order()).await?;
    t.core
        .update_order(
            &admin(),
            o.id,
            o.version,
            OrderPatch {
                final_price: price.then(|| Some(Money::from_kopecks(50_000))),
                master_user_id: anton.map(Some),
                work_done: work.then(|| "Работа".to_owned()),
                warranty: Some(if warranty { "30 дней" } else { " " }.to_owned()),
                ..Default::default()
            },
        )
        .await
}

fn set_required(list: &[mw_domain::issue::IssueRequirement]) -> mw_core::SettingsPatch {
    mw_core::SettingsPatch {
        issue_required: Some(list.to_vec()),
        ..Default::default()
    }
}

async fn issues(t: &TestCore) -> Result<Vec<order_handoff::Model>, CoreError> {
    Ok(order_handoff::Entity::find()
        .filter(order_handoff::Column::Kind.eq("issue"))
        .order_by_asc(order_handoff::Column::AuditId)
        .all(t.core.db())
        .await?)
}

#[tokio::test]
async fn handoffs_require_confirmed_issue() -> Result<(), CoreError> {
    use mw_domain::status::StatusKind;
    for t in cores().await {
        let c = &t.core;
        let editor = actor_with(&[Permission::OrdersEdit]);
        let o = order_with(&t, true, true, true, true).await?;
        let to = status_id_by_kind(c, StatusKind::Issued).await;
        let free = c
            .update_order(
                &admin(),
                o.id,
                o.version,
                OrderPatch {
                    final_price: Some(Some(Money::ZERO)),
                    ..Default::default()
                },
            )
            .await?;
        let changed = c.change_status(&editor, o.id, free.version, to).await?;
        assert!(changed.issued_by.is_none());
        assert!(issues(&t).await?.is_empty());
        let returned = c
            .change_status(&editor, o.id, changed.version, o.status_id)
            .await?;
        let issued = c
            .issue_order_with(
                &editor,
                o.id,
                returned.version,
                IssueRequest {
                    stamp_issued_at: Some(false),
                    ..Default::default()
                },
            )
            .await?;
        let other = c
            .create_status(
                &admin(),
                mw_core::NewStatus {
                    name: "Выдан со склада".into(),
                    kind: StatusKind::Issued,
                    color: "gray".into(),
                },
            )
            .await?;
        let corrected = c
            .issue_order_with(
                &editor,
                o.id,
                issued.version,
                IssueRequest {
                    status_id: Some(other.id),
                    ..Default::default()
                },
            )
            .await?;
        let rows = issues(&t).await?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].issue_version, Some(issued.version));
        assert_eq!(corrected.issued_by, issued.issued_by);
        assert_eq!(corrected.issued_by.unwrap().at, c.now());
    }
    Ok(())
}

#[tokio::test]
async fn handoffs_are_atomic_on_retry() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let who = admin();
        let o = order_with(&t, true, true, true, true).await?;
        let req = IssueRequest {
            settlement: Some(mw_core::IssueSettlement {
                kind: mw_core::IssueDecision::Collectible,
                reason: None,
            }),
            expected_paid: Some(Money::ZERO),
            payment: Some(Money::from_rubles(100)),
            ..Default::default()
        };
        assert!(matches!(
            c.issue_order_with(
                &actor_with(&[Permission::OrdersEdit]),
                o.id,
                o.version,
                req.clone()
            )
            .await,
            Err(CoreError::Forbidden(Permission::Cash))
        ));
        assert!(matches!(
            c.issue_order(&who, o.id, o.version - 1).await,
            Err(CoreError::Conflict { .. })
        ));
        assert_validation(
            c.issue_order_with(
                &who,
                o.id,
                o.version,
                IssueRequest {
                    expected_paid: Some(Money::from_rubles(1)),
                    ..req.clone()
                },
            )
            .await,
            &[("payment", "paid_changed")],
        );
        assert!(issues(&t).await?.is_empty());
        let (a, b) = tokio::join!(
            c.issue_order_marked(&who, o.id, o.version, req.clone()),
            c.issue_order_marked(&who, o.id, o.version, req)
        );
        let (a, b) = (a?, b?);
        assert_ne!(a.1, b.1);
        assert_eq!(a.0, b.0);
        assert_eq!(issues(&t).await?.len(), 1);
        assert_eq!(c.list_order_payments(&who, o.id).await?.payments.len(), 1);
    }
    Ok(())
}

#[tokio::test]
async fn handoffs_undo_targets_one_issue() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let who = admin();
        let o = order_with(&t, true, true, true, true).await?;
        let first = common::settlements::issue_on_credit(c, &who, o.id, o.version).await?;
        let first_id = issues(&t).await?[0].audit_id;
        let back = c
            .change_status(&who, o.id, first.version, o.status_id)
            .await?;
        let restored = c
            .change_status_with(&who, o.id, back.version, first.status_id, false)
            .await?;
        assert_eq!(issues(&t).await?.len(), 1);
        let back = c
            .change_status(&who, o.id, restored.version, o.status_id)
            .await?;
        t.clock.advance(Duration::days(1));
        let second = c
            .issue_order_with(
                &who,
                o.id,
                back.version,
                IssueRequest {
                    settlement: Some(mw_core::IssueSettlement {
                        kind: mw_core::IssueDecision::Collectible,
                        reason: None,
                    }),
                    expected_paid: Some(Money::ZERO),
                    payment: Some(Money::from_rubles(100)),
                    ..Default::default()
                },
            )
            .await?;
        let before = c.list_order_payments(&who, o.id).await?;
        // Пока открыто уведомление об отмене, обычная правка меняет версию карточки.
        let edited = c
            .update_order(
                &who,
                o.id,
                second.version,
                OrderPatch {
                    model: Some("A52s".into()),
                    ..Default::default()
                },
            )
            .await?;
        assert!(matches!(
            c.undo_issue(&who, o.id, second.version, o.status_id, second.version)
                .await,
            Err(CoreError::Conflict { .. })
        ));
        let undo = || c.undo_issue(&who, o.id, edited.version, o.status_id, second.version);
        let undone = undo().await?;
        assert_eq!(undone, undo().await?);
        assert_eq!(undone.model, edited.model);
        assert_eq!(undone.issued_by, first.issued_by);
        assert_eq!(undone.issued_at, first.issued_at);
        let after = c.list_order_payments(&who, o.id).await?;
        assert_eq!(after.paid, before.paid);
        assert_eq!(after.payments.len(), 1);
        assert_eq!(after.payments[0].id, before.payments[0].id);
        let rows = issues(&t).await?;
        let active_issues: Vec<_> = rows
            .iter()
            .filter(|r| r.cancelled_by_audit_id.is_none())
            .map(|r| r.audit_id)
            .collect();
        assert_eq!(active_issues, [first_id]);
        let last = c
            .order_history(&who, o.id, Default::default())
            .await?
            .items
            .remove(0);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].cancelled_by_audit_id, Some(last.id));
        assert!(last.summary.contains("Выдача отменена"));
        assert_eq!(
            last.details.unwrap()["undo_issue_audit_id"],
            rows[1].audit_id
        );
    }
    Ok(())
}

#[tokio::test]
async fn handoffs_reject_stale_undo() -> Result<(), CoreError> {
    use mw_core::{Actor, NoRepairOutcome, WithoutRepair};
    use mw_domain::permission::PermissionSet;
    for t in cores().await {
        let c = &t.core;
        let id = make_master(c, "Антон").await;
        let who = Actor::for_tests(Some(id), "Антон", PermissionSet::all());
        let o = c.create_order(&who, sample_new_order()).await?;
        let issued = c
            .issue_order_with(
                &who,
                o.id,
                o.version,
                IssueRequest {
                    without_repair: Some(WithoutRepair {
                        outcome: NoRepairOutcome::Declined,
                        reason: "Клиент передумал".into(),
                        diagnostic_price: Money::ZERO,
                        master_user_id: None,
                    }),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(issued.version, o.version + 2);
        assert_eq!(issues(&t).await?[0].issue_version, Some(issued.version));
        let other = Actor::for_tests(
            Some(make_master(c, "Андрей").await),
            "Антон",
            PermissionSet::all(),
        );
        assert!(matches!(
            c.undo_issue(&other, o.id, issued.version, o.status_id, issued.version)
                .await,
            Err(CoreError::Forbidden(_))
        ));
        let wrong_status = status_id_by_name(c, "Готов").await;
        for (target, version) in [
            (wrong_status, issued.version),
            (o.status_id, issued.version - 1),
        ] {
            assert!(matches!(
                c.undo_issue(&who, o.id, issued.version, target, version)
                    .await,
                Err(CoreError::Conflict { .. })
            ));
        }
        let back = c
            .change_status(&who, o.id, issued.version, o.status_id)
            .await?;
        assert!(matches!(
            c.undo_issue(&who, o.id, issued.version, o.status_id, issued.version)
                .await,
            Err(CoreError::Conflict { .. })
        ));
        let restored = c
            .change_status_with(&who, o.id, back.version, issued.status_id, false)
            .await?;
        assert!(matches!(
            c.undo_issue(&who, o.id, restored.version, o.status_id, issued.version)
                .await,
            Err(CoreError::Conflict { .. })
        ));
        assert_eq!(issues(&t).await?[0].cancelled_by_audit_id, None);
    }
    Ok(())
}

#[tokio::test]
async fn default_set_blocks_missing_price_master_and_work() -> Result<(), CoreError> {
    use mw_domain::issue::IssueRequirement as R;
    for t in cores().await {
        assert_eq!(
            t.core.settings().issue_required,
            vec![R::FinalPrice, R::WorkDone, R::Master]
        );
        let o = order_with(&t, false, false, false, false).await?;
        let blocked = [
            ("final_price", "required_for_issue"),
            ("master", "required_for_issue"),
            ("work_done", "required_for_issue"),
        ];
        assert_validation(
            t.core.issue_order(&admin(), o.id, o.version).await,
            &blocked,
        );
        let issued = status_id_by_name(&t.core, "Выдан").await;
        assert_validation(
            t.core
                .change_status(&admin(), o.id, o.version, issued)
                .await,
            &blocked,
        );
        // Гарантия не в наборе по умолчанию; не «Выдан» — правило не действует.
        let ready = status_id_by_name(&t.core, "Готов").await;
        t.core
            .change_status(&admin(), o.id, o.version, ready)
            .await?;
        let full = order_with(&t, true, true, true, false).await?;
        assert!(
            common::settlements::issue_on_credit(&t.core, &admin(), full.id, full.version)
                .await
                .is_ok()
        );
        // Пустое после trim — тоже пусто; мастер снят — тоже.
        let ws = t.core.create_order(&admin(), sample_new_order()).await?;
        let ws = t
            .core
            .update_order(
                &admin(),
                ws.id,
                ws.version,
                OrderPatch {
                    master_user_id: Some(None),
                    work_done: Some("Работа".into()),
                    final_price: Some(Some(mw_domain::money::Money::from_kopecks(1))),
                    ..Default::default()
                },
            )
            .await?;
        assert_validation(
            t.core.issue_order(&admin(), ws.id, ws.version).await,
            &[("master", "required_for_issue")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn empty_set_issues_an_empty_order() -> Result<(), CoreError> {
    for t in cores().await {
        t.core.update_settings(&admin(), set_required(&[])).await?;
        let o = order_with(&t, false, false, false, false).await?;
        assert!(t.core.issue_order(&admin(), o.id, o.version).await.is_ok());
    }
    Ok(())
}

#[tokio::test]
async fn ticked_warranty_blocks_an_empty_warranty_and_unticked_price_does_not()
-> Result<(), CoreError> {
    use mw_domain::issue::IssueRequirement as R;
    for t in cores().await {
        t.core
            .update_settings(&admin(), set_required(&[R::Warranty]))
            .await?;
        let o = order_with(&t, false, false, false, false).await?;
        assert_validation(
            t.core.issue_order(&admin(), o.id, o.version).await,
            &[("warranty", "required_for_issue")],
        );
        let ok = order_with(&t, false, false, false, true).await?;
        assert!(
            t.core
                .issue_order(&admin(), ok.id, ok.version)
                .await
                .is_ok()
        );
        // Повторы в наборе отклоняются.
        assert_validation(
            t.core
                .update_settings(&admin(), set_required(&[R::Master, R::Master]))
                .await,
            &[("issue_required", "invalid")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn issued_to_issued_is_checked_like_any_move_into_issued() -> Result<(), CoreError> {
    use mw_domain::issue::IssueRequirement as R;
    for t in cores().await {
        let o = order_with(&t, true, true, true, true).await?;
        let first =
            common::settlements::issue_on_credit(&t.core, &admin(), o.id, o.version).await?;
        // Вторая выдача при потом ужесточённых требованиях: цену стёрли, статус «Выдан» другой.
        t.core
            .update_settings(&admin(), set_required(&[R::FinalPrice, R::Warranty]))
            .await?;
        let cleared = t
            .core
            .update_order(
                &admin(),
                o.id,
                first.version,
                OrderPatch {
                    final_price: Some(None),
                    ..Default::default()
                },
            )
            .await?;
        let other = t
            .core
            .create_status(
                &admin(),
                mw_core::NewStatus {
                    name: "Выдан со склада".into(),
                    kind: mw_domain::status::StatusKind::Issued,
                    color: "gray".into(),
                },
            )
            .await?;
        assert_validation(
            t.core
                .change_status(&admin(), o.id, cleared.version, other.id)
                .await,
            &[("final_price", "required_for_issue")],
        );
    }
    Ok(())
}

/// Точки «Центр» и «Север» и заказ в «Центре».
async fn order_in_center(t: &TestCore) -> Result<(mw_core::Order, i64, i64), CoreError> {
    let center = t.core.create_service_point(&admin(), "Центр").await?.id;
    let north = t.core.create_service_point(&admin(), "Север").await?.id;
    let o = create_order_with(t, |n| n.service_point_id = Some(center)).await;
    Ok((o, center, north))
}

fn move_to(point: Option<i64>) -> OrderPatch {
    OrderPatch {
        service_point_id: Some(point),
        ..Default::default()
    }
}

#[tokio::test]
async fn moving_an_order_writes_its_own_history_entry() -> Result<(), CoreError> {
    for t in cores().await {
        let (o, center, north) = order_in_center(&t).await?;
        let before = audit_entries(&t.core, o.id).await;
        let moved = t
            .core
            .update_order(&admin(), o.id, o.version, move_to(Some(north)))
            .await?;
        assert_eq!(
            (moved.service_point_id, moved.version),
            (Some(north), o.version + 1),
            "{}",
            t.label
        );
        let last = last_audit(&t.core, o.id).await;
        assert_eq!(last.action, "order.moved", "{}", t.label);
        assert_eq!(last.summary, "Перемещён: «Центр» → «Север»");
        assert_eq!(last.details, Some(json!({ "from": center, "to": north })));
        let after = audit_entries(&t.core, o.id).await;
        assert_eq!(after.len(), before.len() + 1, "{}: {after:?}", t.label);
        assert!(
            !after[before.len()..]
                .iter()
                .any(|(a, _)| a == "order.updated")
        );

        // Архивная точка в записи — тоже по имени.
        t.core
            .update_service_point(
                &admin(),
                north,
                mw_core::ServicePointPatch {
                    archived: Some(true),
                    ..Default::default()
                },
            )
            .await?;
        let back = t
            .core
            .update_order(&admin(), o.id, moved.version, move_to(Some(center)))
            .await?;
        assert_eq!(
            last_audit(&t.core, o.id).await.summary,
            "Перемещён: «Север» → «Центр»"
        );

        // В архивную или несуществующую точку не переместить, и журнал не пишется.
        let entries = audit_entries(&t.core, o.id).await;
        for to in [north, 999_999] {
            assert_validation(
                t.core
                    .update_order(&admin(), o.id, back.version, move_to(Some(to)))
                    .await,
                &[("service_point_id", "invalid")],
            );
        }
        assert_eq!(audit_entries(&t.core, o.id).await, entries, "{}", t.label);
    }
    Ok(())
}

#[tokio::test]
async fn moving_and_editing_together_writes_both_entries() -> Result<(), CoreError> {
    for t in cores().await {
        let (o, center, north) = order_in_center(&t).await?;
        let before = audit_entries(&t.core, o.id).await;
        let u = t
            .core
            .update_order(
                &admin(),
                o.id,
                o.version,
                OrderPatch {
                    service_point_id: Some(Some(north)),
                    brand: Some("Apple".into()),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(u.version, o.version + 1, "{}", t.label);
        let after = audit_entries(&t.core, o.id).await;
        assert_eq!(
            after[before.len()..],
            [
                ("order.updated".to_owned(), "Изменено: бренд".to_owned()),
                (
                    "order.moved".to_owned(),
                    "Перемещён: «Центр» → «Север»".to_owned()
                ),
            ],
            "{}",
            t.label
        );
        assert_eq!(
            last_audit(&t.core, o.id).await.details,
            Some(json!({ "from": center, "to": north }))
        );
    }
    Ok(())
}

/// Вторая вкладка с устаревшей версией: перемещение — спор, а не запись; `order.moved` не пишется.
#[tokio::test]
async fn a_stale_move_is_a_conflict_and_writes_no_history() -> Result<(), CoreError> {
    for t in cores().await {
        let (o, center, north) = order_in_center(&t).await?;
        let edited = t
            .core
            .update_order(
                &admin(),
                o.id,
                o.version,
                OrderPatch {
                    brand: Some("Apple".into()),
                    ..Default::default()
                },
            )
            .await?;
        let entries = audit_entries(&t.core, o.id).await;
        let stale = t
            .core
            .update_order(&admin(), o.id, o.version, move_to(Some(north)))
            .await;
        assert!(
            matches!(
                stale,
                Err(CoreError::Conflict { current_version, .. }) if current_version == edited.version
            ),
            "{}: {stale:?}",
            t.label
        );
        assert_eq!(audit_entries(&t.core, o.id).await, entries, "{}", t.label);
        let now = t.core.get_order(&admin(), o.id).await?;
        assert_eq!(
            (now.service_point_id, now.version),
            (Some(center), edited.version),
            "{}",
            t.label
        );
    }
    Ok(())
}

#[tokio::test]
async fn clearing_the_point_says_without_point() -> Result<(), CoreError> {
    for t in cores().await {
        let (o, center, _) = order_in_center(&t).await?;
        let u = t
            .core
            .update_order(&admin(), o.id, o.version, move_to(None))
            .await?;
        assert_eq!(u.service_point_id, None, "{}", t.label);
        let last = last_audit(&t.core, o.id).await;
        assert_eq!(last.action, "order.moved", "{}", t.label);
        assert_eq!(last.summary, "Перемещён: «Центр» → без точки");
        assert_eq!(last.details, Some(json!({ "from": center, "to": null })));
        t.core
            .update_order(&admin(), o.id, u.version, move_to(Some(center)))
            .await?;
        assert_eq!(
            last_audit(&t.core, o.id).await.summary,
            "Перемещён: без точки → «Центр»"
        );
    }
    Ok(())
}

#[tokio::test]
async fn setting_the_same_point_changes_nothing() -> Result<(), CoreError> {
    for t in cores().await {
        let (o, center, _) = order_in_center(&t).await?;
        let before = audit_entries(&t.core, o.id).await;
        // Устаревшая версия в правке без изменений не даёт 409.
        let same = t
            .core
            .update_order(&admin(), o.id, o.version + 5, move_to(Some(center)))
            .await?;
        assert_eq!(same.version, o.version, "{}", t.label);
        assert_eq!(audit_entries(&t.core, o.id).await, before, "{}", t.label);
    }
    Ok(())
}

#[tokio::test]
async fn pickup_is_independent_and_storage_keeps_the_rack_until_issue() -> Result<(), CoreError> {
    use mw_core::{NewStockRack, StockCellRef, StockRackPatch};
    for t in cores().await {
        let c = &t.core;
        let shop = c.create_service_point(&admin(), "Приём").await?;
        let pickup = c.create_service_point(&admin(), "Выдача").await?;
        let rack = c
            .create_stock_rack(
                &admin(),
                NewStockRack {
                    code: "A".into(),
                    shelves: 1,
                    cells_per_shelf: 2,
                    ..Default::default()
                },
            )
            .await?;
        let at = StockCellRef {
            rack_id: rack.id,
            shelf: 1,
            cell: 2,
        };
        let o = c
            .create_order(
                &admin(),
                NewOrder {
                    service_point_id: Some(shop.id),
                    ..sample_new_order()
                },
            )
            .await?;
        let patch = OrderPatch {
            storage_cell: Some(Some(at)),
            pickup_point_id: Some(Some(pickup.id)),
            ..Default::default()
        };
        assert!(matches!(
            c.update_order(
                &actor_with(&[Permission::OrdersEdit]),
                o.id,
                o.version,
                patch.clone()
            )
            .await,
            Err(CoreError::Forbidden(Permission::StockView))
        ));
        for bad in [
            OrderPatch {
                storage_cell: Some(Some(StockCellRef { cell: 3, ..at })),
                ..Default::default()
            },
            OrderPatch {
                pickup_point_id: Some(Some(i64::MAX)),
                ..Default::default()
            },
        ] {
            assert!(matches!(
                c.update_order(&admin(), o.id, o.version, bad).await,
                Err(CoreError::Validation(_))
            ));
        }
        let stored = c
            .update_order(&admin(), o.id, o.version, patch.clone())
            .await?;
        assert_eq!(stored.service_point_id, Some(shop.id));
        assert_eq!(stored.pickup_point_id, Some(pickup.id));
        assert_eq!(c.get_order(&admin(), o.id).await?.storage_cell, Some(at));
        assert_eq!(
            c.update_order(&admin(), o.id, o.version, patch.clone())
                .await?
                .version,
            stored.version
        );
        assert!(matches!(
            c.delete_stock_rack(&admin(), rack.id).await,
            Err(CoreError::InUse(_))
        ));
        assert!(matches!(
            c.update_stock_rack(
                &admin(),
                rack.id,
                StockRackPatch {
                    cells_per_shelf: Some(1),
                    ..Default::default()
                }
            )
            .await,
            Err(CoreError::InUse(_))
        ));
        let changes = c.subscribe_order_updates(&admin());
        c.update_stock_rack(
            &admin(),
            rack.id,
            StockRackPatch {
                code: Some("B".into()),
                ..Default::default()
            },
        )
        .await?;
        assert!(changes.has_changed().unwrap());
        let visible = c.find_orders_by_barcode(&admin(), &o.barcode).await?;
        assert_eq!(visible[0].details.storage.as_deref(), Some("B-2"));
        assert_eq!(visible[0].details.pickup_point_id, Some(pickup.id));
        let hidden = c
            .find_orders_by_barcode(&actor_with(&[]), &o.barcode)
            .await?;
        assert_eq!(hidden[0].details.storage, None);
        c.update_settings(&admin(), set_required(&[])).await?;
        let issued =
            common::settlements::issue_on_credit(c, &admin(), o.id, stored.version).await?;
        assert_eq!(issued.storage_cell, None);
        assert_eq!(issued.pickup_point_id, Some(pickup.id));
        assert!(matches!(
            c.update_order(&admin(), o.id, issued.version, patch).await,
            Err(CoreError::Validation(_))
        ));
        c.delete_stock_rack(&admin(), rack.id).await?;
    }
    Ok(())
}

#[tokio::test]
async fn discount_amount_cannot_exceed_price() -> Result<(), CoreError> {
    use mw_domain::money::PriceAdjustment::Amount;
    let rub = Money::from_rubles;
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let o = c.create_order(&a, sample_new_order()).await?;
        let priced = c
            .update_order(
                &a,
                o.id,
                o.version,
                OrderPatch {
                    final_price: Some(Some(rub(3000))),
                    discount_rule: Some(Amount(rub(500))),
                    ..Default::default()
                },
            )
            .await?;
        let reprice = |price| OrderPatch {
            final_price: Some(Some(rub(price))),
            ..Default::default()
        };
        assert_validation(
            c.update_order(&a, o.id, priced.version, reprice(300)).await,
            &[("final_price", "out_of_range")],
        );
        assert_eq!(c.get_order(&a, o.id).await?.version, priced.version);
        let reduced = c
            .update_order(
                &a,
                o.id,
                priced.version,
                OrderPatch {
                    discount_rule: Some(Amount(Money::ZERO)),
                    ..reprice(300)
                },
            )
            .await?;
        let change = |discount| OrderPatch {
            discount_rule: Some(Amount(rub(discount))),
            ..Default::default()
        };
        assert_validation(
            c.update_order(&a, o.id, reduced.version, change(301)).await,
            &[("discount_rule", "out_of_range")],
        );
        assert_validation(
            c.update_order(
                &a,
                o.id,
                reduced.version,
                OrderPatch {
                    discount: Some(rub(301)),
                    ..Default::default()
                },
            )
            .await,
            &[("discount", "out_of_range")],
        );
        let free = c
            .update_order(&a, o.id, reduced.version, change(300))
            .await?;
        assert_eq!(free.discount, rub(300));

        c.update_client(
            &a,
            o.client_id,
            1,
            mw_core::ClientPatch {
                discount_rule: Some(Amount(rub(500))),
                ..Default::default()
            },
        )
        .await?;
        let next = make_order_for(&t, o.client_id).await;
        assert_eq!(next.discount, rub(500));
        assert_validation(
            c.update_order(&a, next.id, next.version, reprice(300))
                .await,
            &[("final_price", "out_of_range")],
        );
        let priced = c
            .update_order(&a, next.id, next.version, reprice(500))
            .await?;
        assert_eq!(priced.final_price, Some(rub(500)));
    }
    Ok(())
}

#[tokio::test]
async fn update_rejects_money_above_limit() -> Result<(), CoreError> {
    use mw_domain::money::PriceAdjustment::{Amount, PercentBps};
    use mw_domain::payment::MAX_PAYMENT;
    let high = Money::from_kopecks(MAX_PAYMENT.kopecks() + 1);
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let o = c.create_order(&a, sample_new_order()).await?;
        let update = |patch| c.update_order(&a, o.id, o.version, patch);
        assert_validation(
            update(OrderPatch {
                final_price: Some(Some(high)),
                extra_costs: Some(high),
                estimate_to: Some(Some(high)),
                discount_rule: Some(PercentBps(10_000)),
                ..Default::default()
            })
            .await,
            &[
                ("estimate_to", "out_of_range"),
                ("extra_costs", "out_of_range"),
                ("final_price", "out_of_range"),
            ],
        );
        assert_validation(
            update(OrderPatch {
                discount_rule: Some(Amount(high)),
                ..Default::default()
            })
            .await,
            &[("discount_rule", "out_of_range")],
        );
        assert_validation(
            update(OrderPatch {
                urgency_rule: Some(Amount(high)),
                ..Default::default()
            })
            .await,
            &[("urgency_rule", "out_of_range")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn saved_discount_above_price_counts_as_full_discount() -> Result<(), CoreError> {
    use mw_db::entity::order;
    use sea_orm::{ActiveModelTrait, Set};
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let o = order_with(&t, true, true, false, true).await?;
        order::ActiveModel {
            id: Set(o.id),
            discount: Set(70_000),
            ..Default::default()
        }
        .update(c.db())
        .await?;
        let saved = c.get_order(&a, o.id).await?;
        assert_eq!(saved.discount, Money::from_rubles(700));
        let totals = mw_core::OrderSettlement::default().totals(
            saved.final_price,
            saved.urgency_fee,
            saved.discount,
            saved.paid,
        )?;
        assert_eq!(totals.balance, Some(Money::ZERO));
        let edited = c
            .update_order(
                &a,
                o.id,
                o.version,
                OrderPatch {
                    work_done: Some("Диагностика".into()),
                    ..Default::default()
                },
            )
            .await?;
        let issued = c.issue_order(&a, o.id, edited.version).await?;
        assert_eq!(issued.discount, Money::from_rubles(700));
        let day = issued.issued_at.map(|at| at.date());
        let report = c
            .order_report_details(
                &a,
                &mw_core::ReportFilter {
                    from: day,
                    to: day,
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(report.totals.orders, 1);
        assert_eq!(report.totals.revenue, Money::ZERO);
        assert_eq!(report.rows[0].discount, Money::from_rubles(500));
        assert_eq!(report.totals.discounts, Money::from_rubles(500));
    }
    Ok(())
}

#[tokio::test]
async fn order_comment_notifies_subscribers() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let actor = admin();
        let order = c.create_order(&actor, sample_new_order()).await?;
        let mut changes = c.subscribe_order_updates(&actor);
        let comment = mw_core::NewOrderComment {
            body: "Заказали запчасти".to_owned(),
            request_key: "notify-once".to_owned(),
        };
        c.add_order_comment(&actor, order.id, comment.clone())
            .await?;
        assert!(changes.has_changed().unwrap());
        changes.borrow_and_update();
        c.add_order_comment(&actor, order.id, comment).await?;
        assert!(!changes.has_changed().unwrap());
    }
    Ok(())
}
