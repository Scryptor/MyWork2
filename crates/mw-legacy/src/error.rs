use std::path::PathBuf;

use mw_core::{CoreError, ImportTarget};

use crate::report::ImportReport;

/// Ошибки чтения старой папки и импорта.
#[derive(Debug, thiserror::Error)]
pub enum LegacyError {
    #[error("Папка или файл не найдены: {0}")]
    SourceNotFound(PathBuf),
    #[error(
        "Папка {0} подключена ссылкой, файлы из неё перенести нельзя. Скопируйте её внутрь папки MyWork 2"
    )]
    LinkedFolder(PathBuf),
    #[error("В папке нет файла базы baza.sqlite: {0}")]
    NoDatabase(PathBuf),
    #[error("Это не база MyWork 2: нет таблицы Catalog")]
    NotMyWork2,
    #[error("{context}: {source}")]
    Io {
        context: String,
        source: std::io::Error,
    },
    #[error("Ошибка чтения базы: {0}")]
    Sqlite(String),
    #[error(transparent)]
    Core(#[from] CoreError),
    #[error(
        "В базе MyWork 3 уже есть данные (клиенты: {}, заказы: {}, пользователи: {}, записи журнала: {}, \
         операции кассы: {}, позиции склада: {}, предложения поставщиков: {}, поручения: {}, закреплённые объявления: {}, отчёты диагностики: {})",
        .0.clients, .0.orders, .0.users, .0.audit_entries, .0.cash_entries, .0.stock_items, .0.stock_offers, .0.assignments, .0.assignment_notices, .0.diagnostics
    )]
    TargetNotEmpty(ImportTarget),
    #[error("Папка вложений не пуста: {0}")]
    AttachmentsNotEmpty(PathBuf),
    #[error(
        "Замена данных PostgreSQL из интерфейса не поддерживается. Для замены обратитесь к администратору сервера"
    )]
    ReplaceUnsupported,
    #[error(
        "Есть незавершённый импорт. Запустите сервер для восстановления файлов и проверьте результат перед заменой базы"
    )]
    PendingImport,
    #[error("Папка {0} лежит внутри старой папки MyWork 2: в неё ничего не записывается")]
    InsideSource(PathBuf),
    #[error(
        "Связь с базой прервалась во время записи, итог переноса неизвестен. Перезапустите сервер: он закончит установку файлов или уберёт их. Затем проверьте список прошлых импортов"
    )]
    OutcomeUnknown { staging: PathBuf, source: CoreError },
    #[error("Импорт прерван: программа закрывается")]
    Cancelled,
    #[error(
        "База импортирована, но файлы не поставлены на место: они лежат в папке {}",
        .staging.display()
    )]
    FilesNotPlaced {
        staging: PathBuf,
        report: Box<ImportReport>,
    },
}

/// Откуда запущен импорт: от этого зависит подсказка в сообщении об ошибке.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartedFrom {
    /// Команда `mw-server import-legacy`.
    Command,
    /// Интерфейс программы.
    Interface,
}

/// Сообщение об ошибке импорта; для непустой базы добавляет подсказку, как заменить данные.
pub fn import_error_message(error: &LegacyError, from: StartedFrom) -> String {
    match error {
        LegacyError::TargetNotEmpty(_) => match from {
            StartedFrom::Command => format!(
                "{error}. Импорт делается только в пустую базу. Чтобы заменить данные целиком, запустите команду ещё раз с --replace. \
                 Сначала программа сохранит базу в формате SQLite и скопирует вложения."
            ),
            StartedFrom::Interface => format!(
                "{error}. Импорт делается только в пустую базу. Для SQLite перенесите данные с заменой. \
                 Для замены данных PostgreSQL обратитесь к администратору сервера."
            ),
        },
        // Интерфейс не предлагает переносить файлы руками: запуск сервера доустановит их сам.
        LegacyError::FilesNotPlaced { .. } if from == StartedFrom::Interface => {
            "Файлы не удалось поставить на место — перезапустите программу, она закончит перенос сама"
                .to_owned()
        }
        _ => error.to_string(),
    }
}
