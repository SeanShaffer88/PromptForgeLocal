//! Per-module typed errors. Every core module reports failures through
//! [`CoreError`] so callers (UI, CLI) can surface plain-English feedback
//! and pick safe fallbacks — no panics, no swallowed errors.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoreError {
    /// Storage layer (SQLite open/query/write, integrity).
    Db(String),
    /// Config load/save/validation.
    Config(String),
    /// Folder indexing / scanning.
    Index(String),
    /// Payload building or file export.
    Export(String),
    /// The requested snippet does not exist.
    NotFound(String),
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CoreError::Db(m) => write!(f, "Database problem: {m}"),
            CoreError::Config(m) => write!(f, "Config problem: {m}"),
            CoreError::Index(m) => write!(f, "Indexing problem: {m}"),
            CoreError::Export(m) => write!(f, "Export problem: {m}"),
            CoreError::NotFound(id) => write!(f, "Snippet not found: {id}"),
        }
    }
}

impl std::error::Error for CoreError {}

/// Map a storage-layer string error into the typed boundary error.
pub(crate) fn db_err(e: String) -> CoreError {
    CoreError::Db(e)
}

pub type CoreResult<T> = Result<T, CoreError>;
