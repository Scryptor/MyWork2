//! Файлы из системного окна и из сети принадлежат одному ремонту.
#![allow(clippy::unwrap_used, clippy::expect_used)]
mod common;

use common::*;
use mw_core::{CoreError, OrderPatch};
use mw_domain::permission::Permission;
use std::fs;

#[tokio::test]
async fn deleted_order_folder_is_read_only() -> Result<(), CoreError> {
    use std::io::Read;
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let core = t.core.clone().with_attachments_dir(dir.path().into());
        let a = &admin();
        let order = core.create_order(a, sample_new_order()).await?;
        let root = core.order_folder(a, order.id).await?;
        fs::write(root.join("плата.bin"), b"original").unwrap();
        core.delete_order(a, order.id, order.version).await?;
        let deleted = &[("id", "deleted")];
        assert_validation(
            core.start_order_file(a, order.id, "новый.bin")
                .await
                .map(|_| ()),
            deleted,
        );
        assert_validation(
            core.create_order_directory(a, order.id, "Схемы").await,
            deleted,
        );
        assert_validation(
            core.delete_order_file(a, order.id, "плата.bin").await,
            deleted,
        );
        assert_validation(core.order_folder(a, order.id).await, deleted);
        let files = core.order_files(a, order.id).await?;
        assert_eq!(files.len(), 1, "{}", t.label);
        assert_eq!(files[0].name, "плата.bin");
        let mut bytes = vec![];
        let (mut file, len) = core.read_order_file(a, order.id, &files[0].name).await?;
        file.read_to_end(&mut bytes).unwrap();
        assert_eq!(len, bytes.len() as u64);
        assert_eq!(bytes, b"original");
    }
    Ok(())
}

#[tokio::test]
async fn working_folder_follows_the_order_and_keeps_large_originals() -> Result<(), CoreError> {
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let core = t.core.clone().with_attachments_dir(dir.path().into());
        let client = make_client(&t, "Первый", &[]).await;
        let other = make_client(&t, "Второй", &[]).await;
        let a = make_order_for(&t, client.id).await;
        let b = make_order_for(&t, client.id).await;
        let path = core.order_folder(&admin(), a.id).await?;
        let parent = path.parent().unwrap().to_owned();
        assert_eq!(
            core.order_folder(&admin(), b.id).await?.parent(),
            Some(parent.as_path())
        );
        assert_eq!(fs::read_dir(&parent).unwrap().count(), 2);
        assert!(core.order_subfolder(&admin(), a.id, "../").await.is_err());
        assert_ne!(core.order_folder(&admin(), b.id).await?, path);
        assert!(matches!(
            core.order_folder(&actor_with(&[Permission::ClientsView]), a.id)
                .await,
            Err(CoreError::Forbidden(Permission::OrdersEdit))
        ));
        assert!(matches!(
            core.client_folder_orders(&actor_with(&[Permission::OrdersEdit]), client.id)
                .await,
            Err(CoreError::Forbidden(Permission::ClientsView))
        ));
        assert!(core.order_folder(&admin(), i64::MAX).await.is_err());
        fs::create_dir(path.join("Дампы")).unwrap();
        let len = (1_u64 << 32) + 17;
        fs::File::create(path.join("Дампы/память.bin"))
            .unwrap()
            .set_len(len)
            .unwrap();
        let files = core.order_files(&actor_with(&[]), a.id).await?;
        assert_eq!(files.len(), 2);
        assert!(files[0].directory);
        assert_eq!(files[1].name, "Дампы/память.bin");
        assert_eq!(files[1].size, len);
        assert!(core.order_files(&admin(), b.id).await?.is_empty());
        core.update_order(
            &admin(),
            a.id,
            a.version,
            OrderPatch {
                client_id: Some(other.id),
                ..Default::default()
            },
        )
        .await?;
        let moved = core.order_folder(&admin(), a.id).await?;
        assert_ne!(moved.parent(), Some(parent.as_path()));
        assert_eq!(
            core.order_subfolder(&admin(), a.id, "Дампы").await?,
            moved.join("Дампы")
        );
        assert!(!path.exists());
        assert_eq!(core.order_files(&admin(), a.id).await?, files);
        assert_eq!(
            core.client_folder_orders(&admin(), client.id).await?,
            vec![b.id]
        );
    }
    Ok(())
}

#[tokio::test]
async fn failed_or_cancelled_upload_never_replaces_a_file() -> Result<(), CoreError> {
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let core = t.core.clone().with_attachments_dir(dir.path().into());
        let id = core.create_order(&admin(), sample_new_order()).await?.id;
        let path = core.order_folder(&admin(), id).await?;
        for name in [
            "..",
            "../outside",
            "a/b",
            r"a\b",
            "file:stream",
            "aux.txt",
            "a.",
            ".DS_Store",
        ] {
            assert!(
                core.start_order_file(&admin(), id, name).await.is_err(),
                "{name}"
            );
        }
        let mut partial = core.start_order_file(&admin(), id, "плата.bin").await?;
        partial.write(b"123").await?;
        assert!(core.order_files(&admin(), id).await?.is_empty());
        drop(partial);
        let mut upload = core.start_order_file(&admin(), id, "плата.bin").await?;
        upload.write(b"123").await?;
        fs::write(path.join("плата.bin"), b"456").unwrap();
        assert!(core.finish_order_file(&admin(), upload).await.is_err());
        assert_eq!(fs::read(path.join("плата.bin")).unwrap(), b"456");
        assert!(matches!(
            core.delete_order_file(&actor_with(&[Permission::OrdersCreate]), id, "плата.bin")
                .await,
            Err(CoreError::Forbidden(Permission::OrdersEdit))
        ));
        assert_eq!(fs::read(path.join("плата.bin")).unwrap(), b"456");
        assert_eq!(count_audit(&core, "attachment.deleted").await, 0);
        assert!(
            core.read_order_file(&admin(), id, "../плата.bin")
                .await
                .is_err()
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path(), path.join("link")).unwrap();
            fs::write(dir.path().join("outside"), b"outside").unwrap();
            assert!(
                core.read_order_file(&admin(), id, "link/outside")
                    .await
                    .is_err()
            );
            assert!(
                core.delete_order_file(&admin(), id, "link/outside")
                    .await
                    .is_err()
            );
            assert_eq!(core.order_files(&admin(), id).await?.len(), 1);
            assert!(dir.path().join("outside").is_file());
        }
    }
    Ok(())
}

#[tokio::test]
async fn nested_folders_keep_their_relative_names_and_cannot_be_erased_in_bulk()
-> Result<(), CoreError> {
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let core = t.core.with_attachments_dir(dir.path().into());
        let id = core.create_order(&admin(), sample_new_order()).await?.id;
        assert!(matches!(
            core.create_order_directory(&actor_with(&[Permission::OrdersCreate]), id, "Схемы")
                .await,
            Err(CoreError::Forbidden(Permission::OrdersEdit))
        ));
        assert!(core.order_files(&admin(), id).await?.is_empty());
        assert_eq!(count_audit(&core, "attachment.added").await, 0);
        assert!(
            core.create_order_directory(&admin(), id, "Схемы")
                .await?
                .directory
        );
        assert!(
            core.create_order_directory(&admin(), id, "Схемы/..")
                .await
                .is_err()
        );
        let mut upload = core
            .start_order_file(&admin(), id, "Схемы/узел.brd")
            .await?;
        upload.write(b"abc").await?;
        upload.write(b"def").await?;
        let file = core.finish_order_file(&admin(), upload).await?;
        assert_eq!(file.size, 6);
        assert!(!file.directory);
        assert_eq!(file.name, "Схемы/узел.brd");
        assert_eq!(core.order_files(&admin(), id).await?.len(), 2);
        assert!(core.delete_order_file(&admin(), id, "Схемы").await.is_err());
        core.delete_order_file(&admin(), id, &file.name).await?;
        core.delete_order_file(&admin(), id, "Схемы").await?;
        assert!(core.order_files(&admin(), id).await?.is_empty());
    }
    Ok(())
}

#[tokio::test]
async fn restarted_server_skips_unfinished_transfers_and_refuses_ambiguous_orders()
-> Result<(), CoreError> {
    for t in cores().await {
        let dir = tempfile::tempdir().unwrap();
        let core = t.core.clone().with_attachments_dir(dir.path().into());
        let a = core.create_order(&admin(), sample_new_order()).await?;
        let path = core.order_folder(&admin(), a.id).await?;
        let prev = path
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("Клиент № 567")
            .join(path.file_name().unwrap());
        fs::create_dir_all(&prev).unwrap();
        fs::write(prev.join("firmware.img"), b"1").unwrap();
        fs::write(path.join("firmware.img"), b"2").unwrap();
        let restarted = t.core.with_attachments_dir(dir.path().into());
        assert!(matches!(
            restarted.order_files(&admin(), a.id).await,
            Err(CoreError::InUse(_))
        ));
        fs::remove_dir_all(&prev).unwrap();
        assert_eq!(restarted.order_files(&admin(), a.id).await?.len(), 1);
        let temp = dir.path().join("attachments/drafts");
        fs::create_dir_all(&temp).unwrap();
        fs::write(temp.join(".upload-fixture-sample.part"), b"1").unwrap();
        fs::write(temp.join("other"), b"2").unwrap();
        restarted.cleanup_order_uploads()?;
        assert!(!temp.join(".upload-fixture-sample.part").exists());
        assert!(temp.join("other").exists());
    }
    Ok(())
}
