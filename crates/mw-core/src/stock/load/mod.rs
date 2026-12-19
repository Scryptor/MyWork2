//! Импорт прайса. Исходная таблица не зависит от сопоставления полей.
mod source;
mod table;
mod xlsx;

pub use table::{
    StockSourceCell, StockSourceCellKind, StockSourceDelimiter, StockSourceEncoding,
    StockSourceFormat, StockSourceOptions, StockSourceRow, StockSourceTable,
};
