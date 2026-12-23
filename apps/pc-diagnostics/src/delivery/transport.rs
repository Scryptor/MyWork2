//! Обнаруженный адрес сам по себе не даёт права отправить файл.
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
    #[error("Назначение изменилось. Файл остался в очереди")]
    Cancelled,
    #[error("Мастерская недоступна. Проверьте адрес и подключение к её сети")]
    Offline,
    #[error("Приём выключен или недоступен из этой сети")]
    Denied,
    #[error("MyWork занят. Повторите отправку позже")]
    Busy,
    #[error("Нет места во входящих. Попросите мастера разобрать отчёты")]
    Full,
    #[error("Квитанция не найдена. Сверьте отчёт в MyWork")]
    Unknown,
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
