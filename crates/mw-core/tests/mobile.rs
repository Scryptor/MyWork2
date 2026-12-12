#![allow(clippy::unwrap_used)]
mod common;

use common::{admin, cores, role_id_by_name, sample_new_order};
use mw_core::{Core, MobileTarget, NewUser};

async fn owner(core: &Core) -> String {
    core.create_user(
        &admin(),
        NewUser {
            login: "mobile".into(),
            display_name: "Тест".into(),
            role_id: role_id_by_name(core, "Администратор").await,
            password: "pass-test".into(),
            can_sign_in: true,
            is_master: false,
        },
    )
    .await
    .unwrap();
    core.login("mobile", "pass-test", "ПК").await.unwrap().token
}

#[tokio::test]
async fn per_session_limit_releases_expired_slots() {
    for t in cores().await {
        let owner = owner(&t.core).await;
        for _ in 0..8 {
            let ticket = t
                .core
                .issue_mobile_ticket(&owner, MobileTarget::Login {})
                .await
                .unwrap();
            let debug = format!("{ticket:?}");
            assert!(!debug.contains(&ticket.code));
            assert!(!debug.contains(ticket.pin.as_ref().unwrap()));
        }
        assert!(
            t.core
                .issue_mobile_ticket(&owner, MobileTarget::Login {})
                .await
                .is_err()
        );
        t.clock.advance(chrono::Duration::seconds(90));
        assert!(
            t.core
                .issue_mobile_ticket(&owner, MobileTarget::Login {})
                .await
                .is_ok()
        );
    }
}

#[tokio::test]
async fn admitted_upload_cannot_outlive_a_revoke_discard_accept_or_logout() {
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let core = t.core.with_attachments_dir(dir.path().into());
        let owner = owner(&core).await;
        let mut buffer = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(8, 8)
            .write_to(&mut buffer, image::ImageFormat::Png)
            .unwrap();
        for key in ["cancel", "discard", "accept", "logout"] {
            let target = MobileTarget::Draft {
                draft_key: key.into(),
            };
            let ticket = core.issue_mobile_ticket(&owner, target).await.unwrap();
            let camera = core.open_mobile_camera(&ticket.code).await.unwrap();
            let upload = core.start_mobile_upload(&camera.token).await.unwrap();
            let order = match key {
                "cancel" => {
                    core.revoke_mobile_ticket(&owner, &ticket.code)
                        .await
                        .unwrap();
                    None
                }
                "discard" => {
                    core.discard_draft(&admin(), key).await.unwrap();
                    None
                }
                "accept" => {
                    let mut order = sample_new_order();
                    order.attachment_draft = Some(key.into());
                    Some(core.create_order(&admin(), order).await.unwrap().id)
                }
                _ => {
                    core.logout(&owner).await.unwrap();
                    None
                }
            };
            assert!(
                core.save_mobile_photo(upload, buffer.get_ref().clone())
                    .await
                    .is_err()
            );
            assert!(
                core.list_draft_attachments(&admin(), key)
                    .await
                    .unwrap()
                    .is_empty()
            );
            if let Some(id) = order {
                assert!(
                    core.list_order_attachments(&admin(), id)
                        .await
                        .unwrap()
                        .is_empty()
                );
            }
            let folder = dir.path().join("attachments/drafts").join(key);
            assert!(!folder.exists() || folder.read_dir().unwrap().next().is_none());
        }
    }
}
