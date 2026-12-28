use crate::common::{self, *};
use mw_core::{ClientRef, CoreError, NewClient, NewOrder, SerialKind, SettingsPatch};
use mw_domain::barcode::order_barcode;
use mw_domain::money::Money;
use mw_domain::payment::{MAX_PAYMENT, PaymentStage};
use mw_domain::permission::Permission;
use mw_domain::status::StatusKind;
use sea_orm::EntityTrait;

#[tokio::test]
async fn numeric_serial_keeps_its_leading_zeroes_and_explicit_kind_in_search()
-> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let a = admin();
        let serial = "001234567890123";
        let order = c
            .create_order(
                &a,
                NewOrder {
                    serial: serial.into(),
                    serial_kind: Some(SerialKind::Sn),
                    ..sample_new_order()
                },
            )
            .await?;
        assert_eq!(
            (order.serial.as_str(), order.serial_kind),
            (serial, Some(SerialKind::Sn))
        );
        assert_eq!(order, c.get_order(&a, order.id).await?);
        let result = c
            .list_orders(
                &a,
                &mw_core::OrderFilter {
                    query: serial.into(),
                    ..Default::default()
                },
                Default::default(),
                10,
                0,
            )
            .await?;
        assert_eq!(result.total, 1);
        let row = &result.items[0];
        assert_eq!(
            (row.id, row.serial.as_str(), row.serial_kind),
            (order.id, serial, Some(SerialKind::Sn))
        );
        for (number, kind) in [("   ", Some(SerialKind::Imei)), (serial, None)] {
            let saved = c
                .create_order(
                    &a,
                    NewOrder {
                        serial: number.into(),
                        serial_kind: kind,
                        ..sample_new_order()
                    },
                )
                .await?;
            assert_eq!(saved.serial_kind, None);
        }
    }
    Ok(())
}

#[tokio::test]
async fn international_phone_retry_keeps_first_country() -> Result<(), CoreError> {
    for t in cores().await {
        let us = country_phone("12025550143", "US");
        let request = NewOrder {
            request_key: Some("phone-retry".into()),
            client: ClientRef::New(NewClient {
                phones: vec![us.clone()],
                ..Default::default()
            }),
            ..sample_new_order()
        };
        let first = t.core.create_order(&admin(), request.clone()).await?;
        t.core
            .update_settings(
                &admin(),
                SettingsPatch {
                    phone_country: Some("none".into()),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(first.id, t.core.create_order(&admin(), request).await?.id);
        assert_eq!(
            t.core.get_client(&admin(), first.client_id).await?.phones,
            [us]
        );
        assert_eq!(count_audit(&t.core, "order.created").await, 1);
    }
    Ok(())
}

#[tokio::test]
async fn backdated_intake_preserves_audit_and_payment() -> Result<(), CoreError> {
    use mw_db::entity::{audit_log, order_payment};
    use sea_orm::{ColumnTrait, QueryFilter};
    for t in cores().await {
        t.clock.set("2026-12-15T09:23:00Z".parse().unwrap());
        let now = t.core.now();
        let received: chrono::NaiveDateTime = "2026-12-14T19:50:00".parse().unwrap();
        for (i, chosen) in [None, Some("20:02:00".parse().unwrap())]
            .into_iter()
            .enumerate()
        {
            let request = NewOrder {
                received_at: Some(received),
                prepayment: Money::from_kopecks(150_000),
                request_key: Some(format!("backdate-{i}")),
                payment_time: chosen,
                ..sample_new_order()
            };
            let order = t.core.create_order(&admin(), request.clone()).await?;
            assert_eq!(order.received_at, received);
            assert_eq!(order.received_by.as_ref().unwrap().at, now);
            let created = audit_log::Entity::find()
                .filter(audit_log::Column::OrderId.eq(order.id))
                .filter(audit_log::Column::Action.eq("order.created"))
                .one(t.core.db())
                .await?
                .unwrap();
            assert_eq!(created.at, now);
            assert_eq!(
                last_audit(&t.core, order.id).await.details.unwrap()["received_at"],
                serde_json::json!(received)
            );
            let (replay, repeated) = t
                .core
                .create_order_marked(
                    &admin(),
                    NewOrder {
                        received_at: Some(now),
                        ..request
                    },
                )
                .await?;
            assert!(repeated);
            assert_eq!(replay, order);
            let payments = order_payment::Entity::find()
                .filter(order_payment::Column::OrderId.eq(order.id))
                .all(t.core.db())
                .await?;
            assert_eq!(payments.len(), 1);
            assert_eq!(payments[0].day, received.date());
            assert_eq!(payments[0].payment_time, chosen.or(Some(received.time())));
            assert_eq!(payments[0].added_at, now);
        }
    }
    Ok(())
}

#[tokio::test]
async fn manual_intake_needs_permission() -> Result<(), CoreError> {
    for t in cores().await {
        let user = actor_with(&[Permission::OrdersCreate]);
        let now = t.core.now();
        let new = NewOrder {
            received_at: Some(now),
            ..sample_new_order()
        };
        assert!(matches!(
            t.core.create_order(&user, new).await,
            Err(CoreError::Forbidden(Permission::OrderDatesEdit))
        ));
        let future = NewOrder {
            received_at: Some(now + chrono::Duration::minutes(1)),
            ..sample_new_order()
        };
        assert_validation(
            t.core.create_order(&admin(), future).await,
            &[("received_at", "future")],
        );
        assert_eq!(
            t.core
                .create_order(&user, sample_new_order())
                .await?
                .received_at,
            now
        );
    }
    Ok(())
}

#[tokio::test]
async fn handoffs_use_the_acting_user() -> Result<(), CoreError> {
    use mw_core::{Actor, OrderPatch};
    use mw_db::entity::{audit_log, order_handoff, user};
    use mw_domain::permission::PermissionSet;
    use sea_orm::{ColumnTrait, QueryFilter, QueryOrder, Set};

    for t in cores().await {
        let c = &t.core;
        let role = role_id_by_name(c, "Администратор").await;
        for (id, name) in [(11, "Анна"), (22, "Павел"), (33, "Игорь")] {
            user::Entity::insert(user::ActiveModel {
                id: Set(id),
                login: Set(name.into()),
                login_key: Set(mw_domain::search::normalize_search(name)),
                display_name: Set(name.into()),
                is_master: Set(id == 22),
                active: Set(true),
                role_id: Set(role),
                password_hash: Set(String::new()),
                password_scheme: Set("argon2".into()),
                created_at: Set(c.now()),
                updated_at: Set(c.now()),
                ..Default::default()
            })
            .exec(c.db())
            .await?;
        }
        let receiver = Actor::for_tests(
            Some(11),
            "Анна",
            PermissionSet::from_codes(["orders_create"]),
        );
        for (id, name) in [(33, "Игорь"), (22, "Павел")] {
            let issuer = Actor::for_tests(Some(id), name, PermissionSet::all());
            let new = NewOrder {
                request_key: Some(format!("intake-{id}")),
                ..sample_new_order()
            };
            let order = c.create_order(&receiver, new.clone()).await?;
            let (replay, repeated) = c.create_order_marked(&issuer, new).await?;
            assert!(repeated);
            assert_eq!(replay, order);
            let ready = c
                .update_order(
                    &issuer,
                    order.id,
                    order.version,
                    OrderPatch {
                        master_user_id: Some(Some(22)),
                        work_done: Some("Замена экрана".into()),
                        final_price: Some(Some(Money::ZERO)),
                        ..Default::default()
                    },
                )
                .await?;
            let issued = c.issue_order(&issuer, order.id, ready.version).await?;
            assert_eq!(issued.received_by.unwrap().user_id, Some(11));
            assert_eq!(issued.issued_by.unwrap().user_id, Some(id));
            let rows = order_handoff::Entity::find()
                .filter(order_handoff::Column::OrderId.eq(order.id))
                .order_by_asc(order_handoff::Column::AuditId)
                .all(c.db())
                .await?;
            let mut actors = vec![];
            for row in rows {
                let entry = audit_log::Entity::find_by_id(row.audit_id)
                    .one(c.db())
                    .await?
                    .unwrap();
                actors.push(entry.user_id);
            }
            assert_eq!(actors, [Some(11), Some(id)]);
        }
    }
    Ok(())
}

#[tokio::test]
async fn intake_creates_client_order_barcode_and_audit() -> Result<(), CoreError> {
    for t in cores().await {
        let o = t
            .core
            .create_order(
                &actor_with(&[Permission::OrdersCreate, Permission::Cash]),
                NewOrder {
                    prepayment: Money::from_rubles(2000),
                    request_key: Some(uuid::Uuid::new_v4().to_string()),
                    ..sample_new_order()
                },
            )
            .await?;
        assert_eq!(o.barcode, order_barcode(o.id).unwrap(), "{}", t.label);
        assert_eq!(status_name(&t.core, o.status_id).await, "Диагностика");
        assert_eq!(o.received_at.to_string(), "2026-11-11 09:00:00");
        let stored = mw_db::entity::order::Entity::find_by_id(o.id)
            .one(t.core.db())
            .await?
            .unwrap();
        assert_eq!(stored.prepaid_at, None);
        assert_eq!(o.prepayment, Money::from_rubles(2000));
        let pays = t.core.list_order_payments(&admin(), o.id).await?;
        assert_eq!(pays.payments.len(), 1, "{}", t.label);
        let p = &pays.payments[0];
        assert_eq!(p.amount, Money::from_rubles(2000));
        assert_eq!(p.day.to_string(), "2026-11-11");
        assert_eq!(p.stage, PaymentStage::BeforeIssue);
        assert_eq!(p.received_by, "");
        assert_eq!(pays.prepayment, Money::from_rubles(2000));
        assert_eq!(t.core.get_order(&admin(), o.id).await?, o);
        assert_eq!(
            t.core.get_client(&admin(), o.client_id).await?.phones,
            common::phones(&["79211234567"])
        );
        assert_eq!(
            audit_summaries(&t.core, o.id).await,
            vec![format!(
                "Заказ № {} принят, предоплата 2\u{a0}000\u{a0}₽",
                o.id
            )]
        );
        let a = last_audit(&t.core, o.id).await;
        assert_eq!(a.action, "order.created");
        assert_eq!(count_audit(&t.core, "client.created").await, 0);
    }
    Ok(())
}

#[tokio::test]
async fn required_fields_follow_setting() -> Result<(), CoreError> {
    for t in cores().await {
        let empty = NewOrder {
            client: ClientRef::New(NewClient {
                full_name: "Ким".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_validation(
            t.core.create_order(&admin(), empty.clone()).await,
            &[
                ("device_type", "required"),
                ("brand", "required"),
                ("model", "required"),
                ("malfunction", "required"),
            ],
        );
        t.core
            .update_settings(
                &admin(),
                SettingsPatch {
                    intake_required_fields: Some(false),
                    ..Default::default()
                },
            )
            .await?;
        assert!(t.core.create_order(&admin(), empty).await.is_ok());
    }
    Ok(())
}

#[tokio::test]
async fn invalid_references_and_estimate_range() -> Result<(), CoreError> {
    for t in cores().await {
        let issued_id = status_id_by_kind(&t.core, StatusKind::Issued).await;
        let bad = NewOrder {
            client: ClientRef::Existing(9_999),
            service_point_id: Some(9_999),
            status_id: Some(issued_id),
            estimate_from: Some(Money::from_rubles(7000)),
            estimate_to: Some(Money::from_rubles(6000)),
            ..sample_new_order()
        };
        assert_validation(
            t.core.create_order(&admin(), bad).await,
            &[
                ("estimate_to", "estimate_range"),
                ("client_id", "invalid"),
                ("service_point_id", "invalid"),
                ("status_id", "invalid"),
            ],
        );
        assert!(matches!(
            t.core.get_order(&admin(), 9_999).await,
            Err(CoreError::NotFound { .. })
        ));
    }
    Ok(())
}

#[tokio::test]
async fn new_client_needs_name_or_phone_and_rights_are_checked() -> Result<(), CoreError> {
    for t in cores().await {
        let no_client = NewOrder {
            client: ClientRef::default(),
            ..sample_new_order()
        };
        assert_validation(
            t.core.create_order(&admin(), no_client).await,
            &[("full_name", "required")],
        );
        assert!(matches!(
            t.core
                .create_order(
                    &actor_with(&[Permission::ClientsCreate]),
                    sample_new_order()
                )
                .await,
            Err(CoreError::Forbidden(_))
        ));
        let o = t.core.create_order(&admin(), sample_new_order()).await?;
        let again = t
            .core
            .create_order(
                &admin(),
                NewOrder {
                    client: ClientRef::Existing(o.client_id),
                    ..sample_new_order()
                },
            )
            .await?;
        assert_eq!(again.client_id, o.client_id);
        assert_ne!(again.id, o.id);
    }
    Ok(())
}

#[tokio::test]
async fn negative_money_is_rejected() -> Result<(), CoreError> {
    for t in cores().await {
        let bad = NewOrder {
            prepayment: Money::from_rubles(-500),
            estimate_from: Some(Money::from_kopecks(-1)),
            ..sample_new_order()
        };
        let too_much = NewOrder {
            prepayment: Money::from_kopecks(MAX_PAYMENT.kopecks() + 1),
            request_key: Some(uuid::Uuid::new_v4().to_string()),
            ..sample_new_order()
        };
        assert_validation(
            t.core.create_order(&admin(), too_much).await,
            &[("prepayment", "out_of_range")],
        );
        assert_validation(
            t.core.create_order(&admin(), bad).await,
            &[
                ("estimate_from", "out_of_range"),
                ("prepayment", "out_of_range"),
            ],
        );
    }
    Ok(())
}

#[tokio::test]
async fn create_order_is_idempotent_by_request_key() -> Result<(), CoreError> {
    for t in cores().await {
        let actor = actor_with(&[Permission::OrdersCreate]);
        let new = NewOrder {
            request_key: Some("r1".into()),
            ..sample_new_order()
        };
        let a = t.core.create_order(&actor, new.clone()).await?;
        let b = t.core.create_order(&actor, new.clone()).await?;
        assert_eq!(a.id, b.id, "{}", t.label);
        let other_client = NewOrder {
            client: ClientRef::New(NewClient {
                full_name: "Другой".into(),
                ..Default::default()
            }),
            ..new
        };
        assert_eq!(t.core.create_order(&actor, other_client).await?.id, a.id);
        assert_eq!(count_audit(&t.core, "order.created").await, 1);
        assert_validation(
            t.core
                .create_order(
                    &actor,
                    NewOrder {
                        request_key: Some("не ключ".into()),
                        ..sample_new_order()
                    },
                )
                .await,
            &[("request_key", "invalid")],
        );
    }
    Ok(())
}

#[tokio::test]
async fn prepaid_intake_requires_request_key() -> Result<(), CoreError> {
    use mw_db::entity::{cash_entry, order, order_payment};
    use sea_orm::PaginatorTrait;

    for t in cores().await {
        let c = &t.core;
        let mut new = NewOrder {
            prepayment: Money::from_rubles(100),
            request_key: None,
            ..sample_new_order()
        };
        let clerk = actor_with(&[Permission::OrdersCreate]);
        assert!(matches!(
            c.create_order(&clerk, new.clone()).await,
            Err(CoreError::Forbidden(Permission::Cash))
        ));
        assert_validation(
            c.create_order(&admin(), new.clone()).await,
            &[("request_key", "required")],
        );
        assert_eq!(order::Entity::find().count(c.db()).await?, 0, "{}", t.label);
        assert_eq!(cash_entry::Entity::find().count(c.db()).await?, 0);
        new.request_key = Some("prepaid-intake".into());
        let created = c.create_order(&admin(), new.clone()).await?;
        let repeated = c.create_order(&admin(), new).await?;
        assert_eq!(repeated.id, created.id);
        assert_eq!(order::Entity::find().count(c.db()).await?, 1);
        assert_eq!(order_payment::Entity::find().count(c.db()).await?, 1);
        assert_eq!(cash_entry::Entity::find().count(c.db()).await?, 1);
        assert_eq!(
            c.list_order_payments(&admin(), created.id)
                .await?
                .prepayment,
            Money::from_rubles(100)
        );
    }
    Ok(())
}

#[tokio::test]
async fn repeated_intake_pays_once() -> Result<(), CoreError> {
    for t in cores().await {
        let new = NewOrder {
            request_key: Some("pay-once".into()),
            prepayment: Money::from_rubles(500),
            ..sample_new_order()
        };
        let a = t.core.create_order(&admin(), new.clone()).await?;
        let b = t.core.create_order(&admin(), new).await?;
        assert_eq!(a.id, b.id, "{}", t.label);
        let pays = t.core.list_order_payments(&admin(), a.id).await?;
        assert_eq!(pays.payments.len(), 1);
    }
    Ok(())
}

#[tokio::test]
async fn deleted_orders_keep_their_request_key() -> Result<(), CoreError> {
    for t in cores().await {
        let actor = actor_with(&[Permission::OrdersCreate]);
        let new = NewOrder {
            request_key: Some("gone".into()),
            ..sample_new_order()
        };
        let o = t.core.create_order(&actor, new.clone()).await?;
        t.core.delete_order(&admin(), o.id, o.version).await?;
        match t.core.create_order(&actor, new).await {
            Err(CoreError::Validation(f)) => {
                assert_eq!(
                    (f[0].field.as_str(), f[0].code.as_str()),
                    ("request_key", "invalid")
                );
                assert_eq!(
                    f[0].message_ru(),
                    "Этот приём уже был удалён — начните новый"
                );
            }
            other => panic!("{}: {other:?}", t.label),
        }
    }
    Ok(())
}

#[tokio::test]
async fn concurrent_intakes_with_one_key_make_one_order() -> Result<(), CoreError> {
    for t in cores().await {
        let actor = actor_with(&[Permission::OrdersCreate]);
        let new = NewOrder {
            request_key: Some("race".into()),
            ..sample_new_order()
        };
        let (a, b) = tokio::join!(
            t.core.create_order(&actor, new.clone()),
            t.core.create_order(&actor, new.clone())
        );
        assert_eq!(a?.id, b?.id, "{}", t.label);
        assert_eq!(count_audit(&t.core, "order.created").await, 1);
    }
    Ok(())
}

#[tokio::test]
async fn a_new_order_keeps_its_pattern_key() -> Result<(), CoreError> {
    for t in cores().await {
        let o = t
            .core
            .create_order(
                &admin(),
                NewOrder {
                    device_pattern: " 1596 ".into(),
                    ..sample_new_order()
                },
            )
            .await?;
        assert_eq!(o.device_pattern, "1596", "{}", t.label);
        assert_eq!(
            t.core.get_order(&admin(), o.id).await?.device_pattern,
            "1596",
            "{}",
            t.label
        );
        // Приём без ключа: пустой ключ.
        let o = t.core.create_order(&admin(), sample_new_order()).await?;
        assert_eq!(o.device_pattern, "", "{}", t.label);
    }
    // Поле ключа в теле приёма обязательно, как остальные: тело без него не читается.
    let mut body = serde_json::to_value(sample_new_order()).unwrap();
    let removed = body.as_object_mut().unwrap().remove("device_pattern");
    assert_eq!(removed, Some(serde_json::json!("")));
    assert!(serde_json::from_value::<NewOrder>(body).is_err());
    Ok(())
}

#[tokio::test]
async fn only_a_committed_new_intake_notifies_other_workstations() -> Result<(), CoreError> {
    for t in cores().await {
        let mut changes = t.core.subscribe_order_creations(&actor_with(&[]));
        let order = NewOrder {
            request_key: Some("shared-intake".into()),
            ..sample_new_order()
        };
        assert!(matches!(
            t.core
                .create_order(&actor_with(&[Permission::OrdersEdit]), order.clone())
                .await,
            Err(CoreError::Forbidden(Permission::OrdersCreate))
        ));
        assert_eq!(count_audit(&t.core, "order.created").await, 0);
        assert_eq!(count_audit(&t.core, "client.created").await, 0);
        assert!(!changes.has_changed().unwrap());
        let created = t.core.create_order(&admin(), order.clone()).await?;
        assert!(changes.has_changed().unwrap());
        changes.borrow_and_update();
        assert_eq!(t.core.get_order(&admin(), created.id).await?, created);
        assert_eq!(t.core.create_order(&admin(), order).await?, created);
        assert!(!changes.has_changed().unwrap());
    }
    Ok(())
}

#[test]
fn intake_without_client_part_remains_compatible() {
    let mut body = serde_json::to_value(sample_new_order()).unwrap();
    body.as_object_mut().unwrap().remove("client_part");
    let new = serde_json::from_value::<NewOrder>(body).unwrap();
    assert_eq!(new.client_part, None);
}

#[tokio::test]
async fn intake_rejects_estimates_above_the_limit() {
    for t in cores().await {
        let high = Money::from_kopecks(MAX_PAYMENT.kopecks() + 1);
        let order = NewOrder {
            estimate_from: Some(high),
            estimate_to: Some(high),
            ..sample_new_order()
        };
        assert_validation(
            t.core.create_order(&admin(), order).await,
            &[
                ("estimate_from", "out_of_range"),
                ("estimate_to", "out_of_range"),
            ],
        );
    }
}

#[tokio::test]
async fn intake_does_not_copy_an_oversized_saved_discount() -> Result<(), CoreError> {
    use mw_db::entity::client;
    use sea_orm::{ActiveModelTrait, Set};

    for t in cores().await {
        let c = make_client(&t, "Клиент", &[]).await;
        client::ActiveModel {
            id: Set(c.id),
            discount: Set(MAX_PAYMENT.kopecks() + 1),
            ..Default::default()
        }
        .update(t.core.db())
        .await?;
        let order = NewOrder {
            client: ClientRef::Existing(c.id),
            ..sample_new_order()
        };
        assert_validation(
            t.core.create_order(&admin(), order).await,
            &[("discount_rule", "out_of_range")],
        );
    }
    Ok(())
}
