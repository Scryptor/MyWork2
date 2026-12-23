//! Допуск и наблюдение разделены. Единственный вход для исполнителей —
//! ApprovedRun<Hardware>. Отчёт и синтетические датчики такого типа не дают.
pub mod guard;
pub mod limits;
pub mod profile;
pub mod series;

pub use guard::*;
pub use limits::*;
pub use profile::*;
pub use series::*;
mod cpu;
pub(crate) mod gpu;
mod memory;
pub mod workers;
pub use cpu::{Block, BlockResult, verify_block};
pub use gpu::selected_adapter;
pub use memory::{memory_budget, reserve_memory};
pub use workers::*;
