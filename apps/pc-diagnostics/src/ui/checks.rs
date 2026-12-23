//! У одной активной проверки один выбранный источник. Даже при повторе
//! создаём отдельный канал, чтобы не принять запоздалый кадр или ответ.
mod draw;
use super::*;
use crate::{
    Check, CheckDetails,
    CheckId::*,
    CheckReason, CheckStatus as Status, DeviceId, Event, Group, Heard, Method, Outcome,
    checks::{Failure, Request, Source, Task, Update, connectivity::wifi_result, media::*},
};
pub(super) use draw::{draw, observation, wireless_metrics};
pub(super) type Routes = std::collections::BTreeMap<DeviceId, String>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Control {
    Select(usize),
    Choose,
    Reload,
    Start,
    Stop,
    Play(Option<Side>),
    Heard(Side, Heard),
    Distortion(Side),
    Confirm(bool),
    VideoDistortion,
    Disconnected,
    Connected,
    Exchange,
    RetrySearch,
    Done,
}

#[derive(Default)]
pub(super) struct Instrument {
    queue: Option<(Request, Publisher)>,
    worker: Option<(Task, MediaSession)>,
    last_ms: u64,
    sources: Vec<Source>,
    pub(super) selected: Option<usize>,
    choosing: bool,
    pub(super) pair: Option<usize>,
    failure: Option<Failure>,
    result: Option<Status>,
    feedback: [Feedback; 2],
    playback: Option<Source>,
    side: Option<Side>,
    level: f32,
    preview: Option<Arc<Preview>>,
    errors: Option<(u64, u64)>,
    exchange: Option<Result<(), Failure>>,
    link_reason: Option<CheckReason>,
}

#[derive(Default, Clone, Copy)]
struct Feedback {
    submitted: bool,
    heard: Option<Heard>,
    distortion: bool,
}

fn audio(id: CheckId) -> bool {
    matches!(id, AudioLeft | AudioRight)
}
// Уточняем функцию до поиска цели повтора. У одного PnP-узла могут
// оставаться попытки как для выхода, так и для микрофона.
fn scope_source(session: &Session, routes: &Routes, id: CheckId, source: &mut Source) {
    let found = &mut source.found;
    if let Some(existing) = session.device_id(&found.key)
        && let Some(d) = session.view().devices.iter().find(|d| d.id == *existing)
        && !crate::report::fields::check_device(id, &d.kind)
        && !(d.kind == "network" && matches!(id, WifiConnection | EthernetLink))
    {
        found.parent.get_or_insert_with(|| found.key.clone());
        found.key = found.key.clone().function(&found.device.kind);
    }
    // У одного узла возможны два одноимённых источника одного вида.
    // Первую привязку сохраняем, следующей выделяем собственную функцию.
    if let Some(device) = session.device_id(&found.key)
        && routes
            .get(device)
            .is_some_and(|route| *route != source.route)
    {
        found.parent.get_or_insert_with(|| found.key.clone());
        found.key = found
            .key
            .clone()
            .function(&format!("{}:{}", found.device.kind, source.route));
    }
}
pub(super) fn supported(id: CheckId) -> bool {
    matches!(
        id,
        AudioLeft
            | AudioRight
            | CameraPreview
            | MicrophoneLevel
            | WifiConnection
            | EthernetLink
            | BluetoothConnection
    )
}
pub(super) fn method(id: CheckId) -> Method {
    match id {
        WifiConnection | EthernetLink | StorageRead => Method::Automatic,
        CameraPreview | AudioLeft | AudioRight | MicrophoneLevel => Method::Assisted,
        _ => Method::Manual,
    }
}

impl Instrument {
    fn task(&self) -> Option<Task> {
        self.worker.as_ref().map(|w| w.0)
    }
    fn cancel(&mut self) {
        self.queue = None;
        self.worker = None;
        self.side = None;
        self.level = 0.;
        self.preview = None;
    }
    pub(super) fn stop_stream(&mut self) {
        if matches!(
            self.task(),
            Some(Task::Play(_) | Task::VerifyOutput | Task::Camera | Task::Microphone)
        ) {
            self.cancel();
        }
    }

    fn launch(&mut self, task: Task, now: u64) {
        self.cancel();
        let source = self.selected.map(|i| {
            if matches!(task, Task::Play(_) | Task::VerifyOutput) {
                // После обновления списка системный выход уже мог поменяться.
                // До окончания попытки сверяемся с исходным выбором.
                self.playback
                    .get_or_insert_with(|| self.sources[i].clone())
                    .clone()
            } else {
                self.sources[i].clone()
            }
        });
        let (owner, sender) = MediaSession::open();
        self.worker = Some((task, owner));
        self.queue = Some((Request { task, source }, sender));
        self.failure = None;
        self.last_ms = now;
    }

    fn can_finish(&self, id: CheckId) -> bool {
        if self.failure.is_some() {
            return true;
        }
        if self.choosing || self.selected.is_none() {
            return false;
        }
        match id {
            AudioLeft | AudioRight => {
                self.worker.is_none()
                    && self
                        .feedback
                        .iter()
                        .all(|f| f.submitted && f.heard.is_some())
            }
            _ => self.result.is_some() && !matches!(self.task(), Some(Task::Exchange(_))),
        }
    }
}

impl ViewState {
    /// Забирается ровно один раз после редукции. Win32 запускает запрос в
    /// исходном пользовательском контексте. В тесте ответ приходит без ОС.
    pub fn take_probe(&mut self) -> Option<(Request, Publisher)> {
        self.instrument.queue.take()
    }

    pub(super) fn open_tool(&mut self, id: CheckId) {
        if supported(id) {
            self.instrument = Default::default();
            self.instrument
                .launch(Task::Enumerate(id), self.now.monotonic_ms);
        }
    }

    pub(super) fn sync_instrument(&mut self) {
        if !self.running() {
            self.endpoint_routes.clear();
        }
        if self.active_check.is_none() || !matches!(self.page, Page::Test(_)) {
            self.instrument = Default::default();
        } else if self.panel.is_some() {
            self.instrument.stop_stream();
        }
    }

    pub(super) fn current_check(&self) -> Option<&Check> {
        self.report()?.checks.get(self.active_check?)
    }

    pub(super) fn set_outcome(
        &mut self,
        index: usize,
        status: Status,
        details: CheckDetails,
    ) -> Result<(), String> {
        let row = &self.report().unwrap().checks[index];
        if !row.status.unfinished() {
            return Ok(());
        }
        // В v1 нет отдельного поля для вида дефекта изображения. Метка
        // появляется только после явного выбора мастера. Его текст важнее.
        let note = if row.id == CameraPreview && status == Status::Failed && row.note.is_empty() {
            match details.moving_frames {
                Some(false) => "Зависание изображения".to_owned(),
                Some(true) => "Искажения изображения".to_owned(),
                _ => String::new(),
            }
        } else {
            row.note.clone()
        };
        self.apply(Event::UpdateCheck {
            id: row.id,
            attempt: row.attempt,
            device: row.device.clone(),
            outcome: Outcome {
                status,
                details,
                note,
            },
        })
    }

    pub(super) fn progress(&mut self, details: CheckDetails) -> Result<(), String> {
        self.set_outcome(self.active_check.unwrap(), Status::Running, details)
    }

    fn additional(&mut self, id: CheckId, device: DeviceId) -> Result<usize, String> {
        self.apply(Event::RecordCheck {
            id,
            device: Some(device),
            method: method(id),
            outcome: Outcome {
                status: Status::Running,
                details: Default::default(),
                note: String::new(),
            },
        })?;
        Ok(self.report().unwrap().checks.len() - 1)
    }

    pub(super) fn skip_pair(&mut self) -> Result<(), String> {
        if let Some(i) = self.instrument.pair {
            self.set_outcome(
                i,
                Status::Skipped,
                self.report().unwrap().checks[i].details.clone(),
            )?;
        }
        Ok(())
    }

    fn select_source(&mut self, selected: usize) -> Result<(), String> {
        let row = self.current_check().unwrap();
        let id = row.id;
        let old = row.device.clone();
        let Some(source) = self.instrument.sources.get_mut(selected) else {
            return Ok(());
        };
        scope_source(
            self.live.as_ref().unwrap(),
            &self.endpoint_routes,
            id,
            source,
        );
        let found = source.found.clone();
        let session = self.live.as_mut().unwrap();
        let target = session
            .register_instance_with_loss(found, |lost| {
                if old.as_ref() == Some(lost) {
                    self.instrument.cancel();
                }
            })
            .map_err(|e| e.to_string())?;
        if matches!(id, CameraPreview | MicrophoneLevel | AudioLeft | AudioRight) {
            self.endpoint_routes.insert(
                target.clone(),
                self.instrument.sources[selected].route.clone(),
            );
            for source in &mut self.instrument.sources {
                scope_source(session, &self.endpoint_routes, id, source);
            }
        }
        let i = self.active_check.unwrap();
        if old.is_none() {
            session.bind_check(i, target).map_err(|e| e.to_string())?;
        } else if old.as_ref() != Some(&target) {
            if !self.instrument.choosing {
                return Err("Устройство сменилось. Выберите его заново.".into());
            }
            if let Some(pair) = self.instrument.pair {
                self.set_outcome(
                    pair,
                    Status::Interrupted,
                    self.report().unwrap().checks[pair].details.clone(),
                )?;
            }
            self.set_outcome(
                i,
                Status::Interrupted,
                self.report().unwrap().checks[i].details.clone(),
            )?;
            self.active_check = Some(self.additional(id, target)?);
        } else if self.instrument.selected == Some(selected)
            && !(matches!(id, WifiConnection | EthernetLink) && self.instrument.result.is_none())
        {
            self.instrument.choosing = false;
            return Ok(());
        }
        self.instrument = Instrument {
            sources: std::mem::take(&mut self.instrument.sources),
            selected: Some(selected),
            ..Default::default()
        };
        self.page_number = 0;
        match id {
            WifiConnection => self.instrument.launch(Task::Wifi, self.now.monotonic_ms),
            EthernetLink => self
                .instrument
                .launch(Task::Ethernet, self.now.monotonic_ms),
            BluetoothConnection => self.instrument.result = Some(Status::Observed),
            _ => (),
        }
        Ok(())
    }

    fn sources(&mut self, id: CheckId, mut rows: Vec<Source>) -> Result<(), String> {
        let session = self.live.as_mut().unwrap();
        let network = matches!(id, WifiConnection | EthernetLink | BluetoothConnection);
        session.selected_source(if network { Group::Network } else { Group::Pnp });
        for source in &mut rows {
            scope_source(session, &self.endpoint_routes, id, source);
        }
        let target = session.view().checks[self.active_check.unwrap()]
            .device
            .as_ref();
        self.instrument.sources = rows;
        let selected = if let Some(target) = target {
            let mut matching = self
                .instrument
                .sources
                .iter()
                .enumerate()
                .filter(|(_, s)| session.device_id(&s.found.key) == Some(target));
            let first = matching.next().map(|(i, _)| i);
            if matching.next().is_some() {
                self.instrument.choosing = true;
                None
            } else {
                first
            }
        } else {
            (self.instrument.sources.len() == 1).then_some(0)
        };
        if self.instrument.choosing && !self.instrument.sources.is_empty() {
            self.instrument.selected = selected.filter(|_| target.is_some());
            self.page_number = 0;
            Ok(())
        } else if let Some(i) = selected {
            self.select_source(i)
        } else if self.instrument.sources.is_empty() || target.is_some() {
            let code = target
                .and_then(|id| session.view().devices.iter().find(|d| d.id == *id))
                .and_then(|d| d.problem_code);
            self.instrument.choosing = false;
            self.instrument.failure = Some(match code {
                Some(28) => Failure::NoDriver,
                Some(22) => Failure::Disabled,
                _ => Failure::Absent,
            });
            Ok(())
        } else {
            self.instrument.choosing = true;
            Ok(())
        }
    }

    fn play(&mut self, side: Option<Side>) -> Result<(), String> {
        let row = self.current_check().unwrap();
        let opposite = if row.id == AudioLeft {
            AudioRight
        } else {
            AudioLeft
        };
        if self.instrument.pair.is_none() {
            self.instrument.pair = Some(self.additional(opposite, row.device.clone().unwrap())?);
        }
        for which in [Side::Left, Side::Right] {
            if side.is_none_or(|s| s == which) {
                self.instrument.feedback[which.index()] = Feedback::default();
            }
        }
        self.sync_answers()?;
        self.instrument
            .launch(Task::Play(side), self.now.monotonic_ms);
        Ok(())
    }

    fn sync_answers(&mut self) -> Result<(), String> {
        let Some(peer) = self.instrument.pair else {
            return Ok(());
        };
        for index in [self.active_check.unwrap(), peer] {
            let side = if self.report().unwrap().checks[index].id == AudioLeft {
                0
            } else {
                1
            };
            let feedback = self.instrument.feedback[side];
            self.set_outcome(
                index,
                Status::Running,
                CheckDetails {
                    heard: feedback.heard,
                    distortion: feedback.heard.map(|_| feedback.distortion),
                    mono: feedback.submitted.then_some(false),
                    ..Default::default()
                },
            )?;
        }
        Ok(())
    }

    fn confirm(&mut self, id: CheckId, value: bool) -> Result<(), String> {
        let mut details = self.current_check().unwrap().details.clone();
        match id {
            CameraPreview
                if self.instrument.preview.is_some() && (!value || details.fps.is_some()) =>
            {
                details.moving_frames = Some(value)
            }
            MicrophoneLevel
                if self.instrument.task() == Some(Task::Microphone)
                    && details.muted != Some(true)
                    && details.peak_percent.is_some_and(|peak| !value || peak > 0.) =>
            {
                details.reacts = Some(value)
            }
            BluetoothConnection => {
                details.connected = Some(true);
                details.transfer_ok = Some(value);
            }
            _ => return Ok(()),
        }
        self.instrument.stop_stream();
        self.instrument.result = Some(if value {
            Status::Passed
        } else {
            Status::Failed
        });
        self.progress(details)
    }

    pub(super) fn control(
        &mut self,
        control: Control,
        effects: &mut Vec<Effect>,
    ) -> Result<(), String> {
        // Между последней перерисовкой и кликом могло прийти уведомление
        // об отключении. Подтверждать устаревшие данные нельзя.
        if matches!(
            control,
            Control::Confirm(_) | Control::VideoDistortion | Control::Done
        ) {
            self.poll_probe(effects)?;
        }
        let Some(row) = self.current_check() else {
            return Ok(());
        };
        let id = row.id;
        if !row.status.unfinished() || !supported(id) {
            return Ok(());
        }
        use Control::*;
        match control {
            Done if audio(id)
                && self.instrument.failure.is_none()
                && self.instrument.can_finish(id) =>
            {
                self.instrument
                    .launch(Task::VerifyOutput, self.now.monotonic_ms);
            }
            Done if self.instrument.can_finish(id) => self.complete_tool(None, effects)?,
            Select(i) if self.instrument.choosing => self.select_source(i)?,
            Reload
                if self.instrument.worker.is_none()
                    && (self.instrument.selected.is_none() || self.instrument.choosing) =>
            {
                self.instrument.choosing = row.device.is_some();
                self.instrument.selected = None;
                self.instrument.sources.clear();
                self.instrument
                    .launch(Task::Enumerate(id), self.now.monotonic_ms);
            }
            Choose if !self.instrument.sources.is_empty() => {
                self.instrument.cancel();
                self.instrument.choosing = true;
                self.page_number = 0;
            }
            _ if self.instrument.choosing || self.instrument.selected.is_none() => (),
            Stop => self.instrument.stop_stream(),
            _ if self.instrument.task() == Some(Task::VerifyOutput) => (),
            Play(side) if audio(id) && self.instrument.worker.is_none() => self.play(side)?,
            Heard(side, heard) if self.instrument.feedback[side.index()].submitted => {
                self.instrument.feedback[side.index()].heard = Some(heard);
                self.sync_answers()?;
            }
            Distortion(side) if self.instrument.feedback[side.index()].submitted => {
                let f = &mut self.instrument.feedback[side.index()];
                f.distortion = !f.distortion;
                self.sync_answers()?;
            }
            Start
                if matches!(id, CameraPreview | MicrophoneLevel)
                    && self.instrument.worker.is_none() =>
            {
                self.progress(CheckDetails::default())?;
                self.instrument.result = None;
                self.instrument.launch(
                    if id == CameraPreview {
                        Task::Camera
                    } else {
                        Task::Microphone
                    },
                    self.now.monotonic_ms,
                );
            }
            Confirm(value) if self.instrument.failure.is_none() => self.confirm(id, value)?,
            VideoDistortion
                if id == CameraPreview
                    && self.instrument.preview.is_some()
                    && row.details.fps.is_some() =>
            {
                let mut details = row.details.clone();
                details.moving_frames = Some(true);
                self.instrument.stop_stream();
                self.instrument.result = Some(Status::Failed);
                self.progress(details)?;
            }
            Connected | Disconnected if id == BluetoothConnection => {
                let yes = control == Connected;
                self.instrument.result = Some(if yes {
                    Status::Observed
                } else {
                    Status::Failed
                });
                self.progress(CheckDetails {
                    connected: Some(yes),
                    ..Default::default()
                })?;
            }
            Exchange
                if matches!(id, WifiConnection | EthernetLink)
                    && self.instrument.worker.is_none()
                    && row.details.connected == Some(true) =>
            {
                self.panel = Some(Panel::Peer);
                self.input.clear();
            }
            RetrySearch
                if id == WifiConnection
                    && row.details.connected != Some(true)
                    && self.instrument.can_finish(id) =>
            {
                self.complete_tool(None, effects)?;
                self.start_check(id)?;
            }
            _ => (),
        }
        Ok(())
    }

    pub(super) fn probe_peer(&mut self) -> Result<(), String> {
        let peer = self
            .input
            .trim()
            .parse::<std::net::Ipv4Addr>()
            .map_err(|_| "Введите IPv4 узла своей локальной сети.")?;
        if !peer.is_private() && !peer.is_link_local() {
            return Err("Нужен частный адрес узла своей подсети.".into());
        }
        self.input.clear();
        self.panel = None;
        if self.active_check.is_some() && self.instrument.selected.is_some() {
            self.instrument
                .launch(Task::Exchange(peer), self.now.monotonic_ms);
        }
        Ok(())
    }

    fn complete_tool(
        &mut self,
        interruption: Option<Failure>,
        effects: &mut Vec<Effect>,
    ) -> Result<(), String> {
        self.instrument.cancel();
        let index = self.active_check.unwrap();
        for i in [self.instrument.pair, Some(index)].into_iter().flatten() {
            let check = &self.report().unwrap().checks[i];
            let mut details = check.details.clone();
            let status = if let Some(failure) = interruption {
                details.reason = failure.result().1.or(Some(CheckReason::Error));
                Status::Interrupted
            } else if let Some(failure) = self.instrument.failure {
                let (status, reason) = failure.result();
                details.reason = reason;
                if failure == Failure::Mono {
                    details.mono = Some(true)
                }
                status
            } else if audio(check.id) {
                let side = if check.id == AudioLeft {
                    Side::Left
                } else {
                    Side::Right
                };
                let f = self.instrument.feedback[side.index()];
                let (status, answer) = speaker_result(side, f.heard.unwrap(), f.distortion);
                details = answer;
                status
            } else {
                self.instrument.result.unwrap()
            };
            self.set_outcome(i, status, details)?;
        }
        self.check_finished(index, effects);
        Ok(())
    }

    pub fn probe_pending(&self) -> bool {
        self.instrument.worker.is_some()
    }

    pub(super) fn expire_probe(&mut self, effects: &mut Vec<Effect>) -> Result<(), String> {
        if let Some(task) = self.instrument.task()
            && self
                .now
                .monotonic_ms
                .saturating_sub(self.instrument.last_ms)
                >= 15_000
        {
            self.fail_probe(task, Failure::Timeout, effects)?;
        }
        Ok(())
    }

    fn fail_probe(
        &mut self,
        task: Task,
        failure: Failure,
        effects: &mut Vec<Effect>,
    ) -> Result<(), String> {
        let Some(row) = self.current_check() else {
            return Ok(());
        };
        let id = row.id;
        let target = row.device.clone();
        if let Some(session) = self.live.as_mut() {
            session.selected_source(
                if matches!(id, WifiConnection | EthernetLink | BluetoothConnection) {
                    Group::Network
                } else {
                    Group::Pnp
                },
            );
        }
        // Ответы мастера не подтверждают маршрут звука. При сбое повторного
        // открытия прерываем оба канала, не объявляя устройство удалённым.
        if task == Task::VerifyOutput
            || matches!(failure, Failure::Disconnected | Failure::Invalidated)
        {
            if failure == Failure::Disconnected
                && let Some(i) = self.instrument.selected
            {
                let key = self.instrument.sources[i].found.key.clone();
                let session = self.live.as_mut().unwrap();
                if target.is_some() && session.device_id(&key) == target.as_ref() {
                    session
                        .disconnect_instances([key], |_| {})
                        .map_err(|e| e.to_string())?;
                }
            }
            self.complete_tool(Some(failure), effects)?;
        } else {
            self.instrument.cancel();
            self.instrument.failure = Some(failure);
            let mut details = self.current_check().unwrap().details.clone();
            details.reason = failure.result().1;
            if failure == Failure::Mono {
                details.mono = Some(true)
            }
            self.progress(details)?;
        }
        Ok(())
    }

    pub(super) fn poll_probe(&mut self, effects: &mut Vec<Effect>) -> Result<(), String> {
        let Some((task, slot)) = self.instrument.worker.as_ref() else {
            return Ok(());
        };
        let task = *task;
        let Some(update) = slot.take() else {
            return Ok(());
        };
        let Some(row) = self.current_check() else {
            return Ok(());
        };
        if !row.status.unfinished() {
            self.instrument.cancel();
            return Ok(());
        }
        let mut details = row.details.clone();
        self.instrument.last_ms = self.now.monotonic_ms;
        if !matches!(
            update,
            Update::Playing { .. }
                | Update::Level { .. }
                | Update::Preview(..)
                | Update::VideoReset
        ) {
            self.instrument.cancel();
        }
        match (task, update) {
            (_, Update::Failed(failure)) => self.fail_probe(task, failure, effects)?,
            (Task::Enumerate(id), Update::Sources(sources)) => self.sources(id, sources)?,
            (Task::Play(_), Update::Playing { side, peak }) => {
                self.instrument.side = side;
                self.instrument.level = peak;
            }
            (Task::Play(side), Update::Played) => {
                for which in [Side::Left, Side::Right] {
                    if side.is_none_or(|s| s == which) {
                        self.instrument.feedback[which.index()].submitted = true;
                    }
                }
                self.sync_answers()?;
            }
            (Task::VerifyOutput, Update::OutputVerified) => self.complete_tool(None, effects)?,
            (Task::Camera, Update::Preview(frame, fps)) => {
                details.width = Some(frame.width);
                details.height = Some(frame.height);
                details.fps = fps.filter(|n| n.is_finite() && *n > 0.);
                self.instrument.preview = Some(frame);
                self.progress(details)?;
            }
            (Task::Camera, Update::VideoReset) => {
                self.instrument.preview = None;
                self.progress(CheckDetails::default())?;
            }
            (
                Task::Microphone,
                Update::Level {
                    current,
                    peak,
                    muted,
                },
            ) => {
                self.instrument.level = current;
                details.peak_percent = Some(f64::from(peak));
                details.muted = muted;
                self.instrument.result = Some(Status::Observed);
                self.progress(details)?;
            }
            (Task::Wifi, Update::Wifi(state, scan)) => {
                let value = wifi_result(state, scan);
                self.instrument.link_reason = value.details.reason;
                self.instrument.result = Some(value.status);
                self.progress(value.details)?;
            }
            (Task::Ethernet, Update::Ethernet(link)) => {
                self.instrument.errors = link.errors;
                self.instrument.result = Some(Status::Observed);
                details.connected = link.connected;
                details.speed_mbps = link.speed_mbps;
                self.progress(details)?;
            }
            (Task::Exchange(_), Update::Exchange(result)) => {
                self.instrument.exchange = Some(result);
                if result == Err(Failure::WrongPeer) {
                    // При отклонённом адресе запрос не отправлялся. Нельзя
                    // подменять им уже полученный результат обмена.
                    return Ok(());
                }
                self.instrument.result = Some(if result.is_ok() {
                    Status::Passed
                } else {
                    Status::Observed
                });
                if self.current_check().unwrap().id == EthernetLink {
                    details.transfer_ok = Some(result.is_ok());
                }
                if let Err(failure) = result {
                    details.reason = Some(if failure == Failure::Timeout {
                        CheckReason::Timeout
                    } else {
                        CheckReason::Error
                    });
                } else {
                    details.reason = self.instrument.link_reason;
                }
                self.progress(details)?;
            }
            _ => self.fail_probe(task, Failure::Error, effects)?,
        }
        Ok(())
    }
}
