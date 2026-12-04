#![forbid(unsafe_code)]
//! The performance tools: `perfreport` (numbers from the engine's perf logs, compared between runs) and
//! `perfrun` (runs a performance suite: a sandbox user folder per cell, the game started with the perf log on,
//! then the report).

pub mod analysis;
pub mod entry;
pub mod error;
pub mod generator;
pub mod ini;
pub mod label;
pub mod log;
pub mod markdown;
pub mod report_cli;
pub mod run;
pub mod run_cli;
pub mod sample;
pub mod sandbox;
pub mod stats;
pub mod suite;

pub use error::{Error, Result};

/// Process creation flag that keeps a console window from opening.
#[cfg(windows)]
pub(crate) const NO_WINDOW: u32 = 0x0800_0000;
