//! Проверяем и само дерево, и наличие оригиналов, на которые указывает база.
use std::path::Path;

use mw_db::entity::attachment;
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
};
use tokio_util::sync::CancellationToken;

use super::{store, tree};
use crate::CoreError;

/// После сбоя перемещения файл принятого заказа может остаться в drafts.
/// Сохраняем только перечисленные в базе файлы, не соседние черновики.
pub(crate) async fn retained_files(db: &impl ConnectionTrait) -> Result<Vec<String>, CoreError> {
    let rows = attachment::Entity::find()
        .filter(attachment::Column::OrderId.is_not_null())
        .filter(attachment::Column::Path.starts_with("attachments/drafts/"))
        .all(db)
        .await?;
    Ok(rows
        .into_iter()
        .flat_map(|m| std::iter::once(m.path).chain(m.thumb_path))
        .collect())
}

pub(crate) fn copy_retained(
    source: &Path,
    target: &Path,
    paths: &[String],
    stats: &mut tree::TreeStats,
) -> std::io::Result<()> {
    use std::{fs, io::Error};
    let invalid = || Error::other("не удалось проверить сохранённое вложение в черновиках");
    for relative in paths {
        let from = store::resolve(source, relative).ok_or_else(invalid)?;
        let to = store::resolve(target, relative).ok_or_else(invalid)?;
        let draft = from.parent().ok_or_else(invalid)?;
        let drafts = source.join("attachments/drafts");
        if draft.parent() != Some(&*drafts)
            || !draft
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(super::valid_key)
            || !fs::symlink_metadata(&drafts)?.is_dir()
            || !fs::symlink_metadata(draft)?.is_dir()
        {
            return Err(invalid());
        }
        // Отсутствие оригинала обнаружит verify_references. Превью можно создать заново.
        if !from.try_exists()? {
            continue;
        }
        if !fs::symlink_metadata(&from)?.is_file() {
            return Err(invalid());
        }
        fs::create_dir_all(to.parent().ok_or_else(invalid)?)?;
        let size = fs::copy(&from, &to)?;
        if tree::file_digest(&from)? != tree::file_digest(&to)? {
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
    let saved = retained_files(db).await?;
    let (source, dest) = (source.to_owned(), target.to_owned());
    let src = source.join("attachments");
    let dst = target.join("attachments");
    let stats = tokio::task::spawn_blocking(move || {
        let mut stats = tree::copy_tree(
            tree::Scope::live(include_workfiles),
            &src,
            &dst,
            None,
            &cancel,
        )?;
        if tree::tree_digest(&src, include_workfiles)?
            != tree::tree_digest(&dst, include_workfiles)?
        {
            return Err(std::io::Error::other(
                "контрольные суммы вложений отличаются",
            ));
        }
        copy_retained(&source, &dest, &saved, &mut stats)?;
        Ok(stats)
    })
    .await
    .map_err(|_| CoreError::Internal("Проверка вложений прервана".into()))?
    .map_err(|e| CoreError::Internal(format!("Не удалось перенести вложения: {e}")))?;
    verify_references(db, target).await?;
    Ok(stats)
}

pub(crate) async fn verify_references(
    db: &impl ConnectionTrait,
    target: &Path,
) -> Result<(), CoreError> {
    let mut after = None;
    loop {
        let mut query = attachment::Entity::find()
            .filter(
                Condition::any()
                    .add(attachment::Column::DraftKey.is_null())
                    .add(attachment::Column::OrderId.is_not_null()),
            )
            .order_by_asc(attachment::Column::Id)
            .limit(256);
        if let Some(id) = after {
            query = query.filter(attachment::Column::Id.gt(id));
        }
        let rows = query.all(db).await?;
        let Some(last) = rows.last() else { break };
        after = Some(last.id);
        let root = target.to_owned();
        tokio::task::spawn_blocking(move || {
            for row in rows {
                let valid = store::resolve(&root, &row.path)
                    .and_then(|path| std::fs::symlink_metadata(path).ok())
                    .is_some_and(|meta| {
                        meta.is_file() && i64::try_from(meta.len()).ok() == Some(row.size)
                    });
                if !valid {
                    return Err(CoreError::Internal(format!(
                        "Не найдено или повреждено вложение №{}",
                        row.id
                    )));
                }
            }
            Ok(())
        })
        .await
        .map_err(|_| CoreError::Internal("Проверка файлов прервана".into()))??;
    }
    Ok(())
}
