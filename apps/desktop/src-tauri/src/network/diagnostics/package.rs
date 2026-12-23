//! Пакеты диагностики распространяются отдельно от обновлений MyWork.
//! Исполняемые файлы из ZIP хост не распаковывает и не запускает.
use axum::body::Bytes;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::Path;
use std::sync::{Arc, Mutex, RwLock};

pub const FILE: &str = "pc-diagnostics-win-x64.zip";

#[derive(Clone, Copy, Serialize, PartialEq, Eq, Debug)]
pub struct PackageInfo {
    pub version: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    pub signed: bool,
}

const TRIAL: PackageInfo = PackageInfo {
    version: "0.2.0",
    size: 41_329_608,
    sha256: "f5bdc8e8d82fa156e04134c58f7933ca6251fc74b1d0957ca8056d0fdf732682",
    signed: false,
};

// При выпуске в список попадают только проверенные архивы целиком.
// Эталон никогда не берём из скачанного ZIP или файла рядом с ним.
const APPROVED: &[PackageInfo] = &[
    TRIAL,
    #[cfg(test)]
    PackageInfo {
        size: 156,
        sha256: "e1124914bba55737f507e01e8df62bd1fceb772510eee6327961067c075c4139",
        ..TRIAL
    },
];

const UNKNOWN: &str = "Архив повреждён или эта версия диагностики неизвестна MyWork. Выберите исходный ZIP без изменений.";
const UNREADABLE: &str = "Не удалось прочитать ZIP диагностики. Проверьте доступ к файлу.";

#[derive(Clone)]
pub struct Package {
    bytes: Bytes,
    info: PackageInfo,
}

impl Package {
    pub fn info(&self) -> PackageInfo {
        self.info
    }
    pub fn bytes(&self) -> Bytes {
        self.bytes.clone()
    }

    pub fn verify(bytes: Vec<u8>) -> Result<Self, String> {
        let hash = hex::encode(Sha256::digest(&bytes));
        let info = APPROVED
            .iter()
            .find(|p| p.size == bytes.len() as u64 && p.sha256 == hash)
            .copied()
            .ok_or(UNKNOWN)?;
        Ok(Self {
            bytes: bytes.into(),
            info,
        })
    }

    fn read(path: &Path) -> Result<Option<Self>, String> {
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(UNREADABLE.into()),
        };
        if !meta.is_file() || !APPROVED.iter().any(|p| p.size == meta.len()) {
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
        Self::verify(bytes).map(Some)
    }

    pub fn install(&self, data: &Path) -> Result<(), String> {
        crate::files::replace_synced(&data.join(FILE), &self.bytes)
            .map_err(|_| "Не удалось сохранить ZIP диагностики на главном компьютере.".into())
    }
}

#[derive(Clone)]
pub struct Catalog {
    content: Arc<RwLock<Result<Option<Package>, String>>>,
    replace: Arc<Mutex<()>>,
}

impl Catalog {
    pub fn unavailable() -> Self {
        Self {
            content: Arc::new(RwLock::new(Err(UNREADABLE.to_owned()))),
            replace: Arc::default(),
        }
    }

    pub fn load(data: &Path) -> Self {
        Self {
            content: Arc::new(RwLock::new(Package::read(&data.join(FILE)))),
            replace: Arc::default(),
        }
    }

    pub fn current(&self) -> Option<Package> {
        self.content
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .ok()
            .cloned()
            .flatten()
    }

    pub fn problem(&self) -> Option<String> {
        self.content
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .err()
            .cloned()
    }

    /// Проверка и запись могут занять время. Короткая блокировка чтения
    /// нужна только в момент замены проверенного пакета в памяти.
    pub fn replace(&self, data: &Path, path: &Path) -> Result<(), String> {
        let _guard = self.replace.lock().unwrap_or_else(|e| e.into_inner());
        let next = Package::read(path)?.ok_or(UNREADABLE)?;
        next.install(data)?;
        *self.content.write().unwrap_or_else(|e| e.into_inner()) = Ok(Some(next));
        Ok(())
    }
}
