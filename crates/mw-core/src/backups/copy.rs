//! Сборка копии: описание, список, хранение последних N, удаление.

use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use super::{BackupCopy, BackupKind, MANIFEST_FILE, PARTIAL_PREFIX};
use crate::CoreError;
use crate::attachments::tree::{
    Scope, TreeStats, copy_tree, digest, file_digest, file_digest_until, tree_digest,
};

/// Версия формата описания.
pub(crate) const MANIFEST_FORMAT: u32 = 1;

/// Описание копии, `mywork-backup.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Manifest {
    pub format: u32,
    pub kind: BackupKind,
    pub created_at: NaiveDateTime,
    pub app_version: String,
    /// Канонический путь папки данных, из которой сделана копия.
    pub source: String,
    pub database_bytes: u64,
    pub files: u64,
    pub files_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing_files: Option<u64>,
    #[serde(default)]
    pub includes_workfiles: bool,
    /// Перед импортом или установкой обновления сверяем и базу, и дерево вложений.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<Checksums>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Checksums {
    pub(crate) database: String,
    pub(crate) attachments: String,
}

impl Checksums {
    pub(crate) fn read(
        database: &Path,
        attachments: &Path,
        cancel: &CancellationToken,
    ) -> std::io::Result<Self> {
        Self::read_scope(database, attachments, Scope::ALL, cancel)
    }

    /// Новую и прежнюю описи сверяем целиком по одному правилу.
    /// При повторной проверке подготовленных файлов используем найденное правило.
    pub(crate) fn matching_scope(
        &self,
        database: &Path,
        attachments: &Path,
        scope: Scope,
        stats: Option<(u64, u64)>,
    ) -> std::io::Result<Option<Scope>> {
        if file_digest(database)? != self.database {
            return Ok(None);
        }
        for candidate in [scope, scope.exact()] {
            if stats.is_some_and(|expected| {
                crate::attachments::tree::count(attachments, candidate) != expected
            }) {
                continue;
            }
            if digest(attachments, candidate, &CancellationToken::new())? == self.attachments {
                return Ok(Some(candidate));
            }
        }
        Ok(None)
    }

    pub(super) fn read_scope(
        database: &Path,
        attachments: &Path,
        scope: Scope,
        cancel: &CancellationToken,
    ) -> std::io::Result<Self> {
        Ok(Self {
            database: file_digest_until(database, cancel)?,
            attachments: digest(attachments, scope, cancel)?,
        })
    }
}

impl Manifest {
    pub(crate) fn to_copy(&self, name: &str) -> BackupCopy {
        BackupCopy {
            name: name.to_owned(),
            kind: self.kind,
            created_at: self.created_at,
            app_version: self.app_version.clone(),
            database_bytes: self.database_bytes,
            files: self.files,
            files_bytes: self.files_bytes,
            missing_files: self.missing_files,
            includes_workfiles: self.includes_workfiles,
        }
    }
}

pub(crate) fn write_manifest(dir: &Path, manifest: &Manifest) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(manifest).map_err(std::io::Error::other)?;
    write_synced(&dir.join(MANIFEST_FILE), &bytes)
}

/// Пишет файл через временный рядом: данные сбрасываются на диск (`sync_all`) до переименования, чтобы
/// после отключения питания на месте файла не оказался пустой.
pub fn write_synced(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension("tmp");
    let result = (|| {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        std::fs::remove_file(&tmp).ok();
    }
    result
}

/// Копия в списке: папка, копия для экрана, описание.
pub(crate) type ListedCopy = (PathBuf, BackupCopy, Manifest);

/// Новые сверху; при одном времени — по имени.
pub(crate) fn sort_copies(copies: &mut [ListedCopy]) {
    copies.sort_by(|a, b| (b.1.created_at, &b.1.name).cmp(&(a.1.created_at, &a.1.name)));
}

/// Копии папки: только настоящие папки с понятным описанием; новые сверху.
pub(crate) fn list_copies(dir: &Path) -> std::io::Result<Vec<ListedCopy>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry?;
        let kind = entry.file_type()?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !kind.is_dir() || name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let Ok(bytes) = std::fs::read(path.join(MANIFEST_FILE)) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_slice::<Manifest>(&bytes) else {
            continue;
        };
        out.push((path, manifest.to_copy(&name), manifest));
    }
    sort_copies(&mut out);
    Ok(out)
}

/// Имя папки копии по времени; занято — `-2`, `-3`.
pub(crate) fn unique_name(dir: &Path, at: NaiveDateTime) -> String {
    let base = at.format("%Y%m%d-%H%M%S").to_string();
    let taken = |n: &str| {
        std::fs::symlink_metadata(dir.join(n)).is_ok()
            || std::fs::symlink_metadata(dir.join(format!("{PARTIAL_PREFIX}{n}"))).is_ok()
    };
    if !taken(&base) {
        return base;
    }
    (2..)
        .map(|i| format!("{base}-{i}"))
        .find(|n| !taken(n))
        .unwrap_or(base)
}

pub(super) const PARTIAL_SOURCE: &str = ".mywork-source";

/// Каталог копий может быть общим. Непомеченные папки (включая старые) и ссылки оставляем.
pub(crate) fn remove_partials(dir: &Path, source: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry
            .file_name()
            .to_string_lossy()
            .starts_with(PARTIAL_PREFIX)
            || !entry.file_type().is_ok_and(|kind| kind.is_dir())
        {
            continue;
        }
        let marker = entry.path().join(PARTIAL_SOURCE);
        if std::fs::symlink_metadata(&marker)
            .is_ok_and(|m| m.is_file() && m.len() == source.len() as u64)
            && std::fs::read(marker).is_ok_and(|s| s == source.as_bytes())
        {
            remove_dir(&entry.path());
        }
    }
}

/// Удаляет папку; «уже нет» не ошибка.
pub(crate) fn remove_dir_checked(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Удаляет папку, как получится: ошибка только в журнал работы (недоделанные копии, хранение N).
pub(crate) fn remove_dir(path: &Path) {
    if let Err(e) = remove_dir_checked(path) {
        tracing::warn!(path = %path.display(), error = %e, "папка копии не удалена");
    }
}

/// Что нужно, чтобы собрать копию.
#[derive(Clone)]
pub(super) struct BuildPlan {
    pub dir: PathBuf,
    pub name: String,
    pub at: NaiveDateTime,
    pub run: super::BackupRun,
    pub attachments_dir: PathBuf,
    pub source: String,
}

pub(super) fn prepare_partial(plan: &BuildPlan) -> Result<PathBuf, CoreError> {
    let partial = plan.dir.join(format!("{PARTIAL_PREFIX}{}", plan.name));
    std::fs::create_dir_all(&plan.dir)
        .and_then(|()| std::fs::create_dir(&partial))
        .map_err(|e| CoreError::Internal(format!("не удалось подготовить папку копии: {e}")))?;
    if let Err(e) = write_synced(&partial.join(PARTIAL_SOURCE), plan.source.as_bytes()) {
        remove_dir(&partial);
        return Err(CoreError::Internal(format!(
            "не удалось пометить папку копии: {e}"
        )));
    }
    Ok(partial)
}

pub(super) fn publish(partial: &Path, dest: &Path) -> Result<(), CoreError> {
    std::fs::remove_file(partial.join(PARTIAL_SOURCE))
        .and_then(|()| std::fs::rename(partial, dest))
        .map_err(|error| CoreError::Internal(format!("не удалось завершить копию: {error}")))
}

/// Копируем только файлы, перечисленные в снимке, если они остались в drafts.
pub(super) fn stage_files(
    plan: &BuildPlan,
    cancel: &CancellationToken,
    saved: &[crate::attachments::transfer::Retained],
) -> std::io::Result<TreeStats> {
    let partial = plan.dir.join(format!("{PARTIAL_PREFIX}{}", plan.name));
    // Копию перед заменой базы или программы делаем независимо. В дальнейшем и она не служит
    // источником жёстких ссылок для других копий.
    let link_from = if plan.run.verified() {
        None
    } else {
        list_copies(&plan.dir)?
            .into_iter()
            .find(|(path, _, m)| {
                m.source == plan.source
                    && m.kind != BackupKind::BeforeImport
                    && m.sha256.is_none()
                    && path.join("attachments").is_dir()
            })
            .map(|(path, _, _)| path.join("attachments"))
    };
    let includes_workfiles = matches!(plan.run, super::BackupRun::WithWorkfiles);
    let stats = copy_tree(
        Scope::live(includes_workfiles),
        &plan.attachments_dir,
        &partial.join("attachments"),
        link_from.as_deref(),
        cancel,
    )?;
    if plan.run.verified()
        && tree_digest(&plan.attachments_dir, false, cancel)?
            != tree_digest(&partial.join("attachments"), false, cancel)?
    {
        return Err(std::io::Error::other(
            "копия вложений не совпадает с исходными файлами",
        ));
    }
    let source = plan
        .attachments_dir
        .parent()
        .ok_or_else(|| std::io::Error::other("Неверная папка вложений"))?;
    // У обычной копии счётчики должны по-прежнему совпадать с обходом без drafts.
    let mut with_drafts = stats;
    crate::attachments::transfer::copy_retained(source, &partial, saved, &mut with_drafts, cancel)?;
    Ok(if plan.run.verified() {
        with_drafts
    } else {
        stats
    })
}

pub(super) fn describe(
    plan: &BuildPlan,
    stats: TreeStats,
    missing_files: u64,
) -> std::io::Result<BackupCopy> {
    let partial = plan.dir.join(format!("{PARTIAL_PREFIX}{}", plan.name));
    let includes_workfiles = matches!(plan.run, super::BackupRun::WithWorkfiles);
    let sha256 = if plan.run.verified() {
        Some(Checksums::read(
            &partial.join("mywork.db"),
            &partial.join("attachments"),
            &CancellationToken::new(),
        )?)
    } else {
        None
    };
    let manifest = Manifest {
        sha256,
        format: MANIFEST_FORMAT,
        kind: plan.run.kind(),
        created_at: plan.at,
        app_version: mw_domain::product_version().to_owned(),
        source: plan.source.clone(),
        database_bytes: std::fs::metadata(partial.join("mywork.db"))?.len(),
        files: stats.files,
        files_bytes: stats.bytes,
        missing_files: Some(missing_files),
        includes_workfiles,
    };
    write_manifest(&partial, &manifest)?;
    Ok(manifest.to_copy(&plan.name))
}

pub(super) fn failure(e: std::io::Error) -> CoreError {
    if e.kind() == std::io::ErrorKind::Interrupted {
        CoreError::Internal("Копия прервана: программа закрывается".to_owned())
    } else {
        CoreError::Internal(format!("не удалось сделать копию: {e}"))
    }
}

/// Кроме последних `keep` оставляем самую полную копию, если файлы пропадают
/// постепенно. Среди одинаково полных выбираем новейшую. Не трогаем ожидающую восстановления.
pub(crate) fn prune_auto(dir: &Path, source: &str, keep: usize, pending: Option<&Path>) {
    let Ok(copies) = list_copies(dir) else {
        return;
    };
    let own: Vec<_> = copies
        .into_iter()
        .filter(|(_, c, m)| c.kind == BackupKind::Auto && m.source == source)
        .collect();
    // Список от новых к старым, min_by_key выбирает первую при равенстве.
    let best = own
        .iter()
        .min_by_key(|(_, c, _)| c.missing_files.unwrap_or(0))
        .map(|(path, _, _)| path);
    for (path, _, _) in own.iter().skip(keep) {
        if pending == Some(path.as_path()) || best == Some(path) {
            continue;
        }
        remove_dir(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn old_checksums_still_cover_explorer_files() {
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("mywork.db");
        let files = tmp.path().join("attachments");
        fs::create_dir_all(files.join("orders/1")).unwrap();
        let thumb = files.join("orders/1/Thumbs.db");
        fs::write(&thumb, b"saved").unwrap();
        fs::write(&db, b"data").unwrap();
        let expected =
            Checksums::read_scope(&db, &files, Scope::ALL.exact(), &CancellationToken::new())
                .unwrap();
        let verified = || {
            expected
                .matching_scope(&db, &files, Scope::ALL, Some((1, 5)))
                .unwrap()
                .is_some()
        };
        assert!(
            expected
                .matching_scope(&db, &files, Scope::ALL, Some((0, 0)))
                .unwrap()
                .is_none()
        );
        assert!(verified());
        fs::write(&thumb, b"other").unwrap();
        assert!(!verified());
    }
}
