use super::*;
use std::{sync::Arc, time::Duration};
use tokio::time::timeout;

#[tokio::test]
async fn photo_work_waits_for_the_gate() -> Result<(), CoreError> {
    for (_, db) in mw_db::testing::all_backends().await {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(db, Arc::new(crate::SystemClock), "UTC")
            .await?
            .with_attachments_dir(dir.path().to_owned());
        let actor = Actor::unrestricted("Мастер");
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(5, 3)
            .write_to(&mut bytes, image::ImageFormat::Jpeg)
            .unwrap();
        let bytes = bytes.into_inner();
        let original = core
            .add_draft_attachment(&actor, "first", "a.jpg", bytes.clone())
            .await?;
        let thumb = core
            .attachment_file(&actor, original.id, AttachmentVariant::Thumb)
            .await?
            .path;
        std::fs::remove_file(&thumb).unwrap();
        let tx = core.begin_write().await?;
        attachment::Entity::update_many()
            .col_expr(
                attachment::Column::ThumbPath,
                Expr::value(Option::<String>::None),
            )
            .filter(attachment::Column::Id.eq(original.id))
            .exec(&tx)
            .await?;
        tx.commit().await?;

        let mut slots = Vec::new();
        for _ in 0..2 {
            let gate = core.photo_gate.clone();
            let (started, ready) = tokio::sync::oneshot::channel();
            let (release, wait) = std::sync::mpsc::channel();
            let task = tokio::spawn(async move {
                gate.run(move || {
                    started.send(()).unwrap();
                    wait.recv_timeout(Duration::from_secs(10)).ok();
                })
                .await
            });
            timeout(Duration::from_secs(5), ready)
                .await
                .unwrap()
                .unwrap();
            slots.push((release, task));
        }
        let mut upload =
            std::pin::pin!(core.add_draft_attachment(&actor, "second", "b.jpg", bytes));
        let mut rebuild =
            std::pin::pin!(core.attachment_file(&actor, original.id, AttachmentVariant::Thumb));
        let (a, b) = tokio::join!(
            timeout(Duration::from_millis(200), &mut upload),
            timeout(Duration::from_millis(200), &mut rebuild)
        );
        assert!(a.is_err(), "загрузка обошла очередь");
        assert!(b.is_err(), "миниатюра обошла очередь");
        std::fs::write(&thumb, b"already built").unwrap();
        for (release, task) in slots {
            release.send(()).unwrap();
            task.await.unwrap()?;
        }
        upload.await?;
        assert_eq!(rebuild.await?.path, thumb);
        assert_eq!(std::fs::read(thumb).unwrap(), b"already built");
    }
    Ok(())
}
