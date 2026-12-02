//! PromptForge Local core: storage, secret guard, formatting, indexing,
//! config, and the unified command registry. This crate has no UI and no
//! platform FFI — it is fully headless-testable, and the CLI and GUI are
//! both thin shells over [`command::Ops::dispatch`].

pub mod command;
pub mod config;
pub mod db;
pub mod error;
pub mod formatter;
pub mod guard;
pub mod indexer;
pub mod payload;

pub use command::{Command, Ops, Outcome, Snapshot};
pub use error::{CoreError, CoreResult};
