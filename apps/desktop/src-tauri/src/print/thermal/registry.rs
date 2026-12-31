//! В папке программы лежат только номера подключённых принтеров. Адрес, серийная
//! привязка и ключ вместе хранятся в системной связке ключей текущего пользователя.
use super::{
    LocalQueue,
    http::{self, Local},
    system,
    transport::{self, Connected, Target, digest},
    worker::{Binding, Worker},
};
use keyring::Entry;
use mw_core::{
    VersionedId,
    labels::{LabelDeviceState, LabelPrinter},
};
use mw_thermal::Result;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::{sync::Mutex, task::JoinHandle};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

const CREDENTIALS: &str = "Не удалось открыть системное хранилище ключей принтера. Разблокируйте хранилище и повторите подключение";
const STORAGE: &str =
    "Не удалось сохранить привязку принтера. Проверьте доступ на запись в папку данных MyWork";
const UNBOUND: &str = "Принтер подключён к другому рабочему месту или привязка недоступна";
const CLOSED: &str = "Рабочее место отключено";

#[derive(Clone)]
pub(super) struct Vault {
    dir: PathBuf,
    locks: PathBuf,
}
impl Vault {
    pub fn new(data: &Path, profile: Option<[u8; 16]>) -> Self {
        let scope = profile.map(hex::encode).unwrap_or_else(|| "local".into());
        let base = data.join("thermal");
        Self {
            dir: base.join(scope),
            locks: base.join("locks"),
        }
    }
    pub fn marker(&self, id: i64) -> PathBuf {
        self.dir.join(id.to_string())
    }
    pub fn account(&self, id: i64) -> String {
        digest(self.marker(id).as_os_str().as_encoded_bytes())
    }
    fn entry(&self, id: i64) -> Result<Entry> {
        Entry::new("MyWork.Labels", &self.account(id)).map_err(|_| CREDENTIALS.into())
    }
    pub fn list(&self) -> Result<Vec<i64>> {
        let files = match fs::read_dir(&self.dir) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
            Err(_) => return Err(STORAGE.into()),
        };
        Ok(files
            .flatten()
            .filter(|f| f.file_type().is_ok_and(|t| t.is_file()))
            .filter_map(|f| f.file_name().to_str()?.parse().ok())
            .filter(|n| *n > 0)
            .collect())
    }
    pub fn store(&self, entry: &Entry, binding: &Binding) -> Result<()> {
        let bytes = Zeroizing::new(serde_json::to_vec(binding).map_err(|_| STORAGE)?);
        fs::create_dir_all(&self.dir).map_err(|_| STORAGE)?;
        entry.set_secret(&bytes).map_err(|_| CREDENTIALS)?;
        if fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.marker(binding.printer))
            .is_err()
        {
            let _ = entry.delete_credential();
            return Err(STORAGE.into());
        }
        Ok(())
    }
    pub fn read(&self, entry: &Entry, id: i64) -> Result<Binding> {
        let bytes = Zeroizing::new(entry.get_secret().map_err(|_| CREDENTIALS)?);
        let b: Binding = serde_json::from_slice(&bytes).map_err(|_| CREDENTIALS)?;
        if b.printer != id
            || b.secret.len() != 64
            || !b.secret.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return Err(CREDENTIALS.into());
        }
        transport::validate(&b.target)?;
        Ok(b)
    }
    pub fn remove(&self, entry: &Entry, id: i64) -> Result<()> {
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(_) => return Err(CREDENTIALS.into()),
        }
        match fs::remove_file(self.marker(id)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(STORAGE.into()),
        }
    }
    async fn forget(&self, id: i64) {
        let vault = self.clone();
        let result = tokio::task::spawn_blocking(move || vault.remove(&vault.entry(id)?, id)).await;
        if !matches!(result, Ok(Ok(()))) {
            tracing::warn!("Не удалось удалить недействительную привязку принтера");
        }
    }
}

struct Active {
    worker: Arc<Worker>,
    task: JoinHandle<()>,
}
impl Active {
    fn start(worker: Worker, vault: Vault, id: i64) -> Self {
        let worker = Arc::new(worker);
        let handle = worker.clone();
        let task = tokio::spawn(async move {
            if handle.run().await {
                vault.forget(id).await;
            }
        });
        Self { worker, task }
    }
}

#[derive(Default)]
struct Jobs {
    active: BTreeMap<i64, Active>,
    problems: Vec<i64>,
}

pub(crate) struct Registry {
    pub(super) api: Result<Local>,
    vault: Vault,
    jobs: Mutex<Jobs>,
    stop: CancellationToken,
}

impl Drop for Registry {
    fn drop(&mut self) {
        self.stop.cancel();
        for job in self.jobs.get_mut().active.values() {
            job.worker.stop.cancel();
        }
    }
}

impl Registry {
    pub fn start(url: &str, data: &Path, profile: Option<[u8; 16]>) -> Arc<Self> {
        let station = Arc::new(Self {
            api: Local::new(url),
            vault: Vault::new(data, profile),
            jobs: Mutex::default(),
            stop: CancellationToken::new(),
        });
        if station.vault.dir.is_dir() {
            let restore = station.clone();
            tokio::spawn(async move {
                restore.restore().await;
            });
        }
        station
    }

    async fn restore(&self) {
        let Ok(api) = self.api.as_ref() else {
            return;
        };
        let mut jobs = self.jobs.lock().await;
        let Ok(ids) = self.vault.list() else {
            tracing::warn!("Не удалось прочитать список термопринтеров");
            return;
        };
        for id in ids {
            if self.stop.is_cancelled() {
                return;
            }
            if jobs.active.contains_key(&id) {
                continue;
            }
            let v = self.vault.clone();
            let loaded = tokio::task::spawn_blocking(move || v.read(&v.entry(id)?, id)).await;
            if self.stop.is_cancelled() {
                return;
            }
            if let Ok(Ok(binding)) = loaded {
                let worker = Worker::new(api.clone(), &self.vault.locks, binding);
                jobs.active
                    .insert(id, Active::start(worker, self.vault.clone(), id));
            } else {
                jobs.problems.push(id);
            }
        }
    }

    pub async fn ids(&self) -> Result<Vec<i64>> {
        let jobs = self.jobs.lock().await;
        if self.stop.is_cancelled() {
            return Err(CLOSED.into());
        }
        if !jobs.problems.is_empty() && jobs.active.is_empty() {
            return Err(CREDENTIALS.into());
        }
        Ok(jobs
            .active
            .iter()
            .filter(|(_, a)| !a.worker.stop.is_cancelled())
            .map(|(id, _)| *id)
            .collect())
    }
    pub async fn queues(&self, token: &str) -> Result<Vec<LocalQueue>> {
        self.api
            .as_ref()
            .map_err(Clone::clone)?
            .management(token)
            .await?;
        let jobs = self.jobs.lock().await;
        if self.stop.is_cancelled() {
            return Err(CLOSED.into());
        }
        Ok(jobs
            .active
            .values()
            .filter_map(|job| job.worker.local_queue())
            .collect())
    }

    pub(super) async fn worker(&self, id: i64) -> Result<Arc<Worker>> {
        self.jobs
            .lock()
            .await
            .active
            .get(&id)
            .filter(|a| !a.worker.stop.is_cancelled() && !self.stop.is_cancelled())
            .map(|a| a.worker.clone())
            .ok_or_else(|| UNBOUND.into())
    }

    pub async fn pair(
        &self,
        token: &str,
        printer: VersionedId,
        target: Target,
    ) -> Result<LabelPrinter> {
        transport::validate(&target)?;
        let mut jobs = self.jobs.lock().await;
        let id = printer.id;
        let api = self.api.clone()?;
        let ticket = api.pairing(token, &printer, &target).await?;
        if self.stop.is_cancelled() {
            return Err(CLOSED.into());
        }
        if let Some(previous) = jobs.active.remove(&id) {
            previous.worker.stop.cancel();
            let _ = previous.task.await;
        }
        let stop = self.stop.child_token();
        let signal = stop.clone();
        let dir = self.vault.locks.clone();
        let (binding, connection) = tokio::task::spawn_blocking(move || {
            let connection =
                Connected::open(&dir, &target, id, None, signal, Arc::new(system::Native))?;
            let binding = Binding {
                printer: id,
                target,
                identity: connection.identity.clone(),
                secret: http::random_secret()?,
            };
            Ok::<_, String>((binding, connection))
        })
        .await
        .map_err(|_| CLOSED)??;
        let vault = self.vault.clone();
        let binding = tokio::task::spawn_blocking(move || {
            vault.store(&vault.entry(id)?, &binding)?;
            Ok::<_, String>(binding)
        })
        .await
        .map_err(|_| CREDENTIALS)??;
        let device_key = digest(&binding.identity);
        let paired = api.pair(&binding.secret, &ticket, &device_key).await;
        let printer = match paired {
            Ok(p) => p,
            Err(e) => {
                // Если запись состоялась, но ответ потерян, ключ уже пригоден для опроса.
                let confirm: Result<LabelPrinter> = api
                    .post(
                        &binding.secret,
                        "labels/executor/heartbeat",
                        LabelDeviceState::Busy,
                    )
                    .await;
                match confirm {
                    Ok(p) => p,
                    Err(ref reason) if reason == http::REVOKED => {
                        self.vault.forget(id).await;
                        return Err(e);
                    }
                    Err(_) => return Err(e),
                }
            }
        };
        if self.stop.is_cancelled() {
            return Err(CLOSED.into());
        }
        if printer.id != id || !binding.target.matches(&printer) {
            self.vault.forget(id).await;
            return Err(
                "Данные принтера изменились. Обновите список и проверьте способ подключения".into(),
            );
        }
        let worker = Worker::new(api, &self.vault.locks, binding).with_connected(connection, stop);
        jobs.problems.retain(|i| *i != id);
        jobs.active
            .insert(id, Active::start(worker, self.vault.clone(), id));
        Ok(printer)
    }

    pub async fn shutdown(&self) {
        self.stop.cancel();
        let active = std::mem::take(&mut self.jobs.lock().await.active);
        for a in active.values() {
            a.worker.stop.cancel();
        }
        for a in active.into_values() {
            let _ = a.task.await;
        }
    }
}
