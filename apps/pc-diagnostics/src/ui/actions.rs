use super::*;
use crate::checks::disk::{DiskError, DiskResult};
use crate::{
    CheckDetails, CheckStatus, CollectionMode, Event, Group, InterruptReason, Order, Outcome,
    RunState, StopReason, Uuid,
    report::{CheckpointStatus, CheckpointTrigger, SaveError, fields::check_device},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Picker {
    Compare,
    Open,
    Folder,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Compare,
    ChooseOther,
    Swap,
    ConfirmComparison,
    CompareTab(CompareTab),
    CompareDetail(usize),
    RepeatProfile,
    Charts,
    Disk(DiskAction),
    Chart(ChartAction),
    Keyboard(KeyboardAction),
    Manual(ManualAction),
    Control(Control),
    Full,
    Open,
    Recover,
    Restore(usize),
    ReadLatest(usize),
    RetryAccess,
    All,
    Check(CheckId),
    Skip,
    Repeat,
    Finish,
    Refresh,
    Stop,
    Tab(Tab),
    Detail(Detail),
    FirstPage,
    PreviousPage,
    NextPage,
    LastPage,
    Folder,
    Browse,
    Settings,
    Stage(Stage),
    Barcode(bool),
    Note,
    CheckNote,
    Apply,
    Back,
    Save,
    Send,
    Delivery(SendAction),
    Cleanup,
    Close,
    Suspend,
    Discard,
    New,
    Edit,
}

pub enum UiEvent {
    Compared(Uuid, Result<Box<ComparisonView>, String>),
    DiskList(Uuid, Result<DiskList, DiskError>),
    DiskFinished(Uuid, Result<DiskResult, DiskError>),
    DiskClosed(Uuid),
    LoadChecked(Uuid, Result<CheckedLoad, crate::load::Refusal>),
    /// Оба перечисления GPU, PnP и DXGI, завершились успешно.
    Readings(ChartFrame),
    /// Часть источников доступна, отсутствие GPU пока не подтверждено.
    PartialReadings(ChartFrame),
    Active,
    Pointer(PointerEvent),
    Key(crate::checks::keyboard::KeyEvent),
    PollProbe,
    Inactive,
    Start,
    Action(Action),
    Tick(Timestamp),
    Access(Access),
    Chosen(Picker, Option<PathBuf>),
    Suggested(Option<PathBuf>),
    Opened(Result<Opened, String>),
    Recovered(PathBuf, Result<Vec<Recovery>, SaveError>),
    Saved(Result<SavedRevision, SaveError>),
    Workshops(Uuid, Option<Vec<crate::delivery::Workshop>>),
    Inspected(
        Uuid,
        Result<crate::delivery::Recipient, crate::delivery::DeliveryError>,
    ),
    Exchanged(
        Uuid,
        Box<Result<(crate::delivery::Receipt, bool), crate::delivery::DeliveryError>>,
    ),
    QueueDone(
        Uuid,
        Box<Result<crate::delivery::PendingSend, crate::delivery::QueueError>>,
        Result<Option<Uuid>, crate::delivery::QueueError>,
    ),
    Checkpoint(Result<CheckpointStatus, SaveError>),
    Cleaned(Result<(), SaveError>),
    Released(Result<(), SaveError>),
    Error(String),
}

pub enum Effect {
    Compare(Box<CompareJob>),
    ListDisks(Uuid, Vec<PathBuf>),
    ReadDisk(Box<DiskJob>),
    CheckLoad(Box<LoadPlan>),
    Launch(Box<crate::load::ApprovedRun>),
    RequestAccess,
    StartInventory,
    FindWorkshop,
    Network(Box<NetworkJob>),
    SuggestFolder,
    Choose(Picker),
    File(FileOp),
    StopRun,
    Exit,
}

/// Один проход меняет только модель окна. Запросы к ОС выполняются после него.
pub fn reduce(view: &mut ViewState, event: UiEvent) -> Vec<Effect> {
    let mut effects = vec![];
    if let Err(message) = view.event(event, &mut effects) {
        view.error = Some(message);
        view.close_after_save = false;
    }
    view.sync_disk();
    view.sync_instrument();
    view.sync_manual();
    view.milestones(&mut effects);
    view.check_queue_page(&mut effects);
    if effects.iter().any(|e| matches!(e, Effect::FindWorkshop)) {
        view.delivery.search = Some(Uuid::new_v4());
    }
    if view.close_after_save && !view.saving() && view.current_saved() {
        view.close_after_save = false;
        effects.push(Effect::Exit);
    }
    effects
}

impl ViewState {
    fn event(&mut self, event: UiEvent, effects: &mut Vec<Effect>) -> Result<(), String> {
        if matches!(event, UiEvent::Action(_)) {
            self.sync_guard()?;
        }
        match event {
            UiEvent::Workshops(token, rows) => self.workshops(token, rows),
            UiEvent::Inspected(token, result) => self.inspected(token, result),
            UiEvent::Exchanged(token, result) => self.exchanged(token, *result)?,
            UiEvent::QueueDone(token, result, reference) => {
                self.queue_done(token, *result, reference, effects)
            }
            UiEvent::Compared(token, reply) => self.compared(token, reply)?,
            UiEvent::DiskList(token, reply) => self.disk_list(token, reply)?,
            UiEvent::DiskFinished(token, reply) => self.disk_finished(token, reply, effects)?,
            UiEvent::DiskClosed(token) => self.disk_closed(token),
            UiEvent::LoadChecked(token, result) => match self.checked_load(token, result) {
                Ok(Some(run)) => {
                    effects.push(Effect::Launch(Box::new(run)));
                    self.checkpoint(CheckpointTrigger::PhaseChanged, effects);
                }
                Ok(None) => (),
                Err(reason) => self.refuse_load(reason),
            },
            UiEvent::Readings(frame) => self.chart_update(frame, true),
            UiEvent::PartialReadings(frame) => self.chart_update(frame, false),
            UiEvent::Active => self.active = true,
            UiEvent::Pointer(e) => self.pointer_input(e),
            UiEvent::Key(input) => self.key_input(input, effects)?,
            UiEvent::Inactive => {
                self.active = false;
                self.instrument.stop_stream()
            }
            UiEvent::PollProbe => self.poll_probe(effects)?,
            UiEvent::Start if !self.started => {
                self.started = true;
                match self.mode.clone() {
                    LaunchMode::Inspect => self.request(effects),
                    LaunchMode::View(Some(path)) => self.read(path, effects),
                    LaunchMode::View(None) => self.open(effects),
                }
            }
            UiEvent::Action(action) => self.action(action, effects)?,
            UiEvent::Access(access) if self.access == Access::Requesting => self.access = access,
            UiEvent::Tick(now) => {
                self.now = now;
                if self.running() {
                    self.apply(Event::Tick(now))?;
                    self.chart_tick(effects)?;
                    self.expire_probe(effects)?;
                    if let Some(i) = self.active_check
                        && self
                            .report()
                            .is_some_and(|r| !r.checks[i].status.unfinished())
                    {
                        self.check_finished(i, effects);
                    }
                    self.checkpoint(CheckpointTrigger::Tick, effects);
                }
            }
            UiEvent::Chosen(picker, path) if self.picker == Some(picker) => {
                self.picker = None;
                if let Some(path) = path {
                    match (picker, self.panel) {
                        (Picker::Compare, Some(Panel::Compare)) => {
                            self.compare_path(path, effects);
                        }
                        (Picker::Open, Some(Panel::Open)) => {
                            // Пока диалог открыт, с нижней панели можно начать
                            // запись. Её ошибку нельзя скрывать новым отчётом.
                            if self.reading || self.saving() || self.error.is_some() {
                                self.input = path.to_string_lossy().into();
                            } else {
                                self.read(path, effects);
                            }
                        }
                        (
                            Picker::Folder,
                            Some(Panel::Folder | Panel::SendFolder | Panel::Recover),
                        ) => {
                            self.input = path.to_string_lossy().into();
                        }
                        _ => (),
                    }
                }
            }
            UiEvent::Suggested(path) => {
                if matches!(self.panel, Some(Panel::Folder | Panel::SendFolder))
                    && self.input.is_empty()
                    && let Some(suggested) = &path
                {
                    self.input = suggested.to_string_lossy().into();
                }
                self.suggestion = path;
            }
            UiEvent::Opened(result) => {
                self.reading = false;
                if self.live.is_none() {
                    self.panel = None;
                    self.install(result?);
                    self.recovery.clear();
                    self.recovered_id = None;
                }
            }
            UiEvent::Recovered(dir, result) => {
                self.reading = false;
                let rows = result.map_err(|e| e.to_string())?;
                if rows.is_empty() {
                    return Err("В этой папке нет отчётов и рабочих копий.".into());
                }
                self.recovery = rows;
                self.recovery_folder = Some(dir);
                self.go(Page::Recovery);
            }
            // Обрыв канала снимает ожидание всех работ. Поздний ответ
            // на прежнюю запись не должен отменять отказ или менять счётчик.
            UiEvent::Saved(_) | UiEvent::Checkpoint(_) | UiEvent::Cleaned(_) if !self.saving() => {}
            UiEvent::Saved(result) => {
                let Some((key, dispatch)) = self.files.exports.pop_front() else {
                    return Ok(());
                };
                let expected = self
                    .report()
                    .is_some_and(|r| r.report_id == key.report_id)
                    .then_some(key);
                if let Err(message) = self.files.confirm_export(result, expected, self.now.utc) {
                    self.write_failed();
                    return Err(message);
                }
                self.notice = None;
                self.exported(dispatch, effects);
            }
            UiEvent::Checkpoint(result) => {
                if let Err(e) = self.files.confirmed(result) {
                    self.write_failed();
                    self.checkpoint(CheckpointTrigger::Change, effects);
                    return Err(format!("Рабочая копия не обновлена. {e}"));
                }
            }
            UiEvent::Cleaned(result) => {
                self.files.pending -= 1;
                result.map_err(|e| e.to_string())?;
                self.files.cleaned = true;
                self.files.point_ms = None;
                self.notice = Some("Рабочая копия удалена. Файлы отчётов сохранены.".into());
            }
            UiEvent::Released(result) => result.map_err(|e| e.to_string())?,
            UiEvent::Error(message) => return Err(message),
            _ => (),
        }
        Ok(())
    }

    fn install(&mut self, opened: Opened) {
        self.comparison = Default::default();
        self.files = Default::default();
        self.delivery = Default::default();
        self.files.saved = opened.file.clone();
        self.charts = Default::default();
        self.opened = Some(opened);
        self.error = None;
        self.notice = None;
        self.go(Page::Summary(super::Tab::Overview));
    }

    pub(super) fn request(&mut self, effects: &mut Vec<Effect>) {
        self.access = Access::Requesting;
        effects.push(Effect::RequestAccess);
    }

    pub(super) fn choose(&mut self, picker: Picker, effects: &mut Vec<Effect>) {
        if self.picker.is_none() {
            self.picker = Some(picker);
            effects.push(Effect::Choose(picker));
        }
    }

    fn open(&mut self, effects: &mut Vec<Effect>) {
        self.panel = Some(Panel::Open);
        self.input.clear();
        self.choose(Picker::Open, effects);
    }

    fn read(&mut self, path: PathBuf, effects: &mut Vec<Effect>) {
        self.reading = true;
        self.panel = None;
        effects.push(Effect::File(FileOp::Read(path)));
    }

    pub(super) fn apply(&mut self, event: Event) -> Result<(), String> {
        let session = self.live.as_mut().ok_or("Нет открытого осмотра")?;
        let binding = matches!(
            event,
            Event::SetOrder(_) | Event::SetStage(_) | Event::SetDestination(_)
        );
        let previous = binding.then(|| {
            (
                session.view().order.clone(),
                session.view().stage,
                session.destination(),
            )
        });
        session.apply(event).map_err(|e| e.to_string())?;
        if previous.is_some_and(|(order, stage, dest)| {
            order != session.view().order
                || stage != session.view().stage
                || dest != session.destination()
        }) {
            self.delivery.rebind();
        }
        Ok(())
    }

    fn begin_tool(&mut self, id: CheckId, effects: &mut Vec<Effect>) -> Result<(), String> {
        if id == CheckId::StorageRead && self.disk.unconfirmed.is_some() {
            return Err(DiskError::Unconfirmed.to_string());
        }
        if matches!(
            id,
            CheckId::CpuCompute | CheckId::GpuCompute | CheckId::MemoryPattern
        ) {
            self.chart_open();
            return self.chart_action(ChartAction::Profile, effects);
        }
        self.start_check(id)?;
        if id == CheckId::StorageRead {
            self.disk_action(DiskAction::Refresh, effects)?;
        }
        Ok(())
    }

    pub(super) fn start_check(&mut self, id: CheckId) -> Result<(), String> {
        let session = self.live.get_or_insert_with(|| {
            Session::start(Uuid::new_v4(), self.now, CollectionMode::Selected)
        });
        let report = session.view();
        let device = match self.page {
            _ if id == CheckId::StorageRead => None,
            Page::Detail(Detail::Device(i)) => report
                .devices
                .get(i)
                .filter(|d| check_device(id, &d.kind))
                .map(|d| d.id.clone()),
            Page::Detail(Detail::Check(i)) | Page::Result(i) => report
                .checks
                .get(i)
                .filter(|c| c.id == id)
                .and_then(|c| c.device.clone()),
            _ => None,
        };
        if let Some(device) = &device
            && !report
                .devices
                .iter()
                .any(|d| d.id == *device && d.present != Some(false))
        {
            return Err("Устройство отключено. Выберите доступное устройство.".into());
        }
        let details = if id == CheckId::KeyboardKeys {
            self.keys = Default::default();
            self.keys.result().details()
        } else if crate::checks::manual::supported(id) {
            let location = device
                .as_ref()
                .and_then(|target| report.devices.iter().find(|d| d.id == *target))
                .and_then(ports::location);
            CheckDetails {
                location,
                ..Default::default()
            }
        } else {
            CheckDetails::default()
        };
        session
            .apply(Event::RecordCheck {
                id,
                method: checks::method(id),
                device,
                outcome: Outcome {
                    status: CheckStatus::Running,
                    details,
                    note: String::new(),
                },
            })
            .map_err(|e| e.to_string())?;
        // Сеанс только дополняет список. Последней может оказаться фоновая проверка.
        self.active_check = Some(session.view().checks.len() - 1);
        self.go(Page::Test(id));
        self.open_tool(id);
        Ok(())
    }

    fn update_check(
        &mut self,
        status: CheckStatus,
        effects: &mut Vec<Effect>,
    ) -> Result<(), String> {
        let Some(index) = self.active_check else {
            return Ok(());
        };
        let check = &self.report().unwrap().checks[index];
        let event = Event::UpdateCheck {
            id: check.id,
            device: check.device.clone(),
            attempt: check.attempt,
            outcome: Outcome {
                status,
                details: check.details.clone(),
                note: if self.panel == Some(Panel::CheckNote) {
                    self.input.clone()
                } else {
                    check.note.clone()
                },
            },
        };
        self.apply(event)?;
        if status != CheckStatus::Running {
            self.check_finished(index, effects);
        }
        Ok(())
    }

    pub(super) fn check_finished(&mut self, index: usize, effects: &mut Vec<Effect>) {
        self.audio_pair = self.instrument.pair.map(|other| (index, other));
        self.active_check = None;
        self.page = Page::Result(index);
        self.page_number = 0;
        if self.panel == Some(Panel::CheckNote) {
            self.panel = Some(Panel::Note);
            self.input = format!("{}\r\n{}", self.report().unwrap().note, self.input);
            self.notice = Some("Проверка уже окончена. Замечание можно добавить к осмотру.".into());
        }
        self.checkpoint(CheckpointTrigger::CheckFinished, effects);
    }

    fn stop(&mut self, effects: &mut Vec<Effect>) -> Result<(), String> {
        if self.running() && self.report().unwrap().run.state == RunState::Running {
            effects.push(Effect::StopRun);
            if let Some(signals) = &self.charts.signals {
                signals.send(crate::load::GuardEvent::Manual);
                self.sync_guard()?;
                if self.report().unwrap().run.state == RunState::Running {
                    return Err("Ждём подтверждения остановки.".into());
                }
            } else {
                self.apply(Event::RunStopped(StopReason::Manual))?;
            }
        }
        Ok(())
    }

    fn finish(&mut self, effects: &mut Vec<Effect>) -> Result<(), String> {
        self.stop(effects)?;
        self.apply(Event::Complete)?;
        self.delivery.search = None;
        self.active_check = None;
        self.go(Page::Summary(super::Tab::Overview));
        self.panel = Some(Panel::Finished);
        Ok(())
    }

    pub(super) fn folder(&mut self, effects: &mut Vec<Effect>) {
        if self.files.folder.is_none()
            && self.suggestion.is_none()
            && self
                .live
                .as_ref()
                .is_some_and(|s| s.view().collection.mode == CollectionMode::Selected)
        {
            effects.push(Effect::SuggestFolder);
        }
        self.panel = Some(Panel::Folder);
        self.input = self
            .files
            .folder
            .as_ref()
            .or(self.suggestion.as_ref())
            .map(|p| p.to_string_lossy().into())
            .unwrap_or_default();
    }

    fn back(&mut self) {
        if self.back_from_send() {
            return;
        }
        if self.panel.take().is_some() {
            self.close_after_save = false;
            return;
        }
        match self.page {
            Page::Comparison => self.back_from_comparison(),
            Page::Detail(_) => (self.page, self.page_number) = self.previous,
            Page::Test(_) => (),
            _ if self.report().is_some() => self.go(Page::Summary(super::Tab::Overview)),
            _ => self.go(Page::Start),
        }
    }

    fn action(&mut self, action: Action, effects: &mut Vec<Effect>) -> Result<(), String> {
        use Action::*;
        if !matches!(action, Chart(_)) {
            self.charts.review = None;
        }
        if self.reading && !matches!(action, Close | Back | Stop | Discard) {
            return Ok(());
        }
        let inspect = self.mode == LaunchMode::Inspect && self.opened.is_none() && !self.reading;
        let idle = !self.reading && !self.saving();
        let available = inspect
            && (self.live.is_none() || self.running())
            && !matches!(self.page, Page::Test(_));
        if !matches!(
            action,
            Close | Stop | FirstPage | PreviousPage | NextPage | LastPage
        ) {
            self.error = None;
            self.notice = None;
        }
        if matches!(action, Save | Send | Close | Finish | RetryAccess) {
            self.keys.handle(crate::checks::keyboard::KeyEvent::Blur);
        }
        if matches!(action, FirstPage | PreviousPage | NextPage | LastPage) {
            self.follow_key = false;
        }
        if matches!(action, Close | Finish | Stop) {
            self.disk.cancel();
        }
        if action == Stop && self.disk.reading() {
            return Ok(());
        }
        if self.disk.reading() && matches!(action, Finish | Skip | Suspend) {
            return Err("Дождитесь остановки чтения.".into());
        }
        if matches!(
            action,
            Check(_) | Repeat | New | Full | Refresh | RetryAccess
        ) {
            if self.stress_busy() {
                return Err(DiskError::Busy.to_string());
            }
            if self.disk.unconfirmed.is_some()
                && matches!(action, New | Full | Refresh | RetryAccess)
            {
                return Err(DiskError::Unconfirmed.to_string());
            }
            if self.disk.reading() {
                return Err("Дождитесь остановки чтения.".into());
            }
        }
        if action == Close {
            self.stop(effects)?;
        }
        if matches!(action, Save | Send | Finish | Close)
            && matches!(
                self.panel,
                Some(Panel::Settings | Panel::SendOrder | Panel::Note | Panel::CheckNote)
            )
        {
            self.commit_panel(effects)?;
        }
        if action == Save && self.panel == Some(Panel::Folder) {
            return self.commit_panel(effects);
        }
        match action {
            Compare | ChooseOther | CompareTab(_) | CompareDetail(_) | ConfirmComparison | Swap
            | RepeatProfile
                if self.report().is_some() && self.active_check.is_none() =>
            {
                if self.panel == Some(Panel::Settings) {
                    self.commit_panel(effects)?;
                }
                self.compare_action(action, effects);
            }
            Charts if available || self.report().is_some() && self.active_check.is_none() => {
                self.chart_open()
            }
            Chart(c) if self.page == Page::Charts && self.panel.is_none() => {
                self.chart_action(c, effects)?
            }
            Disk(c) => self.disk_action(c, effects)?,
            Keyboard(c) if self.running() => self.keyboard_action(c, effects)?,
            Manual(c) if self.panel.is_none() && self.running() => {
                self.manual_action(c, effects)?
            }
            Control(c) if self.panel.is_none() && self.running() => self.control(c, effects)?,
            RetryAccess if inspect && self.access.can_retry() => self.request(effects),
            Open if self.live.is_none() && idle => self.open(effects),
            Recover if self.live.is_none() && idle => {
                self.panel = Some(Panel::Recover);
                self.input.clear();
            }
            Restore(i) if self.page == Page::Recovery && idle => {
                if let Some(row) = self.recovery.get(i)
                    && let Some(point) = &row.working
                {
                    self.recovered_id = Some(row.report_id);
                    self.install(Opened {
                        report: point.report.clone(),
                        file: None,
                    });
                    self.recovery.clear();
                }
            }
            ReadLatest(i) if self.page == Page::Recovery && idle => {
                if let Some(file) = self.recovery.get(i).and_then(|row| row.latest.as_ref()) {
                    self.read(file.path.clone(), effects);
                }
            }
            Full if available
                && self
                    .report()
                    .is_none_or(|r| r.collection.mode == CollectionMode::Selected) =>
            {
                if self.live.is_some() {
                    self.apply(Event::BeginFullInspection)?;
                } else {
                    self.live = Some(Session::start(
                        Uuid::new_v4(),
                        self.now,
                        CollectionMode::Full,
                    ));
                }
                self.go(Page::Summary(super::Tab::Overview));
                effects.extend([
                    Effect::StartInventory,
                    Effect::FindWorkshop,
                    Effect::SuggestFolder,
                ]);
            }
            Check(id) if available => self.begin_tool(id, effects)?,
            Repeat if available => {
                if let Page::Result(index) = self.page
                    && let Some(row) = self.report().and_then(|r| r.checks.get(index))
                {
                    self.begin_tool(row.id, effects)?;
                }
            }
            Skip if matches!(self.page, Page::Test(_)) => {
                self.skip_pair()?;
                self.update_check(CheckStatus::Skipped, effects)?
            }
            All if available => self.go(Page::All),
            Refresh
                if self.running()
                    && self.report().unwrap().collection.mode == CollectionMode::Full =>
            {
                for group in Group::ALL {
                    self.apply(Event::Refresh(group))?;
                }
                self.checkpoint(CheckpointTrigger::Change, effects);
            }
            Tab(tab) if self.report().is_some() && !matches!(self.page, Page::Test(_)) => {
                self.go(Page::Summary(tab))
            }
            Detail(detail) if self.report().is_some() && self.active_check.is_none() => {
                self.previous = (self.page, self.page_number);
                self.go(Page::Detail(detail));
            }
            FirstPage => self.page_number = 0,
            PreviousPage => self.page_number = self.page_number.saturating_sub(1),
            NextPage => self.page_number = self.page_number.saturating_add(1),
            LastPage => self.page_number = usize::MAX,
            Stop => self.stop(effects)?,
            Settings if self.running() => {
                let report = self.report().unwrap();
                let (stage, barcode, input) = (
                    report.stage,
                    matches!(report.order, Some(Order::Barcode(_))),
                    match &report.order {
                        Some(Order::Barcode(s) | Order::Number(s)) => s.clone(),
                        None => String::new(),
                    },
                );
                self.stage = stage;
                self.barcode = barcode;
                self.input = input;
                self.panel = Some(Panel::Settings);
            }
            Stage(stage)
                if matches!(self.panel, Some(Panel::Settings | Panel::RepeatProfile))
                    || self.panel == Some(Panel::SendOrder) && self.running() =>
            {
                self.stage = stage
            }
            Barcode(barcode) if matches!(self.panel, Some(Panel::Settings | Panel::SendOrder)) => {
                self.barcode = barcode
            }
            Note if self.running() => {
                self.input = self.report().unwrap().note.clone();
                self.panel = Some(Panel::Note);
            }
            CheckNote if matches!(self.page, Page::Test(_)) => {
                if let Some(i) = self.active_check {
                    self.input = self.report().unwrap().checks[i].note.clone();
                }
                self.panel = Some(Panel::CheckNote);
            }
            Folder if self.report().is_some() => self.folder(effects),
            Browse => match self.panel {
                Some(Panel::Open) => self.choose(Picker::Open, effects),
                Some(Panel::Compare) => self.choose(Picker::Compare, effects),
                Some(Panel::Folder | Panel::SendFolder | Panel::Recover) => {
                    self.choose(Picker::Folder, effects)
                }
                _ => (),
            },
            Apply => self.commit_panel(effects)?,
            Back => self.back(),
            Save if self.report().is_some() => {
                if self.files.folder.is_some() {
                    self.save(effects)
                } else {
                    self.folder(effects)
                }
            }
            Send if self.report().is_some() => self.open_send(effects),
            Delivery(a) if self.report().is_some() => self.send_action(a, effects)?,

            Finish if self.running() && self.report().unwrap().run.state == RunState::Running => {
                self.panel = Some(Panel::EndRun)
            }
            Finish if self.running() => self.finish(effects)?,
            Close => {
                if self.running()
                    || self.saving()
                    || self.report().is_some() && !self.current_saved()
                {
                    self.panel = Some(Panel::Close);
                } else {
                    effects.push(Effect::Exit);
                }
            }
            Suspend if self.panel == Some(Panel::Close) => {
                self.close_after_save = true;
                if self.files.folder.is_none() {
                    self.folder(effects);
                } else {
                    self.interrupt_and_save(effects)?;
                }
            }
            Discard if matches!(self.panel, Some(Panel::Close | Panel::Finished)) => {
                effects.push(Effect::Exit)
            }
            Cleanup if self.can_cleanup() => self.panel = Some(Panel::Cleanup),
            New if idle && !self.running() && (self.report().is_none() || self.current_saved()) => {
                let access = self.access;
                *self = Self::new(self.mode.clone(), self.now);
                self.started = true;
                self.access = access;
                effects.push(Effect::File(FileOp::Release));
            }
            _ => (),
        }
        Ok(())
    }

    fn interrupt_and_save(&mut self, effects: &mut Vec<Effect>) -> Result<(), String> {
        if self.running() {
            self.apply(Event::Interrupt(InterruptReason::Manual))?;
            self.active_check = None;
        }
        self.go(Page::Summary(super::Tab::Overview));
        self.panel = Some(Panel::Close);
        self.save(effects);
        Ok(())
    }

    pub(super) fn can_cleanup(&self) -> bool {
        !self.running()
            && !self.saving()
            && self.current_saved()
            && !self.files.cleaned
            && (self.recovered_id.is_some() || self.files.point_ms.is_some())
    }

    fn commit_panel(&mut self, effects: &mut Vec<Effect>) -> Result<(), String> {
        match self.panel {
            Some(Panel::RepeatProfile) => self.begin_repeat(effects)?,
            Some(Panel::Compare) => {
                let path = PathBuf::from(&self.input);
                if !path.is_absolute() {
                    return Err("Выберите файл или введите полный путь.".into());
                }
                self.compare_path(path, effects);
            }
            Some(Panel::Location) => {
                self.add_position()?;
                self.checkpoint(CheckpointTrigger::Change, effects);
            }
            Some(Panel::Peer) => self.probe_peer()?,
            Some(Panel::EndRun) => self.finish(effects)?,
            Some(Panel::Address | Panel::SendOrder) => self.apply_send_input(effects)?,
            Some(Panel::Folder | Panel::SendFolder | Panel::Recover | Panel::Open) => {
                let path = PathBuf::from(&self.input);
                if !path.is_absolute() {
                    return Err("Выберите путь или введите его полностью.".into());
                }
                if self.saving() || self.reading {
                    return Err("Дождитесь окончания операции с файлом.".into());
                }
                match self.panel {
                    Some(Panel::Open) => self.read(path, effects),
                    Some(Panel::Recover) => {
                        self.reading = true;
                        effects.push(Effect::File(FileOp::Recover(path)));
                    }
                    _ => {
                        // Ту же нормализацию применяет Store. На Windows она
                        // сворачивает .. без обращения к носителю.
                        let path = std::path::absolute(path)
                            .map_err(|_| "Не удалось определить путь к папке.")?;
                        if self.files.folder.as_ref() != Some(&path) {
                            if self.disk.unconfirmed.is_some() {
                                return Err(DiskError::Unconfirmed.to_string());
                            }
                            if self.disk.reading() {
                                return Err("Дождитесь остановки чтения перед сменой папки.".into());
                            }
                            self.disk.invalidate();
                        }
                        self.files.select(&path);
                        if self.panel == Some(Panel::SendFolder) {
                            return self.send_folder_chosen(effects);
                        }
                        self.panel = None;
                        if self.close_after_save {
                            self.interrupt_and_save(effects)?;
                        } else {
                            self.save(effects);
                        }
                    }
                }
            }
            Some(Panel::Settings) => {
                let order = (!self.input.is_empty()).then(|| {
                    if self.barcode {
                        Order::Barcode(self.input.clone())
                    } else {
                        Order::Number(self.input.clone())
                    }
                });
                self.apply(Event::SetOrder(order))?;
                self.apply(Event::SetStage(self.stage))?;
                self.panel = None;
                self.checkpoint(CheckpointTrigger::Change, effects);
            }
            Some(Panel::Note) => {
                self.apply(Event::SetNote(self.input.clone()))?;
                self.panel = None;
                self.checkpoint(CheckpointTrigger::Change, effects);
            }
            Some(Panel::CheckNote) => {
                self.update_check(CheckStatus::Running, effects)?;
                self.panel = None;
                self.checkpoint(CheckpointTrigger::Change, effects);
            }
            Some(Panel::Cleanup) if self.can_cleanup() => {
                let (id, folder) = if let Some(id) = self.recovered_id {
                    (id, self.recovery_folder.clone())
                } else {
                    (self.report().unwrap().report_id, self.files.folder.clone())
                };
                if let Some(folder) = folder {
                    self.files.pending += 1;
                    effects.push(Effect::File(FileOp::Cleanup(
                        folder,
                        id,
                        self.saved().unwrap().clone(),
                    )));
                    self.panel = None;
                }
            }
            _ => (),
        }
        Ok(())
    }
}
