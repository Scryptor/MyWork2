//! Фрагменты фото ссылаются только на оригиналы того же заказа.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;

use common::*;
use mw_core::{ChecklistDevice, CoreError, NewOrder, OrderPatch};
use serde_json::{Value, json};
use std::io::Cursor;

fn photo() -> Vec<u8> {
    let mut image = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(40, 20)
        .write_to(&mut image, image::ImageFormat::Png)
        .unwrap();
    image.into_inner()
}

fn checklist(id: i64) -> Value {
    json!({"template":{"id":"custom","name":"Экран","items":[
        {"key":"screen","label":"Экран","group":"Корпус","icon":"display"}
    ]},"results":[],"photos":[{"attachment_id":id,"description":"Трещина","x":0.2,"y":0.1,"width":0.8,"height":0.5}],"note":""})
}

fn intake(data: Value, draft: &str) -> NewOrder {
    let mut input = serde_json::to_value(sample_new_order()).unwrap();
    input["checklist"] = data;
    input["attachment_draft"] = json!(draft);
    serde_json::from_value(input).unwrap()
}

fn patch(data: Value) -> OrderPatch {
    serde_json::from_value(data).unwrap()
}

#[tokio::test]
async fn usage_includes_photos_or_notes_but_skips_empty_and_outgoing_checks()
-> Result<(), CoreError> {
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let core = t.core.with_attachments_dir(dir.path().to_path_buf());
        let who = admin();
        let pic = core
            .add_draft_attachment(&who, "draft-a", "photo.png", photo())
            .await?;
        let mut data = checklist(pic.id);
        data["template"]["id"] = json!("tablet");
        core.create_order(&who, intake(data.clone(), "draft-a"))
            .await?;
        data["photos"] = json!([]);
        data["template"]["id"] = json!("phone");
        data["note"] = json!("Проверить при выдаче");
        core.create_order(&who, intake(data.clone(), "draft-b"))
            .await?;

        let outgoing = data.clone();
        data["note"] = json!("  ");
        let empty = core.create_order(&who, intake(data, "draft-c")).await?;
        core.update_order(
            &who,
            empty.id,
            1,
            patch(json!({"outgoing_checklist":outgoing})),
        )
        .await?;
        let device = ChecklistDevice {
            device_type: "ТЕЛЕФОН".into(),
            brand: "Samsung".into(),
            model: "A52".into(),
        };
        let usage = core.checklist_template_usage(&who, &device).await?;
        // Время приёма совпадает, стабильный порядок определяется идентификатором.
        assert_eq!(
            json!(usage),
            json!([{"id":"phone","count":1},{"id":"tablet","count":1}])
        );
        assert_eq!(count_audit(&core, "checklist_templates.updated").await, 0);
    }
    Ok(())
}

#[tokio::test]
async fn intake_accepts_own_draft_only_and_requires_descriptions_and_valid_crops()
-> Result<(), CoreError> {
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let core = t.core.with_attachments_dir(dir.path().to_path_buf());
        let pic = core
            .add_draft_attachment(&admin(), "draft-a", "photo.png", photo())
            .await?;
        let file = core
            .add_draft_attachment(&admin(), "draft-a", "doc.pdf", b"%PDF-1.4".to_vec())
            .await?;
        let valid = checklist(pic.id);
        for (field, bad) in [
            ("description", json!("  ")),
            ("description", json!("а".repeat(181))),
            ("width", json!(0.9)),
            ("x", json!(-0.2)),
            ("height", json!(0.0)),
            ("attachment_id", json!(file.id)),
            ("attachment_id", json!(99999)),
        ] {
            let mut data = valid.clone();
            data["photos"][0][field] = bad;
            assert!(
                matches!(
                    core.create_order(&admin(), intake(data, "draft-a")).await,
                    Err(CoreError::Validation(_))
                ),
                "{}",
                field
            );
        }
        assert!(matches!(
            core.create_order(&admin(), intake(valid.clone(), "draft-b"))
                .await,
            Err(CoreError::Validation(_))
        ));
        assert_eq!(count_audit(&core, "order.created").await, 0);
        let order = core
            .create_order(&admin(), intake(valid.clone(), "draft-a"))
            .await?;
        assert_eq!(serde_json::to_value(&order).unwrap()["checklist"], valid);
        assert!(
            last_audit(&core, order.id)
                .await
                .summary
                .contains("чек-лист")
        );
        let other = core.create_order(&admin(), sample_new_order()).await?;
        assert!(matches!(
            core.update_order(&admin(), other.id, 1, patch(json!({"checklist":valid})))
                .await,
            Err(CoreError::Validation(_))
        ));
        assert!(matches!(
            core.delete_attachment(&admin(), pic.id).await,
            Err(CoreError::InUse(_))
        ));
        let switch = patch(json!({"checklist":null,"outgoing_checklist":valid}));
        let updated = core
            .update_order(&admin(), order.id, 1, switch.clone())
            .await?;
        assert_eq!(updated.version, 2);
        let audit = last_audit(&core, order.id).await;
        assert_eq!(audit.details.unwrap()["changes"]["checklist"][0], valid);
        assert_eq!(
            core.update_order(&admin(), order.id, 1, switch).await?,
            updated
        );
        assert_eq!(count_audit(&core, "order.updated").await, 1);
        assert!(matches!(
            core.delete_attachment(&admin(), pic.id).await,
            Err(CoreError::InUse(_))
        ));
        core.update_order(
            &admin(),
            order.id,
            2,
            patch(json!({"outgoing_checklist":null})),
        )
        .await?;
        core.delete_attachment(&admin(), pic.id).await?;
    }
    Ok(())
}

/// Порядок обхода пунктов не меняет ни итог проверки, ни подпись сотрудника.
#[tokio::test]
async fn reordering_answers_does_not_replace_the_original_stamp() -> Result<(), CoreError> {
    for t in cores().await {
        let mut data = checklist(1);
        data["photos"] = json!([]);
        data["template"]["items"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "key":"body","label":"Корпус","group":"Корпус","icon":"body"
            }));
        data["results"] = json!([
            {"key":"body","status":"ok","note":""},
            {"key":"screen","status":"skipped","note":"Не включается"}
        ]);
        let order = t
            .core
            .create_order(&admin(), intake(data.clone(), "draft-a"))
            .await?;
        data["results"].as_array_mut().unwrap().reverse();
        let same = t
            .core
            .update_order(
                &mw_core::Actor::unrestricted("Мастер"),
                order.id,
                0,
                patch(json!({"checklist":data})),
            )
            .await?;
        assert_eq!(same, order);
        assert_eq!(count_audit(&t.core, "order.updated").await, 0);
    }
    Ok(())
}

#[tokio::test]
async fn saving_and_deleting_a_photo_cannot_leave_a_dangling_reference() -> Result<(), CoreError> {
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let core = t.core.with_attachments_dir(dir.path().to_path_buf());
        let who = admin();
        for save_first in [true, false] {
            let order = core.create_order(&who, sample_new_order()).await?;
            let pic = core
                .add_order_attachment(&who, order.id, "photo.png", photo())
                .await?;
            let data = checklist(pic.id);
            let save = core.update_order(&who, order.id, 1, patch(json!({"checklist":data})));
            let delete = core.delete_attachment(&who, pic.id);
            let outcome = if save_first {
                tokio::join!(biased; save,delete)
            } else {
                let (removed, saved) = tokio::join!(biased;delete,save);
                (saved, removed)
            };
            let current = core.get_order(&who, order.id).await?;
            let files = core.list_order_attachments(&who, order.id).await?;
            match outcome {
                (Ok(saved), Err(CoreError::InUse(_))) => {
                    assert_eq!(current, saved);
                    assert_eq!(current.checklist.unwrap().photos[0].attachment_id, pic.id);
                    assert_eq!(files, vec![pic]);
                }
                (Err(CoreError::Validation(_)), Ok(())) => {
                    assert_eq!(current, order);
                    assert!(files.is_empty());
                }
                other => panic!("{}: {other:?}", t.label),
            }
        }
    }
    Ok(())
}

#[tokio::test]
async fn snapshots_templates_and_original_photos_survive_transfer_and_backup()
-> Result<(), CoreError> {
    use mw_core::{AttachmentVariant, BackupKind, Core, backups::RestoreSource};
    use std::fs;

    // Пустая база на каждом движке. Реальный перенос идёт через проверенный пакет SQLite.
    for (backend, target) in mw_db::testing::all_backends_up_to(0).await {
        let t = cores().await.remove(0);
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let core = t.core.with_attachments_dir(folder.join("мастерская"));
        let who = admin();
        let order = core.create_order(&who, sample_new_order()).await?;
        let pic = core
            .add_order_attachment(&who, order.id, "photo.png", photo())
            .await?;
        let original = core
            .attachment_file(&who, pic.id, AttachmentVariant::Full)
            .await?;
        let bytes = fs::read(original.path).unwrap();
        let intake = checklist(pic.id);
        let mut outgoing = intake.clone();
        outgoing["photos"][0]["description"] = json!("Метка на рамке");
        outgoing["photos"][0]["x"] = json!(0.0);
        let sheets = patch(json!({"checklist":intake,"outgoing_checklist":outgoing}));
        let saved = core.update_order(&who, order.id, 1, sheets).await?;
        let expected = core
            .update_order(&who, order.id, 2, patch(json!({"device_type":"Планшет"})))
            .await?;
        assert_eq!(expected.device_type, "Планшет");
        assert_eq!(expected.checklist, saved.checklist);
        assert_eq!(expected.outgoing_checklist, saved.outgoing_checklist);
        let templates = core
            .save_checklist_templates(
                &who,
                serde_json::from_value(json!({
                    "version":0,"templates":[intake["template"]]
                }))
                .unwrap(),
            )
            .await?;

        let package = folder.join("перенос");
        core.export_workshop(&who, &package).await?;
        let verified = Core::verify_transfer_package(&package).await?;
        let open = async |path: &std::path::Path| -> Result<Core, CoreError> {
            let db = mw_db::connect(&mw_db::sqlite_url(&path.join("mywork.db"))).await?;
            Ok(Core::open(db, t.clock.clone(), "UTC")
                .await?
                .with_attachments_dir(path.into()))
        };
        let source = open(&package).await?;
        let server = folder.join("сервер");
        fs::create_dir(&server).unwrap();
        source
            .transfer_verified_workshop(&who, &target, &server, verified)
            .await?;
        let migrated = Core::open(target, t.clock.clone(), "UTC")
            .await?
            .with_attachments_dir(server);
        let returned = folder.join("возврат");
        migrated.export_workshop(&who, &returned).await?;
        let local = open(&returned).await?.with_backups();
        let backup = local.create_backup(&who, BackupKind::Manual).await?;
        let copy_dir = returned.join("backups").join(backup.name);
        RestoreSource::inspect(&returned, &copy_dir).await?;
        let copy = open(&copy_dir).await?;

        for current in [source, migrated, local, copy] {
            assert_eq!(
                current.get_order(&who, order.id).await?,
                expected,
                "{backend}"
            );
            assert_eq!(
                current.checklist_templates(&who).await?,
                templates,
                "{backend}"
            );
            let photo = current
                .attachment_file(&who, pic.id, AttachmentVariant::Full)
                .await?;
            assert_eq!(fs::read(&photo.path).unwrap(), bytes, "{backend}");
            assert!(matches!(
                current.delete_attachment(&who, pic.id).await,
                Err(CoreError::InUse(_))
            ));
            current.db().clone().close().await?;
        }
    }
    Ok(())
}

#[tokio::test]
async fn concurrent_replay_returns_the_same_intake_after_draft_photos_move() -> Result<(), CoreError>
{
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let core = t.core.with_attachments_dir(dir.path().to_path_buf());
        let who = admin();
        let pic = core
            .add_draft_attachment(&who, "intake-a", "photo.png", photo())
            .await?;
        let new = NewOrder {
            request_key: Some("repeat".into()),
            ..intake(checklist(pic.id), "intake-a")
        };
        let (first, second) = tokio::join!(
            core.create_order_marked(&who, new.clone()),
            core.create_order_marked(&who, new)
        );
        let (a, replayed_a) = first?;
        let (b, replayed_b) = second?;
        assert_ne!(replayed_a, replayed_b, "{}", t.label);
        assert_eq!(a, b, "{}", t.label);
        assert_eq!(a.checklist.unwrap().photos[0].attachment_id, pic.id);
        assert_eq!(core.list_order_attachments(&who, a.id).await?.len(), 1);
        assert_eq!(count_audit(&core, "order.created").await, 1);
    }
    Ok(())
}

fn filled_checklist(id: &str) -> Value {
    let items = (0..48).map(|i| json!({
        "key":format!("button-{i}"),"label":format!("Кнопка {i}"),"group":"Управление","icon":"button"
    })).collect::<Vec<_>>();
    let results = (0..48)
        .map(|i| {
            json!({
                "key":format!("button-{i}"),"status":"ok","note":""
            })
        })
        .collect::<Vec<_>>();
    json!({"template":{"id":id,"name":"Кнопки","items":items},"results":results,"note":"","photos":[]})
}

#[tokio::test]
async fn usage_counts_only_recent_model_intakes() -> Result<(), CoreError> {
    use mw_db::entity::order;
    use sea_orm::EntityTrait;
    for t in cores().await {
        let who = admin();
        let with_template = |id| {
            let mut input = sample_new_order();
            input.checklist = Some(serde_json::from_value(filled_checklist(id)).unwrap());
            input
        };
        let device = ChecklistDevice {
            device_type: "Телефон".into(),
            brand: "Samsung".into(),
            model: "A52".into(),
        };
        // Идентификаторы растут, время приёма у первых 501 заказа одинаковое.
        t.core.create_order(&who, with_template("tablet")).await?;
        let o = t.core.create_order(&who, with_template("phone")).await?;
        let size = order::Entity::find_by_id(o.id)
            .one(t.core.db())
            .await?
            .unwrap()
            .checklist
            .unwrap()
            .len();
        eprintln!("{}: {size} байт на приём, {} на 1000", t.label, size * 1000);
        copy_orders(&t, o.id, 499).await;
        let deleted = t.core.create_order(&who, with_template("tablet")).await?;
        t.core
            .delete_order(&who, deleted.id, deleted.version)
            .await?;
        let mut other = with_template("tablet");
        other.model = "A53".into();
        t.core.create_order(&who, other).await?;
        t.core.create_order(&who, sample_new_order()).await?;
        // Более поздний номер, но приём днём раньше тоже не попадает в первые 500.
        t.clock.set(t.core.now_utc() - chrono::Duration::days(1));
        t.core.create_order(&who, with_template("tablet")).await?;
        let usage = t.core.checklist_template_usage(&who, &device).await?;
        assert_eq!(
            json!(usage),
            json!([{"id":"phone","count":500}]),
            "{}",
            t.label
        );
    }
    Ok(())
}
