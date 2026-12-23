//! Состояние передачи не меняет ни отчёт, ни снимок, ожидающий отправки.
use super::{DeliveryError, PendingSend};
use crate::{Baseline, Order, Stage, Uuid};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptStatus {
    PendingReview,
    Accepted,
    Rejected,
}

/// Привязка проверенной квитанции у отправителя. Путь и отображаемое
/// название мастерской в идентификации не участвуют.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Receipt {
    pub id: Uuid,
    pub key: Baseline,
    pub sha256: [u8; 32],
    pub address: SocketAddr,
    pub target_order: Order,
    pub stage: Stage,
    pub status: ReceiptStatus,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DeliveryState {
    Saved,
    Pending(PendingSend),
    Unconfirmed(PendingSend),
    Received(Receipt),
}

impl PendingSend {
    pub fn label(&self) -> &'static str {
        "Ждёт отправки"
    }
}

impl DeliveryState {
    pub fn pending(item: &PendingSend) -> Self {
        Self::Pending(item.clone())
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Saved => "Сохранён",
            Self::Pending(item) => item.label(),
            Self::Unconfirmed(_) => "Доставка не подтверждена",
            Self::Received(receipt) => match receipt.status {
                ReceiptStatus::PendingReview => "Доставлен, ждёт проверки",
                ReceiptStatus::Accepted => "Принят в заказ",
                ReceiptStatus::Rejected => "Отклонён",
            },
        }
    }

    /// Только обрыв после возможной передачи оставляет результат неизвестным.
    /// Ошибка новой попытки не отменяет уже подтверждённую доставку.
    pub fn after_error(&self, error: &DeliveryError) -> Self {
        match (self, error) {
            (Self::Pending(item), DeliveryError::Unconfirmed) => Self::Unconfirmed(item.clone()),
            _ => self.clone(),
        }
    }
}

/// Чужой ответ, опоздавшее подтверждение и попытка изменить принятое
/// решение не должны затронуть эту редакцию.
pub fn reconcile(previous: &DeliveryState, reply: Receipt) -> DeliveryState {
    let matches = match previous {
        DeliveryState::Saved => false,
        DeliveryState::Pending(item) | DeliveryState::Unconfirmed(item) => {
            !reply.id.is_nil()
                && reply.key == item.snapshot.key
                && reply.sha256 == item.snapshot.sha256
                && reply.address == item.target.workshop.address
                && reply.target_order == item.target.target_order
                && reply.stage == item.stage
        }
        DeliveryState::Received(old) => {
            let mut expected = old.clone();
            expected.status = reply.status;
            old.status == ReceiptStatus::PendingReview && expected == reply
        }
    };
    if matches {
        DeliveryState::Received(reply)
    } else {
        previous.clone()
    }
}
