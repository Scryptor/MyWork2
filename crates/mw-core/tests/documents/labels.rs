#![allow(clippy::unwrap_used)]
use crate::common::*;
use mw_core::{Actor, AttachmentVariant, CoreError, labels::*};
use mw_db::entity::{attachment, label_template};
use mw_domain::{
    labels::{LabelProfile, LabelSpec},
    permission::{Permission, PermissionSet},
};
use sea_orm::{EntityTrait, PaginatorTrait};
use serde_json::json;

fn tech(id: i64) -> Actor {
    Actor::for_tests(
        Some(id),
        "Приёмка",
        PermissionSet::from_codes(["labels_print"]),
    )
}

pub(super) fn template(shared: bool) -> LabelTemplateEdit {
    LabelTemplateEdit {
        id: None,
        version: 0,
        name: "Микросхема".into(),
        shared,
        spec: LabelSpec::new("text", json!({"text":"NE555"})),
        profile: LabelProfile::large(),
    }
}

#[tokio::test]
async fn labels_permissions_and_versions() {
    for t in cores().await {
        let core = t.core;
        let role = role_id_by_name(&core, "Администратор").await;
        let admin = Actor::for_tests(
            Some(insert_user_row(&core, "admin", role, true).await),
            "Администратор",
            PermissionSet::all(),
        );
        let user = tech(insert_user_row(&core, "printer", role, true).await);
        let initial = core.label_state(&admin).await.unwrap();
        assert!(initial.enabled);
        assert_eq!(initial.scope.len(), 64);
        assert!(core.label_templates(&user).await.unwrap().is_empty());
        assert!(matches!(
            core.enable_labels(&user, false).await,
            Err(CoreError::Forbidden(Permission::SettingsManage))
        ));
        assert_eq!(core.label_state(&user).await.unwrap(), initial);
        let off = core.enable_labels(&admin, false).await.unwrap();
        assert!(!off.enabled);
        assert_eq!(off.scope, initial.scope);
        assert_eq!(core.label_state(&user).await.unwrap(), off);
        assert!(core.label_templates(&admin).await.is_err());
        assert_eq!(core.enable_labels(&admin, true).await.unwrap(), initial);
        assert!(matches!(
            core.label_templates(&user_actor(9)).await,
            Err(CoreError::Forbidden(_))
        ));
        assert!(matches!(
            core.save_label_template(&user, template(true)).await,
            Err(CoreError::Forbidden(Permission::LabelsManage))
        ));
        let mut restricted = printer(false);
        restricted.system = true;
        assert!(matches!(
            core.save_label_printer(&user, restricted).await,
            Err(CoreError::Forbidden(Permission::LabelsManage))
        ));
        assert!(core.label_printers(&admin).await.unwrap().is_empty());
        let mut old = template(false);
        let saved = core.save_label_template(&user, old.clone()).await.unwrap();
        assert_eq!(saved.version, 1);
        assert!(core.label_templates(&admin).await.unwrap().is_empty());
        old.id = Some(saved.id);
        old.version = 1;
        assert_eq!(
            core.save_label_template(&user, old.clone()).await.unwrap(),
            saved
        );
        assert!(
            core.save_label_template(&tech(11), old.clone())
                .await
                .is_err()
        );
        let mut next = old.clone();
        next.name = "Таймеры".into();
        assert_eq!(
            core.save_label_template(&user, next).await.unwrap().version,
            2
        );
        assert!(matches!(
            core.save_label_template(&user, old).await,
            Err(CoreError::Conflict {
                current_version: 2,
                ..
            })
        ));
        let public = core
            .save_label_template(&admin, template(true))
            .await
            .unwrap();
        assert_eq!(core.label_templates(&user).await.unwrap().len(), 2);
        assert!(
            core.delete_label_template(&user, public.id, 1)
                .await
                .is_err()
        );
        core.enable_labels(&admin, false).await.unwrap();
        assert!(core.label_templates(&user).await.is_err());
        assert_eq!(
            label_template::Entity::find()
                .count(core.db())
                .await
                .unwrap(),
            2
        );
        mw_db::transfer::check_schema(core.db()).await.unwrap();
    }
}

pub(super) fn png() -> Vec<u8> {
    let mut buffer = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(32, 16, image::Rgba([0, 0, 0, 128]))
        .write_to(&mut buffer, image::ImageFormat::Png)
        .unwrap();
    buffer.into_inner()
}

#[tokio::test]
async fn labels_internal_images_are_not_attachments_or_public_drafts() {
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let core = t.core.with_attachments_dir(dir.path().into());
        let admin = admin();
        let other = tech(32);
        core.enable_labels(&admin, true).await.unwrap();
        assert!(
            core.upload_label_image(&admin, b"invalid".to_vec())
                .await
                .is_err()
        );
        let id = core.upload_label_image(&admin, png()).await.unwrap().id;
        let row = attachment::Entity::find()
            .one(core.db())
            .await
            .unwrap()
            .unwrap();
        assert!(
            core.attachment_file(&admin, row.id, AttachmentVariant::Full)
                .await
                .is_err()
        );
        assert!(core.delete_attachment(&admin, row.id).await.is_err());
        assert!(
            core.update_attachment_caption(&admin, row.id, "МК".into())
                .await
                .is_err()
        );
        assert!(core.label_image_bytes(&other, &id).await.is_err());
        let mut form = template(true);
        form.spec = LabelSpec::new("image", json!({"image":"missing"}));
        assert!(
            core.save_label_template(&admin, form.clone())
                .await
                .is_err()
        );
        assert_eq!(
            label_template::Entity::find()
                .count(core.db())
                .await
                .unwrap(),
            0
        );
        form.spec.values["image"] = json!(id);
        let saved = core.save_label_template(&admin, form).await.unwrap();
        let bytes = core.label_image_bytes(&other, &id).await.unwrap();
        assert_eq!(
            image::load_from_memory(&bytes).unwrap().to_rgba8()[(0, 0)][3],
            128
        );
        core.delete_label_template(&admin, saved.id, saved.version)
            .await
            .unwrap();
        assert!(core.label_image_bytes(&other, &id).await.is_err());
        assert!(core.label_image_bytes(&admin, &id).await.is_ok());
    }
}

#[tokio::test]
async fn labels_roll_library_is_versioned_and_separate_from_device() {
    for t in cores().await {
        let core = t.core;
        let a = admin();
        core.enable_labels(&a, true).await.unwrap();
        let mut edit = LabelRollEdit {
            id: None,
            version: 0,
            profile: LabelProfile::small(),
        };
        assert!(core.save_label_roll(&tech(4), edit.clone()).await.is_err());
        let first = core.save_label_roll(&a, edit.clone()).await.unwrap();
        edit.id = Some(first.id);
        assert_eq!(
            core.save_label_roll(&a, edit.clone())
                .await
                .unwrap()
                .version,
            1
        );
        edit.profile.x_shift = -2;
        assert!(matches!(
            core.save_label_roll(&a, edit.clone()).await,
            Err(CoreError::Conflict { .. })
        ));
        edit.version = 1;
        assert_eq!(core.save_label_roll(&a, edit).await.unwrap().version, 2);
        assert_eq!(core.label_rolls(&a).await.unwrap()[0].profile.x_shift, -2);
        core.delete_label_roll(&a, first.id, 2).await.unwrap();
        assert!(core.label_rolls(&a).await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn labels_import_is_explicit_and_saves_nothing_during_review() {
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let core = t.core.with_attachments_dir(dir.path().into());
        let a = admin();
        core.enable_labels(&a, true).await.unwrap();
        let saved = core.save_label_template(&a, template(true)).await.unwrap();
        let key = "0123456789abcdef0123456789abcdef.png";
        let mut request = LabelImportInput {
            profiles: json!({"43x15":LabelProfile::small()}),
            presets: json!([
                {"name":"Плата","template":"editor","profile":"43x15","values":{"orientation":"portrait","layout":{"width":15,"height":43,"layers":[{"kind":"image","x":1,"y":4,"w":13,"h":6,"src":key}]}}},
                {"name":"Ссылка","template":"image","profile":"43x15","values":{"image":"../missing.png"}},
                {"name":"Номера","template":"serial","profile":"43x15","values":{"prefix":"№ А-","start":42,"code":"qr"}},
                {"name":saved.name,"template":"text","profile":"58x40-d","values":{"text":"NE556"}},
                {"name":saved.name,"template":"text","profile":"58x40-d","values":{"text":"NE555"}},
                {"name":"Слой","template":"editor","profile":"43x15","values":{"layout":{"width":43,"height":15,"layers":[{"kind":"future","x":1,"y":1,"w":5,"h":5}]}}}
            ]),
            images: Default::default(),
        };
        assert!(
            core.inspect_label_import(&tech(4), request.clone())
                .await
                .is_err()
        );
        let first = core
            .inspect_label_import(&a, request.clone())
            .await
            .unwrap();
        assert!(first.templates[0].issue.contains("Изображение недоступно"));
        assert!(first.templates[1].template.is_none());
        assert_eq!(first.templates[2].previous_code, "-0042");
        assert!(first.templates[2].needs_choice);
        assert!(first.templates[3].conflict);
        assert_ne!(first.templates[3].name, saved.name);
        assert!(first.templates[4].duplicate);
        assert!(first.templates[5].issue.contains("Слой"));
        let image = core.upload_label_image(&a, png()).await.unwrap();
        request.images.insert(key.into(), image.id.clone());
        let reviewed = core.inspect_label_import(&a, request).await.unwrap();
        assert_eq!(core.label_templates(&a).await.unwrap().len(), 1);
        assert!(core.label_rolls(&a).await.unwrap().is_empty());
        let item = reviewed.templates[0].template.clone().unwrap();
        assert_eq!(item.spec.values["layout"]["layers"][0]["src"], image.id);
        assert_eq!(item.spec.values["orientation"], "portrait");
        core.discard_label_image(&a, &image.id).await.unwrap();
        assert!(core.save_label_template(&a, item).await.is_err());
        assert_eq!(core.label_templates(&a).await.unwrap().len(), 1);
    }
}

pub(super) fn printer(emulator: bool) -> LabelPrinterEdit {
    LabelPrinterEdit {
        id: None,
        version: 0,
        name: "Приёмка".into(),
        station: "Стойка".into(),
        emulator,
        system: false,
        shared: false,
        profile: LabelProfile::large(),
    }
}

#[tokio::test]
async fn labels_system_printer_is_distinct_from_direct_and_emulator() {
    for t in cores().await {
        let core = t.core;
        let a = admin();
        let mut legacy = serde_json::to_value(printer(false)).unwrap();
        legacy.as_object_mut().unwrap().remove("system");
        let mut edit: LabelPrinterEdit = serde_json::from_value(legacy).unwrap();
        assert_eq!(edit, printer(false));
        edit.profile.dpi = 203;
        let save = |body| core.save_label_printer(&a, body);
        assert!(
            matches!(save(edit.clone()).await, Err(CoreError::InUse(msg)) if msg.contains("300 dpi"))
        );
        edit.system = true;
        let mut invalid = edit.clone();
        invalid.emulator = true;
        assert!(
            matches!(save(invalid).await, Err(CoreError::InUse(msg)) if msg.contains("эмулятор"))
        );
        for (speed, darkness) in [(Some(2), None), (None, Some(8))] {
            let mut invalid = edit.clone();
            invalid.profile.speed = speed;
            invalid.profile.darkness = darkness;
            assert!(
                matches!(save(invalid).await, Err(CoreError::InUse(msg)) if msg.contains("драйвере"))
            );
        }
        assert!(core.label_printers(&a).await.unwrap().is_empty());
        edit.profile.dpi = 300;
        let p = save(edit.clone()).await.unwrap();
        assert!(p.system && !p.emulator && !p.shared && !p.online && !p.pending);
        edit.system = false;
        edit.id = Some(p.id);
        edit.version = p.version;
        assert!(
            matches!(save(edit).await, Err(CoreError::InUse(msg)) if msg.contains("подключения"))
        );
        assert_eq!(core.label_printers(&a).await.unwrap(), [p]);
    }
}

#[tokio::test]
async fn labels_printer_is_private_and_cannot_change_roll_over_a_normal_edit() {
    for t in cores().await {
        let core = t.core;
        let a = admin();
        core.enable_labels(&a, true).await.unwrap();
        let mut edit = printer(false);
        let saved = core.save_label_printer(&a, edit.clone()).await.unwrap();
        assert!(!saved.online && !saved.shared && saved.pending);
        assert!(core.label_printers(&tech(7)).await.unwrap().is_empty());
        edit.id = Some(saved.id);
        edit.version = saved.version;
        edit.shared = true;
        let new = core.save_label_printer(&a, edit.clone()).await.unwrap();
        assert_eq!(
            core.label_printers(&tech(7)).await.unwrap(),
            std::slice::from_ref(&new)
        );
        edit.version = new.version;
        edit.profile = LabelProfile::small();
        assert!(core.save_label_printer(&a, edit).await.is_err());
        assert_eq!(
            core.label_printers(&a).await.unwrap()[0].profile,
            LabelProfile::large()
        );
        core.delete_label_printer(&a, new.id, new.version)
            .await
            .unwrap();
        assert!(core.label_printers(&a).await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn labels_import_of_conflicting_profile_is_idempotent() {
    for t in cores().await {
        let a = admin();
        t.core.enable_labels(&a, true).await.unwrap();
        let mut profile = LabelProfile::small();
        t.core
            .save_label_roll(
                &a,
                LabelRollEdit {
                    id: None,
                    version: 0,
                    profile: profile.clone(),
                },
            )
            .await
            .unwrap();
        profile.x_shift = -2;
        let input = LabelImportInput {
            presets: json!([]),
            profiles: json!({"43x15":profile}),
            images: Default::default(),
        };
        let mut review = t
            .core
            .inspect_label_import(&a, input.clone())
            .await
            .unwrap();
        assert!(review.rolls[0].conflict);
        let edited = review.rolls[0].roll.take().unwrap();
        t.core.save_label_roll(&a, edited).await.unwrap();
        let review = t.core.inspect_label_import(&a, input).await.unwrap();
        assert!(review.rolls[0].duplicate);
    }
}

#[tokio::test]
async fn labels_import_and_save_reject_a_shifted_barcode_just_like_preview() {
    for t in cores().await {
        let a = admin();
        let core = t.core;
        core.enable_labels(&a, true).await.unwrap();
        let mut edit = template(true);
        edit.spec = LabelSpec::new("barcode", json!({"kind":"code128","data":"0042"}));
        edit.profile.x_shift = -200;
        let preview = core
            .preview_label(
                &a,
                LabelRequest {
                    printer: None,
                    profile: edit.profile.clone(),
                    copies: 1,
                    source: LabelSource::Form {
                        spec: edit.spec.clone(),
                    },
                },
            )
            .await
            .unwrap();
        let reason = "После сдвига";
        assert!(
            preview.blockers.iter().any(|v| v.contains(reason)),
            "{:?}",
            preview.blockers
        );
        let incoming = LabelImportInput {
            profiles: json!({"58x40-d":edit.profile}),
            presets: json!([{"name":edit.name,"template":"barcode","profile":"58x40-d","values":edit.spec.values}]),
            images: Default::default(),
        };
        let review = core.inspect_label_import(&a, incoming).await.unwrap();
        let item = &review.templates[0];
        let blocked = matches!(core.save_label_template(&a, edit.clone()).await, Err(CoreError::InUse(v)) if v.contains(reason));
        assert_eq!(
            (
                item.issue.contains(reason),
                item.template.is_none(),
                blocked,
                core.label_templates(&a).await.unwrap().len()
            ),
            (true, true, true, 0)
        );
        edit.profile.x_shift = 0;
        core.save_label_template(&a, edit).await.unwrap();
    }
}
