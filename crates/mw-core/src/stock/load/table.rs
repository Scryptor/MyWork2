//! Общие для текста и Excel разреженные строки, координаты и пределы.
use std::io::{self, Write};

use mw_domain::validation::FieldError;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use utoipa::ToSchema;

use crate::CoreError;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StockSourceFormat {
    #[default]
    Paste,
    Csv,
    Xlsx,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum StockSourceEncoding {
    Utf8,
    Windows1251,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StockSourceDelimiter {
    Semicolon,
    Comma,
    Tab,
}

/// На входе достаточно формата. В ответе указаны применённые параметры.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    Serialize,
    Deserialize,
    TS,
    ToSchema,
    utoipa::IntoParams,
)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct StockSourceOptions {
    pub format: StockSourceFormat,
    /// Номер листа в книге с нуля.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub sheet: Option<u32>,
    /// Только названия листов XLSX, без чтения ячеек. Номер листа при этом не передают.
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub sheets_only: Option<bool>,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub encoding: Option<StockSourceEncoding>,
    #[serde(
        default,
        deserialize_with = "crate::patch::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub delimiter: Option<StockSourceDelimiter>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StockSourceCellKind {
    Text,
    Number,
    Formula,
    Error,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StockSourceCell {
    /// Столбец с нуля, включая промежуточные пустые.
    pub column: u8,
    /// Содержимое до сопоставления полей. Числа Excel сохраняют десятичную запись.
    pub text: String,
    pub kind: StockSourceCellKind,
    /// Обозначение валюты из числового формата Excel для последующей проверки цены.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    #[schema(nullable = false)]
    pub currency: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StockSourceRow {
    /// Номер исходной строки с единицы, до удаления заголовка и пустых строк.
    pub source_row: u32,
    pub cells: Vec<StockSourceCell>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StockSourceTable {
    pub sheets: Vec<String>,
    pub options: StockSourceOptions,
    /// Пропуски до последней исходной строки включительно. В rows их нет.
    pub empty_rows: u32,
    pub rows: Vec<StockSourceRow>,
}

pub(super) const MAX_COLUMNS: u32 = 64;
pub(super) const MAX_DATA_ROWS: u32 = 50_000;
pub(super) const MAX_CELLS: usize = 300_000;
pub(super) const MAX_TABLE_BYTES: usize = 16 * 1024 * 1024;

pub(super) fn invalid(field: &str, code: &str, message: &'static str) -> CoreError {
    CoreError::Validation(vec![FieldError::with_message(field, code, message)])
}

pub(super) fn check_row(row: u32) -> Result<(), CoreError> {
    if row > MAX_DATA_ROWS + 1 {
        return Err(invalid(
            "source",
            "too_many_rows",
            "Разделите файл на части до 50 000 строк с данными и одной строки заголовка",
        ));
    }
    Ok(())
}

pub(super) fn too_many_columns() -> CoreError {
    invalid(
        "source",
        "too_many_columns",
        "Оставьте в файле не больше 64 столбцов",
    )
}

pub(super) fn too_many_cells() -> CoreError {
    invalid(
        "source",
        "too_many_cells",
        "Оставьте не больше 300 000 заполненных ячеек или разделите файл",
    )
}

pub(super) fn table_too_large() -> CoreError {
    invalid(
        "source",
        "table_too_large",
        "Таблица превышает 16 МиБ. Уберите лишние столбцы или разделите файл",
    )
}

/// Проверка фактического размера JSON с экранированием без второй копии в памяти.
struct ByteLimit(usize);

impl Write for ByteLimit {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(bytes.len())
            .ok_or(io::ErrorKind::FileTooLarge)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn fits_json(value: &impl Serialize, limit: usize) -> bool {
    serde_json::to_writer(ByteLimit(limit), value).is_ok()
}

#[derive(Default)]
pub(super) struct Rows {
    rows: Vec<StockSourceRow>,
    cells: usize,
    bytes: usize,
}

impl Rows {
    /// Вызывается и для пустых ячеек, чтобы проверить ширину. Общие строки
    /// и форматы копируются только после проверки накопленного размера.
    pub(super) fn push(
        &mut self,
        source_row: u32,
        column: u32,
        kind: StockSourceCellKind,
        text: &str,
        currency: Option<&str>,
    ) -> Result<(), CoreError> {
        if column >= MAX_COLUMNS {
            return Err(too_many_columns());
        }
        if text.is_empty() && kind == StockSourceCellKind::Text {
            return Ok(());
        }
        self.cells += 1;
        if self.cells > MAX_CELLS {
            return Err(too_many_cells());
        }
        self.bytes += text.len() + currency.map_or(0, str::len);
        if self.bytes > MAX_TABLE_BYTES {
            return Err(table_too_large());
        }
        if self
            .rows
            .last()
            .is_none_or(|row| row.source_row != source_row)
        {
            self.rows.push(StockSourceRow {
                source_row,
                cells: Vec::new(),
            });
        }
        if let Some(row) = self.rows.last_mut() {
            row.cells.push(StockSourceCell {
                column: column as u8,
                text: text.to_owned(),
                kind,
                currency: currency.map(str::to_owned),
            });
        }
        Ok(())
    }

    pub(super) fn finish(
        self,
        options: StockSourceOptions,
        sheets: Vec<String>,
        last_row: u32,
    ) -> Result<StockSourceTable, CoreError> {
        let table = StockSourceTable {
            sheets,
            options,
            empty_rows: last_row - self.rows.len() as u32,
            rows: self.rows,
        };
        if !fits_json(&table, MAX_TABLE_BYTES) {
            return Err(table_too_large());
        }
        Ok(table)
    }
}
