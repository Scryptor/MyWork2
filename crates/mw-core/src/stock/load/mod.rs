//! Импорт прайса. Исходная таблица не зависит от сопоставления полей.
mod apply;
mod match_rows;
mod preview;
mod source;
mod table;
mod types;
mod xlsx;

pub use table::{
    StockSourceCell, StockSourceCellKind, StockSourceDelimiter, StockSourceEncoding,
    StockSourceFormat, StockSourceOptions, StockSourceRow, StockSourceTable,
};
pub use types::*;
