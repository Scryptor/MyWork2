//! Разрешение на передачу выдаётся в окне. Исполнитель не выбирает
//! мастерскую, файл, редакцию или заказ и не ставит повтор в очередь.
use super::*;
use crate::delivery::{DeliveryError, DeliveryState, Receipt, ReceiptStatus, Recipient, reconcile};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NetworkAction {
    Inspect,
    Send,
    Status,
}

enum Request {
    Inspect(SocketAddr),
    Exchange {
        recipient: Recipient,
        item: Box<PendingSend>,
        status: Option<Box<Receipt>>,
        alive: Arc<AtomicBool>,
    },
}

pub struct NetworkJob {
    token: Uuid,
    request: Request,
}

impl NetworkJob {
    pub fn token(&self) -> Uuid {
        self.token
    }
    pub fn kind(&self) -> NetworkAction {
        match &self.request {
            Request::Inspect(_) => NetworkAction::Inspect,
            Request::Exchange {
                status: Some(_), ..
            } => NetworkAction::Status,
            Request::Exchange { .. } => NetworkAction::Send,
        }
    }

    pub fn address(&self) -> SocketAddr {
        match &self.request {
            Request::Inspect(address) => *address,
            Request::Exchange { recipient, .. } => recipient.address(),
        }
    }

    #[cfg(windows)]
    pub(crate) fn refused(&self) -> UiEvent {
        if self.kind() == NetworkAction::Inspect {
            UiEvent::Inspected(self.token, Err(DeliveryError::Busy))
        } else {
            UiEvent::Exchanged(self.token, Box::new(Err(DeliveryError::Busy)))
        }
    }

    pub fn execute(self) -> UiEvent {
        match self.request {
            Request::Inspect(address) => {
                #[cfg(feature = "transport")]
                let result = crate::delivery::inspect_recipient(address);
                #[cfg(not(feature = "transport"))]
                let result = {
                    let _ = address;
                    Err(DeliveryError::Offline)
                };
                UiEvent::Inspected(self.token, result)
            }
            Request::Exchange {
                recipient,
                item,
                status,
                alive,
            } => {
                let result = exchange(&recipient, &item, status.as_deref(), &alive);
                UiEvent::Exchanged(self.token, Box::new(result))
            }
        }
    }
}

fn exchange(
    recipient: &Recipient,
    item: &PendingSend,
    status: Option<&Receipt>,
    alive: &AtomicBool,
) -> Result<(Receipt, bool), DeliveryError> {
    if !alive.load(Ordering::Acquire) {
        return Err(DeliveryError::Cancelled);
    }
    #[cfg(feature = "transport")]
    {
        if let Some(receipt) = status {
            return recipient.status(receipt).map(|r| (r, true));
        }
        let receipt = recipient.send_while(item, &|| alive.load(Ordering::Acquire))?;
        let stored = item.save_reference(&receipt).is_ok();
        Ok((receipt, stored))
    }
    #[cfg(not(feature = "transport"))]
    {
        let _ = (recipient, item, status);
        Err(DeliveryError::Offline)
    }
}

/// Смена реквизитов отзывает даже уже выданное задание до начала отправки.
struct Approval {
    id: Uuid,
    recipient: Recipient,
    alive: Arc<AtomicBool>,
}

impl Approval {
    fn new(recipient: Recipient) -> Self {
        Self {
            id: Uuid::new_v4(),
            recipient,
            alive: Arc::new(AtomicBool::new(true)),
        }
    }
}

impl Drop for Approval {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
    }
}

#[derive(Default)]
pub(super) struct Trust {
    pub(super) from: Option<Panel>,
    pub(super) checking: Option<(Uuid, SocketAddr)>,
    pub(super) candidate: Option<Recipient>,
    pub(super) error: Option<String>,
    approved: Option<Approval>,
    pub(super) automatic: Option<Uuid>,
}

impl Trust {
    pub(super) fn permit(&self, address: SocketAddr) -> Option<Uuid> {
        self.approved
            .as_ref()
            .filter(|a| a.recipient.address() == address)
            .map(|a| a.id)
    }

    pub(in crate::ui) fn rebind(&mut self) {
        self.automatic = None;
        if let Some(old) = self.approved.take() {
            self.approved = Some(Approval::new(old.recipient.clone()));
        }
    }

    pub(super) fn inspect(&mut self, address: SocketAddr, effects: &mut Vec<Effect>) {
        self.approved = None;
        self.automatic = None;
        self.candidate = None;
        self.checking = None;
        self.error = None;
        if !Workshop::is_local_address(address) {
            self.error = Some("Для передачи нужен локальный IPv4 и порт MyWork.".into());
            return;
        }
        let token = Uuid::new_v4();
        self.checking = Some((token, address));
        effects.push(Effect::Network(Box::new(NetworkJob {
            token,
            request: Request::Inspect(address),
        })));
    }
}

#[derive(Default)]
pub(super) struct Progress {
    // Подсказка с носителя никогда сама по себе не означает «Доставлен».
    pub(super) hint: Option<Uuid>,
    pub(super) expired_hint: Option<Uuid>,
    pub(super) confirmed: Option<Receipt>,
    pub(super) error: Option<String>,
    pub(super) missing_reference: bool,
    pub(super) unconfirmed: bool,
    active: Option<(Uuid, NetworkAction, Uuid)>,
}

impl Progress {
    pub(super) fn busy(&self) -> bool {
        self.active.is_some()
    }

    pub(super) fn has_receipt(&self) -> bool {
        self.hint.is_some() || self.confirmed.is_some()
    }

    pub(super) fn final_status(&self) -> bool {
        self.confirmed
            .as_ref()
            .is_some_and(|r| r.status != ReceiptStatus::PendingReview)
    }

    pub(super) fn message(&self, item: &PendingSend) -> Option<(String, scene::Color)> {
        use scene::*;
        let revision = item.snapshot.key.revision;
        if let Some((_, kind, _)) = self.active {
            let action = if kind == NetworkAction::Status {
                "Запрашиваем статус"
            } else {
                "Отправляем отчёт"
            };
            return Some((format!("{action} · ред. {revision}…"), AQUA));
        }
        if let Some(receipt) = &self.confirmed {
            let text = DeliveryState::Received(receipt.clone()).label();
            let color = match receipt.status {
                ReceiptStatus::Accepted => GREEN,
                ReceiptStatus::Rejected => RED,
                ReceiptStatus::PendingReview => AQUA,
            };
            return Some((format!("{text} · ред. {revision}"), color));
        }
        if self.hint.is_some() {
            return Some((
                format!("Есть квитанция · ред. {revision}. Обновите статус в MyWork."),
                AMBER,
            ));
        }
        if self.unconfirmed {
            return Some((
                format!("Доставка не подтверждена · ред. {revision}. Файл сохранён."),
                AMBER,
            ));
        }
        if let Some(error) = &self.error {
            return Some((format!("Ждёт отправки · ред. {revision} · {error}"), AMBER));
        }
        None
    }

    fn complete(
        &mut self,
        item: &PendingSend,
        receipt: Receipt,
        stored: bool,
        kind: NetworkAction,
    ) {
        let prior = self
            .confirmed
            .clone()
            .or_else(|| self.hint.map(|id| item.for_status(id)));
        let expected = match prior {
            Some(old) if kind == NetworkAction::Status => DeliveryState::Received(old),
            None if kind == NetworkAction::Send => DeliveryState::pending(item),
            _ => return,
        };
        let matching = reconcile(&expected, receipt.clone())
            == DeliveryState::Received(receipt.clone())
            && reconcile(&DeliveryState::pending(item), receipt.clone())
                == DeliveryState::Received(receipt.clone());
        if !matching || !receipt.proof().valid() {
            self.error = Some(DeliveryError::Unconfirmed.to_string());
            self.unconfirmed = kind == NetworkAction::Send;
            return;
        }
        self.confirmed = Some(receipt);
        self.error = None;
        self.unconfirmed = false;
        if kind == NetworkAction::Send {
            self.missing_reference = !stored;
        }
    }
}

impl ViewState {
    pub(super) fn verification_target(&self) -> Option<&Workshop> {
        let panel = if self.panel == Some(Panel::VerifyWorkshop) {
            self.delivery.trust.from
        } else {
            self.panel
        };
        if panel == Some(Panel::Queue) {
            let (target, _) = self.delivery.entry()?.status.destination()?;
            if self.differs(target) {
                return None;
            }
            return Some(&target.workshop);
        }
        self.delivery.selected()
    }

    pub(super) fn verify_address(
        &mut self,
        again: bool,
        effects: &mut Vec<Effect>,
    ) -> Result<(), String> {
        let Some(address) = self.verification_target().map(|w| w.address) else {
            return Ok(());
        };
        if self.panel != Some(Panel::VerifyWorkshop) {
            self.delivery.trust.from = self.panel;
            self.panel = Some(Panel::VerifyWorkshop);
        }
        let trust = &self.delivery.trust;
        if again
            || (trust
                .candidate
                .as_ref()
                .is_none_or(|r| r.address() != address)
                && trust.checking.is_none_or(|(_, a)| a != address))
        {
            if self.running() {
                self.apply(Event::SetConsent(None))?;
            }
            self.delivery.trust.inspect(address, effects);
        }
        Ok(())
    }

    pub(in crate::ui) fn inspected(
        &mut self,
        token: Uuid,
        result: Result<Recipient, DeliveryError>,
    ) {
        let trust = &mut self.delivery.trust;
        let Some((_, address)) = trust.checking.filter(|(id, _)| *id == token) else {
            return;
        };
        trust.checking = None;
        match result {
            Ok(candidate) if candidate.address() == address => trust.candidate = Some(candidate),
            Ok(_) => trust.error = Some(DeliveryError::WrongRecipient.to_string()),
            Err(error) => trust.error = Some(error.to_string()),
        }
    }

    pub(super) fn confirm_address(&mut self) {
        let Some(address) = self.verification_target().map(|w| w.address) else {
            return;
        };
        let trust = &mut self.delivery.trust;
        if let Some(candidate) = trust.candidate.as_ref().filter(|r| r.address() == address) {
            if trust.permit(address).is_none() {
                trust.approved = Some(Approval::new(candidate.clone()));
            }
            self.panel = trust.from.take();
        }
    }

    pub(super) fn transfer(
        &mut self,
        entry: u64,
        permit: Uuid,
        refresh: bool,
        effects: &mut Vec<Effect>,
    ) {
        let Some(approval) = self
            .delivery
            .trust
            .approved
            .as_ref()
            .filter(|a| a.id == permit)
        else {
            return;
        };
        let Some(index) = self.delivery.history.iter().position(|row| row.id == entry) else {
            return;
        };
        let row = &self.delivery.history[index];
        let Status::Waiting(item) = &row.status else {
            return;
        };
        if row.progress.busy()
            || row.progress.final_status()
            || refresh != row.progress.has_receipt()
            || self.differs(&item.target)
            || item.target.workshop.address != approval.recipient.address()
        {
            return;
        }
        let status = row
            .progress
            .confirmed
            .clone()
            .or_else(|| row.progress.hint.map(|id| item.for_status(id)));
        let token = Uuid::new_v4();
        let job = NetworkJob {
            token,
            request: Request::Exchange {
                recipient: approval.recipient.clone(),
                item: Box::new(item.clone()),
                status: status.map(Box::new),
                alive: approval.alive.clone(),
            },
        };
        let progress = &mut self.delivery.history[index].progress;
        progress.active = Some((token, job.kind(), permit));
        progress.error = None;
        effects.push(Effect::Network(Box::new(job)));
    }

    pub(in crate::ui) fn exchanged(
        &mut self,
        token: Uuid,
        result: Result<(Receipt, bool), DeliveryError>,
    ) -> Result<(), String> {
        let Some(row) = self
            .delivery
            .history
            .iter_mut()
            .find(|row| row.progress.active.is_some_and(|(id, _, _)| id == token))
        else {
            return Ok(());
        };
        let Some((_, kind, permit)) = row.progress.active.take() else {
            return Ok(());
        };
        let Status::Waiting(item) = &row.status else {
            return Ok(());
        };
        let progress = &mut row.progress;
        match result {
            Ok((receipt, stored)) => progress.complete(item, receipt, stored, kind),
            Err(error) => {
                progress.unconfirmed |=
                    kind == NetworkAction::Send && matches!(error, DeliveryError::Unconfirmed);
                if matches!(error, DeliveryError::Unknown) && kind == NetworkAction::Status {
                    // Хост мог восстановить резервную копию. Сохраняем исходник,
                    // следующая попытка возможна только по команде мастера.
                    let previous = progress.confirmed.take();
                    progress.expired_hint = progress
                        .hint
                        .take()
                        .or(progress.expired_hint)
                        .or_else(|| previous.map(|receipt| receipt.id));
                    progress.missing_reference = false;
                }
                progress.error = Some(error.to_string());
                if matches!(error, DeliveryError::Untrusted)
                    && self.delivery.trust.permit(item.target.workshop.address) == Some(permit)
                {
                    self.delivery.trust = Trust {
                        error: Some(error.to_string()),
                        ..Default::default()
                    };
                    if self.running() {
                        self.apply(Event::SetConsent(None))?;
                    }
                }
            }
        }
        Ok(())
    }
}
