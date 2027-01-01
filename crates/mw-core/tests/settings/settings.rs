use std::sync::Arc;

use crate::common::*;
use chrono::{TimeZone, Utc};
use mw_core::{Core, CoreError, FixedClock, SettingsPatch, TermsGuard};
use mw_domain::act_terms::{TermsValue, initial_terms};
use mw_domain::links::{FirmLink, default_links};
use mw_domain::permission::Permission;
use mw_domain::validation::FieldError;

#[tokio::test]
async fn phone_country_is_shared_validated_and_protected() -> Result<(), CoreError> {
    let patch = |code: &str| {
        serde_json::from_value::<SettingsPatch>(serde_json::json!({"phone_country":code})).unwrap()
    };
    let code =
        |core: &Core| serde_json::to_value(core.settings()).unwrap()["phone_country"].clone();
    for t in cores().await {
        assert_eq!(code(&t.core), "RU");
        assert!(matches!(
            t.core
                .update_settings(&actor_with(&[Permission::OrdersEdit]), patch("BY"))
                .await,
            Err(CoreError::Forbidden(Permission::SettingsManage))
        ));
        for bad in ["", "+7", "ZZ", "ru", "intl"] {
            assert_validation(
                t.core.update_settings(&admin(), patch(bad)).await,
                &[("phone_country", "invalid")],
            );
        }
        t.core.update_settings(&admin(), patch("BY")).await?;
        let reopened = Core::open(t.core.db().clone(), t.clock.clone(), "UTC").await?;
        assert_eq!(code(&reopened), "BY");
        reopened.update_settings(&admin(), patch("BY")).await?;
        reopened
            .update_settings(&admin(), SettingsPatch::default())
            .await?;
        assert_eq!(count_audit(&reopened, "settings.updated").await, 1);
        reopened.update_settings(&admin(), patch("none")).await?;
        assert_eq!(code(&reopened), "none");
    }
    Ok(())
}

#[tokio::test]
async fn partner_order_number_visibility_is_shared_and_protected() -> Result<(), CoreError> {
    for t in cores().await {
        let visible = |core: &Core| {
            serde_json::to_value(core.settings()).unwrap()["show_partner_order_number"].clone()
        };
        assert_eq!(visible(&t.core), true);
        let patch = |show| {
            serde_json::from_value::<SettingsPatch>(
                serde_json::json!({"show_partner_order_number":show}),
            )
            .unwrap()
        };
        assert!(matches!(
            t.core
                .update_settings(&actor_with(&[Permission::OrdersEdit]), patch(false))
                .await,
            Err(CoreError::Forbidden(Permission::SettingsManage))
        ));
        t.core.update_settings(&admin(), patch(false)).await?;
        let reopened = Core::open(t.core.db().clone(), t.clock.clone(), "UTC").await?;
        assert_eq!(visible(&reopened), false);
        reopened.update_settings(&admin(), patch(false)).await?;
        assert_eq!(count_audit(&reopened, "settings.updated").await, 1);
        reopened.update_settings(&admin(), patch(true)).await?;
        assert_eq!(visible(&reopened), true);
    }
    Ok(())
}

#[tokio::test]
async fn client_part_warranty_is_shared_protected_and_resettable() -> Result<(), CoreError> {
    let patch = |text: &str| SettingsPatch {
        client_part_warranty: Some(text.into()),
        ..Default::default()
    };
    for t in cores().await {
        let standard = t.core.settings().client_part_warranty;
        assert_eq!(
            standard,
            "На эту запчасть гарантия сервисного центра не распространяется."
        );
        assert!(matches!(
            t.core
                .update_settings(
                    &actor_with(&[Permission::OrdersEdit]),
                    patch("Своя формулировка")
                )
                .await,
            Err(CoreError::Forbidden(Permission::SettingsManage))
        ));
        t.core
            .update_settings(&admin(), patch("  Гарантия только на установку. "))
            .await?;
        let reopened = Core::open(t.core.db().clone(), t.clock.clone(), "UTC").await?;
        assert_eq!(
            reopened.settings().client_part_warranty,
            "Гарантия только на установку."
        );
        reopened
            .update_settings(&admin(), patch("Гарантия только на установку."))
            .await?;
        assert_eq!(count_audit(&reopened, "settings.updated").await, 1);
        reopened.update_settings(&admin(), patch("  ")).await?;
        assert_eq!(reopened.settings().client_part_warranty, standard);
        assert_eq!(reopened.settings().default_warranty, "30 дней");
        assert_eq!(count_audit(&reopened, "settings.updated").await, 2);
    }
    Ok(())
}

#[tokio::test]
async fn simultaneous_timezone_and_percent_change_is_effective_immediately() -> Result<(), CoreError>
{
    for t in cores().await {
        let updated = t
            .core
            .update_settings(
                &admin(),
                SettingsPatch {
                    timezone: Some("America/New_York".into()),
                    master_percent: Some(44),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(updated.master_percent, 44);
        assert_eq!(t.core.settings().master_percent, 44);
        let h = t.core.master_rates(&admin(), None).await?;
        assert_eq!(h.effective_at, Some(t.core.now()));
    }
    Ok(())
}

#[tokio::test]
async fn defaults_and_timezone_saved_once() -> Result<(), CoreError> {
    for (label, db) in mw_db::testing::all_backends().await {
        let clock = Arc::new(FixedClock::new(
            Utc.with_ymd_and_hms(2026, 11, 11, 7, 30, 0).unwrap(),
        ));
        let core = Core::open(db.clone(), clock.clone(), "Europe/Moscow").await?;
        let s = core.settings();
        assert_eq!(
            (
                s.currency_symbol.as_str(),
                s.master_percent,
                s.diagnostics_overdue_days
            ),
            ("₽", 50, 4),
            "{label}"
        );
        assert_eq!(
            (s.default_warranty.as_str(), s.intake_required_fields),
            ("30 дней", true)
        );
        assert_eq!(core.now().to_string(), "2026-11-11 10:30:00");
        let reopened = Core::open(db, clock, "UTC").await?;
        assert_eq!(reopened.settings().timezone, "Europe/Moscow");
    }
    Ok(())
}

#[tokio::test]
async fn update_settings_checks_rights_validates_and_audits() -> Result<(), CoreError> {
    for t in cores().await {
        let no_rights = actor_with(&[]);
        let err = t
            .core
            .update_settings(
                &no_rights,
                SettingsPatch {
                    master_percent: Some(40),
                    ..Default::default()
                },
            )
            .await;
        assert!(
            matches!(err, Err(CoreError::Forbidden(Permission::SettingsManage))),
            "{}",
            t.label
        );
        let bad = SettingsPatch {
            master_percent: Some(101),
            timezone: Some("Mars/Olympus".into()),
            ..Default::default()
        };
        match t.core.update_settings(&admin(), bad).await {
            Err(CoreError::Validation(f)) => assert_eq!(
                f,
                vec![
                    FieldError::new("master_percent", "out_of_range"),
                    FieldError::new("timezone", "invalid")
                ]
            ),
            other => panic!("{}: {other:?}", t.label),
        }
        let s = t
            .core
            .update_settings(
                &admin(),
                SettingsPatch {
                    default_warranty: Some("6 месяцев".into()),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(s.default_warranty, "6 месяцев");
        assert_eq!(t.core.settings().default_warranty, "6 месяцев");
        assert_eq!(count_audit(&t.core, "settings.updated").await, 1);
    }
    Ok(())
}

#[tokio::test]
async fn reopening_keeps_single_timezone_row_with_first_value() -> Result<(), CoreError> {
    use mw_db::entity::setting;
    use sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter};
    for (label, db) in mw_db::testing::all_backends().await {
        let clock = Arc::new(FixedClock::new(
            Utc.with_ymd_and_hms(2026, 11, 11, 7, 30, 0).unwrap(),
        ));
        Core::open(db.clone(), clock.clone(), "Europe/Moscow").await?;
        let second = Core::open(db.clone(), clock, "Asia/Tokyo").await?;
        let rows = setting::Entity::find()
            .filter(setting::Column::Key.eq("timezone"))
            .count(&db)
            .await?;
        assert_eq!(rows, 1, "{label}");
        assert_eq!(second.settings().timezone, "Europe/Moscow", "{label}");
    }
    Ok(())
}

#[tokio::test]
async fn new_settings_have_defaults_and_validate_service_point() -> Result<(), CoreError> {
    for t in cores().await {
        let s = t.core.settings();
        assert_eq!(
            (
                s.default_warranty.as_str(),
                s.default_service_point_id,
                s.default_master_user_id,
                s.firm_name.as_str()
            ),
            ("30 дней", None, None, ""),
            "{}",
            t.label
        );
        let p = t.core.create_service_point(&admin(), "Мира, 5").await?;
        let s = t
            .core
            .update_settings(
                &admin(),
                SettingsPatch {
                    default_service_point_id: Some(Some(p.id)),
                    intake_terms: Some("Строка 1\nСтрока 2\n".into()),
                    intake_terms_guard: Some(TermsGuard {
                        expected: initial_terms(None),
                        formatted: true,
                    }),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(
            (s.default_service_point_id, s.intake_terms.as_str()),
            (Some(p.id), "Строка 1\nСтрока 2\n"),
            "{}",
            t.label
        );
        assert_validation(
            t.core
                .update_settings(
                    &admin(),
                    SettingsPatch {
                        default_service_point_id: Some(Some(9_999)),
                        ..Default::default()
                    },
                )
                .await,
            &[("default_service_point_id", "invalid")],
        );
        let cleared = t
            .core
            .update_settings(
                &admin(),
                SettingsPatch {
                    default_service_point_id: Some(None),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(cleared.default_service_point_id, None, "{}", t.label);
    }
    Ok(())
}

#[tokio::test]
async fn archived_default_point_is_invalid_to_set_again() -> Result<(), CoreError> {
    use mw_core::ServicePointPatch;
    for t in cores().await {
        let p = t.core.create_service_point(&admin(), "Мира, 5").await?;
        let set = |id| SettingsPatch {
            default_service_point_id: Some(Some(id)),
            ..Default::default()
        };
        t.core.update_settings(&admin(), set(p.id)).await?;
        t.core
            .update_service_point(
                &admin(),
                p.id,
                ServicePointPatch {
                    archived: Some(true),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(t.core.settings().default_service_point_id, None);
        let before = count_audit(&t.core, "settings.updated").await;
        assert_validation(
            t.core.update_settings(&admin(), set(p.id)).await,
            &[("default_service_point_id", "invalid")],
        );
        assert_eq!(count_audit(&t.core, "settings.updated").await, before);
        let other = t.core.create_service_point(&admin(), "Ленина, 1").await?;
        t.core
            .update_service_point(
                &admin(),
                other.id,
                ServicePointPatch {
                    archived: Some(true),
                    ..Default::default()
                },
            )
            .await?;
        assert_validation(
            t.core.update_settings(&admin(), set(other.id)).await,
            &[("default_service_point_id", "invalid")],
        );
        assert_validation(
            t.core
                .update_settings(
                    &admin(),
                    SettingsPatch {
                        default_service_point_id: Some(Some(other.id)),
                        master_percent: Some(101),
                        timezone: Some("Mars/Olympus".into()),
                        ..Default::default()
                    },
                )
                .await,
            &[
                ("master_percent", "out_of_range"),
                ("default_service_point_id", "invalid"),
                ("timezone", "invalid"),
            ],
        );
    }
    Ok(())
}

#[tokio::test]
async fn archived_default_point_reads_as_none() -> Result<(), CoreError> {
    use mw_core::ServicePointPatch;
    for t in cores().await {
        let point = t.core.create_service_point(&admin(), "Мира, 5").await?.id;
        let s = t
            .core
            .update_settings(
                &admin(),
                SettingsPatch {
                    default_service_point_id: Some(Some(point)),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(s.default_service_point_id, Some(point), "{}", t.label);
        let archive = |archived: bool| ServicePointPatch {
            archived: Some(archived),
            ..Default::default()
        };
        t.core
            .update_service_point(&admin(), point, archive(true))
            .await?;
        assert_eq!(t.core.settings().default_service_point_id, None);
        let reopened = Core::open(t.core.db().clone(), t.clock.clone(), "UTC").await?;
        assert_eq!(reopened.settings().default_service_point_id, None);
        t.core
            .update_service_point(&admin(), point, archive(false))
            .await?;
        assert_eq!(t.core.settings().default_service_point_id, Some(point));
        set_setting_directly(
            &t.core,
            "default_service_point_id",
            serde_json::json!(987_654),
        )
        .await;
        let reopened = Core::open(t.core.db().clone(), t.clock.clone(), "UTC").await?;
        assert_eq!(reopened.settings().default_service_point_id, None);
    }
    Ok(())
}

/// «Обязательно при выдаче» — набор: хранится в порядке перечисления, тот же набор в другом
/// порядке — правка без изменений (без записи и журнала).
#[tokio::test]
async fn issue_required_is_a_set_in_enum_order() -> Result<(), CoreError> {
    use mw_domain::issue::IssueRequirement as R;
    let set = |list: &[R]| SettingsPatch {
        issue_required: Some(list.to_vec()),
        ..Default::default()
    };
    for t in cores().await {
        assert_eq!(
            t.core.settings().issue_required,
            vec![R::FinalPrice, R::WorkDone, R::Master],
            "{}",
            t.label
        );
        // Набор по умолчанию в другом порядке: ничего не меняется.
        let same = t
            .core
            .update_settings(&admin(), set(&[R::Master, R::WorkDone, R::FinalPrice]))
            .await?;
        assert_eq!(
            same.issue_required,
            vec![R::FinalPrice, R::WorkDone, R::Master]
        );
        assert_eq!(
            count_audit(&t.core, "settings.updated").await,
            0,
            "{}",
            t.label
        );

        // Новый набор сохраняется в порядке перечисления; он же в другом порядке — снова ничего.
        let saved = t
            .core
            .update_settings(&admin(), set(&[R::Warranty, R::Master]))
            .await?;
        assert_eq!(saved.issue_required, vec![R::Master, R::Warranty]);
        assert_eq!(
            t.core.settings().issue_required,
            vec![R::Master, R::Warranty]
        );
        assert_eq!(count_audit(&t.core, "settings.updated").await, 1);
        t.core
            .update_settings(&admin(), set(&[R::Master, R::Warranty]))
            .await?;
        t.core
            .update_settings(&admin(), set(&[R::Warranty, R::Master]))
            .await?;
        assert_eq!(count_audit(&t.core, "settings.updated").await, 1);

        // Строка, записанная в другом порядке (раньше), читается как набор.
        set_setting_directly(
            &t.core,
            "issue_required",
            serde_json::json!(["warranty", "final_price"]),
        )
        .await;
        let reopened = Core::open(t.core.db().clone(), t.clock.clone(), "UTC").await?;
        assert_eq!(
            reopened.settings().issue_required,
            vec![R::FinalPrice, R::Warranty]
        );
        reopened
            .update_settings(&admin(), set(&[R::Warranty, R::FinalPrice]))
            .await?;
        assert_eq!(count_audit(&reopened, "settings.updated").await, 1);
        // Повторы по-прежнему отклоняются, в любом порядке.
        assert_validation(
            reopened
                .update_settings(&admin(), set(&[R::Master, R::Warranty, R::Master]))
                .await,
            &[("issue_required", "invalid")],
        );
    }
    Ok(())
}

fn links_patch(list: Vec<FirmLink>) -> SettingsPatch {
    SettingsPatch {
        firm_links: Some(list),
        ..Default::default()
    }
}

fn own(id: &str, name: &str, url: &str) -> FirmLink {
    FirmLink {
        id: id.into(),
        name: name.into(),
        url: url.into(),
        enabled: true,
        qr_icon: None,
    }
}

#[tokio::test]
async fn firm_links_default_to_the_builtins() {
    for t in cores().await {
        assert_eq!(t.core.settings().firm_links, default_links(), "{}", t.label);
    }
}

#[tokio::test]
async fn firm_links_patch_replaces_the_list_and_journals_once() -> Result<(), CoreError> {
    for t in cores().await {
        let mut list = default_links();
        list[1].enabled = false;
        list[2].url = "  https://t.me/example_service ".into();
        list.push(own("link_k3x9", "ВКонтакте", "https://vk.com/example"));
        let s = t
            .core
            .update_settings(&admin(), links_patch(list.clone()))
            .await?;
        list[2].url = "https://t.me/example_service".into();
        assert_eq!(s.firm_links, list, "{}", t.label);
        assert_eq!(t.core.settings().firm_links, list, "{}", t.label);
        assert_eq!(count_audit(&t.core, "settings.updated").await, 1);
        assert!(
            audit_json(&t.core, "settings.updated")
                .await
                .contains("ссылки для QR-кодов"),
            "{}",
            t.label
        );
        // Тот же список — не правка.
        t.core
            .update_settings(&admin(), links_patch(list.clone()))
            .await?;
        assert_eq!(count_audit(&t.core, "settings.updated").await, 1);
    }
    Ok(())
}

#[tokio::test]
async fn firm_link_icons_persist_without_logging_the_image() -> Result<(), CoreError> {
    use mw_db::entity::setting;
    use sea_orm::EntityTrait;

    let png = "png:iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGN4rWEOAANMAUt//wpHAAAAAElFTkSuQmCC";
    let mut addresses = default_links();
    addresses[2].url = "https://t.me/example_service".into();
    let patch = |value: &str| {
        let mut links = serde_json::json!(addresses);
        links[2]["qr_icon"] = value.into();
        links_patch(serde_json::from_value(links).unwrap())
    };
    for t in cores().await {
        assert!(matches!(
            t.core.update_settings(&actor_with(&[]), patch(png)).await,
            Err(CoreError::Forbidden(Permission::SettingsManage))
        ));
        assert_validation(
            t.core.update_settings(&admin(), patch("png:bad")).await,
            &[("firm_links.2.qr_icon", "invalid_qr_icon")],
        );
        assert_eq!(t.core.settings().firm_links, default_links());
        assert_eq!(count_audit(&t.core, "settings.updated").await, 0);
        t.core.update_settings(&admin(), patch(png)).await?;
        // Старый сервер отклоняет список целиком при наличии неизвестного поля.
        let stored = setting::Entity::find_by_id("firm_links")
            .one(t.core.db())
            .await?
            .unwrap();
        let old = serde_json::from_str::<serde_json::Value>(&stored.value).unwrap();
        assert!(
            old == serde_json::json!(addresses),
            "{}: формат адресов изменился",
            t.label
        );
        let reopened = Core::open(t.core.db().clone(), t.clock.clone(), "UTC").await?;
        assert_eq!(
            serde_json::json!(reopened.settings().firm_links)[2]["qr_icon"],
            png
        );
        reopened.update_settings(&admin(), patch(png)).await?;
        assert_eq!(count_audit(&reopened, "settings.updated").await, 1);
        assert!(
            !audit_json(&reopened, "settings.updated")
                .await
                .contains("iVBORw0")
        );
        let cleared = reopened.update_settings(&admin(), patch("")).await?;
        assert_eq!(cleared.firm_links, addresses);
    }
    Ok(())
}

#[tokio::test]
async fn firm_links_patch_errors_come_with_paths() -> Result<(), CoreError> {
    for t in cores().await {
        let mut no_telegram = default_links();
        no_telegram.remove(2);
        assert_validation(
            t.core
                .update_settings(&admin(), links_patch(no_telegram))
                .await,
            &[("firm_links", "builtin_missing")],
        );
        let mut bad = default_links();
        bad[0].url = "t.me/servis".into();
        assert_validation(
            t.core.update_settings(&admin(), links_patch(bad)).await,
            &[("firm_links.0.url", "not_a_link")],
        );
        // Регистр схемы не важен, как и раньше.
        let mut ok = default_links();
        ok[2].url = "HTTPS://t.me/x".into();
        t.core.update_settings(&admin(), links_patch(ok)).await?;
    }
    Ok(())
}

#[tokio::test]
async fn firm_links_need_settings_manage() {
    for t in cores().await {
        let res = t
            .core
            .update_settings(&actor_with(&[]), links_patch(default_links()))
            .await;
        assert!(
            matches!(res, Err(CoreError::Forbidden(Permission::SettingsManage))),
            "{}",
            t.label
        );
    }
}

#[tokio::test]
async fn act_terms_compare_both_values_and_avoid_logging_contents() -> Result<(), CoreError> {
    let contract = "  <p>Локальные условия</p>\r\nПродолжение  ";
    for t in cores().await {
        let patch = |text: &str, expected: TermsValue, formatted| SettingsPatch {
            intake_terms: Some(text.into()),
            intake_terms_guard: Some(TermsGuard {
                expected,
                formatted,
            }),
            ..Default::default()
        };
        let raw = TermsValue {
            text: contract.to_owned(),
            formatted: false,
        };
        let saved = t
            .core
            .update_settings(&admin(), patch(contract, initial_terms(None), false))
            .await?;
        assert_eq!(saved.intake_terms, contract);
        assert!(!saved.intake_terms_formatted);
        let format = patch(contract, raw.clone(), true);
        let formatted = t.core.update_settings(&admin(), format.clone()).await?;
        assert_eq!(formatted.intake_terms, contract);
        assert!(formatted.intake_terms_formatted);
        let audit_count_before_noop = count_audit(&t.core, "settings.updated").await;
        assert_eq!(audit_count_before_noop, 2);
        t.core.update_settings(&admin(), format).await?;
        t.core
            .update_settings(
                &admin(),
                SettingsPatch {
                    intake_terms: Some(contract.into()),
                    ..Default::default()
                },
            )
            .await?;
        let audit_count_after_noop = count_audit(&t.core, "settings.updated").await;
        assert_eq!(audit_count_after_noop, audit_count_before_noop);
        // Старое окно видит тот же текст, но не знает о новом оформлении.
        assert!(matches!(
            t.core
                .update_settings(&admin(), patch("Старое окно", raw, false))
                .await,
            Err(CoreError::TermsConflict)
        ));
        let stale_text = TermsValue {
            text: contract.trim().into(),
            formatted: true,
        };
        assert!(matches!(
            t.core
                .update_settings(&admin(), patch(contract, stale_text, false))
                .await,
            Err(CoreError::TermsConflict)
        ));
        let reopened = Core::open(t.core.db().clone(), t.clock.clone(), "UTC").await?;
        assert_eq!(reopened.settings(), formatted);
        let audit = audit_json(&reopened, "settings.updated").await;
        assert!(!audit.contains("Локальные условия"));
        assert!(!audit.contains("Стоимость услуг"));
        assert!(audit.contains("условий приёма") || audit.contains("условия приёма"));
    }
    Ok(())
}

#[tokio::test]
async fn act_terms_concurrent_updates_only_one_can_succeed() -> Result<(), CoreError> {
    for t in cores().await {
        let other = Core::open(t.core.db().clone(), t.clock.clone(), "UTC").await?;
        let patch = |text: &str| SettingsPatch {
            issue_terms: Some(text.to_owned()),
            issue_terms_guard: Some(TermsGuard {
                expected: initial_terms(None),
                formatted: true,
            }),
            firm_phone: Some(text.to_owned()),
            ..Default::default()
        };
        let actor = admin();
        let (first, second) = tokio::join!(
            t.core.update_settings(&actor, patch("111")),
            other.update_settings(&actor, patch("222"))
        );
        let winner = match (first, second) {
            (Ok(saved), Err(CoreError::TermsConflict))
            | (Err(CoreError::TermsConflict), Ok(saved)) => saved,
            result => panic!("{}: {result:?}", t.label),
        };
        assert_eq!(winner.issue_terms, winner.firm_phone);
        let reopened = Core::open(t.core.db().clone(), t.clock.clone(), "UTC").await?;
        assert_eq!(reopened.settings(), winner);
        assert_eq!(count_audit(&reopened, "settings.updated").await, 1);
    }
    Ok(())
}
