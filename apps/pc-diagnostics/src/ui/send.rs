//! Форма передачи работает поверх любой проверки. При подтверждении
//! окно фиксирует редакцию и адресата. Обе записи выполняются в Files.
mod draw;
mod network;
use super::*;
use crate::{
    Baseline, CollectionMode, Event, Milestone, Order, Uuid,
    delivery::{Destination, PendingSend, QueueError, SendRequest, Workshop, prepare},
    report::CheckpointTrigger,
};
pub(super) use draw::draw;
pub use network::{NetworkAction, NetworkJob};
use network::{Progress, Trust};
use std::net::SocketAddr;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SendAction {
    Workshops,
    Discover,
    Choose(SocketAddr),
    Address,
    Order,
    Folder,
    Preview,
    Verify,
    CheckAgain,
    Confirm,
    RefreshStatus,
    Contents,
    Now,
    Auto(Milestone),
    CancelAuto,
    Queue,
    Retry,
    Previous,
    Next,
}

pub(super) enum Dispatch {
    Save,
    WithoutTarget,
    To(Destination, Stage, Option<Uuid>),
}

fn same(a: &Destination, b: &Destination) -> bool {
    a.workshop.address == b.workshop.address && a.target_order == b.target_order
}

impl Dispatch {
    pub(super) fn same_recipient(&self, desired: &Destination) -> bool {
        matches!(self, Self::To(target,..) if same(target,desired))
    }
}

#[derive(Clone)]
enum Operation {
    Prepare(Destination, Stage),
    Inspect,
    Verify(PendingSend),
}

#[derive(Clone)]
pub struct QueueJob {
    token: Uuid,
    permit: Option<Uuid>,
    entry: Option<u64>,
    snapshot: SavedRevision,
    operation: Operation,
}

impl QueueJob {
    pub(super) fn execute(self) -> UiEvent {
        let result = match self.operation {
            Operation::Prepare(target, _) => prepare(self.snapshot, target),
            Operation::Inspect => PendingSend::open(self.snapshot),
            Operation::Verify(item) => item.read_verified().map(|_| item),
        };
        let reference = match &result {
            Ok(item) => item.reference(),
            Err(_) => Ok(None),
        };
        UiEvent::QueueDone(self.token, Box::new(result), reference)
    }
}

enum Status {
    Only(SavedRevision),
    Waiting(PendingSend),
    Failed(QueueJob, QueueError),
}

impl Status {
    fn file(&self) -> &SavedRevision {
        match self {
            Self::Only(file) => file,
            Self::Waiting(item) => &item.snapshot,
            Self::Failed(job, _) => &job.snapshot,
        }
    }

    fn destination(&self) -> Option<(&Destination, Stage)> {
        match self {
            Self::Waiting(item) => Some((&item.target, item.stage)),
            Self::Failed(job, _) => match &job.operation {
                Operation::Prepare(target, stage) => Some((target, *stage)),
                Operation::Verify(item) => Some((&item.target, item.stage)),
                Operation::Inspect => None,
            },
            Self::Only(_) => None,
        }
    }
}

// Идентификатор относится к одной записи списка. Ввод-вывод может
// завершиться после перехода на другую страницу или новой отправки.
struct Entry {
    id: u64,
    status: Status,
    progress: Progress,
}

#[derive(Default)]
pub(super) struct SendState {
    trust: Trust,
    pub search: Option<Uuid>,
    results: Option<Result<Vec<Workshop>, ()>>,
    selected: Option<Workshop>,
    proposal: Option<Option<Order>>,
    page: usize,
    after_folder: Option<SendAction>,
    pub jobs: Vec<QueueJob>,
    history: Vec<Entry>,
    latest: u64,
    deferred_check: Option<u64>,
}

impl SendState {
    pub(super) fn rebind(&mut self) {
        self.trust.rebind()
    }
    pub(super) fn at_event(&self, snapshot: &Report, request: Option<SendRequest>) -> Dispatch {
        let (Some(request), Some(order)) = (request, &snapshot.order) else {
            return Dispatch::Save;
        };
        let workshop = self
            .selected
            .as_ref()
            .filter(|w| w.address == request.address)
            .cloned()
            .unwrap_or(Workshop {
                address: request.address,
                name: String::new(),
            });
        Dispatch::To(
            Destination {
                workshop,
                target_order: order.clone(),
            },
            snapshot.stage,
            self.trust.automatic,
        )
    }

    fn workshops(&self) -> &[Workshop] {
        self.results
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    fn remember(&mut self, status: Status, browsing: bool) {
        let existing = self.history.iter().position(|row| {
            row.status.file() == status.file()
                && match (row.status.destination(), status.destination()) {
                    (Some((before, _)), Some((after, _))) => same(before, after),
                    _ => true,
                }
        });
        // Простое сохранение не отменяет состоявшуюся постановку.
        if status.destination().is_none()
            && existing.is_some_and(|i| self.history[i].status.destination().is_some())
        {
            return;
        }
        self.latest += 1;
        let entry = Entry {
            id: self.latest,
            status,
            progress: Progress::default(),
        };
        if let Some(index) = existing {
            if browsing {
                self.history[index] = entry;
                return;
            }
            self.history.remove(index);
        }
        let index = if browsing { self.history.len() } else { 0 };
        self.history.insert(index, entry);
    }

    fn entry(&self) -> Option<&Entry> {
        self.history
            .get(self.page.min(self.history.len().saturating_sub(1)))
    }

    fn busy(&self, entry: &Entry) -> bool {
        entry.progress.busy() || self.jobs.iter().any(|job| job.entry == Some(entry.id))
    }

    fn request_check(&mut self) {
        self.deferred_check = self.entry().map(|row| row.id);
    }

    // Не скрываем ошибку раннего снимка после успеха следующего.
    fn primary_index(&self) -> usize {
        self.history
            .iter()
            .enumerate()
            .max_by_key(|(_, row)| (matches!(row.status, Status::Failed(..)), row.id))
            .map(|(index, _)| index)
            .unwrap_or_default()
    }

    fn primary(&self) -> Option<&Entry> {
        self.history.get(self.primary_index())
    }

    pub(super) fn selected(&self) -> Option<&Workshop> {
        self.selected.as_ref()
    }

    pub(super) fn current(&self, file: Option<&SavedRevision>) -> bool {
        self.primary()
            .is_some_and(|row| Some(row.status.file()) == file)
    }

    pub(super) fn status(&self) -> Option<(String, scene::Color)> {
        self.message(self.primary())
    }

    fn message(&self, entry: Option<&Entry>) -> Option<(String, scene::Color)> {
        use scene::*;
        if entry.is_some_and(|row| self.deferred_check == Some(row.id)) {
            return Some((
                "Проверим файл после завершения текущих операций.".into(),
                MUTED,
            ));
        }
        // Постановка другой редакции не устраняет прежнюю ошибку.
        let failed = entry.filter(|row| matches!(row.status, Status::Failed(..)));
        if entry.is_some_and(|row| self.jobs.iter().any(|job| job.entry == Some(row.id)))
            || self.jobs.iter().any(|job| {
                job.entry.is_none() && failed.is_none_or(|row| row.status.file() == &job.snapshot)
            })
        {
            return Some(("Проверяем файл и очередь…".into(), MUTED));
        }
        Some(match &entry?.status {
            Status::Only(file) => (
                format!(
                    "Файл сохранён · ред. {}. Выберите мастерскую и заказ позже.",
                    file.key.revision
                ),
                SOFT,
            ),
            Status::Waiting(item) => entry?.progress.message(item).unwrap_or_else(|| {
                (
                    format!(
                        "{} · ред. {} · Приём пока недоступен · файл сохранён",
                        item.label(),
                        item.snapshot.key.revision
                    ),
                    AQUA,
                )
            }),
            Status::Failed(job, err) => {
                let label = match (&job.operation, err) {
                    (_, QueueError::OrderConflict | QueueError::DestinationConflict) => {
                        "Сверьте привязку"
                    }
                    (
                        _,
                        QueueError::ChangedFile
                        | QueueError::MissingFile
                        | QueueError::Uncertain
                        | QueueError::InvalidRecord,
                    ) => "Повтор остановлен",
                    (Operation::Prepare(..), _) => "Файл сохранён · очереди нет",
                    _ => "Очередь не подтверждена",
                };
                (format!("{label} · {err}"), RED)
            }
        })
    }
}

impl ViewState {
    pub(super) fn preparing(&self, key: Baseline, desired: &Destination) -> bool {
        self.delivery.history.iter().any(|row| {
            row.status.file().key == key
                && row.status.destination().is_some_and(|(target, _)| same(target, desired))
                && (row.progress.busy() || row.progress.confirmed.is_some())
        }) || self.files
            .exports
            .iter()
            .any(|(k, request)| *k == key && request.same_recipient(desired))
            || self.delivery.jobs.iter().any(|job| {
                job.snapshot.key == key
                    && matches!(&job.operation, Operation::Prepare(target, _) if same(target, desired))
            })
    }

    fn retry_busy(&self, row: &Entry) -> bool {
        !self.files.manual_slot_available()
            || self.delivery.deferred_check == Some(row.id)
            || self.delivery.busy(row)
            || row
                .status
                .destination()
                .is_some_and(|(target, _)| self.preparing(row.status.file().key, target))
    }

    pub fn discovery_token(&self) -> Option<Uuid> {
        self.delivery.search
    }

    pub(super) fn workshops(&mut self, token: Uuid, rows: Option<Vec<Workshop>>) {
        if self.delivery.search != Some(token) {
            return;
        }
        self.delivery.search = None;
        self.delivery.results = Some(rows.ok_or(()));
        if self.panel == Some(Panel::Workshops) {
            self.delivery.page = 0;
        }
    }

    pub(super) fn open_send(&mut self, effects: &mut Vec<Effect>) {
        self.close_after_save = false;
        self.panel = Some(Panel::Send);
        if self
            .live
            .as_ref()
            .is_some_and(|s| s.view().collection.mode == CollectionMode::Selected)
            && self.delivery.search.is_none()
        {
            effects.push(Effect::FindWorkshop);
        }
    }

    fn order(&self) -> Option<&Order> {
        self.delivery
            .proposal
            .as_ref()
            .unwrap_or(&self.report()?.order)
            .as_ref()
    }

    fn target(&self) -> Option<Destination> {
        Some(Destination {
            workshop: self.delivery.selected.clone()?,
            target_order: self.order()?.clone(),
        })
    }

    fn conflict(&self) -> bool {
        self.report()
            .and_then(|r| r.order.as_ref())
            .zip(self.order())
            .is_some_and(|(a, b)| a != b)
    }

    fn select_workshop(
        &mut self,
        workshop: Workshop,
        effects: &mut Vec<Effect>,
    ) -> Result<(), String> {
        if self.running() {
            self.apply(Event::SetDestination(Some(workshop.address)))?;
        }
        if self.delivery.trust.permit(workshop.address).is_none() {
            self.delivery.trust.inspect(workshop.address, effects);
        }
        self.delivery.selected = Some(workshop);
        self.panel = Some(Panel::Send);
        Ok(())
    }

    pub(super) fn apply_send_input(&mut self, effects: &mut Vec<Effect>) -> Result<(), String> {
        if self.panel == Some(Panel::Address) {
            let address =
                Workshop::manual(&self.input).ok_or("Введите IPv4 и порт через двоеточие.")?;
            return self.select_workshop(address, effects);
        }
        let order = if self.input.is_empty() {
            None
        } else if self.barcode {
            let value = self
                .input
                .strip_suffix("\r\n")
                .or_else(|| self.input.strip_suffix(['\r', '\n']))
                .unwrap_or(&self.input);
            Some(Order::Barcode(value.into()))
        } else {
            Some(Order::Number(self.input.clone()))
        };
        if order
            .as_ref()
            .is_some_and(|o| !crate::delivery::intent::valid_order(o))
        {
            return Err(crate::SessionError::InvalidOrder.to_string());
        }
        if self.running() {
            self.apply(Event::SetOrder(order))?;
            self.apply(Event::SetStage(self.stage))?;
            self.checkpoint(CheckpointTrigger::Change, effects);
        } else {
            if self.order() != order.as_ref() {
                self.delivery.rebind();
            }
            self.delivery.proposal = Some(order);
        }
        self.panel = Some(Panel::Send);
        Ok(())
    }

    pub(super) fn back_from_send(&mut self) -> bool {
        if self.panel == Some(Panel::VerifyWorkshop) {
            self.panel = self.delivery.trust.from.take().or(Some(Panel::Send));
            return true;
        }
        self.panel = match self.panel {
            Some(Panel::Contents) => Some(Panel::SendPreview),
            Some(Panel::SendFolder) if self.delivery.after_folder.take().is_some() => {
                Some(Panel::SendPreview)
            }
            Some(
                Panel::Address
                | Panel::SendOrder
                | Panel::SendFolder
                | Panel::SendPreview
                | Panel::Queue
                | Panel::Workshops,
            ) => Some(Panel::Send),
            _ => return false,
        };
        self.delivery.page = 0;
        true
    }

    pub(super) fn send_folder_chosen(&mut self, effects: &mut Vec<Effect>) -> Result<(), String> {
        if let Some(action) = self.delivery.after_folder.take() {
            self.panel = Some(Panel::SendPreview);
            self.send_action(action, effects)
        } else {
            self.panel = Some(Panel::Send);
            Ok(())
        }
    }

    pub(super) fn send_action(
        &mut self,
        action: SendAction,
        effects: &mut Vec<Effect>,
    ) -> Result<(), String> {
        use SendAction::*;
        if !matches!(
            self.panel,
            Some(
                Panel::Send
                    | Panel::Workshops
                    | Panel::SendPreview
                    | Panel::Contents
                    | Panel::Queue
                    | Panel::VerifyWorkshop
            )
        ) {
            return Ok(());
        }
        match action {
            CheckAgain if self.panel == Some(Panel::VerifyWorkshop) => {
                self.verify_address(true, effects)?
            }
            Confirm if self.panel == Some(Panel::VerifyWorkshop) => self.confirm_address(),
            _ if self.panel == Some(Panel::VerifyWorkshop) => (),
            Verify
                if matches!(
                    self.panel,
                    Some(Panel::Queue | Panel::Send | Panel::SendPreview)
                ) =>
            {
                self.verify_address(false, effects)?
            }
            Workshops => {
                self.delivery.page = 0;
                self.panel = Some(Panel::Workshops);
            }
            Discover if self.delivery.search.is_none() => {
                self.delivery.page = 0;
                self.panel = Some(Panel::Workshops);
                effects.push(Effect::FindWorkshop);
            }
            Choose(address) if self.panel == Some(Panel::Workshops) => {
                if let Some(row) = self
                    .delivery
                    .workshops()
                    .iter()
                    .find(|r| r.address == address)
                    .cloned()
                {
                    self.select_workshop(row, effects)?;
                }
            }
            Address => {
                self.input = self
                    .delivery
                    .selected
                    .as_ref()
                    .map(|w| w.address.to_string())
                    .unwrap_or_default();
                self.panel = Some(Panel::Address);
            }
            Order => {
                self.stage = self.report().unwrap().stage;
                self.barcode = matches!(self.order(), Some(crate::Order::Barcode(_)));
                self.input = match self.order() {
                    Some(crate::Order::Number(s) | crate::Order::Barcode(s)) => s.clone(),
                    None => String::new(),
                };
                self.panel = Some(Panel::SendOrder);
            }
            Folder => {
                self.delivery.after_folder = None;
                self.folder(effects);
                self.panel = Some(Panel::SendFolder);
            }
            Preview => self.panel = Some(Panel::SendPreview),
            Contents => {
                self.delivery.page = 0;
                self.panel = Some(Panel::Contents);
            }
            Previous | Next => {
                let current = self.delivery.page;
                self.delivery.page = if action == Previous {
                    current.saturating_sub(1)
                } else {
                    current.saturating_add(1)
                };
                if self.panel == Some(Panel::Queue) {
                    self.delivery.page = self
                        .delivery
                        .page
                        .min(self.delivery.history.len().saturating_sub(1));
                    if self.delivery.page != current {
                        self.delivery.request_check();
                    }
                }
            }
            CancelAuto if self.running() => {
                self.apply(Event::SetConsent(None))?;
                self.delivery.trust.automatic = None;
            }
            Now | Auto(_) if self.panel == Some(Panel::SendPreview) => {
                if self.conflict() {
                    return Err("Сверьте заказ. Исходный отчёт не изменён.".into());
                }
                if let Auto(event) = action
                    && (self.target().is_none() || !self.can_arm(event))
                {
                    return Err("Для этого события автоотправка недоступна. Проверьте адресата и отложите снимок по кнопке.".into());
                }
                if self.files.folder.is_none() {
                    self.delivery.after_folder = Some(action);
                    self.folder(effects);
                    self.panel = Some(Panel::SendFolder);
                    return Ok(());
                }
                if let Auto(event) = action {
                    self.apply(Event::SetConsent(Some(event)))?;
                    self.delivery.trust.automatic = self
                        .target()
                        .and_then(|d| self.delivery.trust.permit(d.workshop.address));
                } else {
                    let dispatch = self
                        .target()
                        .map(|target| {
                            let permit = self.delivery.trust.permit(target.workshop.address);
                            Dispatch::To(target, self.report().unwrap().stage, permit)
                        })
                        .unwrap_or(Dispatch::WithoutTarget);
                    self.save_for(dispatch, effects);
                }
                self.panel = Some(Panel::Send);
            }
            Queue => {
                self.panel = Some(Panel::Queue);
                self.delivery.page = self.delivery.primary_index();
                if self.delivery.history.is_empty()
                    && self.delivery.jobs.is_empty()
                    && let Some(file) = self.saved().cloned()
                {
                    self.delivery.remember(Status::Only(file), true);
                }
                self.delivery.request_check();
            }
            RefreshStatus if self.panel == Some(Panel::Queue) => {
                if let Some(row) = self.delivery.entry()
                    && !self.delivery.busy(row)
                    && self.delivery.deferred_check != Some(row.id)
                    && let Some((target, _)) = row.status.destination()
                    && let Some(permit) = self.delivery.trust.permit(target.workshop.address)
                {
                    self.transfer(row.id, permit, true, effects);
                }
            }
            Retry if self.panel == Some(Panel::Queue) => {
                let Some(row) = self.delivery.entry() else {
                    return Ok(());
                };
                if self.retry_busy(row) || row.progress.has_receipt() {
                    return Ok(());
                }
                let operation = match &row.status {
                    Status::Failed(job, _) => job.operation.clone(),
                    Status::Waiting(item) => Operation::Verify(item.clone()),
                    Status::Only(_) => return Ok(()),
                };
                let original = match &operation {
                    Operation::Inspect => None,
                    Operation::Prepare(target, _) => Some(target),
                    Operation::Verify(item) => Some(&item.target),
                };
                if original.is_some_and(|target| self.differs(target)) {
                    return Err(
                        "Сверьте мастерскую и заказ. Отложенная редакция не перенаправлена.".into(),
                    );
                }
                let permit =
                    original.and_then(|target| self.delivery.trust.permit(target.workshop.address));
                if permit.is_none()
                    && matches!(operation, Operation::Verify(_))
                    && self.delivery.search.is_none()
                {
                    effects.push(Effect::FindWorkshop);
                }
                self.queue_job(
                    row.status.file().clone(),
                    operation,
                    Some(row.id),
                    permit,
                    effects,
                );
            }
            _ => (),
        }
        Ok(())
    }

    // После автоматических снимков проверяем только выбранную страницу.
    // Слот может освободить любой ответ Files, в том числе обычное сохранение.
    pub(super) fn check_queue_page(&mut self, effects: &mut Vec<Effect>) {
        let Some(id) = self.delivery.deferred_check.take() else {
            return;
        };
        let Some(row) = self
            .delivery
            .entry()
            .filter(|row| row.id == id && self.panel == Some(Panel::Queue))
        else {
            return;
        };
        if row.progress.confirmed.is_some() || row.progress.busy() {
            return;
        }
        let operation = match &row.status {
            Status::Only(_) => Operation::Inspect,
            Status::Waiting(item) => Operation::Verify(item.clone()),
            Status::Failed(job, _) => match job.operation {
                // Повтор постановки требует команды мастера даже при занятой очереди.
                Operation::Prepare(..) => return,
                _ => job.operation.clone(),
            },
        };
        if self.delivery.busy(row) || !self.files.manual_slot_available() {
            // До смены страницы ответ уже мог быть готов. Пока он в пути,
            // любое число повторных открытий требует ещё одного чтения.
            self.delivery.deferred_check = Some(id);
            return;
        }
        self.queue_job(
            row.status.file().clone(),
            operation,
            Some(row.id),
            None,
            effects,
        );
    }

    fn can_arm(&self, event: Milestone) -> bool {
        self.running()
            && match event {
                Milestone::InspectionCompleted => true,
                Milestone::InventoryReady => self.report().is_some_and(|r| {
                    r.collection.mode == CollectionMode::Full && r.collection.auto_at_ms.is_none()
                }),
                Milestone::RunEnded => false,
            }
    }

    fn differs(&self, target: &Destination) -> bool {
        self.delivery
            .selected
            .as_ref()
            .is_some_and(|s| s.address != target.workshop.address)
            || self.order().is_some_and(|o| *o != target.target_order)
            || self.running() && self.order().is_none()
    }

    pub(super) fn exported(&mut self, dispatch: Dispatch, effects: &mut Vec<Effect>) {
        let Some(file) = self.saved().cloned() else {
            return;
        };
        match dispatch {
            Dispatch::Save => (),
            Dispatch::WithoutTarget => self
                .delivery
                .remember(Status::Only(file), self.panel == Some(Panel::Queue)),
            Dispatch::To(target, stage, permit) => {
                // Продолжение подтверждённого экспорта использует его же слот.
                self.queue_job(
                    file,
                    Operation::Prepare(target, stage),
                    None,
                    permit,
                    effects,
                )
            }
        }
    }

    fn queue_job(
        &mut self,
        snapshot: SavedRevision,
        operation: Operation,
        entry: Option<u64>,
        permit: Option<Uuid>,
        effects: &mut Vec<Effect>,
    ) {
        let job = QueueJob {
            token: Uuid::new_v4(),
            permit,
            entry,
            snapshot,
            operation,
        };
        self.delivery.jobs.push(job.clone());
        self.files.pending += 1;
        effects.push(Effect::File(FileOp::Queue(Box::new(job))));
    }

    pub(super) fn queue_done(
        &mut self,
        token: Uuid,
        result: Result<PendingSend, QueueError>,
        reference: Result<Option<Uuid>, QueueError>,
        effects: &mut Vec<Effect>,
    ) {
        let Some(index) = self.delivery.jobs.iter().position(|j| j.token == token) else {
            return;
        };
        let job = self.delivery.jobs.remove(index);
        self.files.complete_request();
        let entry = job.entry;
        let permit = job.permit;
        let status = match result {
            Ok(item) => Status::Waiting(item),
            Err(QueueError::NotQueued) if matches!(job.operation, Operation::Inspect) => {
                Status::Only(job.snapshot)
            }
            Err(error) => Status::Failed(job, error),
        };
        let id = if let Some(id) = entry {
            let Some(row) = self.delivery.history.iter_mut().find(|row| row.id == id) else {
                return;
            };
            row.status = status;
            id
        } else {
            self.delivery
                .remember(status, self.panel == Some(Panel::Queue));
            self.delivery.latest
        };
        let Some(row) = self.delivery.history.iter_mut().find(|row| row.id == id) else {
            return;
        };
        if !matches!(row.status, Status::Waiting(_)) {
            return;
        }
        match reference {
            Ok(hint) => {
                row.progress.hint = hint.filter(|id| Some(*id) != row.progress.expired_hint)
            }
            Err(_) => row.progress.error = Some("Не удалось сверить ссылку на квитанцию".into()),
        }
        if let Some(permit) = permit {
            self.transfer(id, permit, false, effects);
        }
    }
}
