//! Восстановление из копии: запрос и отмена в работающей программе, шаги — при следующем запуске
//! до подключения базы (`apply_pending_restore` работает только с файлами).

use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;
use mw_domain::permission::Permission;
use mw_domain::validation::FieldError;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use super::copy::{
    Checksums, MANIFEST_FORMAT, Manifest, remove_dir_checked, unique_name, write_manifest,
    write_synced,
};
use super::{
    BackupCopy, BackupKind, BackupRestorePending, BackupRestoreResult, MANIFEST_FILE,
    default_backups_dir,
};
use crate::attachments::tree::{Scope, WORKFILES, copy_tree, count};
use crate::{Actor, Core, CoreError, NewAuditEntry, write_audit};

/// Отметка «восстановить при запуске» в папке данных.
pub const RESTORE_MARKER: &str = "restore.json";
/// Рабочая папка восстановления в папке данных.
pub const RESTORE_STAGING: &str = ".restore";
/// Итог последнего восстановления в папке данных.
pub const RESTORE_RESULT: &str = "restore-result.json";

const RESET_SESSIONS: &str = "restore-reset-sessions";
const PHASE_FILE: &str = "phase.json";
const PHASE_COPIED: &str = "copied";
const PHASE_MOVED_ASIDE: &str = "moved_aside";
const DB_FILE: &str = "mywork.db";
const DB_WAL: &str = "mywork.db-wal";
const DB_SHM: &str = "mywork.db-shm";
const DB_JOURNAL: &str = "mywork.db-journal";
const ATTACHMENTS: &str = "attachments";

/// Отметка в `restore.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Marker {
    /// Полный путь папки копии.
    copy_path: PathBuf,
    copy: BackupCopy,
    #[serde(default)]
    sha256: Option<Checksums>,
    requested_at: NaiveDateTime,
    requested_by: String,
}

/// Шаг в `.restore/phase.json`.
#[derive(Debug, Serialize, Deserialize)]
struct Phase {
    phase: String,
    /// Имя страховочной копии.
    safety: String,
    /// Чья это подготовка: копия и время запроса отметки.
    copy_path: PathBuf,
    requested_at: NaiveDateTime,
    /// WAL мог уже переехать перед базой. У старых отметок проверяем исходную копию.
    #[serde(default)]
    has_wal: Option<bool>,
}

impl Phase {
    fn belongs_to(&self, marker: &Marker) -> bool {
        self.copy_path == marker.copy_path && self.requested_at == marker.requested_at
    }
}

/// Где остановить восстановление (только для тестов): сразу после записи шага.
#[cfg(any(test, feature = "testing"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreStop {
    AfterCopied,
    AfterMovedAside,
}

fn io_err(what: &str, path: &Path, e: std::io::Error) -> CoreError {
    CoreError::Internal(format!("{what}: {} ({e})", path.display()))
}

/// Читает JSON-файл; нет файла — `None`, испорчен — `None` и предупреждение в журнале работы.
fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let bytes = std::fs::read(path).ok()?;
    match serde_json::from_slice(&bytes) {
        Ok(v) => Some(v),
        Err(e) => {
            tracing::warn!(path = %path.display(), error = %e, "файл восстановления не разобран, считается отсутствующим");
            None
        }
    }
}

/// Пишет JSON во временный файл рядом, сбрасывает его на диск и переименовывает.
fn write_json<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?;
    write_synced(path, &bytes)
}

/// Удаляет файл; «уже нет» не ошибка.
fn remove_file_checked(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn read_marker(data_dir: &Path) -> Option<Marker> {
    read_json(&data_dir.join(RESTORE_MARKER))
}

/// Открывать отсутствующую базу или сбрасывать подготовку можно только до переноса данных.
/// Оставшийся файл шага или подготовленная база требуют ручной проверки, даже если JSON повреждён.
fn check_staging_without_database(data_dir: &Path) -> Result<(), CoreError> {
    if data_dir.join(DB_FILE).is_file() {
        return Ok(());
    }
    let staging = data_dir.join(RESTORE_STAGING);
    for name in [PHASE_FILE, DB_FILE] {
        let path = staging.join(name);
        if path
            .try_exists()
            .map_err(|e| io_err("не удалось проверить подготовленные данные", &path, e))?
        {
            return Err(CoreError::Internal(format!(
                "Восстановление данных прервано. В рабочей папке отсутствует {DB_FILE}. \
                 Проверьте {RESTORE_MARKER} и {RESTORE_STAGING}/{PHASE_FILE}. Подготовленные данные находятся в {}, \
                 страховочные копии — в {}.",
                staging.display(),
                default_backups_dir(data_dir).display()
            )));
        }
    }
    Ok(())
}

/// Проверяет, можно ли подключить SQLite в папке данных (подключение создаёт отсутствующий файл).
pub fn check_restore_before_open(data_dir: &Path) -> Result<(), CoreError> {
    if read_marker(data_dir).is_some() {
        return Err(CoreError::Unavailable(
            "Восстановление данных не закончено — запустите программу, она его продолжит",
        ));
    }
    check_staging_without_database(data_dir)
}

/// Ждущее восстановление (отметка `restore.json`); пока оно есть, базу папки данных открывать нельзя:
/// шаг 2 мог уже её перенести.
pub fn pending_restore(data_dir: &Path) -> Option<BackupRestorePending> {
    read_marker(data_dir).map(|m| BackupRestorePending {
        copy: m.copy,
        requested_at: m.requested_at,
        requested_by: m.requested_by,
    })
}

/// Путь копии, которая ждёт восстановления.
pub(crate) fn pending_copy_path(data_dir: &Path) -> Option<PathBuf> {
    read_marker(data_dir).map(|m| m.copy_path)
}

/// Итог последнего восстановления.
pub(crate) fn read_last_result(data_dir: &Path) -> Option<BackupRestoreResult> {
    read_json(&data_dir.join(RESTORE_RESULT))
}

fn bad(code: &str) -> CoreError {
    CoreError::Validation(vec![FieldError::new("name", code)])
}

/// Описание копии из её папки; нет или не разобрано — «копии нет».
fn read_manifest(copy_dir: &Path) -> Option<Manifest> {
    let bytes = std::fs::read(copy_dir.join(MANIFEST_FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Годится ли файл базы: цел и без неизвестных миграций. `Err` — код ошибки поля `name`.
pub(super) async fn check_base(db: &Path) -> Result<(), &'static str> {
    match mw_db::backup::inspect_copy(db).await {
        Err(_) => Err("backup_damaged"),
        Ok(c) if !c.intact => Err("backup_damaged"),
        Ok(c) if !c.unknown_migrations.is_empty() => Err("backup_too_new"),
        Ok(_) => Ok(()),
    }
}

/// Для копии перед импортом или обновлением сверяем с описанием и базу, и все вложения.
/// Обычные копии прежнего формата не содержат контрольных сумм.
async fn check_snapshot(
    dir: &Path,
    attachments: &Path,
    copy: &BackupCopy,
    sha256: Option<&Checksums>,
) -> Result<Scope, &'static str> {
    let path = dir.join(DB_FILE);
    check_base(&path).await?;
    if copy.kind != BackupKind::BeforeImport && sha256.is_none() {
        // У обычной копии есть число и общий размер вложений, даже если нет сумм SHA-256.
        // Потерянные файлы нельзя молча заменить пустой папкой.
        let attachments = attachments.to_owned();
        let scope = Scope::live(copy.includes_workfiles);
        let expected = (copy.files, copy.files_bytes);
        return tokio::task::spawn_blocking(move || {
            [scope, scope.exact()]
                .into_iter()
                .find(|&candidate| count(&attachments, candidate) == expected)
        })
        .await
        .map_err(|_| "backup_damaged")?
        .ok_or("backup_damaged");
    }
    let expected = sha256.ok_or("backup_damaged")?.clone();
    let dir = dir.to_owned();
    let attachments = attachments.to_owned();
    let (database_bytes, files, files_bytes) = (copy.database_bytes, copy.files, copy.files_bytes);
    // После обрыва шага 3 живые папки уже могут находиться среди
    // подготовленных файлов. Проверяем только исходный состав снимка.
    let scope = Scope::package(copy.includes_workfiles);
    tokio::task::spawn_blocking(move || {
        if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() == database_bytes)
            || exists(&dir.join(DB_WAL))
        {
            return None;
        }
        expected
            .matching_scope(&path, &attachments, scope, Some((files, files_bytes)))
            .ok()
            .flatten()
    })
    .await
    .map_err(|_| "backup_damaged")?
    .ok_or("backup_damaged")
}

pub(crate) async fn check_copy(
    copy_dir: &Path,
) -> Result<(BackupCopy, Option<Checksums>, Scope), &'static str> {
    let manifest = read_manifest(copy_dir).ok_or("backup_missing")?;
    if manifest.format > MANIFEST_FORMAT {
        return Err("backup_too_new");
    }
    let name = copy_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let copy = manifest.to_copy(&name);
    let scope = check_snapshot(
        copy_dir,
        &copy_dir.join(ATTACHMENTS),
        &copy,
        manifest.sha256.as_ref(),
    )
    .await?;
    Ok((copy, manifest.sha256, scope))
}

/// Проверенная копия для восстановления без открытия действующей базы. Отметка
/// появится только после подтверждения. Перед заменой `prepare` снова сверит копию.
pub struct RestoreSource {
    data: PathBuf,
    path: PathBuf,
    copy: BackupCopy,
    sha256: Option<Checksums>,
}

impl RestoreSource {
    /// Проверяет выбранную папку, не изменяя состояние незавершённого восстановления.
    pub async fn inspect(data_dir: &Path, copy_dir: &Path) -> Result<Self, CoreError> {
        let path = copy_dir.canonicalize().map_err(|_| bad("backup_missing"))?;
        let data = data_dir
            .canonicalize()
            .or_else(|e| match e.kind() {
                std::io::ErrorKind::NotFound => std::path::absolute(data_dir),
                _ => Err(e),
            })
            .map_err(|e| io_err("не удалось открыть папку данных", data_dir, e))?;
        if data.starts_with(&path)
            || path.starts_with(data.join(RESTORE_STAGING))
            || path.starts_with(data.join(ATTACHMENTS))
        {
            return Err(CoreError::InUse(
                "Выберите папку копии вне рабочих файлов базы и вложений".into(),
            ));
        }
        let (copy, sha256, _) = check_copy(&path).await.map_err(bad)?;
        Ok(Self {
            data,
            path,
            copy,
            sha256,
        })
    }

    pub fn copy(&self) -> &BackupCopy {
        &self.copy
    }

    /// Только под замком папки данных. Чужую подготовку или отметку не заменяем.
    pub fn schedule(
        self,
        requested_at: NaiveDateTime,
        requested_by: &str,
    ) -> Result<BackupRestorePending, CoreError> {
        for name in [RESTORE_MARKER, RESTORE_STAGING] {
            let path = self.data.join(name);
            match std::fs::symlink_metadata(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(io_err("не удалось проверить восстановление", &path, e)),
                Ok(_) => {
                    return Err(CoreError::InUse(format!(
                        "Новое восстановление не начато. Проверьте прежнее восстановление в {}. Файлы оставлены на месте.",
                        path.display()
                    )));
                }
            }
        }
        write_marker(
            &self.data,
            &self.path,
            &self.copy,
            self.sha256,
            requested_at,
            requested_by,
        )
    }
}

/// Проверяет копию и пишет отметку `restore.json` без открытия действующей базы.
pub async fn schedule_restore(
    data_dir: &Path,
    copy_dir: &Path,
    requested_at: NaiveDateTime,
    requested_by: &str,
) -> Result<BackupRestorePending, CoreError> {
    RestoreSource::inspect(data_dir, copy_dir)
        .await?
        .schedule(requested_at, requested_by)
}

fn write_marker(
    data_dir: &Path,
    copy_dir: &Path,
    copy: &BackupCopy,
    sha256: Option<Checksums>,
    requested_at: NaiveDateTime,
    requested_by: &str,
) -> Result<BackupRestorePending, CoreError> {
    check_staging_without_database(data_dir)?;
    let marker = Marker {
        copy_path: copy_dir.to_path_buf(),
        copy: copy.clone(),
        sha256,
        requested_at,
        requested_by: requested_by.to_owned(),
    };
    // Пока программа работает, `.restore/` — только остаток прежней попытки.
    remove_dir_checked(&data_dir.join(RESTORE_STAGING)).map_err(|e| {
        io_err(
            "не удалось убрать остатки восстановления",
            &data_dir.join(RESTORE_STAGING),
            e,
        )
    })?;
    // Итог прошлого восстановления уходит до новой отметки: иначе «Скрыть» итога отменило бы новый запрос.
    let result_path = data_dir.join(RESTORE_RESULT);
    remove_file_checked(&result_path).map_err(|e| {
        io_err(
            "не удалось убрать итог прошлого восстановления",
            &result_path,
            e,
        )
    })?;
    let path = data_dir.join(RESTORE_MARKER);
    write_json(&path, &marker)
        .map_err(|e| io_err("не удалось записать отметку восстановления", &path, e))?;
    Ok(BackupRestorePending {
        copy: marker.copy,
        requested_at,
        requested_by: marker.requested_by,
    })
}

impl Core {
    /// Просит восстановить данные из копии при следующем запуске программы.
    pub async fn request_restore(
        &self,
        actor: &Actor,
        name: &str,
    ) -> Result<BackupRestorePending, CoreError> {
        actor.require(Permission::UsersManage)?;
        actor.require(Permission::SettingsManage)?;
        let data_dir = self.backups_data_dir()?.to_path_buf();
        let _guard = self.backup_guard().await?;
        let core = self.clone();
        let requested = name.to_owned();
        let path = super::on_disk(move || core.find_copy(&requested)).await?;
        let (copy, sha256, _) = check_copy(&path).await.map_err(bad)?;
        let at = self.now();
        let tx = self.begin_write().await?;
        write_audit(
            &tx,
            at,
            actor,
            NewAuditEntry {
                action: "backup.restore_requested",
                order_id: None,
                client_id: None,
                stock_item_id: None,
                summary: format!("Запрошено восстановление из копии {name}"),
                details: Some(serde_json::json!({ "name": name })),
            },
        )
        .await?;
        let pending = write_marker(&data_dir, &path, &copy, sha256, at, &actor.name)?;
        if let Err(e) = tx.commit().await {
            std::fs::remove_file(data_dir.join(RESTORE_MARKER)).ok();
            return Err(e.into());
        }
        Ok(pending)
    }

    /// Отменяет ждущее восстановление и убирает его итог.
    pub async fn cancel_restore(&self, actor: &Actor) -> Result<(), CoreError> {
        actor.require(Permission::UsersManage)?;
        actor.require(Permission::SettingsManage)?;
        let data_dir = self.backups_data_dir()?.to_path_buf();
        check_staging_without_database(&data_dir)?;
        let pending = pending_restore(&data_dir);
        let tx = self.begin_write().await?;
        if let Some(pending) = &pending {
            write_audit(
                &tx,
                self.now(),
                actor,
                NewAuditEntry {
                    action: "backup.restore_cancelled",
                    order_id: None,
                    client_id: None,
                    stock_item_id: None,
                    summary: format!("Отменено восстановление из копии {}", pending.copy.name),
                    details: Some(serde_json::json!({ "name": pending.copy.name })),
                },
            )
            .await?;
        }
        for file in [RESTORE_MARKER, RESTORE_RESULT] {
            let path = data_dir.join(file);
            remove_file_checked(&path).map_err(|e| io_err("не удалось убрать файл", &path, e))?;
        }
        remove_dir_checked(&data_dir.join(RESTORE_STAGING)).map_err(|e| {
            io_err(
                "не удалось убрать остатки восстановления",
                &data_dir.join(RESTORE_STAGING),
                e,
            )
        })?;
        tx.commit().await?;
        Ok(())
    }

    /// Сеансы из снимка могли отозвать после его создания. Даже при перезапуске
    /// между установкой файлов и открытием базы очищаем их до приёма запросов.
    pub async fn clear_restored_sessions(&self) -> Result<(), CoreError> {
        use sea_orm::EntityTrait;
        let marker = self.backups_data_dir()?.join(RESET_SESSIONS);
        if !marker
            .try_exists()
            .map_err(|e| io_err("не удалось проверить отметку сброса сеансов", &marker, e))?
        {
            return Ok(());
        }
        let tx = self.begin_write().await?;
        mw_db::entity::session::Entity::delete_many()
            .exec(&tx)
            .await?;
        mw_db::transfer::reset_label_queue(&tx).await?;
        tx.commit().await?;
        std::fs::remove_file(&marker)
            .map_err(|e| io_err("не удалось убрать отметку сброса сеансов", &marker, e))
    }

    /// Пишет в журнал действий итог восстановления: от имени того, кто его запросил.
    pub async fn record_restore(&self, result: &BackupRestoreResult) -> Result<(), CoreError> {
        if !result.ok {
            return Ok(());
        }
        self.clear_restored_sessions().await?;
        let actor = Actor::unrestricted(result.requested_by.clone());
        let tx = self.begin_write().await?;
        write_audit(
            &tx,
            self.now(),
            &actor,
            NewAuditEntry {
                action: "backup.restored",
                order_id: None,
                client_id: None,
                stock_item_id: None,
                summary: format!(
                    "Данные восстановлены из копии от {}",
                    result.copy.created_at.format("%d.%m.%Y %H:%M")
                ),
                details: Some(serde_json::json!({
                    "name": result.copy.name, "safety": result.safety,
                })),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

/// Выполняет ждущее восстановление (решение 6 плана) до подключения базы. `None` — отметки нет.
pub async fn apply_pending_restore(
    data_dir: &Path,
) -> Result<Option<BackupRestoreResult>, CoreError> {
    apply(data_dir, None).await
}

/// То же, но с остановкой ошибкой сразу после записи шага. Только для тестов.
#[cfg(any(test, feature = "testing"))]
pub async fn apply_pending_restore_until(
    data_dir: &Path,
    stop: RestoreStop,
) -> Result<Option<BackupRestoreResult>, CoreError> {
    let phase = match stop {
        RestoreStop::AfterCopied => PHASE_COPIED,
        RestoreStop::AfterMovedAside => PHASE_MOVED_ASIDE,
    };
    apply(data_dir, Some(phase)).await
}

fn stopped(phase: &str) -> CoreError {
    CoreError::Internal(format!("восстановление остановлено после шага {phase}"))
}

async fn apply(
    data_dir: &Path,
    stop_after: Option<&str>,
) -> Result<Option<BackupRestoreResult>, CoreError> {
    let Some(marker) = read_marker(data_dir) else {
        check_staging_without_database(data_dir)?;
        return Ok(None);
    };
    let staging = data_dir.join(RESTORE_STAGING);
    let mut phase = read_json::<Phase>(&staging.join(PHASE_FILE)).filter(|p| {
        p.belongs_to(&marker) && matches!(p.phase.as_str(), PHASE_COPIED | PHASE_MOVED_ASIDE)
    });

    if let Some(saved) = &phase {
        // Отметка подтверждает прошлую проверку. За время остановки подготовленные
        // файлы могли исчезнуть или измениться. В середине шага 3 часть из них
        // уже перенесена, а часть ещё в .restore.
        let moving = saved.phase == PHASE_MOVED_ASIDE;
        let root = |name| {
            if moving && !exists(&staging.join(name)) {
                data_dir
            } else {
                staging.as_path()
            }
        };
        let checked = check_snapshot(
            root(DB_FILE),
            &root(ATTACHMENTS).join(ATTACHMENTS),
            &marker.copy,
            marker.sha256.as_ref(),
        )
        .await;
        if let Err(code) = checked {
            let safety = default_backups_dir(data_dir).join(&saved.safety);
            let reason = FieldError::new("name", code).message_ru().to_owned();
            // До первого переноса исходные данные целы. Если перенос мог уже
            // начаться, не удаляем ни отметку, ни одну часть восстановления.
            if !moving && !exists(&safety) && data_dir.join(DB_FILE).is_file() {
                return fail(data_dir, &marker, &staging, reason).map(Some);
            }
            return Err(CoreError::Internal(format!(
                "Восстановление не закончено. {reason}. Проверьте подготовленные данные в {} и страховочную копию в {}.",
                staging.display(),
                safety.display()
            )));
        }
    } else {
        // Начать заново можно, только пока на месте прежняя база или подготовка ещё пуста.
        check_staging_without_database(data_dir)?;
        match prepare(data_dir, &marker, &staging).await {
            Ok(safety) => {
                let p = Phase {
                    phase: PHASE_COPIED.to_owned(),
                    safety,
                    copy_path: marker.copy_path.clone(),
                    requested_at: marker.requested_at,
                    has_wal: Some(exists(&staging.join(DB_WAL))),
                };
                write_phase(&staging, &p)?;
                phase = Some(p);
                if stop_after == Some(PHASE_COPIED) {
                    return Err(stopped(PHASE_COPIED));
                }
            }
            Err(message) => return fail(data_dir, &marker, &staging, message).map(Some),
        }
    }
    let mut phase = phase.ok_or_else(|| CoreError::Internal("нет шага восстановления".into()))?;

    if phase.phase == PHASE_COPIED {
        let (d, s, m, safety) = (
            data_dir.to_path_buf(),
            staging.clone(),
            marker.clone(),
            phase.safety.clone(),
        );
        let (d2, safety2) = (d.clone(), safety.clone());
        run_blocking(move || move_aside(&d, &s, &safety)).await?;
        let kept = default_backups_dir(&d2).join(&safety2).join(DB_FILE);
        if kept.is_file()
            && let Err(e) = mw_db::backup::make_single_file(&kept).await
        {
            tracing::warn!(error = %e, "страховочная копия осталась с журналом WAL");
        }
        run_blocking(move || write_safety_manifest(&d2, &m, &safety2)).await?;
        phase.phase = PHASE_MOVED_ASIDE.to_owned();
        write_phase(&staging, &phase)?;
        if stop_after == Some(PHASE_MOVED_ASIDE) {
            return Err(stopped(PHASE_MOVED_ASIDE));
        }
    }

    let (d, s) = (data_dir.to_path_buf(), staging.clone());
    let has_wal = phase
        .has_wal
        .unwrap_or_else(|| exists(&marker.copy_path.join(DB_WAL)));
    let preserve = (!marker.copy.includes_workfiles).then(|| phase.safety.clone());
    run_blocking(move || move_into_place(&d, &s, has_wal, preserve.as_deref())).await?;
    // Без базы на месте подключение создало бы пустую: это не успех.
    if !data_dir.join(DB_FILE).is_file() {
        return Err(CoreError::Internal(format!(
            "Восстановление не закончено: после переноса копии в папке данных нет базы {DB_FILE}. \
             Прежние данные — в страховочной копии {}.",
            default_backups_dir(data_dir).join(&phase.safety).display()
        )));
    }
    let result = BackupRestoreResult {
        ok: true,
        copy: marker.copy.clone(),
        requested_at: marker.requested_at,
        requested_by: marker.requested_by.clone(),
        safety: Some(phase.safety),
        error: None,
    };
    let reset = data_dir.join(RESET_SESSIONS);
    write_synced(&reset, b"1")
        .map_err(|e| io_err("не удалось отметить сброс сеансов", &reset, e))?;
    // Итог — до удаления отметки: оборвавшись между ними, следующий запуск дойдёт до конца сам.
    let result_path = data_dir.join(RESTORE_RESULT);
    write_json(&result_path, &result)
        .map_err(|e| io_err("не удалось записать итог восстановления", &result_path, e))?;
    let marker_path = data_dir.join(RESTORE_MARKER);
    std::fs::remove_file(&marker_path)
        .map_err(|e| io_err("не удалось убрать отметку восстановления", &marker_path, e))?;
    remove_dir_checked(&staging).ok();
    Ok(Some(result))
}

async fn run_blocking<F>(f: F) -> Result<(), CoreError>
where
    F: FnOnce() -> Result<(), CoreError> + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| CoreError::Internal(e.to_string()))?
}

fn write_phase(staging: &Path, phase: &Phase) -> Result<(), CoreError> {
    let path = staging.join(PHASE_FILE);
    write_json(&path, phase).map_err(|e| io_err("не удалось записать шаг восстановления", &path, e))
}

/// Ошибка до переноса текущих данных: итог с ошибкой, отметка и `.restore/` убраны.
fn fail(
    data_dir: &Path,
    marker: &Marker,
    staging: &Path,
    message: String,
) -> Result<BackupRestoreResult, CoreError> {
    tracing::warn!(error = %message, "восстановление не выполнено, данные прежние");
    let result = BackupRestoreResult {
        ok: false,
        copy: marker.copy.clone(),
        requested_at: marker.requested_at,
        requested_by: marker.requested_by.clone(),
        safety: None,
        error: Some(message),
    };
    let result_path = data_dir.join(RESTORE_RESULT);
    write_json(&result_path, &result)
        .map_err(|e| io_err("не удалось записать итог восстановления", &result_path, e))?;
    let marker_path = data_dir.join(RESTORE_MARKER);
    std::fs::remove_file(&marker_path)
        .map_err(|e| io_err("не удалось убрать отметку восстановления", &marker_path, e))?;
    remove_dir_checked(staging).ok();
    Ok(result)
}

/// Шаг 1: копирует базу и вложения копии в `.restore/`, проверяет их, выбирает имя страховочной
/// копии. `Err` — текст для итога.
async fn prepare(data_dir: &Path, marker: &Marker, staging: &Path) -> Result<String, String> {
    let code_text = |code: &str| FieldError::new("name", code).message_ru().to_owned();
    let copy_dir = &marker.copy_path;
    match check_copy(copy_dir).await {
        Ok((copy, sha256, _)) if copy == marker.copy && sha256 == marker.sha256 => {}
        Ok(_) => return Err(code_text("backup_damaged")),
        Err("backup_missing") => {
            return Err(format!("Копии больше нет: {}", copy_dir.display()));
        }
        Err(code) => return Err(code_text(code)),
    }
    let (src, dst) = (copy_dir.clone(), staging.to_path_buf());
    let scope = if marker.sha256.is_some() {
        Scope::package(marker.copy.includes_workfiles)
    } else {
        Scope::stored(marker.copy.includes_workfiles)
    };
    tokio::task::spawn_blocking(move || copy_into_staging(&src, &dst, scope))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Не удалось подготовить копию к восстановлению: {e}"))?;
    if let Err(code) = check_snapshot(
        staging,
        &staging.join(ATTACHMENTS),
        &marker.copy,
        marker.sha256.as_ref(),
    )
    .await
    {
        return Err(code_text(code));
    }
    Ok(unique_name(
        &default_backups_dir(data_dir),
        marker.requested_at,
    ))
}

fn copy_into_staging(copy_dir: &Path, staging: &Path, scope: Scope) -> std::io::Result<()> {
    remove_dir_checked(staging)?;
    std::fs::create_dir_all(staging)?;
    std::fs::copy(copy_dir.join(DB_FILE), staging.join(DB_FILE))?;
    let wal = copy_dir.join(DB_WAL);
    if wal.is_file() {
        std::fs::copy(wal, staging.join(DB_WAL))?;
    }
    let src = copy_dir.join(ATTACHMENTS);
    let dst = staging.join(ATTACHMENTS);
    copy_tree(scope, &src, &dst, None, &CancellationToken::new())?;
    Ok(())
}

fn exists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

fn conflict_hint(data_dir: &Path, name: &str) -> String {
    let files = if name == ATTACHMENTS {
        "постороннюю папку attachments"
    } else {
        "посторонние файлы базы (mywork.db, mywork.db-wal, mywork.db-shm и mywork.db-journal, если они есть)"
    };
    format!(
        "Закройте MyWork. Сохраните копию папки данных {}. Если вы уверены в происхождении файлов, \
         перенесите {files} из папки данных в отдельную папку и снова запустите MyWork. \
         Не удаляйте файлы восстановления. Если сомневаетесь, обратитесь к администратору.",
        data_dir.display()
    )
}

/// Шаг 2: прежние база и вложения уходят в страховочную копию; переносится только то, что ещё на месте.
/// Поверх того, что уже лежит в страховочной копии, не переносится ничего: там прежние данные, а в папке
/// данных после оборванного шага может оказаться новая пустая база.
fn move_aside(data_dir: &Path, staging: &Path, safety: &str) -> Result<(), CoreError> {
    let safety_dir = default_backups_dir(data_dir).join(safety);
    let fail = |e: std::io::Error| {
        CoreError::Internal(format!(
            "Восстановление не закончено: не удалось сохранить прежние данные в {} ({e}). \
             Копия подготовлена в {}; следующий запуск продолжит.",
            safety_dir.display(),
            staging.display()
        ))
    };
    let taken = |name: &str| {
        CoreError::Internal(format!(
            "Восстановление не закончено: {name} есть и в папке данных, и в страховочной копии {}. \
             Чтобы не затереть страховочную копию, ничего не перенесено: данные на месте, \
             страховочная копия цела. {}",
            safety_dir.display(),
            conflict_hint(data_dir, name)
        ))
    };
    std::fs::create_dir_all(&safety_dir).map_err(fail)?;
    let present: Vec<&str> = [DB_FILE, DB_WAL, DB_SHM, DB_JOURNAL, ATTACHMENTS]
        .into_iter()
        .filter(|name| exists(&data_dir.join(name)))
        .collect();
    if let Some(name) = present.iter().find(|name| exists(&safety_dir.join(name))) {
        return Err(taken(name));
    }
    for name in present {
        let to = safety_dir.join(name);
        // `rename` заменил бы файл на месте: проверка ещё раз прямо перед переносом.
        if exists(&to) {
            return Err(taken(name));
        }
        std::fs::rename(data_dir.join(name), &to).map_err(fail)?;
    }
    Ok(())
}

/// Если в выбранной копии нет папок заказов, возвращаем живую папку целиком
/// переименованием на том же диске. Повтор после обрыва не затрагивает уже
/// перенесённую папку. До завершения этого шага отметка восстановления остаётся.
fn preserve_workfiles(data_dir: &Path, safety: &str) -> Result<(), CoreError> {
    let previous = default_backups_dir(data_dir).join(safety).join(ATTACHMENTS);
    let prepared = data_dir.join(ATTACHMENTS);
    let old = previous.join(WORKFILES);
    let next = prepared.join(WORKFILES);
    let fail = |e| io_err("не удалось сохранить папки заказов", &old, e);
    for path in [&previous, &prepared] {
        match std::fs::symlink_metadata(path) {
            Ok(m) if m.is_dir() => {}
            Ok(_) => return Err(fail(std::io::Error::other("ожидалась папка вложений"))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(fail(e)),
        }
    }
    match std::fs::symlink_metadata(&old) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(fail(e)),
        Ok(_) => {}
    }
    std::fs::create_dir_all(&prepared).map_err(fail)?;
    match std::fs::symlink_metadata(&next) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(fail(e)),
        Ok(_) => {
            return Err(fail(std::io::Error::other(
                "такая папка уже есть в папке данных",
            )));
        }
    }
    std::fs::rename(&old, next).map_err(fail)
}

/// Описание страховочной копии: после сведения базы к одному файлу, чтобы размер был итоговым.
fn write_safety_manifest(data_dir: &Path, marker: &Marker, safety: &str) -> Result<(), CoreError> {
    let safety_dir = default_backups_dir(data_dir).join(safety);
    let fail = |e: std::io::Error| {
        CoreError::Internal(format!(
            "Восстановление не закончено: не удалось записать описание {} ({e}). \
             Следующий запуск продолжит.",
            safety_dir.display()
        ))
    };
    let includes_workfiles = marker.copy.includes_workfiles;
    let (files, files_bytes) = count(
        &safety_dir.join(ATTACHMENTS),
        Scope::live(includes_workfiles),
    );
    let manifest = Manifest {
        format: MANIFEST_FORMAT,
        kind: BackupKind::BeforeRestore,
        missing_files: None,
        sha256: None,
        created_at: marker.requested_at,
        app_version: mw_domain::product_version().to_owned(),
        source: std::fs::canonicalize(data_dir)
            .unwrap_or_else(|_| data_dir.to_path_buf())
            .to_string_lossy()
            .into_owned(),
        database_bytes: std::fs::metadata(safety_dir.join(DB_FILE)).map_or(0, |m| m.len()),
        files,
        files_bytes,
        includes_workfiles,
    };
    write_manifest(&safety_dir, &manifest).map_err(fail)
}

/// Шаг 3: копия из `.restore/` встаёт на место; вложения раньше базы, база — последней.
fn move_into_place(
    data_dir: &Path,
    staging: &Path,
    has_wal: bool,
    preserve: Option<&str>,
) -> Result<(), CoreError> {
    // Файлы чужой базы могут остаться и без самой базы. Не открываем снимок с чужим журналом.
    if exists(&staging.join(DB_FILE)) {
        for name in [DB_SHM, DB_JOURNAL, DB_WAL] {
            if (name != DB_WAL || !has_wal) && exists(&data_dir.join(name)) {
                return Err(CoreError::Internal(format!(
                    "Восстановление не закончено. В папке данных обнаружен посторонний файл {name}. {}",
                    conflict_hint(data_dir, name)
                )));
            }
        }
    }
    let names = [ATTACHMENTS, DB_WAL, DB_FILE];
    for name in names {
        if exists(&staging.join(name)) && exists(&data_dir.join(name)) {
            return Err(CoreError::Internal(format!(
                "Восстановление не закончено. {name} есть и в папке данных, и в подготовленной копии {}. {}",
                staging.display(),
                conflict_hint(data_dir, name)
            )));
        }
    }
    for name in names {
        let from = staging.join(name);
        // Живые папки не помещаем во временную .restore. После установки
        // вложений возвращаем их прямо на место, до переноса базы.
        if name == DB_FILE
            && let Some(safety) = preserve
        {
            preserve_workfiles(data_dir, safety)?;
        }
        if exists(&from) {
            let to = data_dir.join(name);
            if exists(&to) {
                return Err(CoreError::Internal(format!(
                    "Восстановление не закончено. Файл или папка {name} уже существует. {}",
                    conflict_hint(data_dir, name)
                )));
            }
            std::fs::rename(&from, &to).map_err(|e| {
                CoreError::Internal(format!(
                    "Восстановление не закончено: не удалось перенести {} на место ({e}). \
                     Следующий запуск продолжит.",
                    from.display()
                ))
            })?;
        }
    }
    Ok(())
}
