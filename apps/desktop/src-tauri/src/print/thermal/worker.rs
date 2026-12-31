//! Один последовательный исполнитель на устройстве. Чтение состояния и работа с лентой
//! не перемежаются с печатью, даже если два окна одновременно открыли настройки.
use super::{
    LocalQueue,
    http::{Local, REVOKED},
    system,
    transport::{Channel, Connected, Output, Target},
};
use crate::locked;
use base64::{Engine, engine::general_purpose::STANDARD};
use mw_core::labels::*;
use mw_thermal::{
    Bitmap, Result,
    device::{Configuration, Device, Status, Transport},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroize;

const STOPPED: &str = "Принтер отключён";
const INVALID: &str = "Растр задания не соответствует рулону";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Binding {
    pub printer: i64,
    pub target: Target,
    pub identity: String,
    pub secret: String,
}
impl Drop for Binding {
    fn drop(&mut self) {
        self.secret.zeroize();
    }
}

#[derive(Serialize)]
pub(crate) struct Report {
    pub printer: LabelPrinter,
    pub configuration: Option<Configuration>,
}

pub(super) fn sheets(work: &LabelWork) -> Result<Vec<Bitmap>> {
    mw_thermal::check_batch(work.pages.len(), work.copies, &work.profile)?;
    work.pages
        .iter()
        .map(|v| {
            let bytes = STANDARD.decode(v).map_err(|_| INVALID)?;
            Bitmap::from_bytes(&work.profile, bytes)
        })
        .collect()
}

fn state(status: Status) -> LabelDeviceState {
    use LabelDeviceState as D;
    match status.code {
        0 if status.ready() => D::Ready,
        0 | 50 | 60 => D::Busy,
        1 => D::NoPaper,
        2 | 10 => D::Jam,
        3 => D::Ribbon,
        4 => D::HeadOpen,
        20 => D::Paused,
        _ => D::Error,
    }
}

fn preflight(
    device: &mut Device<Channel>,
    work: &LabelWork,
    emulated: bool,
) -> Option<LabelOutcome> {
    use LabelOutcome as O;
    let Ok(status) = device.status() else {
        return Some(O::Timeout);
    };
    if status.ready() {
        if !emulated
            && device
                .config()
                .and_then(|cfg| cfg.check(&work.profile))
                .is_err()
        {
            return Some(O::Error);
        }
        return None;
    }
    Some(match state(status) {
        LabelDeviceState::NoPaper => O::NoPaper,
        LabelDeviceState::Jam => O::Jam,
        LabelDeviceState::Ribbon => O::Ribbon,
        LabelDeviceState::HeadOpen => O::HeadOpen,
        LabelDeviceState::Paused => O::Paused,
        LabelDeviceState::Busy => O::Busy,
        _ => O::Error,
    })
}

pub(super) fn transmit<T: Transport>(
    device: &mut Device<T>,
    work: &LabelWork,
    pages: &[Bitmap],
) -> LabelOutcome {
    // После получения разрешения не повторяем даже первую запись.
    let done = if work.probe {
        pages.iter().all(|p| {
            (0..work.copies).all(|_| {
                device
                    .print(&work.profile, std::slice::from_ref(p), 1)
                    .is_ok()
            })
        })
    } else {
        device.print(&work.profile, pages, work.copies).is_ok()
    };
    if done {
        LabelOutcome::Complete
    } else {
        LabelOutcome::Unknown
    }
}

fn service_output(
    output: &mut Output,
    action: LabelService,
    configure: bool,
    sense: bool,
) -> Result<Option<Configuration>> {
    let device = match output {
        Output::Direct(device) => device,
        Output::System(queue) => {
            if let LabelService::Apply {
                profile,
                sense: false,
            } = action
                && !sense
                && !configure
            {
                profile.dimensions()?;
                queue.check()?;
                return Ok(None);
            }
            return Err(
                "Для системного принтера доступен только выбор рулона без настройки датчика".into(),
            );
        }
    };
    match action {
        LabelService::Read => device.config().map(Some),
        LabelService::Feed => device.feed().map(|_| None),
        LabelService::Apply { profile, .. } if configure => {
            device.configure(&profile, sense).map(Some)
        }
        LabelService::Apply { .. } => Ok(None),
        LabelService::Setting { key, value } => {
            device.change_setting(key, value)?;
            device.config().map(Some)
        }
    }
}

pub(super) struct Worker {
    api: Local,
    binding: Arc<Binding>,
    spool: Arc<dyn system::Spool>,
    dir: PathBuf,
    pub stop: CancellationToken,
    gate: tokio::sync::Mutex<()>,
    loss_pending: AtomicBool,
    port: Arc<Mutex<Option<Connected>>>,
}

impl Worker {
    pub fn new(api: Local, dir: &Path, binding: Binding) -> Self {
        Self::using(api, dir, binding, Arc::new(system::Native))
    }

    pub fn using(api: Local, dir: &Path, binding: Binding, spool: Arc<dyn system::Spool>) -> Self {
        Self {
            api,
            spool,
            binding: Arc::new(binding),
            dir: dir.to_owned(),
            stop: CancellationToken::new(),
            gate: tokio::sync::Mutex::new(()),
            loss_pending: AtomicBool::new(false),
            port: Arc::default(),
        }
    }
    pub fn local_queue(&self) -> Option<LocalQueue> {
        match &self.binding.target {
            Target::System { name } if !self.stop.is_cancelled() => Some(LocalQueue {
                id: self.binding.printer,
                name: name.clone(),
            }),
            _ => None,
        }
    }

    pub fn with_connected(self, connection: Connected, stop: CancellationToken) -> Self {
        *locked(&self.port) = Some(connection);
        Self { stop, ..self }
    }

    #[cfg(test)]
    pub fn emulated_counts(&self) -> Option<(u64, u64)> {
        locked(&self.port).as_ref().and_then(|p| p.counts())
    }

    async fn release(&self) {
        let port = self.port.clone();
        let _ = tokio::task::spawn_blocking(move || drop(locked(&port).take())).await;
    }

    async fn io<T: Send + 'static>(
        &self,
        op: impl FnOnce(&mut Output) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let port = self.port.clone();
        let binding = self.binding.clone();
        let dir = self.dir.clone();
        let spool = self.spool.clone();
        let stop = self.stop.clone();
        tokio::task::spawn_blocking(move || {
            let mut guard = locked(&port);
            if stop.is_cancelled() {
                return Err(STOPPED.into());
            }
            if guard.is_none() {
                *guard = Some(Connected::open(
                    &dir,
                    &binding.target,
                    binding.printer,
                    Some(&binding.identity),
                    stop,
                    spool,
                )?);
            }
            let result = op(&mut guard.as_mut().ok_or(STOPPED)?.output);
            if result.is_err() {
                guard.take();
            }
            result
        })
        .await
        .map_err(|_| STOPPED)?
    }

    pub async fn prove(&self, ticket: &str) -> Result<String> {
        if self.stop.is_cancelled() {
            return Err(STOPPED.into());
        }
        self.api
            .post(
                &self.binding.secret,
                "labels/executor/prove",
                json!({"ticket":ticket}),
            )
            .await
    }

    async fn heartbeat(&self, status: LabelDeviceState) -> Result<LabelPrinter> {
        // Если сервер был недоступен, сначала сообщаем об исчезновении очереди.
        // За это время ОС могла присвоить освободившееся имя другому принтеру.
        if status == LabelDeviceState::Error && matches!(self.binding.target, Target::System { .. })
        {
            self.loss_pending.store(true, Ordering::Relaxed);
        }
        let missing = self.loss_pending.load(Ordering::Relaxed);
        let status = if missing {
            LabelDeviceState::Error
        } else {
            status
        };
        let p: LabelPrinter = self
            .api
            .post(&self.binding.secret, "labels/executor/heartbeat", status)
            .await?;
        if p.id != self.binding.printer || !self.binding.target.matches(&p) {
            return Err(REVOKED.into());
        }
        if missing {
            self.loss_pending.store(false, Ordering::Relaxed);
        }
        Ok(p)
    }

    async fn finish(&self, claim: &LabelClaim, outcome: LabelOutcome) -> Result<()> {
        self.api
            .claim(&self.binding.secret, claim, Some(outcome))
            .await?;
        Ok(())
    }

    // Пока принтер занят, сообщаем серверу о связи, не посылая новых команд принтеру.
    async fn monitor<T>(&self, operation: impl Future<Output = T>) -> T {
        tokio::pin!(operation);
        let mut timer = tokio::time::interval(Duration::from_secs(7));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        timer.tick().await;
        loop {
            tokio::select! {
                result=&mut operation=>return result,
                _=timer.tick()=>{
                    if self.heartbeat(LabelDeviceState::Busy).await.is_err_and(|s|s==REVOKED){self.stop.cancel();}
                }
            }
        }
    }

    async fn deliver(&self, printer: &LabelPrinter, work: LabelWork) -> Result<()> {
        let claim = work.claim.clone();
        if printer.profile != work.profile {
            return self.finish(&claim, LabelOutcome::Error).await;
        }
        let Ok(pages) = sheets(&work) else {
            return self.finish(&claim, LabelOutcome::Error).await;
        };
        let media = if printer.system {
            let Ok(batch) = system::Batch::new(&work.profile, &pages, work.copies) else {
                return self.finish(&claim, LabelOutcome::MediaMismatch).await;
            };
            Some(batch.media)
        } else {
            None
        };
        let emulated = printer.emulator;
        let work = Arc::new(work);
        let check = work.clone();
        let failure = self
            .io(move |output| match output {
                Output::Direct(device) => Ok(preflight(device, &check, emulated)),
                Output::System(queue) => queue.preflight(media.ok_or(INVALID)?),
            })
            .await;
        match failure {
            Ok(Some(outcome)) => return self.finish(&claim, outcome).await,
            // Очередь пропала после резервирования. К следующему опросу ОС
            // может вернуть то же имя. Сообщаем о потере сразу, чтобы сервер
            // снял задание и отозвал подтверждение автопечати.
            Err(_) if printer.system => {
                self.heartbeat(LabelDeviceState::Error).await?;
                return Ok(());
            }
            Err(_) => return self.finish(&claim, LabelOutcome::Error).await,
            Ok(None) => {}
        }
        if self.stop.is_cancelled() {
            return Err(STOPPED.into());
        }
        if !self.api.claim(&self.binding.secret, &claim, None).await? {
            return Ok(());
        }
        let stop = self.stop.clone();
        let outcome = self
            .monitor(self.io(move |output| match output {
                Output::Direct(device) => Ok(transmit(device, &work, &pages)),
                Output::System(queue) => {
                    let batch = system::Batch::new(&work.profile, &pages, work.copies)?;
                    queue.print(&batch, &stop)
                }
            }))
            .await;
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(_) if printer.system && !self.stop.is_cancelled() => {
                // Сервер сам прервёт начатую передачу и отменит следующие задания.
                self.heartbeat(LabelDeviceState::Error).await?;
                return Ok(());
            }
            Err(_) => LabelOutcome::Unknown,
        };
        if outcome == LabelOutcome::Unknown {
            self.release().await;
        }
        self.finish(&claim, outcome).await
    }

    async fn enabled(&self) -> Result<bool> {
        self.api
            .post(&self.binding.secret, "labels/executor/enabled", ())
            .await
    }

    pub async fn tick(&self) -> Result<()> {
        let _guard = self.gate.lock().await;
        if self.stop.is_cancelled() {
            return Err(STOPPED.into());
        }
        if !self.enabled().await? {
            self.release().await;
            return Ok(());
        }
        let current = self
            .io(|output| match output {
                Output::Direct(device) => device.status().map(state),
                Output::System(queue) => queue.check().map(|_| LabelDeviceState::Ready),
            })
            .await
            .unwrap_or(LabelDeviceState::Error);
        let printer = self.heartbeat(current).await?;
        if !printer.online || printer.pending || printer.paused || self.stop.is_cancelled() {
            return Ok(());
        }
        let next: Option<LabelWork> = self
            .api
            .post(&self.binding.secret, "labels/executor/reserve", ())
            .await?;
        if let Some(work) = next {
            self.deliver(&printer, work).await?;
        }
        Ok(())
    }

    pub async fn service(&self, ticket: &str) -> Result<Report> {
        let _guard = tokio::time::timeout(Duration::from_secs(8), self.gate.lock())
            .await
            .map_err(|_| "Принтер занят. Дождитесь завершения операции")?;
        if self.stop.is_cancelled() {
            return Err(STOPPED.into());
        }
        let work: LabelServiceWork = self
            .api
            .post(
                &self.binding.secret,
                "labels/executor/service",
                json!({"ticket":ticket}),
            )
            .await?;
        let result = self
            .monitor(
                self.io(move |output| {
                    service_output(output, work.action, work.configure, work.sense)
                }),
            )
            .await;
        let confirmed: Result<LabelPrinter> = self
            .api
            .post(
                &self.binding.secret,
                "labels/executor/confirm",
                json!({"nonce":work.nonce,"success":result.is_ok()}),
            )
            .await;
        // Сначала закрываем настройку на прежней версии. Потеря очереди
        // отзывает согласие на автопечать даже при неизменном рулоне.
        if result.is_err() && matches!(self.binding.target, Target::System { .. }) {
            self.heartbeat(LabelDeviceState::Error).await?;
        }
        Ok(Report {
            printer: confirmed?,
            configuration: result?,
        })
    }

    pub async fn close(&self) {
        self.stop.cancel();
        let _guard = self.gate.lock().await;
        self.release().await;
        let _ = tokio::time::timeout(
            Duration::from_secs(2),
            self.heartbeat(LabelDeviceState::Offline),
        )
        .await;
    }

    pub async fn run(&self) -> bool {
        let mut revoked = false;
        while !self.stop.is_cancelled() {
            let delay = match self.tick().await {
                Ok(()) => Duration::from_millis(1600),
                Err(e) if e == REVOKED => {
                    // Стирать ключ из системного хранилища можно только после
                    // независимого отказа сервера на проверку самого подключения.
                    if self.enabled().await.is_err_and(|reason| reason == REVOKED) {
                        revoked = true;
                        break;
                    }
                    Duration::from_secs(5)
                }
                Err(_) => {
                    self.release().await;
                    let _ = self.heartbeat(LabelDeviceState::Offline).await;
                    Duration::from_secs(5)
                }
            };
            tokio::select! {_=self.stop.cancelled()=>break,_=tokio::time::sleep(delay)=>{}}
        }
        self.close().await;
        revoked
    }
}
