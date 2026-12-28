//! Настройки общей ставки и личных ставок мастеров.

use crate::common::*;
use chrono::{Duration, NaiveDateTime};
use mw_core::{Core, CoreError, MasterRateChange, SettingsPatch, UserPatch};
use mw_domain::permission::Permission::{SettingsManage, UsersManage};
use serde_json::json;

fn change(
    version: i64,
    effective_at: Option<NaiveDateTime>,
    percent: Option<u8>,
) -> MasterRateChange {
    MasterRateChange {
        version,
        effective_at,
        percent,
        delete: false,
        confirm_past: false,
    }
}

#[tokio::test]
async fn future_rate_switches_without_restart_and_old_settings_preserve_history()
-> Result<(), CoreError> {
    for t in cores().await {
        set_setting_directly(&t.core, "master_percent", json!(37)).await;
        let core = Core::open(t.core.db().clone(), t.clock.clone(), "UTC").await?;
        core.update_settings(
            &admin(),
            SettingsPatch {
                timezone: Some("Europe/Moscow".into()),
                ..Default::default()
            },
        )
        .await?;
        let now = core.now();
        let future = now + Duration::seconds(1);
        let h = core.master_rates(&admin(), None).await?;
        assert_eq!(
            (h.now, h.current_percent, h.initial_percent, h.version),
            (now, 37, 37, 0)
        );
        let h = core
            .change_master_rate(&admin(), None, change(h.version, Some(future), Some(45)))
            .await?;
        assert_eq!(
            (h.current_percent, h.version, core.settings().master_percent),
            (37, 1, 37)
        );
        t.clock.advance(Duration::seconds(1));
        assert_eq!(core.settings().master_percent, 45);

        // После перевода местного времени назад та же ставка снова запланирована.
        // В настройках и в истории она должна вступить в силу в одну и ту же секунду.
        let shifted = core
            .update_settings(
                &admin(),
                SettingsPatch {
                    timezone: Some("Europe/Kaliningrad".into()),
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(shifted.master_percent, 37);
        for (elapsed, percent, active) in [(3599, 37, None), (1, 45, Some(future))] {
            t.clock.advance(Duration::seconds(elapsed));
            let history = core.master_rates(&admin(), None).await?;
            assert_eq!(core.settings().master_percent, percent);
            assert_eq!(
                (history.current_percent, history.effective_at),
                (percent, active)
            );
            assert_eq!(
                (history.version, history.rates.as_slice()),
                (1, h.rates.as_slice())
            );
        }

        let patch = |percent| SettingsPatch {
            master_percent: Some(percent),
            ..Default::default()
        };
        assert_eq!(
            core.update_settings(&admin(), patch(45))
                .await?
                .master_percent,
            45
        );
        assert_eq!(core.master_rates(&admin(), None).await?.version, 1);
        t.clock.advance(Duration::seconds(1));
        assert_eq!(
            core.update_settings(&admin(), patch(100))
                .await?
                .master_percent,
            100
        );
        let reopened = Core::open(core.db().clone(), t.clock.clone(), "UTC").await?;
        assert_eq!(reopened.settings().master_percent, 100);
        let h = reopened.master_rates(&admin(), None).await?;
        assert_eq!(
            (h.initial_percent, h.current_percent, h.version),
            (37, 100, 2)
        );
        assert_eq!(h.rates.len(), 2);
        assert_eq!(h.rates[0].effective_at, future);
        assert_eq!(h.rates[1].effective_at, core.now());
        assert_eq!(h.rates[1].percent, Some(100));
    }
    Ok(())
}

#[tokio::test]
async fn first_personal_rate_preserves_the_initial_general_percent() -> Result<(), CoreError> {
    for t in cores().await {
        let c = &t.core;
        let master = make_master(c, "Антон").await;
        c.change_master_rate(&admin(), Some(master), change(0, None, Some(45)))
            .await?;
        assert_eq!(setting_value(c, "master_percent").await, json!(50));
        c.change_master_rate(&admin(), None, change(0, None, Some(42)))
            .await?;
        let second = make_master(c, "Борис").await;
        c.change_master_rate(&admin(), Some(second), change(0, None, Some(30)))
            .await?;
        assert_eq!(setting_value(c, "master_percent").await, json!(50));
    }
    Ok(())
}

#[tokio::test]
async fn personal_rate_can_fix_same_percent_and_revert_to_changing_general_rate()
-> Result<(), CoreError> {
    for t in cores().await {
        let core = &t.core;
        let id = make_master(core, "Антон").await;
        let future = core.now() + Duration::hours(1);
        let personal = Some(id);
        let h = core
            .change_master_rate(&admin(), personal, change(0, Some(future), Some(50)))
            .await?;
        assert_eq!((h.version, h.rates.len()), (1, 1));
        core.change_master_rate(&admin(), None, change(0, None, Some(42)))
            .await?;
        assert_eq!(
            core.master_rates(&admin(), personal).await?.current_percent,
            42
        );
        t.clock.advance(Duration::hours(1));
        let h = core.master_rates(&admin(), personal).await?;
        assert_eq!(
            (h.current_percent, h.general_percent, h.effective_at),
            (50, 42, Some(future))
        );
        t.clock.advance(Duration::seconds(1));
        let h = core
            .change_master_rate(&admin(), personal, change(1, None, Some(0)))
            .await?;
        assert_eq!(h.current_percent, 0);
        t.clock.advance(Duration::seconds(1));
        let h = core
            .change_master_rate(&admin(), personal, change(2, None, None))
            .await?;
        assert_eq!(
            (h.current_percent, h.version, h.rates[2].percent),
            (42, 3, None)
        );
        t.clock.advance(Duration::seconds(1));
        core.change_master_rate(&admin(), None, change(1, None, Some(41)))
            .await?;
        let h = core
            .change_master_rate(&admin(), personal, change(2, None, None))
            .await?;
        assert_eq!((h.current_percent, h.version, h.rates.len()), (41, 3, 3));
        let audit = audit_details(core, "master_rate.changed").await;
        assert_eq!(audit.len(), 5);
        assert_eq!(audit[0]["master_user_id"], id);
        assert_eq!(audit[0]["effective_at"], json!(future));
        assert_eq!(audit[2]["percent"], 0);
        assert_eq!(audit[3]["percent"], json!(null));
        assert!(
            serde_json::to_value(core.settings())
                .unwrap()
                .get("rates")
                .is_none()
        );
    }
    Ok(())
}

#[tokio::test]
async fn conflicts_retries_and_past_corrections_are_distinct() -> Result<(), CoreError> {
    for t in cores().await {
        let core = &t.core;
        let at = core.now();
        let initial = change(0, None, Some(38));
        core.change_master_rate(&admin(), None, initial.clone())
            .await?;
        t.clock.advance(Duration::seconds(1));
        let h = core.change_master_rate(&admin(), None, initial).await?;
        assert_eq!((h.version, h.rates.len()), (1, 1));
        assert!(matches!(
            core.change_master_rate(&admin(), None, change(0, None, Some(40)))
                .await,
            Err(CoreError::Conflict {
                current_version: 1,
                ..
            })
        ));
        let mut correction = change(1, Some(at), Some(40));
        assert_validation(
            core.change_master_rate(&admin(), None, correction.clone())
                .await,
            &[("confirm_past", "required")],
        );
        correction.confirm_past = true;
        let h = core
            .change_master_rate(&admin(), None, correction.clone())
            .await?;
        assert_eq!((h.current_percent, h.rates.len(), h.version), (40, 1, 2));
        correction.confirm_past = false;
        assert_eq!(
            core.change_master_rate(&admin(), None, correction).await?,
            h
        );
        let mut deletion = MasterRateChange {
            delete: true,
            ..change(2, Some(at), None)
        };
        assert_validation(
            core.change_master_rate(&admin(), None, deletion.clone())
                .await,
            &[("confirm_past", "required")],
        );
        deletion.confirm_past = true;
        let h = core
            .change_master_rate(&admin(), None, deletion.clone())
            .await?;
        assert_eq!((h.current_percent, h.rates.len(), h.version), (50, 0, 3));
        assert_eq!(core.change_master_rate(&admin(), None, deletion).await?, h);
        assert_eq!(core.settings().master_percent, 50);
        assert_eq!(count_audit(core, "master_rate.changed").await, 3);
    }
    Ok(())
}

#[tokio::test]
async fn validate_rights_master_and_rate_before_writing() -> Result<(), CoreError> {
    for t in cores().await {
        let core = &t.core;
        let id = make_master(core, "Антон").await;
        for (actor, target, missing) in [
            (actor_with(&[]), None, SettingsManage),
            (actor_with(&[UsersManage]), Some(id), SettingsManage),
            (actor_with(&[SettingsManage]), Some(id), UsersManage),
        ] {
            assert!(
                matches!(core.master_rates(&actor, target).await, Err(CoreError::Forbidden(p)) if p == missing)
            );
            assert!(
                matches!(core.change_master_rate(&actor, target, change(0, None, Some(20))).await, Err(CoreError::Forbidden(p)) if p == missing)
            );
        }
        core.master_rates(&actor_with(&[SettingsManage]), None)
            .await?;
        assert!(matches!(
            core.change_master_rate(&admin(), Some(id + 999), change(0, None, Some(20)))
                .await,
            Err(CoreError::NotFound { .. })
        ));
        let disabled = core
            .update_user(
                &admin(),
                id,
                1,
                UserPatch {
                    active: Some(false),
                    ..Default::default()
                },
            )
            .await?;
        core.master_rates(&admin(), Some(id)).await?;
        core.update_user(
            &admin(),
            id,
            disabled.version,
            UserPatch {
                is_master: Some(false),
                ..Default::default()
            },
        )
        .await?;
        assert!(matches!(
            core.master_rates(&admin(), Some(id)).await,
            Err(CoreError::NotFound { .. })
        ));
        let now = core.now();
        for (input, field, code) in [
            (change(0, None, Some(101)), "percent", "out_of_range"),
            (change(0, None, None), "percent", "required"),
            (
                MasterRateChange {
                    delete: true,
                    ..change(0, None, None)
                },
                "effective_at",
                "required",
            ),
            (
                MasterRateChange {
                    delete: true,
                    ..change(0, Some(now), Some(45))
                },
                "percent",
                "invalid",
            ),
            (
                change(0, Some(now + Duration::milliseconds(1)), Some(45)),
                "effective_at",
                "invalid",
            ),
        ] {
            assert_validation(
                core.change_master_rate(&admin(), None, input).await,
                &[(field, code)],
            );
        }
        assert_eq!(count_audit(core, "master_rate.changed").await, 0);
        assert_eq!(core.master_rates(&admin(), None).await?.version, 0);
    }
    Ok(())
}

#[test]
fn omitted_fields_never_request_now_or_revert_to_general() {
    for bad in [
        json!({"version": 1, "percent": 45}),
        json!({"version": 1, "effective_at": null}),
        json!({"version": 1, "effective_at": null, "percent": null, "unknown": true}),
    ] {
        assert!(serde_json::from_value::<MasterRateChange>(bad).is_err());
    }
}
