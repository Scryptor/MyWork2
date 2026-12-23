//! Один переносимый снимок .mwdiag. Чтение не создаёт сеанс и не обращается к устройствам.
mod archive;
mod checkpoint;
pub mod compare;
pub mod fields;
mod json;
mod recovery;
pub(crate) mod store;
mod validate;
pub use archive::{decode, encode};
pub use checkpoint::{
    CheckpointDelta, CheckpointSchedule, CheckpointStatus, CheckpointStore, CheckpointTrigger,
};
pub use compare::{Comparison, compare, repeat_profile};
pub use recovery::{Recovery, RestoredCheckpoint, cleanup_working_copy, recover};
pub use store::{ExportMedia, SaveError, SavedRevision, Store, check_storage};
pub use validate::validate;

use thiserror::Error;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Error)]
pub enum ReportError {
    #[error("Не удалось прочитать или записать отчёт")]
    Io,
    #[error("Повреждён заголовок ZIP или архив обрезан")]
    Archive,
    #[error("Ожидались только report.json и samples.ndjson в корне архива без повторов и ссылок")]
    Entries,
    #[error("Этот вид сжатия или шифрования ZIP не поддерживается")]
    Unsupported,
    #[error("Не совпадают размер или контрольная сумма части отчёта")]
    Integrity,
    #[error("Для открытия отчёта требуется поддержка формата версии {0}")]
    UnknownVersion(u64),
    #[error("В файле {0} неверные данные JSON")]
    Json(&'static str),
    #[error("В JSON повторяется имя поля")]
    DuplicateKey,
    #[error("{}", limit_message(.0))]
    Limit(&'static str),
    #[error("Проверьте поле отчёта «{0}»")]
    Invalid(&'static str),
}

fn limit_message(field: &str) -> String {
    const MIB: usize = 1024 * 1024;
    match field {
        "archive" => format!(
            "Размер файла отчёта превышает {} МиБ",
            MAX_ARCHIVE_BYTES / MIB
        ),
        "report.json" => format!(
            "Описание осмотра занимает больше {} МиБ",
            MAX_REPORT_BYTES / MIB
        ),
        "samples.ndjson" => format!("Измерения занимают больше {} МиБ", MAX_SAMPLES_BYTES / MIB),
        "samples.line" => format!("Строка измерений длиннее {} КиБ", MAX_LINE_BYTES / 1024),
        "samples.rows" => format!("Слишком много строк измерений. Предел — {MAX_SAMPLE_ROWS}"),
        _ => format!("В отчёте превышено ограничение «{field}»"),
    }
}

pub const MAX_ARCHIVE_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_REPORT_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_SAMPLES_BYTES: usize = 48 * 1024 * 1024;
pub const MAX_LINE_BYTES: usize = 16 * 1024;
pub const MAX_SAMPLE_ROWS: usize = 14_401;
pub const MAX_WINDOW_MS: u64 = 14_400_000;
pub const MAX_DEPTH: usize = 32;
pub const MAX_EVENTS: usize = 4096;
pub const MAX_HISTORY: usize = 512;
pub const MAX_ID_CHARS: usize = 512;
pub const MAX_DESCRIPTION_CHARS: usize = 1024;
