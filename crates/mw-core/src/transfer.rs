//! Администраторский перенос мастерской при остановленном сервере.
//! Источник остаётся на месте. Работающие программы не меняют подключение сами.
use std::path::Path;
use tokio_util::sync::CancellationToken;

use crate::backups::copy::{Checksums, write_synced};
use mw_db::transfer::{TransferCounts, copy_records};
use mw_domain::permission::Permission;
use sea_orm::{ConnectionTrait, DatabaseConnection, DbBackend};

use crate::{Actor, Core, CoreError, attachments, core::begin_write_on};

const MANIFEST: &str = "mywork-transfer.json";

#[derive(
    Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize, ts_rs::TS, utoipa::ToSchema,
)]
pub struct TransferReport {
    pub orders: u64,
    pub clients: u64,
    pub attachments: u64,
    pub rows: u64,
    pub files: u64,
    pub bytes: u64,
}

fn io(error: std::io::Error) -> CoreError {
    CoreError::Internal(format!("Не удалось подготовить папку переноса: {error}"))
}

fn authorize(actor: &Actor) -> Result<(), CoreError> {
    actor.require(Permission::SettingsManage)?;
    actor.require(Permission::UsersManage)
}

fn staging(parent: &Path) -> Result<tempfile::TempDir, CoreError> {
    crate::backups::private_tempdir(parent, ".mywork-transfer-").map_err(io)
}

fn database_file(dir: &Path) -> Result<std::path::PathBuf, CoreError> {
    let file = dir.join("mywork.db");
    if !std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_file())
        || dir.join("mywork.db-wal").try_exists().map_err(io)?
    {
        return Err(CoreError::Unavailable(
            "Нужна папка переноса с файлом mywork.db без журнала WAL",
        ));
    }
    Ok(file)
}

fn checksums(dir: &Path, cancel: &CancellationToken) -> Result<Checksums, CoreError> {
    Checksums::read(&database_file(dir)?, &dir.join("attachments"), cancel).map_err(io)
}

/// Контрольные суммы исходной папки до подготовки временной базы и файлов.
#[derive(Clone, Debug)]
pub struct VerifiedTransfer {
    checksums: Checksums,
    scope: attachments::tree::Scope,
}

impl VerifiedTransfer {
    /// Сверяем локальную копию до открытия и применения миграций.
    pub async fn verify_database(&self, file: &Path) -> Result<(), CoreError> {
        let file = file.to_owned();
        let digest = tokio::task::spawn_blocking(move || attachments::tree::file_digest(&file))
            .await
            .map_err(|_| CoreError::Unavailable("Проверка базы прервана"))?
            .map_err(io)?;
        if digest != self.checksums.database {
            return Err(CoreError::Unavailable("База изменилась во время переноса"));
        }
        Ok(())
    }
}

impl Core {
    /// Проверка после доставки копии на другой компьютер, до открытия SQLite.
    pub async fn verify_transfer_package(dir: &Path) -> Result<VerifiedTransfer, CoreError> {
        if !dir.join(MANIFEST).try_exists().map_err(io)? {
            if let Ok((copy, Some(sums), scope)) = crate::backups::check_copy(dir).await
                && copy.kind == crate::BackupKind::BeforeImport
            {
                return Ok(VerifiedTransfer {
                    checksums: sums,
                    scope,
                });
            }
            return Err(CoreError::Unavailable(
                "Нужна проверенная копия перед импортом или папка переноса",
            ));
        }
        let dir = dir.to_owned();
        tokio::task::spawn_blocking(move || {
            let path = dir.join(MANIFEST);
            let invalid =
                || CoreError::Unavailable("Нужна папка переноса с описанием mywork-transfer.json");
            if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() <= 4096) {
                return Err(invalid());
            }
            let expected: Checksums =
                serde_json::from_slice(&std::fs::read(path).map_err(io)?).map_err(|_| invalid())?;
            let scope = expected
                .matching_scope(
                    &database_file(&dir)?,
                    &dir.join("attachments"),
                    attachments::tree::Scope::ALL,
                    None,
                )
                .map_err(io)?
                .ok_or(CoreError::Unavailable(
                    "Контрольные суммы базы или вложений не совпадают. Скопируйте папку заново",
                ))?;
            Ok(VerifiedTransfer {
                checksums: expected,
                scope,
            })
        })
        .await
        .map_err(|_| CoreError::Unavailable("Проверка копии прервана"))?
    }

    /// Копия для перехода на сервер. Папка назначения занята вызывающей командой.
    pub async fn transfer_verified_workshop(
        &self,
        actor: &Actor,
        target: &DatabaseConnection,
        dir: &Path,
        verified: VerifiedTransfer,
    ) -> Result<TransferReport, CoreError> {
        authorize(actor)?;
        if self.db.get_database_backend() != DbBackend::Sqlite {
            return Err(CoreError::Unavailable("Нужна исходная база SQLite"));
        }
        let source = self.data_dir()?;
        let dest = dir.join("attachments");
        if dest.try_exists().map_err(io)? || dir.join("mywork.db").try_exists().map_err(io)? {
            return Err(CoreError::Unavailable(
                "В папке назначения уже есть база или вложения",
            ));
        }
        let temp = staging(dir)?;
        let from = self.begin_write().await?;
        let to = begin_write_on(target).await?;
        let counts = copy_records(&from, &to).await?;
        let report = self.copy_files(&from, source, temp.path(), counts).await?;
        let files = temp.path().join("attachments");
        let staged = files.clone();
        let cancel = self.shutdown_token();
        let digest = tokio::task::spawn_blocking(move || {
            attachments::tree::digest(&staged, verified.scope, &cancel)
        })
        .await
        .map_err(|_| CoreError::Unavailable("Проверка вложений прервана"))?
        .map_err(io)?;
        if digest != verified.checksums.attachments {
            return Err(CoreError::Unavailable(
                "Вложения изменились во время переноса",
            ));
        }
        // Сначала файлы. При потере связи во время COMMIT его исход неизвестен:
        // файлы оставляем на месте, повторная команда их не перезапишет.
        if files.is_dir() {
            std::fs::rename(files, dest).map_err(io)?;
        }
        to.commit().await?;
        Ok(report)
    }

    /// Предварительная оценка без копирования и остановки сотрудников. Окончательный
    /// размер известен только после выгрузки под блокировкой.
    pub async fn workshop_estimate(&self, actor: &Actor) -> Result<u64, CoreError> {
        authorize(actor)?;
        let data = self.data_dir()?.to_owned();
        tokio::task::spawn_blocking(move || {
            use attachments::tree::{Scope, count};
            let (_, files) = count(&data.join("attachments"), Scope::live(true));
            ["mywork.db", "mywork.db-wal"]
                .iter()
                .fold(files, |size, name| {
                    size.saturating_add(
                        data.join(name)
                            .symlink_metadata()
                            .ok()
                            .filter(|m| m.is_file())
                            .map_or(0, |m| m.len()),
                    )
                })
        })
        .await
        .map_err(|_| CoreError::Unavailable("Не удалось оценить объём переноса"))
    }

    /// Обратный перенос в новую папку. Публикуем только проверенную копию.
    pub async fn export_workshop(
        &self,
        actor: &Actor,
        dir: &Path,
    ) -> Result<TransferReport, CoreError> {
        authorize(actor)?;
        let dir = std::path::absolute(dir).map_err(io)?;
        let parent = dir
            .parent()
            .ok_or(CoreError::Unavailable("Укажите новую папку"))?;
        let source = self.data_dir()?;
        if dir.try_exists().map_err(io)?
            || parent
                .canonicalize()
                .map_err(io)?
                .starts_with(source.canonicalize().map_err(io)?.join("attachments"))
        {
            return Err(CoreError::Unavailable("Укажите новую папку вне вложений"));
        }
        let temp = staging(parent)?;
        let tx = self.begin_write().await?;
        let counts = export_database(&tx, &temp.path().join("mywork.db")).await?;
        let report = self.copy_files(&tx, source, temp.path(), counts).await?;
        let path = temp.path().to_owned();
        let cancel = self.shutdown_token();
        tokio::task::spawn_blocking(move || {
            let bytes = serde_json::to_vec(&checksums(&path, &cancel)?)
                .map_err(|_| CoreError::Unavailable("Не удалось записать описание копии"))?;
            write_synced(&path.join(MANIFEST), &bytes).map_err(io)
        })
        .await
        .map_err(|_| CoreError::Unavailable("Запись описания копии прервана"))??;
        std::fs::rename(temp.path(), dir).map_err(io)?;
        Ok(report)
    }

    async fn copy_files(
        &self,
        db: &impl ConnectionTrait,
        source: &Path,
        dir: &Path,
        counts: TransferCounts,
    ) -> Result<TransferReport, CoreError> {
        let stats =
            attachments::transfer::copy_verified(db, source, dir, self.shutdown_token(), true)
                .await?;
        Ok(TransferReport {
            orders: counts.orders,
            clients: counts.clients,
            attachments: counts.attachments,
            rows: counts.rows,
            files: stats.files,
            bytes: stats.bytes,
        })
    }

    /// Перед повторным импортом используется уже открытая транзакция записи.
    pub(crate) async fn export_sqlite(
        tx: &impl ConnectionTrait,
        db_path: &Path,
    ) -> Result<(), CoreError> {
        export_database(tx, db_path).await.map(|_| ())
    }
}

async fn export_database(
    from: &impl ConnectionTrait,
    file: &Path,
) -> Result<TransferCounts, CoreError> {
    std::fs::File::create_new(file).map_err(io)?;
    let db = mw_db::connect(&mw_db::sqlite_url(file)).await?;
    let result = async {
        let to = begin_write_on(&db).await?;
        let counts = copy_records(from, &to).await?;
        to.commit().await?;
        Ok::<_, CoreError>(counts)
    }
    .await;
    db.close().await?;
    let counts = result?;
    mw_db::backup::make_single_file(file).await?;
    if !mw_db::backup::inspect_copy(file).await?.intact {
        return Err(CoreError::Unavailable(
            "Не пройдена проверка SQLite после переноса",
        ));
    }
    Ok(counts)
}
