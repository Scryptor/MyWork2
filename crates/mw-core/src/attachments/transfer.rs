//! Проверяем и само дерево, и наличие оригиналов, на которые указывает база.
use std::path::Path;

use mw_db::entity::attachment;
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
};
use tokio_util::sync::CancellationToken;

use super::{store, tree};
use crate::CoreError;

/// Пока создавалась копия базы, принятый заказ мог переехать из drafts в orders.
pub(crate) struct Retained {
    path: String,
    moved: String,
}

pub(crate) async fn retained_files(db: &impl ConnectionTrait) -> Result<Vec<Retained>, CoreError> {
    use attachment::Column as A;
    // Читаем только столбцы, имеющиеся и в прежних версиях базы.
    let rows = attachment::Entity::find()
        .select_only()
        .column(A::OrderId)
        .column(A::Path)
        .column(A::ThumbPath)
        .filter(A::OrderId.is_not_null())
        .filter(A::Path.starts_with("attachments/drafts/"))
        .into_tuple::<(i64, String, Option<String>)>()
        .all(db)
        .await?;
    let mut files = Vec::with_capacity(rows.len());
    for (id, path, thumb) in rows {
        let name = path.rsplit('/').next().unwrap_or_default();
        let moved = format!("attachments/orders/{id}/{name}");
        if let Some(path) = thumb {
            files.push(Retained {
                path,
                moved: store::thumb_rel(&moved),
            });
        }
        files.push(Retained { path, moved });
    }
    Ok(files)
}

/// Проверяем каждую папку, включая корень вложений. Исчезнувший путь допустим,
/// символическая ссылка никогда не заменяет файл или папку.
fn regular_file(root: &Path, file: &Path) -> std::io::Result<bool> {
    use std::io::{Error, ErrorKind};
    let mut path = root.to_path_buf();
    for part in file.strip_prefix(root).map_err(Error::other)?.components() {
        path.push(part);
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if (path == file && meta.is_file()) || (path != file && meta.is_dir()) => {}
            Ok(_) => return Err(Error::other("Недопустимый путь сохранённого вложения")),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

pub(crate) fn copy_retained(
    source: &Path,
    target: &Path,
    paths: &[Retained],
    stats: &mut tree::TreeStats,
    cancel: &CancellationToken,
) -> std::io::Result<()> {
    use std::{fs, io::Error};
    let invalid = || Error::other("не удалось проверить сохранённое вложение в черновиках");
    for saved in paths {
        tree::check_cancel(cancel)?;
        let from = store::resolve(source, &saved.path).ok_or_else(invalid)?;
        let to = store::resolve(target, &saved.path).ok_or_else(invalid)?;
        let draft = from.parent().ok_or_else(invalid)?;
        let drafts = source.join("attachments/drafts");
        if draft.parent() != Some(&*drafts)
            || !draft
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(super::valid_key)
        {
            return Err(invalid());
        }
        let from = if regular_file(source, &from)? {
            from
        } else {
            let moved = store::resolve(source, &saved.moved).ok_or_else(invalid)?;
            if !regular_file(source, &moved)? {
                // Отсутствие оригинала обнаружит сверка со снимком. Превью можно создать заново.
                continue;
            }
            moved
        };
        fs::create_dir_all(to.parent().ok_or_else(invalid)?)?;
        let size = fs::copy(&from, &to)?;
        if tree::file_digest_until(&from, cancel)? != tree::file_digest_until(&to, cancel)? {
            return Err(invalid());
        }
        stats.files += 1;
        stats.bytes += size;
    }
    Ok(())
}

pub(crate) async fn copy_verified(
    db: &impl ConnectionTrait,
    source: &Path,
    target: &Path,
    cancel: CancellationToken,
    include_workfiles: bool,
) -> Result<tree::TreeStats, CoreError> {
    let stats = copy_attachments(db, source, target, cancel, include_workfiles).await?;
    verify_references(db, target).await?;
    Ok(stats)
}

/// Для дампа PostgreSQL сохраняем доступные файлы и отдельно сообщаем, каких не хватает.
pub(crate) async fn copy_attachments(
    db: &impl ConnectionTrait,
    source: &Path,
    target: &Path,
    cancel: CancellationToken,
    include_workfiles: bool,
) -> Result<tree::TreeStats, CoreError> {
    let saved = retained_files(db).await?;
    let (source, dest) = (source.to_owned(), target.to_owned());
    let src = source.join("attachments");
    let dst = target.join("attachments");
    tokio::task::spawn_blocking(move || {
        let mut stats = tree::copy_tree(
            tree::Scope::live(include_workfiles),
            &src,
            &dst,
            None,
            &cancel,
        )?;
        if tree::tree_digest(&src, include_workfiles, &cancel)?
            != tree::tree_digest(&dst, include_workfiles, &cancel)?
        {
            return Err(std::io::Error::other(
                "контрольные суммы вложений отличаются",
            ));
        }
        copy_retained(&source, &dest, &saved, &mut stats, &cancel)?;
        Ok(stats)
    })
    .await
    .map_err(|_| CoreError::Internal("Проверка вложений прервана".into()))?
    .map_err(|e| CoreError::Internal(format!("Не удалось перенести вложения: {e}")))
}

pub(crate) async fn verify_references(
    db: &impl ConnectionTrait,
    target: &Path,
) -> Result<(), CoreError> {
    if let Some(id) = missing_files(db, target).await?.first() {
        return Err(CoreError::Internal(format!(
            "Не найдено или повреждено вложение №{id}"
        )));
    }
    Ok(())
}

/// Проверяем только оригиналы принятых вложений. Превью можно создать заново.
pub(crate) async fn missing_files(
    db: &impl ConnectionTrait,
    target: &Path,
) -> Result<Vec<i64>, CoreError> {
    use attachment::Column as A;
    let mut missing = Vec::new();
    let mut after = None;
    loop {
        let mut query = attachment::Entity::find()
            .select_only()
            .columns([A::Id, A::Path, A::Size])
            .filter(
                Condition::any()
                    .add(A::DraftKey.is_null())
                    .add(A::OrderId.is_not_null()),
            )
            .order_by_asc(A::Id)
            .limit(256);
        if let Some(id) = after {
            query = query.filter(A::Id.gt(id));
        }
        let rows = query.into_tuple::<(i64, String, i64)>().all(db).await?;
        let Some(last) = rows.last() else { break };
        after = Some(last.0);
        let root = target.to_owned();
        let absent = tokio::task::spawn_blocking(move || {
            let mut absent = Vec::new();
            for (id, rel, size) in rows {
                let valid = store::resolve(&root, &rel)
                    .and_then(|path| std::fs::symlink_metadata(path).ok())
                    .is_some_and(|meta| {
                        meta.is_file() && i64::try_from(meta.len()).ok() == Some(size)
                    });
                if !valid {
                    absent.push(id);
                }
            }
            absent
        })
        .await
        .map_err(|_| CoreError::Internal("Проверка файлов прервана".into()))?;
        missing.extend(absent);
    }
    Ok(missing)
}

/// Между снимком и копированием пользователь мог удалить вложения.
pub(crate) async fn still_present(
    db: &impl ConnectionTrait,
    ids: &[i64],
) -> Result<Vec<i64>, CoreError> {
    use attachment::Column as A;
    let mut remaining = Vec::new();
    for batch in ids.chunks(256) {
        let rows = attachment::Entity::find()
            .select_only()
            .column(A::Id)
            .filter(A::Id.is_in(batch.iter().copied()))
            .order_by_asc(A::Id)
            .into_tuple::<i64>()
            .all(db)
            .await?;
        remaining.extend(rows);
    }
    Ok(remaining)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn cancelled_transfer_does_not_copy_an_attachment_moved_out_of_drafts() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let target = root.path().join("copy");
        let moved = "attachments/orders/7/a.jpg";
        fs::create_dir_all(data.join("attachments/orders/7")).unwrap();
        fs::write(data.join(moved), b"saved").unwrap();
        let cancel = CancellationToken::new();
        cancel.cancel();
        let paths = [Retained {
            path: "attachments/drafts/k/a.jpg".into(),
            moved: moved.into(),
        }];
        let mut stats = tree::TreeStats::default();
        let error = copy_retained(&data, &target, &paths, &mut stats, &cancel).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::Interrupted);
        assert!(!target.exists());
    }

    #[test]
    fn a_file_moved_out_of_drafts_is_taken_from_the_order_folder() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let target = root.path().join("copy");
        let path = "attachments/drafts/k/a.jpg";
        let moved = "attachments/orders/7/a.jpg";
        fs::create_dir_all(data.join("attachments/orders/7")).unwrap();
        fs::write(data.join(moved), b"saved").unwrap();
        let mut stats = tree::TreeStats::default();
        copy_retained(
            &data,
            &target,
            &[Retained {
                path: path.to_owned(),
                moved: moved.to_owned(),
            }],
            &mut stats,
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(fs::read(target.join(path)).unwrap(), b"saved");
        assert_eq!((stats.files, stats.bytes), (1, 5));
    }
}
