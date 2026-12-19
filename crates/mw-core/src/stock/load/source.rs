//! Права и ограничитель общие для всех трёх способов чтения.
use std::borrow::Cow;

use mw_domain::permission::Permission::{StockCreate, StockEdit, StockView};

use super::table::{
    MAX_COLUMNS, Rows, StockSourceCellKind, StockSourceDelimiter as Delimiter,
    StockSourceEncoding as Encoding, StockSourceFormat as Format, StockSourceOptions,
    StockSourceTable, check_row, invalid, too_many_columns,
};
use super::xlsx;
use crate::{Actor, Core, CoreError};

const MAX_INPUT_BYTES: usize = 8 * 1024 * 1024;

impl Core {
    /// Только чтение в памяти. Сопоставление полей и решение о записи выполняются отдельно.
    pub async fn read_stock_source(
        &self,
        actor: &Actor,
        options: StockSourceOptions,
        bytes: Vec<u8>,
    ) -> Result<StockSourceTable, CoreError> {
        actor.require(StockView)?;
        actor.require_any(&[StockCreate, StockEdit])?;
        if bytes.len() > MAX_INPUT_BYTES {
            return Err(invalid(
                "source",
                "too_large",
                "Разделите файл на части до 8 МиБ",
            ));
        }
        if bytes.is_empty() {
            return Err(invalid(
                "source",
                "required",
                "Вставьте список или выберите непустой файл",
            ));
        }
        if options.sheets_only == Some(true)
            && (options.format != Format::Xlsx || options.sheet.is_some())
        {
            return Err(invalid(
                "sheets_only",
                "invalid",
                "Для списка листов укажите формат XLSX без номера листа",
            ));
        }
        self.stock_source_gate
            .run(move || match options.format {
                Format::Xlsx => xlsx::read(options, &bytes),
                Format::Csv | Format::Paste => read_text(options, &bytes),
            })
            .await?
    }
}

fn bad_encoding() -> CoreError {
    invalid(
        "encoding",
        "invalid",
        "Проверьте кодировку. Используйте UTF-8 или выберите Windows-1251 для CSV",
    )
}

fn bad_text() -> CoreError {
    invalid(
        "source",
        "invalid",
        "Не удалось прочитать таблицу. Проверьте кавычки, разделитель и формат файла",
    )
}

fn read_text(options: StockSourceOptions, bytes: &[u8]) -> Result<StockSourceTable, CoreError> {
    let paste = options.format == Format::Paste;
    let encoding = if paste {
        Encoding::Utf8
    } else {
        options.encoding.unwrap_or(Encoding::Utf8)
    };
    let text = match encoding {
        Encoding::Utf8 => {
            let value = std::str::from_utf8(bytes).map_err(|_| bad_encoding())?;
            Cow::Borrowed(value.strip_prefix('\u{feff}').unwrap_or(value))
        }
        Encoding::Windows1251 => {
            // Код 98h в этой таблице не определён, некоторые декодеры заменяют его управляющим знаком.
            if bytes.contains(&0x98) || bytes.starts_with(b"\xef\xbb\xbf") {
                return Err(bad_encoding());
            }
            encoding_rs::WINDOWS_1251
                .decode_without_bom_handling_and_without_replacement(bytes)
                .ok_or_else(bad_encoding)?
        }
    };
    if text.as_bytes().contains(&0) {
        return Err(bad_text());
    }
    let delimiter = match (paste, options.delimiter) {
        (true, _) => Delimiter::Tab,
        (false, Some(value)) => value,
        (false, None) => detect(&text)?,
    };

    let layout = scan(&text, delimiter, usize::MAX)?;
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter.byte())
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes());
    let mut rows = Rows::default();
    let mut record = csv::StringRecord::new();
    for (source_row, width) in layout.records {
        if width > MAX_COLUMNS {
            return Err(too_many_columns());
        }
        if !reader.read_record(&mut record).map_err(|_| bad_text())?
            || record.len() != width as usize
        {
            return Err(bad_text());
        }
        for (column, text) in record.iter().enumerate() {
            rows.push(
                source_row,
                column as u32,
                StockSourceCellKind::Text,
                text,
                None,
            )?;
        }
    }
    if reader.read_record(&mut record).map_err(|_| bad_text())? {
        return Err(bad_text());
    }
    let selected = StockSourceOptions {
        format: options.format,
        sheets_only: None,
        sheet: None,
        encoding: Some(encoding),
        delimiter: Some(delimiter),
    };
    rows.finish(selected, Vec::new(), layout.last_row)
}

impl Delimiter {
    fn byte(self) -> u8 {
        match self {
            Self::Semicolon => b';',
            Self::Comma => b',',
            Self::Tab => b'\t',
        }
    }
}

fn detect(text: &str) -> Result<Delimiter, CoreError> {
    let choices = [Delimiter::Semicolon, Delimiter::Comma, Delimiter::Tab];
    let mut single_column = 0;
    let mut candidates = Vec::new();
    for delimiter in choices {
        let Ok(sample) = scan(text, delimiter, 16) else {
            continue;
        };
        if sample.records.iter().all(|&(_, w)| w == 1) {
            single_column += 1;
        } else if sample
            .records
            .iter()
            .all(|&(_, w)| w == sample.records[0].1)
        {
            candidates.push(delimiter);
        }
    }
    match candidates.as_slice() {
        [delimiter] => Ok(*delimiter),
        [] if !text.contains([';', ',', '\t']) => Ok(Delimiter::Semicolon),
        // Первая строка с кодом или ценой может следовать после 16 имён.
        // Отдельный выбор не нужен, только если во всём файле один столбец.
        [] if single_column == choices.len() => {
            let mut failed = Vec::new();
            for delimiter in choices {
                match scan(text, delimiter, usize::MAX) {
                    Ok(layout) if layout.records.iter().any(|&(_, width)| width != 1) => {
                        return Err(choose_delimiter());
                    }
                    Ok(_) => {}
                    Err(error) => failed.push(error),
                }
            }
            // Например, 50 002 имени в кавычках превысят предел при любом разделителе.
            match failed.len() {
                0 => Ok(Delimiter::Semicolon),
                n if n == choices.len() => Err(failed.remove(0)),
                _ => Err(choose_delimiter()),
            }
        }
        _ => Err(choose_delimiter()),
    }
}

fn choose_delimiter() -> CoreError {
    invalid("delimiter", "required", "Выберите разделитель столбцов CSV")
}

#[derive(Default)]
struct Layout {
    records: Vec<(u32, u32)>,
    last_row: u32,
}

/// CSV пропускает пустые строки и допускает незакрытые кавычки. До выделения
/// массива полей проверяем границы записей. Перенос внутри кавычек сохраняется.
fn scan(text: &str, delimiter: Delimiter, limit: usize) -> Result<Layout, CoreError> {
    let sep = delimiter.byte();
    let bytes = text.as_bytes();
    let mut layout = Layout::default();
    let mut at = 0;
    while at < bytes.len() && layout.records.len() < limit {
        layout.last_row += 1;
        check_row(layout.last_row)?;
        let start = at;
        let mut width = 1;
        loop {
            if bytes.get(at) == Some(&b'"') {
                at += 1;
                loop {
                    let Some(offset) = bytes[at..].iter().position(|&ch| ch == b'"') else {
                        return Err(bad_text());
                    };
                    at += offset + 1;
                    if bytes.get(at) != Some(&b'"') {
                        break;
                    }
                    at += 1;
                }
            } else {
                while at < bytes.len() && bytes[at] != sep && !matches!(bytes[at], b'\r' | b'\n') {
                    at += 1;
                }
            }
            match bytes.get(at) {
                Some(&byte) if byte == sep => {
                    width += 1;
                    at += 1;
                }
                None | Some(b'\r' | b'\n') => break,
                _ => return Err(bad_text()),
            }
        }
        if at > start {
            layout.records.push((layout.last_row, width));
        }
        if bytes.get(at) == Some(&b'\r') {
            at += 1;
            if bytes.get(at) == Some(&b'\n') {
                at += 1;
            }
        } else if at < bytes.len() {
            at += 1;
        }
    }
    Ok(layout)
}
