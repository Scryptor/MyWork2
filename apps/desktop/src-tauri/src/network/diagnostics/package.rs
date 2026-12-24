//! Один проверенный комплект на компьютер. Окно и страница раздачи
//! получают один и тот же снимок байтов. Программа не запускает EXE.
mod export;
mod manifest;
mod trial;

#[cfg(test)]
pub(in crate::network) mod fixtures;
#[cfg(test)]
mod tests;

use crate::updates::{KEY, github};
use axum::body::Bytes;
use manifest::Manifest;
use semver::Version;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

pub const FILE: &str = "pc-diagnostics-win-x64.zip";
const EMBEDDED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/diagnostics.zip"));
const MANIFEST: &str =
    "https://github.com/Scryptor/MyWork2/releases/latest/download/diagnostics.json";
const UNKNOWN: &str = "Архив повреждён или эта версия диагностики неизвестна MyWork. Выберите исходный ZIP без изменений.";
const UNREADABLE: &str = "Не удалось прочитать ZIP диагностики. Проверьте доступ к файлу.";
const SAVE_ERROR: &str =
    "Не удалось сохранить комплект диагностики. Проверьте свободное место и доступ к папке данных.";

#[derive(Clone, Serialize, PartialEq, Eq, Debug)]
pub struct PackageInfo {
    pub version: String,
    pub size: u64,
    pub sha256: String,
    pub signed: bool,
}

impl PackageInfo {
    fn trial() -> Self {
        Self {
            version: trial::VERSION.into(),
            size: trial::SIZE,
            sha256: trial::SHA256.into(),
            signed: false,
        }
    }

    pub fn filename(&self) -> String {
        let suffix = if self.signed { "" } else { "-trial" };
        format!("MyWorkDiagnostics-{}-win-x64{suffix}.zip", self.version)
    }

    fn newer_than(&self, current: &Self) -> Result<bool, String> {
        let version = |info: &Self| Version::parse(&info.version).map_err(|_| UNKNOWN);
        if self == current {
            Ok(false)
        } else if version(self)? > version(current)? {
            Ok(true)
        } else {
            Err("Нельзя заменить комплект диагностики другой сборкой той же версии или более старой версией.".into())
        }
    }
}

fn read_file(path: &Path, limit: u64) -> Result<Option<Vec<u8>>, String> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(UNREADABLE.into()),
    };
    if !meta.is_file() || meta.len() > limit {
        return Err(UNKNOWN.into());
    }
    let file = File::open(path).map_err(|_| UNREADABLE)?;
    let current = file.metadata().map_err(|_| UNREADABLE)?;
    if !current.is_file() || current.len() != meta.len() {
        return Err(UNKNOWN.into());
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize + 1);
    file.take(meta.len() + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| UNREADABLE)?;
    if bytes.len() as u64 != meta.len() {
        return Err(UNKNOWN.into());
    }
    Ok(Some(bytes))
}

#[derive(Clone)]
pub struct Package {
    bytes: Bytes,
    info: PackageInfo,
}

impl Package {
    pub fn info(&self) -> PackageInfo {
        self.info.clone()
    }
    pub fn bytes(&self) -> Bytes {
        self.bytes.clone()
    }

    fn checked(bytes: Bytes, info: PackageInfo) -> Result<Self, String> {
        if bytes.len() as u64 != info.size || hex::encode(Sha256::digest(&bytes)) != info.sha256 {
            return Err(UNKNOWN.into());
        }
        Ok(Self { bytes, info })
    }

    pub fn verify(bytes: Vec<u8>) -> Result<Self, String> {
        #[cfg(test)]
        if bytes.len() == 156 {
            return Self::checked(
                bytes.into(),
                PackageInfo {
                    size: 156,
                    sha256: "e1124914bba55737f507e01e8df62bd1fceb772510eee6327961067c075c4139"
                        .into(),
                    ..PackageInfo::trial()
                },
            );
        }
        Self::checked(bytes.into(), PackageInfo::trial())
    }

    fn read(path: &Path) -> Result<Option<Self>, String> {
        read_file(path, trial::SIZE)?.map(Self::verify).transpose()
    }
}

#[derive(Default)]
struct Snapshot {
    current: Option<Package>,
    problem: Option<String>,
    slot: Option<usize>,
    // Сохраняем нижнюю границу версии даже при повреждении самого ZIP.
    latest: Option<PackageInfo>,
}

impl Snapshot {
    fn needs_update(&self, info: &PackageInfo) -> Result<bool, String> {
        if let Some(last) = &self.latest {
            info.newer_than(last)?;
        }
        match &self.current {
            Some(current) => info.newer_than(&current.info),
            None => Ok(true),
        }
    }

    fn restore_slot(&mut self, data: &Path, slot: usize, key: &str) -> Result<(), String> {
        let path = data.join(format!("pc-diagnostics-{slot}.json"));
        let Some(bytes) = read_file(&path, manifest::LIMIT)? else {
            return Ok(());
        };
        let info = Manifest::verify(&bytes, key)?.info;
        if let Some(current) = &self.current
            && !info.newer_than(&current.info).unwrap_or(false)
        {
            return Ok(());
        }
        if self
            .latest
            .as_ref()
            .is_none_or(|last| info.newer_than(last).unwrap_or(false))
        {
            self.latest = Some(info.clone());
        }
        let path = data.join(format!("pc-diagnostics-{slot}.zip"));
        let bytes = read_file(&path, info.size)?.ok_or(UNREADABLE)?;
        let package = Package::checked(bytes.into(), info)?;
        self.current = Some(package);
        self.slot = Some(slot);
        Ok(())
    }
}

#[derive(Clone, Default)]
pub struct Catalog {
    content: Arc<RwLock<Snapshot>>,
    replace: Arc<Mutex<()>>,
}

impl Catalog {
    pub async fn open(data: &Path) -> Self {
        let dir = data.to_path_buf();
        tokio::task::spawn_blocking(move || Self::load(&dir))
            .await
            .unwrap_or_else(|_| {
                Self::from_snapshot(Snapshot {
                    problem: Some(UNREADABLE.into()),
                    ..Snapshot::default()
                })
            })
    }

    fn from_snapshot(state: Snapshot) -> Self {
        Self {
            content: Arc::new(RwLock::new(state)),
            ..Self::default()
        }
    }

    fn load(data: &Path) -> Self {
        static BUILTIN: OnceLock<Result<Package, String>> = OnceLock::new();
        let package = (!EMBEDDED.is_empty())
            .then(|| {
                BUILTIN
                    .get_or_init(|| {
                        Package::checked(Bytes::from_static(EMBEDDED), PackageInfo::trial())
                    })
                    .clone()
            })
            .transpose();
        match package {
            Ok(builtin) => Self::restore(data, builtin, KEY),
            Err(error) => {
                let catalog = Self::restore(data, None, KEY);
                catalog
                    .content
                    .write()
                    .unwrap_or_else(|e| e.into_inner())
                    .problem = Some(error);
                catalog
            }
        }
    }

    pub(in crate::network) fn restore(data: &Path, builtin: Option<Package>, key: &str) -> Self {
        let mut state = Snapshot {
            current: builtin,
            ..Snapshot::default()
        };
        match Package::read(&data.join(FILE)) {
            Ok(Some(p)) => match state.needs_update(&p.info) {
                Ok(true) => state.current = Some(p),
                Ok(false) => {}
                Err(error) => state.problem = Some(error),
            },
            Err(error) => state.problem = Some(error),
            Ok(None) => {}
        }
        for slot in 0..2 {
            if let Err(error) = state.restore_slot(data, slot, key) {
                state.problem = Some(error);
            }
        }
        Self::from_snapshot(state)
    }

    pub fn current(&self) -> Option<Package> {
        self.content
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .current
            .clone()
    }

    pub fn problem(&self) -> Option<String> {
        self.content
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .problem
            .clone()
    }

    fn needs_update(&self, info: &PackageInfo) -> Result<bool, String> {
        self.content
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .needs_update(info)
    }

    /// Проверка и запись могут занять время. Короткая блокировка чтения
    /// нужна только в момент замены проверенного пакета в памяти.
    pub fn replace(&self, data: &Path, path: &Path) -> Result<(), String> {
        let _guard = self.replace.lock().unwrap_or_else(|e| e.into_inner());
        let next = Package::read(path)?.ok_or(UNREADABLE)?;
        self.needs_update(&next.info)?;
        crate::files::replace_synced(&data.join(FILE), &next.bytes).map_err(|_| SAVE_ERROR)?;
        let mut snapshot = self.content.write().unwrap_or_else(|e| e.into_inner());
        snapshot.current = Some(next);
        snapshot.problem = None;
        Ok(())
    }

    // Два места для подписанных обновлений. Сначала пишем архив в неактивное,
    // затем его опись. После сбоя выбираем старшую целую пару по подписи и SHA.
    fn install_update(
        &self,
        data: &Path,
        manifest: Manifest,
        bytes: Vec<u8>,
    ) -> Result<PackageInfo, String> {
        let next = Package::checked(bytes.into(), manifest.info)?;
        next.validate_archive()?;
        let _guard = self.replace.lock().unwrap_or_else(|e| e.into_inner());
        let slot = {
            let snapshot = self.content.read().unwrap_or_else(|e| e.into_inner());
            if !snapshot.needs_update(&next.info)? {
                return Ok(next.info);
            }
            usize::from(snapshot.slot == Some(0))
        };
        let root = data.join(format!("pc-diagnostics-{slot}"));
        crate::files::replace_synced(&root.with_extension("zip"), &next.bytes)
            .map_err(|_| SAVE_ERROR)?;
        crate::files::replace_synced(&root.with_extension("json"), &manifest.envelope)
            .map_err(|_| SAVE_ERROR)?;
        let info = next.info();
        *self.content.write().unwrap_or_else(|e| e.into_inner()) = Snapshot {
            current: Some(next),
            slot: Some(slot),
            latest: Some(info.clone()),
            problem: None,
        };
        Ok(info)
    }

    pub async fn update(&self, data: PathBuf) -> Result<PackageInfo, String> {
        static CHECK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let _guard = CHECK
            .try_lock()
            .map_err(|_| "Проверка обновлений диагностики уже идёт.")?;
        if KEY.trim().is_empty() {
            return Err(
                "Для этой сборки MyWork проверка обновлений диагностики недоступна.".into(),
            );
        }
        let client = github::client()?;
        self.refresh(data, KEY, |url, limit, timeout| {
            let client = client.clone();
            async move { github::get(&client, &url, limit, Some(timeout), |_| {}).await }
        })
        .await
    }

    pub(in crate::network) async fn refresh<F: Future<Output = Result<Vec<u8>, String>> + Send>(
        &self,
        data: PathBuf,
        key: &str,
        fetch: impl Fn(String, u64, Duration) -> F,
    ) -> Result<PackageInfo, String> {
        let envelope = fetch(MANIFEST.into(), manifest::LIMIT, Duration::from_secs(30)).await?;
        let manifest = Manifest::verify(&envelope, key)?;
        if !self.needs_update(&manifest.info)? {
            return Ok(manifest.info);
        }
        let bytes = fetch(manifest.url(), manifest.info.size, Duration::from_secs(300)).await?;
        let catalog = self.clone();
        tokio::task::spawn_blocking(move || catalog.install_update(&data, manifest, bytes))
            .await
            .map_err(|_| UNREADABLE)?
    }
}
