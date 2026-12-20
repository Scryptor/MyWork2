//! Резервные копии: база и файлы вложений в папке копий, автокопия раз в сутки.

pub(crate) mod copy;
mod legacy;
mod lock;
pub use lock::BackupGuard;
pub mod postgres;
mod restore;
pub(crate) use restore::check_copy;
mod settings;

use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;
use mw_domain::permission::Permission;
use mw_domain::validation::FieldError;
use sea_orm::{DatabaseBackend, DatabaseConnection, DatabaseTransaction};
use serde::{Deserialize, Serialize};

pub use copy::write_synced;
use copy::{ListedCopy, list_copies, sort_copies, unique_name};
pub use restore::{
    RESTORE_MARKER, RESTORE_RESULT, RESTORE_STAGING, RestoreSource, apply_pending_restore,
    check_restore_before_open, pending_restore, schedule_restore,
};
#[cfg(any(test, feature = "testing"))]
pub use restore::{RestoreStop, apply_pending_restore_until};

use crate::{Actor, Core, CoreError, NewAuditEntry, write_audit};

/// Временно храним данные мастерской. После переименования готовая папка
/// сохраняет те же права независимо от настроек запуска сервера.
pub(crate) fn private_tempdir(parent: &Path, prefix: &str) -> std::io::Result<tempfile::TempDir> {
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    builder.prefix(prefix).tempdir_in(parent)
}

/// Файл настроек в папке данных.
pub const SETTINGS_FILE: &str = "backup-settings.json";
/// Папка копий по умолчанию внутри папки данных.
pub const DEFAULT_DIR: &str = "backups";
/// Описание копии внутри её папки.
pub const MANIFEST_FILE: &str = "mywork-backup.json";
/// Начало имени недоделанной копии.
pub const PARTIAL_PREFIX: &str = ".partial-";
/// Наибольшее число хранимых автокопий.
pub const KEEP_MAX: u16 = 100;

const REASON_POSTGRES: &str =
    "Для PostgreSQL резервные копии делает pg_dump по расписанию на сервере";
const REASON_OTHER: &str = "Резервные копии делаются только для базы в папке данных";
const SETTINGS_WARNING: &str =
    "Настройки копий не прочитаны — автокопии идут в папку по умолчанию, старые не удаляются";
const BUSY: &str = "Копия уже делается — дождитесь её";

/// Вид копии.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum BackupKind {
    Auto,
    Manual,
    BeforeRestore,
    BeforeImport,
}

/// Копия перед обновлением видна в общем списке ручных и не подлежит автоочистке.
#[derive(Clone, Copy)]
enum BackupRun {
    Regular(BackupKind),
    WithWorkfiles,
    BeforeUpdate,
}

impl BackupRun {
    fn manual(include_workfiles: bool) -> Self {
        if include_workfiles {
            Self::WithWorkfiles
        } else {
            Self::Regular(BackupKind::Manual)
        }
    }

    fn kind(self) -> BackupKind {
        match self {
            Self::Regular(kind) => kind,
            Self::WithWorkfiles | Self::BeforeUpdate => BackupKind::Manual,
        }
    }

    fn verified(self) -> bool {
        matches!(
            self,
            Self::BeforeUpdate | Self::Regular(BackupKind::BeforeImport)
        )
    }
}

/// Копия в папке копий.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct BackupCopy {
    /// Имя папки копии.
    pub name: String,
    pub kind: BackupKind,
    /// Когда сделана (местное время предприятия).
    pub created_at: NaiveDateTime,
    /// Версия программы, сделавшей копию.
    pub app_version: String,
    /// Размер базы, байт.
    #[ts(type = "number")]
    pub database_bytes: u64,
    /// Сколько файлов вложений в копии.
    #[ts(type = "number")]
    pub files: u64,
    /// Размер файлов вложений, байт.
    #[ts(type = "number")]
    pub files_bytes: u64,
    /// Недостающие или повреждённые оригиналы. У старых и страховочных копий число неизвестно.
    #[serde(default)]
    #[schema(required = true)]
    #[ts(type = "number | null")]
    pub missing_files: Option<u64>,
    /// Включены папки заказов и клиентов. В прежних копиях этих папок нет.
    #[serde(default)]
    #[schema(required = true)]
    pub includes_workfiles: bool,
}

/// Настройки копий.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(default)]
pub struct BackupSettings {
    /// Делать автокопию раз в сутки.
    #[schema(required = true)]
    pub auto: bool,
    /// Сколько последних автокопий хранить, 1–100.
    #[schema(required = true)]
    pub keep: u16,
    /// Своя папка копий; пусто — папка по умолчанию.
    #[schema(required = true)]
    pub folder: Option<String>,
    /// Пользователь ответил на предложение взять настройки MyWork 2.
    #[schema(required = true)]
    pub legacy_reviewed: bool,
}

impl Default for BackupSettings {
    fn default() -> Self {
        Self {
            auto: true,
            keep: 10,
            folder: None,
            legacy_reviewed: false,
        }
    }
}

/// Правка настроек; не переданное поле не меняется, `folder: null` возвращает папку по умолчанию.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
#[ts(optional_fields)]
pub struct BackupSettingsPatch {
    /// Делать автокопию раз в сутки.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub auto: Option<bool>,
    /// Сколько последних автокопий хранить, 1–100.
    #[serde(default, deserialize_with = "crate::patch::present")]
    #[schema(nullable = false)]
    pub keep: Option<u16>,
    /// Своя папка копий; `null` — папка по умолчанию.
    #[serde(default, deserialize_with = "crate::patch::nullable")]
    pub folder: Option<Option<String>>,
}

/// Ответ на предложение взять настройки копий MyWork 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BackupLegacyChoice {
    /// Взять настройки (`true`) или оставить свои (`false`).
    pub apply: bool,
}

/// Какую копию восстановить.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ts_rs::TS, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BackupRestoreRequest {
    /// Имя папки копии.
    pub name: String,
}

/// Ход последней копии с запуска сервера.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct BackupJob {
    pub kind: BackupKind,
    pub started_at: NaiveDateTime,
    /// Когда закончилась; пусто — идёт.
    #[schema(required = true)]
    pub finished_at: Option<NaiveDateTime>,
    /// Имя готовой копии.
    #[schema(required = true)]
    pub copy: Option<String>,
    /// Что пошло не так.
    #[schema(required = true)]
    pub error: Option<String>,
    /// Пометка: например, копия ушла в папку по умолчанию.
    #[schema(required = true)]
    pub note: Option<String>,
}

/// Восстановление, которое ждёт перезапуска программы.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct BackupRestorePending {
    pub copy: BackupCopy,
    pub requested_at: NaiveDateTime,
    pub requested_by: String,
}

/// Итог последнего восстановления.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct BackupRestoreResult {
    pub ok: bool,
    pub copy: BackupCopy,
    pub requested_at: NaiveDateTime,
    /// Кто запросил восстановление.
    pub requested_by: String,
    /// Имя страховочной копии прежних данных.
    #[schema(required = true)]
    pub safety: Option<String>,
    #[schema(required = true)]
    pub error: Option<String>,
}

/// Настройки копий в MyWork 2, которые можно взять.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct BackupLegacySettings {
    pub auto: bool,
    pub folders: Vec<String>,
}

struct AutoPlan {
    guard: BackupGuard,
    dir: PathBuf,
    source: String,
    keep: Option<usize>,
    note: Option<String>,
}

/// Итог автоматического копирования хранится отдельно от ручных заданий и настроек.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct AutoStatus {
    last_auto_at: Option<NaiveDateTime>,
    error: Option<String>,
}

const AUTO_STATUS_FILE: &str = "backup-auto.json";

/// Всё для экрана «Резервные копии».
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct BackupOverview {
    pub supported: bool,
    #[schema(required = true)]
    pub reason: Option<String>,
    pub settings: BackupSettings,
    /// Полный путь папки, из которой список.
    pub folder: String,
    /// Почему выбранная папка не используется.
    #[schema(required = true)]
    pub folder_problem: Option<String>,
    /// Ошибка чтения списка, при которой можно повторить запрос.
    #[schema(required = true)]
    pub list_error: Option<String>,
    /// Последняя удачная автоматическая копия этой мастерской.
    #[schema(required = true)]
    pub last_auto_at: Option<NaiveDateTime>,
    /// Причина последнего сбоя до следующего успешного автокопирования.
    #[schema(required = true)]
    pub auto_error: Option<String>,
    /// Сколько оригиналов не хватает в последней автокопии этой мастерской.
    #[serde(default)]
    #[schema(required = true)]
    #[ts(type = "number | null")]
    pub auto_missing_files: Option<u64>,
    /// Новые сверху.
    pub copies: Vec<BackupCopy>,
    #[schema(required = true)]
    pub job: Option<BackupJob>,
    #[schema(required = true)]
    pub pending: Option<BackupRestorePending>,
    #[schema(required = true)]
    pub last_restore: Option<BackupRestoreResult>,
    #[schema(required = true)]
    pub legacy: Option<BackupLegacySettings>,
}

fn data_dir_if<'a>(reason: Option<&str>, data_dir: Option<&'a Path>) -> Option<&'a Path> {
    data_dir.filter(|_| reason.is_none())
}

/// Папка по умолчанию.
pub(crate) fn default_backups_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(DEFAULT_DIR)
}

/// В том числе сетевой диск может надолго остановить поток обработки запросов.
async fn on_disk<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, CoreError> + Send + 'static,
) -> Result<T, CoreError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| CoreError::Internal(e.to_string()))?
}

/// Копия SQLite до миграций. Старая схема не допускает открытия Core и записи в журнал.
pub async fn backup_outdated(
    db: &DatabaseConnection,
    data_dir: &Path,
    at: NaiveDateTime,
    include_workfiles: bool,
) -> Result<PathBuf, CoreError> {
    let data = data_dir.to_owned();
    let (_guard, dir) = on_disk(move || {
        let guard = BackupGuard::acquire(Default::default(), Some(&data))?;
        let (dir, _) = Core::manual_target(&data)?;
        Ok((guard, dir))
    })
    .await?;
    let copy = Core::build_backup(
        db,
        data_dir,
        at,
        BackupRun::manual(include_workfiles),
        dir.clone(),
        tokio_util::sync::CancellationToken::new(),
    )
    .await?;
    Ok(dir.join(copy.name))
}

impl Core {
    /// Включает резервные копии: сервер зовёт это, когда база — файл в папке данных.
    pub fn with_backups(mut self) -> Core {
        self.backups_on = true;
        self
    }

    /// Почему копии недоступны; `None` — доступны.
    fn backups_unavailable(&self) -> Option<&'static str> {
        if self.db.get_database_backend() == DatabaseBackend::Postgres {
            Some(REASON_POSTGRES)
        } else if !self.backups_on || self.data_dir.is_none() {
            Some(REASON_OTHER)
        } else {
            None
        }
    }

    /// Папка данных, если копии доступны.
    fn backups_data_dir(&self) -> Result<&Path, CoreError> {
        match (self.backups_unavailable(), self.data_dir.as_deref()) {
            (None, Some(dir)) => Ok(dir),
            (Some(reason), _) => Err(CoreError::Unavailable(reason)),
            (None, None) => Err(CoreError::Unavailable(REASON_OTHER)),
        }
    }

    fn backup_settings_now(&self) -> BackupSettings {
        self.data_dir
            .as_deref()
            .map(settings::read)
            .unwrap_or_default()
    }

    /// Папка, из которой список и в которую идёт автокопия, и почему не выбранная.
    pub(crate) fn backups_root(&self) -> Result<(PathBuf, Option<String>), CoreError> {
        let data_dir = self.backups_data_dir()?;
        let settings = settings::read_checked(data_dir);
        Ok(Self::auto_target(data_dir, settings.as_ref().ok()))
    }

    fn auto_target(
        data_dir: &Path,
        settings: Option<&BackupSettings>,
    ) -> (PathBuf, Option<String>) {
        let default = default_backups_dir(data_dir);
        let Some(settings) = settings else {
            return (default, Some(SETTINGS_WARNING.into()));
        };
        let Some(folder) = &settings.folder else {
            return (default, None);
        };
        if Path::new(folder).is_dir() {
            (PathBuf::from(folder), None)
        } else {
            let problem = format!("Папки {folder} нет — автокопии идут в папку по умолчанию");
            (default, Some(problem))
        }
    }

    /// Из папки данных добавляем страховочные копии и прежние копии этой мастерской.
    /// При совпадении имён приоритет у выбранной папки.
    fn listed_copies(&self, dir: &Path) -> Result<Vec<ListedCopy>, CoreError> {
        let read = |folder: &Path| {
            list_copies(folder).map_err(|e| {
                CoreError::Internal(format!(
                    "Не удалось прочитать папку копий {} ({e})",
                    folder.display()
                ))
            })
        };
        let mut copies = read(dir)?;
        let default = default_backups_dir(self.backups_data_dir()?);
        if dir != default {
            let own: std::collections::HashSet<String> =
                copies.iter().map(|(_, c, _)| c.name.clone()).collect();
            let source = Self::backup_source(self.backups_data_dir()?);
            copies.extend(read(&default)?.into_iter().filter(|(_, c, m)| {
                !own.contains(&c.name)
                    && (m.source == source
                        || matches!(c.kind, BackupKind::BeforeRestore | BackupKind::BeforeImport))
            }));
            sort_copies(&mut copies);
        }
        Ok(copies)
    }

    /// Папка копии из списка по имени; нет такой — `backup_missing`.
    fn find_copy(&self, name: &str) -> Result<PathBuf, CoreError> {
        self.listed_copies(&self.backups_root()?.0)?
            .into_iter()
            .find(|(_, c, _)| c.name == name)
            .map(|(path, _, _)| path)
            .ok_or_else(|| CoreError::Validation(vec![FieldError::new("name", "backup_missing")]))
    }

    fn auto_status(&self, data_dir: &Path) -> AutoStatus {
        let mut cache = self.auto_status.lock().unwrap_or_else(|e| e.into_inner());
        cache
            .get_or_insert_with(|| {
                std::fs::read(data_dir.join(AUTO_STATUS_FILE))
                    .ok()
                    .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                    .unwrap_or_default()
            })
            .clone()
    }

    async fn save_auto_status(&self, result: &Result<BackupCopy, CoreError>) {
        let outcome = match result {
            Ok(copy) => Ok(copy.created_at),
            Err(CoreError::Internal(message)) => Err(message.clone()),
            Err(e) => Err(e.to_string()),
        };
        let core = self.clone();
        if let Err(error) = on_disk(move || {
            core.record_auto_status(core.backups_data_dir()?, outcome);
            Ok(())
        })
        .await
        {
            tracing::warn!(%error, "не удалось обновить итог автокопирования");
        }
    }

    fn record_auto_status(&self, data_dir: &Path, outcome: Result<NaiveDateTime, String>) {
        let mut status = self.auto_status(data_dir);
        status.error = match outcome {
            Ok(at) => {
                status.last_auto_at = Some(at);
                None
            }
            Err(message) => Some(message),
        };
        *self.auto_status.lock().unwrap_or_else(|e| e.into_inner()) = Some(status.clone());
        let saved = serde_json::to_vec(&status)
            .map_err(std::io::Error::other)
            .and_then(|bytes| copy::write_synced(&data_dir.join(AUTO_STATUS_FILE), &bytes));
        if let Err(e) = saved {
            tracing::warn!(error = %e, "не удалось записать итог автокопирования");
        }
    }

    /// Канонический путь папки данных: так копия помечает, чья она.
    fn backup_source(data_dir: &Path) -> String {
        std::fs::canonicalize(data_dir)
            .unwrap_or_else(|_| data_dir.to_path_buf())
            .to_string_lossy()
            .into_owned()
    }

    /// Текущая папка копий для файлового менеджера на компьютере мастерской.
    pub fn backup_folder(&self, actor: &Actor) -> Result<PathBuf, CoreError> {
        actor.require(Permission::SettingsManage)?;
        self.backups_root().map(|(folder, _)| folder)
    }

    /// Всё для экрана копий.
    pub async fn backup_overview(&self, actor: &Actor) -> Result<BackupOverview, CoreError> {
        actor.require(Permission::SettingsManage)?;
        let core = self.clone();
        let mut overview = on_disk(move || core.read_backup_overview()).await?;
        if overview.supported && !overview.settings.legacy_reviewed {
            overview.legacy = self.read_legacy_backup_settings().await?;
        }
        Ok(overview)
    }

    fn read_backup_overview(&self) -> Result<BackupOverview, CoreError> {
        let reason = self.backups_unavailable();
        let settings = self.backup_settings_now();
        let job = self
            .backup_job
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let mut list_error = None;
        let mut auto = AutoStatus::default();
        let mut auto_missing_files = None;
        let (folder, folder_problem, copies) =
            if let Some(data_dir) = data_dir_if(reason, self.data_dir.as_deref()) {
                let (dir, problem) = self.backups_root()?;
                auto = self.auto_status(data_dir);
                let copies = self.listed_copies(&dir).unwrap_or_else(|e| {
                    list_error = Some(match e {
                        CoreError::Internal(message) => message,
                        other => other.to_string(),
                    });
                    Vec::new()
                });
                // При обновлении программы файла истории ещё нет.
                let source = Self::backup_source(data_dir);
                let previous = copies
                    .iter()
                    .find(|(_, c, m)| c.kind == BackupKind::Auto && m.source == source);
                auto_missing_files = previous.and_then(|(_, c, _)| c.missing_files);
                auto.last_auto_at = auto
                    .last_auto_at
                    .max(previous.map(|(_, c, _)| c.created_at));
                (
                    dir,
                    problem,
                    copies.into_iter().map(|(_, c, _)| c).collect(),
                )
            } else {
                (
                    self.data_dir
                        .as_deref()
                        .map(default_backups_dir)
                        .unwrap_or_default(),
                    None,
                    Vec::new(),
                )
            };
        Ok(BackupOverview {
            supported: reason.is_none(),
            reason: reason.map(str::to_owned),
            settings,
            folder: folder.to_string_lossy().into_owned(),
            folder_problem,
            list_error,
            last_auto_at: auto.last_auto_at,
            auto_error: auto.error,
            auto_missing_files,
            copies,
            job,
            pending: data_dir_if(reason, self.data_dir.as_deref())
                .and_then(restore::pending_restore),
            last_restore: data_dir_if(reason, self.data_dir.as_deref())
                .and_then(restore::read_last_result),
            legacy: None,
        })
    }

    /// Меняет настройки копий.
    pub async fn update_backup_settings(
        &self,
        actor: &Actor,
        patch: BackupSettingsPatch,
    ) -> Result<BackupSettings, CoreError> {
        actor.require(Permission::SettingsManage)?;
        let data_dir = self.backups_data_dir()?.to_path_buf();
        let _guard = self.backup_settings_gate.lock().await;
        let data = data_dir.clone();
        let (old, new, repair) = on_disk(move || Self::apply_backup_patch(&data, patch)).await?;
        if new.keep < old.keep {
            actor.require(Permission::UsersManage)?;
        }
        if repair || old != new {
            self.store_backup_settings(actor, &data_dir, &old, &new)
                .await?;
        }
        Ok(new)
    }

    fn apply_backup_patch(
        data_dir: &Path,
        patch: BackupSettingsPatch,
    ) -> Result<(BackupSettings, BackupSettings, bool), CoreError> {
        let (old, repair) = settings::for_edit(data_dir)?;
        let mut new = old.clone();
        let mut errors = Vec::new();
        if let Some(auto) = patch.auto {
            new.auto = auto;
        }
        if let Some(keep) = patch.keep {
            if (1..=KEEP_MAX).contains(&keep) {
                new.keep = keep;
            } else {
                errors.push(FieldError::new("keep", "out_of_range"));
            }
        }
        if let Some(folder) = patch.folder {
            match folder {
                None => new.folder = None,
                Some(f) => {
                    let f = f.trim().to_owned();
                    if new.folder.as_deref() != Some(f.as_str())
                        && let Err(e) = settings::check_folder(data_dir, &f)
                    {
                        errors.push(e);
                    }
                    new.folder = Some(f);
                }
            }
        }
        if !errors.is_empty() {
            return Err(CoreError::Validation(errors));
        }
        Ok((old, new, repair))
    }

    /// Записывает настройки; изменение `auto`, `keep` или `folder` — ещё и в журнал.
    async fn store_backup_settings(
        &self,
        actor: &Actor,
        data_dir: &Path,
        old: &BackupSettings,
        new: &BackupSettings,
    ) -> Result<(), CoreError> {
        let mut changes = Vec::new();
        if new.auto != old.auto {
            changes.push(format!(
                "автокопия {}",
                if new.auto {
                    "включена"
                } else {
                    "выключена"
                }
            ));
        }
        if new.keep != old.keep {
            changes.push(format!("хранить {}", new.keep));
        }
        if new.folder != old.folder {
            changes.push(match &new.folder {
                Some(f) => format!("папка {f}"),
                None => "папка по умолчанию".to_owned(),
            });
        }
        let data = data_dir.to_owned();
        let saved = new.clone();
        let write = move || {
            settings::write(&data, &saved)
                .map_err(|e| CoreError::Internal(format!("не удалось записать настройки: {e}")))
        };
        if changes.is_empty() {
            return on_disk(write).await;
        }
        let tx = self.begin_write().await?;
        write_audit(
            &tx,
            self.now(),
            actor,
            NewAuditEntry {
                action: "backup.settings",
                order_id: None,
                client_id: None,
                stock_item_id: None,
                summary: format!("Настройки резервных копий: {}", changes.join(", ")),
                details: Some(serde_json::json!({
                    "auto": new.auto, "keep": new.keep, "folder": new.folder,
                })),
            },
        )
        .await?;
        on_disk(write).await?;
        tx.commit().await?;
        Ok(())
    }

    fn lock_backups(&self) -> Result<BackupGuard, CoreError> {
        BackupGuard::acquire(self.backup_lock.clone(), self.data_dir.as_deref())
    }

    pub(crate) async fn backup_guard(&self) -> Result<BackupGuard, CoreError> {
        let core = self.clone();
        on_disk(move || core.lock_backups()).await
    }

    fn set_job(&self, job: Option<BackupJob>) {
        *self.backup_job.lock().unwrap_or_else(|e| e.into_inner()) = job;
    }

    fn job_begin(&self, kind: BackupKind, note: Option<String>) -> BackupJob {
        let job = BackupJob {
            kind,
            started_at: self.now(),
            finished_at: None,
            copy: None,
            error: None,
            note,
        };
        self.set_job(Some(job.clone()));
        job
    }

    fn job_end(&self, result: &Result<BackupCopy, CoreError>) {
        let mut guard = self.backup_job.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(job) = guard.as_mut() {
            job.finished_at = Some(self.now());
            match result {
                Ok(copy) => {
                    job.copy = Some(copy.name.clone());
                    if let Some(count) = copy.missing_files.filter(|n| *n > 0) {
                        let note = job.note.get_or_insert_with(String::new);
                        if !note.is_empty() {
                            note.push(' ');
                        }
                        note.push_str(&format!("В копии не хватает файлов вложений: {count}. В папке данных их нет или они изменились"));
                    }
                }
                Err(CoreError::Internal(m)) => job.error = Some(m.clone()),
                Err(e) => job.error = Some(e.to_string()),
            }
        }
    }

    /// Ручная копия идёт в выбранную папку: её нужно проверить заново, нет — отказ.
    fn manual_target(data_dir: &Path) -> Result<(PathBuf, Option<String>), CoreError> {
        let Ok(settings) = settings::read_checked(data_dir) else {
            return Ok((
                default_backups_dir(data_dir),
                Some(SETTINGS_WARNING.replace("автокопии идут", "копия сохранена")),
            ));
        };
        match settings.folder {
            Some(folder) => {
                settings::check_folder(data_dir, &folder)
                    .map_err(|e| CoreError::Validation(vec![e]))?;
                Ok((PathBuf::from(folder), None))
            }
            None => Ok((default_backups_dir(data_dir), None)),
        }
    }

    fn prepare_folder(
        data: &Path,
        folder: &Path,
        at: NaiveDateTime,
    ) -> Result<(String, String), CoreError> {
        let source = Self::backup_source(data);
        std::fs::create_dir_all(folder)
            .map_err(|e| CoreError::Internal(format!("не удалось подготовить папку копий: {e}")))?;
        copy::remove_partials(folder, &source);
        Ok((source, unique_name(folder, at)))
    }

    /// Собирает копию в `dir`; ход и блокировка — на вызывающем.
    async fn build_backup(
        db: &DatabaseConnection,
        data_dir: &Path,
        at: NaiveDateTime,
        run: BackupRun,
        dir: PathBuf,
        cancel: tokio_util::sync::CancellationToken,
    ) -> Result<BackupCopy, CoreError> {
        let data = data_dir.to_owned();
        let folder = dir.clone();
        let (source, name) = on_disk(move || Self::prepare_folder(&data, &folder, at)).await?;
        Self::build_snapshot(
            db,
            copy::BuildPlan {
                dir,
                name,
                at,
                run,
                attachments_dir: data_dir.join("attachments"),
                source,
            },
            cancel,
            None,
        )
        .await
    }

    /// Вызывается до замены, когда уже взяты блокировки копирования и записи в базу.
    /// У команды импорта может не быть настроенного каталога вложений в `Core`.
    pub(crate) async fn backup_before_import(
        &self,
        tx: &DatabaseTransaction,
        backup_dir: &Path,
        attachments_dir: &Path,
    ) -> Result<(), CoreError> {
        let invalid = || CoreError::Internal("Неверная папка копии перед импортом".into());
        let dir = backup_dir.parent().ok_or_else(invalid)?.to_owned();
        let name = backup_dir
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(invalid)?
            .to_owned();
        let data = attachments_dir.parent().ok_or_else(invalid)?.to_owned();
        let target = backup_dir.to_owned();
        let source = on_disk(move || {
            if target.exists() {
                return Err(CoreError::Internal("Папка копии уже существует".into()));
            }
            Ok(Self::backup_source(&data))
        })
        .await?;
        let plan = copy::BuildPlan {
            dir,
            name,
            at: self.now(),
            run: BackupRun::Regular(BackupKind::BeforeImport),
            attachments_dir: attachments_dir.to_owned(),
            source,
        };
        // С этапа записи импорт уже нельзя отменять при закрытии программы.
        Self::build_snapshot(
            &self.db,
            plan,
            tokio_util::sync::CancellationToken::new(),
            Some(tx),
        )
        .await?;
        Ok(())
    }

    async fn build_snapshot(
        db: &DatabaseConnection,
        plan: copy::BuildPlan,
        cancel: tokio_util::sync::CancellationToken,
        import_tx: Option<&DatabaseTransaction>,
    ) -> Result<BackupCopy, CoreError> {
        let (plan, partial) = on_disk(move || {
            let partial = copy::prepare_partial(&plan)?;
            Ok((plan, partial))
        })
        .await?;
        let result = Self::stage_snapshot(db, plan, cancel, import_tx, &partial).await;
        if result.is_err() {
            on_disk(move || {
                copy::remove_dir(&partial);
                Ok(())
            })
            .await?;
        }
        result
    }

    async fn stage_snapshot(
        db: &DatabaseConnection,
        plan: copy::BuildPlan,
        cancel: tokio_util::sync::CancellationToken,
        import_tx: Option<&DatabaseTransaction>,
        partial: &Path,
    ) -> Result<BackupCopy, CoreError> {
        use crate::attachments::transfer;
        let db_path = partial.join("mywork.db");
        let postgres = import_tx.filter(|_| db.get_database_backend() == DatabaseBackend::Postgres);
        match postgres {
            // До окончания импорта уже держим блокировку писателя. Вторую брать нельзя.
            Some(tx) => Self::export_sqlite(tx, &db_path).await,
            None => mw_db::backup::vacuum_into(db, &db_path)
                .await
                .map_err(CoreError::from),
        }
        .map_err(|e| CoreError::Internal(format!("не удалось сделать копию базы: {e}")))?;
        if plan.run.kind() == BackupKind::BeforeImport
            && restore::check_base(&db_path).await.is_err()
        {
            return Err(CoreError::Internal(
                "Копия базы перед импортом не прошла проверку".into(),
            ));
        }
        let update = matches!(plan.run, BackupRun::BeforeUpdate);
        let dest = plan.dir.join(&plan.name);
        #[cfg(test)]
        tests::pause_after_snapshot().await;
        let snapshot = mw_db::backup::open_copy(&db_path).await?;
        let staged = async {
            let supports_files = mw_db::backup::supports_attachments(&snapshot).await?;
            let saved = if supports_files {
                transfer::retained_files(&snapshot).await?
            } else {
                Vec::new()
            };
            let files = plan.clone();
            let stats =
                tokio::task::spawn_blocking(move || copy::stage_files(&files, &cancel, &saved))
                    .await
                    .map_err(|e| CoreError::Internal(e.to_string()))?
                    .map_err(copy::failure)?;
            let missing = if !supports_files {
                Vec::new()
            } else if update || postgres.is_some() {
                transfer::verify_references(&snapshot, partial).await?;
                Vec::new()
            } else {
                let ids = transfer::missing_files(&snapshot, partial).await?;
                match import_tx {
                    Some(tx) => transfer::still_present(tx, &ids).await?,
                    None => transfer::still_present(db, &ids).await?,
                }
            };
            if !missing.is_empty() {
                tracing::warn!(
                    count = missing.len(),
                    ids = ?&missing[..missing.len().min(20)],
                    "В копии не хватает файлов вложений"
                );
            }
            Ok::<_, CoreError>((stats, missing.len() as u64))
        }
        .await;
        // На Windows открытый файл не даст убрать или опубликовать папку.
        snapshot.close().await?;
        let (stats, missing) = staged?;
        let copy = tokio::task::spawn_blocking(move || copy::describe(&plan, stats, missing))
            .await
            .map_err(|e| CoreError::Internal(e.to_string()))?
            .map_err(copy::failure)?;
        if update && restore::check_copy(partial).await.is_err() {
            return Err(CoreError::Unavailable(
                "Копия перед обновлением не прошла проверку",
            ));
        }
        let partial = partial.to_owned();
        on_disk(move || copy::publish(&partial, &dest)).await?;
        Ok(copy)
    }

    async fn record_backup(&self, actor: &Actor, copy: &BackupCopy) -> Result<(), CoreError> {
        let tx = self.begin_write().await?;
        write_audit(
            &tx,
            self.now(),
            actor,
            NewAuditEntry {
                action: "backup.created",
                order_id: None,
                client_id: None,
                stock_item_id: None,
                summary: format!("Сделана резервная копия {}", copy.name),
                details: Some(serde_json::json!({
                    "name": copy.name,
                    "includes_workfiles": copy.includes_workfiles,
                })),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Копия под блокировкой: ход, сборка, запись в журнал для ручной.
    async fn run_backup(
        &self,
        _guard: &BackupGuard,
        run: BackupRun,
        dir: PathBuf,
        actor: Option<&Actor>,
    ) -> Result<BackupCopy, CoreError> {
        let kind = run.kind();
        let result = Self::build_backup(
            &self.db,
            self.backups_data_dir()?,
            self.now(),
            run,
            dir,
            self.shutdown_token(),
        )
        .await;
        if let (Ok(copy), Some(actor), BackupKind::Manual) = (&result, actor, kind)
            && let Err(error) = self.record_backup(actor, copy).await
        {
            tracing::warn!(name = %copy.name, %error, "Копия создана, но записать это в журнал не удалось");
        }
        if kind == BackupKind::Auto {
            self.save_auto_status(&result).await;
        }
        self.job_end(&result);
        if let Err(e) = &result {
            tracing::warn!(error = %e, "резервная копия не сделана");
        }
        result
    }

    /// Только для тестов: занимает «одну копию за раз», пока жив возвращённый знак.
    #[cfg(any(test, feature = "testing"))]
    pub fn hold_backup_lock_for_tests(&self) -> Result<Box<dyn std::any::Any + Send>, CoreError> {
        Ok(Box::new(self.lock_backups()?))
    }

    /// Установка в настольной программе. Вызывающий уже исключил запросы к API через
    /// `reserve_replacement`. До остановки сервера также запрещаем запись фонового импорта
    /// в пустую базу, восстановление и удаление подготовленной копии.
    pub async fn backup_before_update(
        &self,
        actor: &Actor,
    ) -> Result<(PathBuf, BackupGuard), CoreError> {
        actor.require(Permission::SettingsManage)?;
        let data = self.backups_data_dir()?.to_owned();
        let guard = self.backup_guard().await?;
        if !self.background.is_empty() || self.shutdown.is_cancelled() {
            return Err(CoreError::Unavailable(
                "Дождитесь завершения фоновых задач и повторите обновление",
            ));
        }
        let (dir, note) = on_disk(move || Self::update_target(&data)).await?;
        self.job_begin(BackupKind::Manual, note);
        let copy = self
            .run_backup(&guard, BackupRun::BeforeUpdate, dir.clone(), Some(actor))
            .await?;
        Ok((dir.join(copy.name), guard))
    }

    fn update_target(data: &Path) -> Result<(PathBuf, Option<String>), CoreError> {
        for name in [RESTORE_MARKER, RESTORE_STAGING] {
            match std::fs::symlink_metadata(data.join(name)) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                _ => {
                    return Err(CoreError::Unavailable(
                        "Перед обновлением завершите восстановление базы",
                    ));
                }
            }
        }
        Self::manual_target(data)
    }

    /// Делает копию и ждёт её конца.
    pub async fn create_backup(
        &self,
        actor: &Actor,
        kind: BackupKind,
    ) -> Result<BackupCopy, CoreError> {
        self.create_snapshot(actor, BackupRun::Regular(kind)).await
    }

    /// Разовый выбор состава копии в команде сервера.
    pub async fn create_manual_backup(
        &self,
        actor: &Actor,
        include_workfiles: bool,
    ) -> Result<BackupCopy, CoreError> {
        self.create_snapshot(actor, BackupRun::manual(include_workfiles))
            .await
    }

    async fn create_snapshot(
        &self,
        actor: &Actor,
        run: BackupRun,
    ) -> Result<BackupCopy, CoreError> {
        actor.require(Permission::SettingsManage)?;
        let data_dir = self.backups_data_dir()?.to_path_buf();
        let kind = run.kind();
        let core = self.clone();
        let (dir, note) = on_disk(move || match kind {
            BackupKind::Manual => Self::manual_target(&data_dir),
            _ => core.backups_root(),
        })
        .await?;
        let guard = self.backup_guard().await?;
        self.job_begin(kind, note);
        self.run_backup(&guard, run, dir, Some(actor)).await
    }

    /// Ручная копия фоном: сразу возвращает ход.
    pub async fn start_backup(
        &self,
        actor: &Actor,
        include_workfiles: bool,
    ) -> Result<BackupJob, CoreError> {
        actor.require(Permission::SettingsManage)?;
        let data_dir = self.backups_data_dir()?.to_path_buf();
        let (dir, note) = on_disk(move || Self::manual_target(&data_dir)).await?;
        let guard = self.backup_guard().await?;
        let job = self.job_begin(BackupKind::Manual, note);
        let core = self.clone();
        let actor = actor.clone();
        self.spawn_background(async move {
            core.run_backup(
                &guard,
                BackupRun::manual(include_workfiles),
                dir,
                Some(&actor),
            )
            .await
            .ok();
        });
        Ok(job)
    }

    fn prepare_auto_backup(&self) -> Result<Option<AutoPlan>, CoreError> {
        let Ok(data_dir) = self.backups_data_dir() else {
            return Ok(None);
        };
        let settings = settings::read_checked(data_dir).ok();
        if settings.as_ref().is_some_and(|s| !s.auto) {
            return Ok(None);
        }
        let guard = match self.lock_backups() {
            Ok(guard) => guard,
            Err(CoreError::InUse(_)) => return Ok(None),
            Err(error) => {
                let message = match &error {
                    CoreError::Internal(message) => message.clone(),
                    e => e.to_string(),
                };
                self.record_auto_status(data_dir, Err(message));
                return Err(error);
            }
        };
        let (dir, problem) = Self::auto_target(data_dir, settings.as_ref());
        let source = Self::backup_source(data_dir);
        let today = self.now().date();
        let note = problem.map(|p| p.replace("автокопии идут", "копия сохранена"));
        let copies = match list_copies(&dir) {
            Ok(copies) => copies,
            Err(e) => {
                let message = format!("Не удалось прочитать папку копий {} ({e})", dir.display());
                self.record_auto_status(data_dir, Err(message.clone()));
                self.job_begin(BackupKind::Auto, note);
                self.job_end(&Err(CoreError::Internal(message.clone())));
                return Err(CoreError::Internal(message));
            }
        };
        if copies.iter().any(|(_, c, m)| {
            c.kind == BackupKind::Auto && m.source == source && c.created_at.date() == today
        }) {
            return Ok(None);
        }
        Ok(Some(AutoPlan {
            guard,
            dir,
            source,
            note,
            keep: settings.map(|s| usize::from(s.keep)),
        }))
    }

    /// Автокопия, если она нужна: включена, не идёт другая и сегодня своей ещё нет.
    pub async fn run_auto_backup_if_due(&self) -> Result<Option<BackupCopy>, CoreError> {
        let core = self.clone();
        let Some(AutoPlan {
            guard,
            dir,
            source,
            keep,
            note,
        }) = on_disk(move || core.prepare_auto_backup()).await?
        else {
            return Ok(None);
        };
        self.job_begin(BackupKind::Auto, note);
        let copy = self
            .run_backup(
                &guard,
                BackupRun::Regular(BackupKind::Auto),
                dir.clone(),
                None,
            )
            .await?;
        if let Some(keep) = keep {
            let data_dir = self.backups_data_dir()?.to_path_buf();
            on_disk(move || {
                // Отметка читается под замком копий: запрос восстановления его тоже берёт.
                let _guard = guard;
                let pending = restore::pending_copy_path(&data_dir);
                copy::prune_auto(&dir, &source, keep, pending.as_deref());
                Ok(())
            })
            .await?;
        }
        Ok(Some(copy))
    }

    /// Удаляет копию по имени.
    pub async fn delete_backup(&self, actor: &Actor, name: &str) -> Result<(), CoreError> {
        actor.require(Permission::UsersManage)?;
        actor.require(Permission::SettingsManage)?;
        let data_dir = self.backups_data_dir()?.to_path_buf();
        // Под замком копий: запрос восстановления и чистка автокопий не идут одновременно с удалением.
        let core = self.clone();
        let requested = name.to_owned();
        let _guard = on_disk(move || {
            let guard = core.lock_backups()?;
            let path = core.find_copy(&requested)?;
            if restore::pending_copy_path(&data_dir).is_some_and(|p| p == path) {
                return Err(CoreError::Validation(vec![FieldError::new(
                    "name",
                    "backup_pending",
                )]));
            }
            copy::remove_dir_checked(&path)
                .map_err(|e| CoreError::Internal(format!("не удалось удалить копию: {e}")))?;
            Ok(guard)
        })
        .await?;
        let tx = self.begin_write().await?;
        write_audit(
            &tx,
            self.now(),
            actor,
            NewAuditEntry {
                action: "backup.deleted",
                order_id: None,
                client_id: None,
                stock_item_id: None,
                summary: format!("Удалена резервная копия {name}"),
                details: Some(serde_json::json!({ "name": name })),
            },
        )
        .await?;
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tokio::sync::Notify;
    tokio::task_local! { static SNAPSHOT: (Arc<Notify>, Arc<Notify>); }

    pub(super) async fn pause_after_snapshot() {
        if let Ok((ready, resume)) = SNAPSHOT.try_with(Clone::clone) {
            ready.notify_one();
            resume.notified().await;
        }
    }

    #[tokio::test]
    async fn update_copy_is_checked_against_its_own_snapshot() -> Result<(), CoreError> {
        for (kind, db) in mw_db::testing::all_backends().await {
            let tmp = tempfile::tempdir().unwrap();
            let data = tmp.path().join("data");
            std::fs::create_dir_all(&data).unwrap();
            let db = if kind == "sqlite" {
                let live = mw_db::connect(&mw_db::sqlite_url(&tmp.path().join("live.db"))).await?;
                mw_db::migrate(&live).await?;
                live
            } else {
                db
            };
            let core = Core::open(db, Arc::new(crate::SystemClock), "UTC")
                .await?
                .with_attachments_dir(data)
                .with_backups();
            let actor = Actor::unrestricted("Тест");
            if kind != "sqlite" {
                assert!(matches!(
                    core.backup_before_update(&actor).await,
                    Err(CoreError::Unavailable(_))
                ));
                continue;
            }
            let client = core
                .create_client(
                    &actor,
                    crate::NewClient {
                        full_name: "Тест".into(),
                        ..Default::default()
                    },
                )
                .await?;
            let file = core
                .add_client_attachment(&actor, client.id, "a.bin", vec![1, 2, 3])
                .await?;
            let ready = Arc::new(Notify::new());
            let resume = Arc::new(Notify::new());
            let mut backup = std::pin::pin!(SNAPSHOT.scope(
                (ready.clone(), resume.clone()),
                core.backup_before_update(&actor)
            ));
            tokio::select! {
                _=ready.notified()=>{},
                result=&mut backup=>panic!("Копия завершилась до снимка: {result:?}"),
            }
            core.delete_attachment(&actor, file.id).await?;
            resume.notify_one();
            assert!(
                matches!(backup.await,Err(CoreError::Internal(m)) if m.contains(&format!("вложение №{}",file.id)))
            );
            assert!(core.backup_overview(&actor).await?.copies.is_empty());

            // Обычная копия не предупреждает о штатном удалении во время копирования.
            let file = core
                .add_client_attachment(&actor, client.id, "b.bin", vec![4, 5, 6])
                .await?;
            let mut manual = std::pin::pin!(SNAPSHOT.scope(
                (ready.clone(), resume.clone()),
                core.create_backup(&actor, BackupKind::Manual)
            ));
            tokio::select! {
                _ = ready.notified() => {},
                result = &mut manual => panic!("Копия завершилась до снимка: {result:?}"),
            }
            core.delete_attachment(&actor, file.id).await?;
            resume.notify_one();
            assert_eq!(manual.await?.missing_files, Some(0));
        }
        Ok(())
    }
}
