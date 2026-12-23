//! Рабочего обмена с MyWork пока нет. Обнаруженный адрес сам по себе
//! не даёт права отправить файл. Учебная реализация живёт в tests/.
use super::{PendingSend, QueueError, Receipt};
use crate::report::ReportError;
use thiserror::Error;

pub trait Transport {
    /// Передавать только результат повторной проверки PendingSend::read_verified.
    fn send(&self, item: &PendingSend) -> Result<Receipt, DeliveryError>;
}

#[derive(Debug, Error)]
pub enum DeliveryError {
    #[error(transparent)]
    Queue(#[from] QueueError),
    #[error(transparent)]
    InvalidReport(#[from] ReportError),
    #[error("Проверьте выбранную мастерскую")]
    WrongRecipient,
    #[error("Не удалось подтвердить адресата или допуск. Повторите сверку")]
    Untrusted,
    #[error("Мастерская не поддерживает эту версию отчёта")]
    Incompatible,
    #[error("Проверьте редакцию, этап, контрольную сумму и заказ")]
    InvalidIntent,
    #[error("Получатель не смог проверить отчёт")]
    InvalidPayload,
    #[error("Эта редакция уже получена с другим содержимым. Нужна сверка")]
    ContentConflict,
    #[error("Этот отчёт уже связан с другим заказом. Нужна сверка")]
    OrderConflict,
    #[error("Доставка не подтверждена")]
    Unconfirmed,
}
