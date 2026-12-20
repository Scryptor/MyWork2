//! Рабочие файлы ремонта. Владелец и права берутся из базы, содержимое — с диска.
//! Папки можно менять из файлового менеджера, в том числе когда MyWork закрыт.

use super::{store, tree::WORKFILES};
use crate::{Actor, Core, CoreError, NewAuditEntry, write_audit};
use mw_db::entity::order;
use mw_domain::permission::Permission;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
};
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS, utoipa::ToSchema)]
pub struct OrderFile {
    /// Относительное имя внутри заказа. Подпапки разделяются косой чертой.
    pub name: String,
    /// Длина в байтах, для каталога — ноль.
    pub size: u64,
    pub directory: bool,
}

fn invalid() -> CoreError {
    CoreError::InUse("Проверьте имя и расположение файла или папки".into())
}

fn io_error(error: io::Error) -> CoreError {
    match error.kind() {
        io::ErrorKind::AlreadyExists => {
            CoreError::InUse("Такое имя уже занято. Укажите другое имя".into())
        }
        io::ErrorKind::NotFound => {
            CoreError::InUse("Файл или папка больше не существует. Обновите список".into())
        }
        io::ErrorKind::DirectoryNotEmpty => {
            CoreError::InUse("Можно удалить только пустую папку. Проверьте и скрытые файлы".into())
        }
        io::ErrorKind::StorageFull => CoreError::Unavailable("На диске закончилось место"),
        _ => {
            tracing::warn!(%error, "не удалось обратиться к рабочим файлам заказа");
            CoreError::Unavailable(
                "Не удалось открыть папку или файл заказа. Проверьте доступ к диску",
            )
        }
    }
}

fn valid_part(part: &str) -> bool {
    if part.is_empty()
        || part.len() > 255
        || part.starts_with('.')
        || part.ends_with(['.', ' '])
        || part.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*'])
        || part.chars().any(char::is_control)
    {
        return false;
    }
    let stem = part
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    !matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) && !super::tree::explorer_file(part)
        && !["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix)
                .is_some_and(|s| s.chars().count() == 1 && "0123456789¹²³".contains(s))
        })
}

fn validate(name: &str) -> Result<(), CoreError> {
    if name.len() > 4096 || name.split('/').count() > 64 || !name.split('/').all(valid_part) {
        return Err(invalid());
    }
    Ok(())
}

fn ordinary(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Точки повторной обработки включают и соединения каталогов NTFS.
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.is_file() && meta.nlink() != 1 {
            return false;
        }
    }
    meta.is_file() || meta.is_dir()
}

fn directory(path: &Path, create: bool) -> Result<bool, CoreError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if ordinary(&meta) && meta.is_dir() => Ok(true),
        Ok(_) => Err(invalid()),
        Err(e) if e.kind() == io::ErrorKind::NotFound && create => match fs::create_dir(path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => directory(path, false),
            Err(e) => Err(io_error(e)),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(io_error(e)),
    }
}

/// Проверяем каждый компонент, в том числе уже созданный вручную.
fn base(data: &Path, leaf: &str, create: bool) -> Result<Option<PathBuf>, CoreError> {
    let path = store::resolve(data, &format!("attachments/{leaf}")).ok_or_else(invalid)?;
    let parent = path.parent().ok_or_else(invalid)?;
    Ok((directory(parent, create)? && directory(&path, create)?).then_some(path))
}

fn checked_child(root: &Path, name: &str, existing: bool) -> Result<PathBuf, CoreError> {
    validate(name)?;
    let mut path = root.to_owned();
    let mut parts = name.split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        if parts.peek().is_some() && !directory(&path, false)? {
            return Err(invalid());
        }
    }
    match fs::symlink_metadata(&path) {
        Ok(meta) if existing && ordinary(&meta) => Ok(path),
        Ok(_) if !existing => Err(io_error(io::ErrorKind::AlreadyExists.into())),
        Ok(_) => Err(invalid()),
        Err(e) if !existing && e.kind() == io::ErrorKind::NotFound => Ok(path),
        Err(e) => Err(io_error(e)),
    }
}

/// Восстановление старой базы может повторно выдать тот же номер заказа.
/// Отличительная часть не содержит ни ФИО, ни самого ключа проверки статуса.
struct Location {
    client: String,
    order: String,
}

impl Location {
    fn new(model: &order::Model) -> Self {
        let key = format!(
            "{}|{}|{}",
            model.id,
            model.created_at,
            model.status_token.as_deref().unwrap_or_default()
        );
        let hash = hex::encode(Sha256::digest(key.as_bytes()));
        Self {
            client: format!("Клиент № {}", model.client_id),
            order: format!("Заказ № {} · {}", model.id, &hash[..16]),
        }
    }
}

/// Читаем только имена на двух верхних уровнях, один раз при первом обращении.
/// При смене клиента переносим каталог целиком, не копируя содержимое.
#[derive(Default)]
pub(crate) struct FolderIndex(Option<HashMap<String, Option<String>>>);

impl FolderIndex {
    fn locate(
        &mut self,
        data: &Path,
        loc: &Location,
        create: bool,
    ) -> Result<Option<PathBuf>, CoreError> {
        let Some(root) = base(data, WORKFILES, create)? else {
            return Ok(None);
        };
        if self.0.is_none() {
            let mut owners = HashMap::new();
            for entry in fs::read_dir(&root).map_err(io_error)? {
                let client = entry.map_err(io_error)?;
                let Some(name) = client.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                if !name.starts_with("Клиент № ")
                    || !valid_part(&name)
                    || !client.file_type().map_err(io_error)?.is_dir()
                    || !directory(&client.path(), false)?
                {
                    continue;
                }
                for entry in fs::read_dir(client.path()).map_err(io_error)? {
                    let entry = entry.map_err(io_error)?;
                    if let Some(leaf) = entry.file_name().to_str()
                        && leaf.starts_with("Заказ № ")
                        && entry.file_type().map_err(io_error)?.is_dir()
                    {
                        owners
                            .entry(leaf.to_owned())
                            .and_modify(|previous| *previous = None)
                            .or_insert_with(|| Some(name.clone()));
                    }
                }
            }
            self.0 = Some(owners);
        }
        let duplicate = || {
            CoreError::InUse(
                "Найдены две папки этого заказа. Проверьте файлы на главном компьютере".into(),
            )
        };
        if let Some(None) = self.0.as_ref().and_then(|owners| owners.get(&loc.order)) {
            // Следующая попытка перечитает диск, если мастер уже убрал дубликат.
            self.0 = None;
            return Err(duplicate());
        }
        let owners = self.0.as_mut().ok_or_else(invalid)?;
        let parent = root.join(&loc.client);
        let path = parent.join(&loc.order);
        if let Some(Some(owner)) = owners.get(&loc.order)
            && owner != &loc.client
        {
            let prev = root.join(owner);
            let old = prev.join(&loc.order);
            if directory(&prev, false)? && directory(&old, false)? {
                directory(&parent, true)?;
                if directory(&path, false)? {
                    return Err(duplicate());
                }
                fs::rename(old, &path).map_err(io_error)?;
            }
        }
        if !directory(&parent, create)? || !directory(&path, create)? {
            return Ok(None);
        }
        owners.insert(loc.order.clone(), Some(loc.client.clone()));
        Ok(Some(path))
    }
}

fn listing(folder: &Path) -> Result<Vec<OrderFile>, CoreError> {
    let mut pending = vec![(folder.to_owned(), String::new())];
    let mut result = Vec::new();
    while let Some((dir, prefix)) = pending.pop() {
        if !directory(&dir, false)? {
            continue;
        }
        for entry in fs::read_dir(dir).map_err(io_error)? {
            let entry = entry.map_err(io_error)?;
            let Some(part) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let name = format!("{prefix}{part}");
            if validate(&name).is_err() {
                continue;
            }
            let meta = match fs::symlink_metadata(entry.path()) {
                Ok(m) if ordinary(&m) => m,
                Ok(_) => continue,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(io_error(e)),
            };
            if meta.is_dir() {
                pending.push((entry.path(), format!("{name}/")));
            }
            result.push(OrderFile {
                name,
                directory: meta.is_dir(),
                size: if meta.is_dir() { 0 } else { meta.len() },
            });
        }
    }
    result.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(result)
}

/// Временный файл вне дерева заказов. При обрыве запроса TempPath убирает его.
pub struct OrderUpload {
    order_id: i64,
    name: String,
    file: tokio::fs::File,
    temporary: tempfile::TempPath,
}
impl OrderUpload {
    pub async fn write(&mut self, bytes: &[u8]) -> Result<(), CoreError> {
        self.file.write_all(bytes).await.map_err(io_error)
    }
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, CoreError> + Send + 'static,
) -> Result<T, CoreError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| CoreError::Internal(e.to_string()))?
}

impl Core {
    /// Только при запуске сервера под блокировкой папки данных, до приёма запросов.
    /// При штатной отмене TempPath удаляется сам, здесь остаются лишь оборванные записи.
    pub fn cleanup_order_uploads(&self) -> Result<(), CoreError> {
        let Some(dir) = base(self.data_dir()?, "drafts", false)? else {
            return Ok(());
        };
        for entry in fs::read_dir(dir).map_err(io_error)? {
            let item = entry.map_err(io_error)?;
            if item
                .file_name()
                .to_str()
                .is_some_and(|s| s.starts_with(".upload-") && s.ends_with(".part"))
                && item.file_type().map_err(io_error)?.is_file()
            {
                fs::remove_file(item.path()).map_err(io_error)?;
            }
        }
        Ok(())
    }

    pub async fn client_folder_orders(
        &self,
        actor: &Actor,
        id: i64,
    ) -> Result<Vec<i64>, CoreError> {
        actor.require(Permission::ClientsView)?;
        crate::clients::find_live(&self.db, id)
            .await?
            .ok_or(CoreError::NotFound {
                entity: "клиент",
                id,
            })?;
        Ok(order::Entity::find()
            .select_only()
            .column(order::Column::Id)
            .filter(order::Column::ClientId.eq(id))
            .order_by_desc(order::Column::Id)
            .into_tuple::<i64>()
            .all(&self.db)
            .await?)
    }

    async fn locate_order(
        &self,
        order: &order::Model,
        create: bool,
    ) -> Result<Option<PathBuf>, CoreError> {
        let loc = Location::new(order);
        let folders = self.work_folders.clone();
        let data = self.data_dir()?.to_owned();
        blocking(move || {
            folders
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .locate(&data, &loc, create)
        })
        .await
    }

    /// Программный доступ к файловому менеджеру даёт и возможность записи.
    pub async fn order_folder(&self, actor: &Actor, id: i64) -> Result<PathBuf, CoreError> {
        actor.require(Permission::OrdersEdit)?;
        let order = crate::orders::live_order(&self.db, id).await?;
        self.locate_order(&order, true).await?.ok_or_else(invalid)
    }

    pub async fn order_subfolder(
        &self,
        actor: &Actor,
        id: i64,
        subfolder: &str,
    ) -> Result<PathBuf, CoreError> {
        let root = self.order_folder(actor, id).await?;
        if subfolder.is_empty() {
            return Ok(root);
        }
        let subfolder = subfolder.to_owned();
        blocking(move || {
            let path = checked_child(&root, &subfolder, true)?;
            if !directory(&path, false)? {
                return Err(invalid());
            }
            Ok(path)
        })
        .await
    }

    pub async fn order_files(&self, actor: &Actor, id: i64) -> Result<Vec<OrderFile>, CoreError> {
        let order = self.get_order_model(actor, id).await?;
        let Some(root) = self.locate_order(&order, false).await? else {
            return Ok(vec![]);
        };
        blocking(move || listing(&root)).await
    }

    pub async fn read_order_file(
        &self,
        actor: &Actor,
        id: i64,
        name: &str,
    ) -> Result<(fs::File, u64), CoreError> {
        let order = self.get_order_model(actor, id).await?;
        let root = self
            .locate_order(&order, false)
            .await?
            .ok_or_else(invalid)?;
        let name = name.to_owned();
        blocking(move || {
            let path = checked_child(&root, &name, true)?;
            if !fs::symlink_metadata(&path).map_err(io_error)?.is_file() {
                return Err(invalid());
            }
            let opened = fs::File::open(path).map_err(io_error)?;
            let meta = opened.metadata().map_err(io_error)?;
            if !ordinary(&meta) || !meta.is_file() {
                return Err(invalid());
            }
            Ok((opened, meta.len()))
        })
        .await
    }

    pub async fn start_order_file(
        &self,
        actor: &Actor,
        id: i64,
        name: &str,
    ) -> Result<OrderUpload, CoreError> {
        actor.require(Permission::OrdersEdit)?;
        validate(name)?;
        let root = self.order_folder(actor, id).await?;
        let name = name.to_owned();
        let data = self.data_dir()?.to_owned();
        blocking(move || {
            checked_child(&root, &name, false)?;
            let temp = base(&data, "drafts", true)?.ok_or_else(invalid)?;
            let (file, temporary) = tempfile::Builder::new()
                .prefix(".upload-")
                .suffix(".part")
                .tempfile_in(temp)
                .map_err(io_error)?
                .into_parts();
            Ok(OrderUpload {
                order_id: id,
                name,
                file: tokio::fs::File::from_std(file),
                temporary,
            })
        })
        .await
    }

    pub async fn finish_order_file(
        &self,
        actor: &Actor,
        mut upload: OrderUpload,
    ) -> Result<OrderFile, CoreError> {
        actor.require(Permission::OrdersEdit)?;
        let actor = actor.clone();
        let core = self.clone();
        self.run_detached(async move {
            upload.file.flush().await.map_err(io_error)?;
            upload.file.sync_all().await.map_err(io_error)?;
            let size = upload.file.metadata().await.map_err(io_error)?.len();
            drop(upload.file);
            let OrderUpload {
                order_id: id,
                name,
                temporary,
                ..
            } = upload;
            core.add_work_file(&actor, id, name, Some(temporary), size)
                .await
        })
        .await
    }

    pub async fn create_order_directory(
        &self,
        actor: &Actor,
        id: i64,
        name: &str,
    ) -> Result<OrderFile, CoreError> {
        actor.require(Permission::OrdersEdit)?;
        let core = self.clone();
        let actor = actor.clone();
        let name = name.to_owned();
        self.run_detached(async move { core.add_work_file(&actor, id, name, None, 0).await })
            .await
    }

    /// Пустая папка и готовая загрузка одинаково согласуются с журналом.
    async fn add_work_file(
        &self,
        actor: &Actor,
        id: i64,
        name: String,
        temporary: Option<tempfile::TempPath>,
        size: u64,
    ) -> Result<OrderFile, CoreError> {
        let root = self.order_folder(actor, id).await?;
        let tx = self.begin_write().await?;
        crate::orders::live_order(&tx, id).await?;
        let directory = temporary.is_none();
        let entry = name.clone();
        let path = blocking(move || {
            let path = checked_child(&root, &entry, false)?;
            if let Some(temporary) = temporary {
                temporary
                    .persist_noclobber(&path)
                    .map_err(|e| io_error(e.error))?;
            } else {
                fs::create_dir(&path).map_err(io_error)?;
            }
            Ok(path)
        })
        .await?;
        let verb = if directory {
            "Создана папка"
        } else {
            "Добавлен файл"
        };
        let recorded = async {
            self.audit_work_file(&tx, actor, id, &name, "attachment.added", verb)
                .await?;
            tx.commit().await?;
            Ok::<(), CoreError>(())
        }
        .await;
        if let Err(error) = recorded {
            if let Err(undo) = blocking(move || {
                if directory {
                    fs::remove_dir(path)
                } else {
                    fs::remove_file(path)
                }
                .map_err(io_error)
            })
            .await
            {
                tracing::warn!(order_id=id,%undo,"Не удалось убрать рабочий файл после сбоя записи журнала");
            }
            return Err(error);
        }
        Ok(OrderFile {
            name,
            size,
            directory,
        })
    }

    pub async fn delete_order_file(
        &self,
        actor: &Actor,
        id: i64,
        name: &str,
    ) -> Result<(), CoreError> {
        actor.require(Permission::OrdersEdit)?;
        let core = self.clone();
        let actor = actor.clone();
        let name = name.to_owned();
        self.run_detached(async move {
            let order = crate::orders::live_order(&core.db, id).await?;
            let root = core
                .locate_order(&order, false)
                .await?
                .ok_or_else(invalid)?;
            let tx = core.begin_write().await?;
            crate::orders::live_order(&tx, id).await?;
            let entry = name.clone();
            let (path, is_dir) = blocking(move || {
                let path = checked_child(&root, &entry, true)?;
                let is_dir = fs::symlink_metadata(&path).map_err(io_error)?.is_dir();
                Ok((path, is_dir))
            })
            .await?;
            let verb = if is_dir {
                "Удалена папка"
            } else {
                "Удалён файл"
            };
            core.audit_work_file(&tx, &actor, id, &name, "attachment.deleted", verb)
                .await?;
            blocking(move || {
                if is_dir {
                    fs::remove_dir(path)
                } else {
                    fs::remove_file(path)
                }
                .map_err(io_error)
            })
            .await?;
            tx.commit().await?;
            Ok(())
        })
        .await
    }

    async fn audit_work_file(
        &self,
        tx: &sea_orm::DatabaseTransaction,
        actor: &Actor,
        id: i64,
        name: &str,
        action: &'static str,
        verb: &str,
    ) -> Result<(), CoreError> {
        #[cfg(test)]
        if tests::take_failure(name) {
            return Err(CoreError::Internal("Тестовый сбой журнала".into()));
        }
        write_audit(
            tx,
            self.now(),
            actor,
            NewAuditEntry {
                action,
                order_id: Some(id),
                client_id: None,
                stock_item_id: None,
                summary: format!("{verb} «{name}» в папке заказа"),
                details: Some(serde_json::json!({"name":name,"workfile":true})),
            },
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::{ClientRef, NewClient, NewOrder};
    use std::sync::{Arc, Mutex};

    static FAIL_WORKFILE_AUDIT: Mutex<Option<String>> = Mutex::new(None);
    fn fail_once(name: &str) {
        *FAIL_WORKFILE_AUDIT.lock().unwrap() = Some(name.into());
    }
    pub(super) fn take_failure(name: &str) -> bool {
        let mut failure = FAIL_WORKFILE_AUDIT.lock().unwrap();
        if failure.as_deref() == Some(name) {
            *failure = None;
            true
        } else {
            false
        }
    }

    #[tokio::test]
    async fn failed_audit_leaves_no_work_file() -> Result<(), CoreError> {
        for (label, db) in mw_db::testing::all_backends().await {
            let dir = tempfile::tempdir().unwrap();
            let core = Core::open(db, Arc::new(crate::SystemClock), "UTC")
                .await?
                .with_attachments_dir(dir.path().to_owned());
            let actor = &Actor::unrestricted("Мастер");
            let id = core
                .create_order(
                    actor,
                    NewOrder {
                        client: ClientRef::New(NewClient {
                            full_name: "Клиент".into(),
                            ..Default::default()
                        }),
                        device_type: "Телефон".into(),
                        brand: "Марка".into(),
                        model: "Модель".into(),
                        malfunction: "Нет звука".into(),
                        ..Default::default()
                    },
                )
                .await?
                .id;
            let root = core.order_folder(actor, id).await?;
            let name = "схема.bin";
            let mut first = core.start_order_file(actor, id, name).await?;
            first.write(b"draft").await?;
            fail_once(name);
            assert!(matches!(
                core.finish_order_file(actor, first).await,
                Err(CoreError::Internal(_))
            ));
            assert!(!root.join(name).exists(), "{label}");
            let mut retry = core.start_order_file(actor, id, name).await?;
            retry.write(b"final").await?;
            core.finish_order_file(actor, retry).await?;
            fail_once("Схемы");
            assert!(matches!(
                core.create_order_directory(actor, id, "Схемы").await,
                Err(CoreError::Internal(_))
            ));
            assert!(!root.join("Схемы").exists());
            fail_once(name);
            assert!(matches!(
                core.delete_order_file(actor, id, name).await,
                Err(CoreError::Internal(_))
            ));
            assert_eq!(fs::read(root.join(name)).unwrap(), b"final");
            core.create_order_directory(actor, id, "Схемы").await?;
            fs::write(root.join("Схемы/заполнено.bin"), b"file").unwrap();
            assert!(core.delete_order_file(actor, id, "Схемы").await.is_err());
            let deleted = mw_db::entity::audit_log::Entity::find()
                .filter(mw_db::entity::audit_log::Column::Action.eq("attachment.deleted"))
                .one(core.db())
                .await?;
            assert!(deleted.is_none(), "{label}");
        }
        Ok(())
    }
}
