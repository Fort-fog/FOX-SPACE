//! Shared read-only analysis engine for the command-line and desktop applications.

mod duplicates;
mod engine;
mod scan;

pub mod report;

pub use engine::{Mode, Options, Progress, analyze};
