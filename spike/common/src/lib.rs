//! Shared by the spikes: re-exports the real design tokens from `syzygy-core`, plus a
//! deterministic fake package list and the benchmark recorder every UI spike reports with.

pub mod bench;
pub mod data;

pub use syzygy_core::design::*;
