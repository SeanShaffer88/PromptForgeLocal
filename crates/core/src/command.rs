//! Unified command architecture. Every user interaction — toolbar
//! button, keyboard shortcut, tray menu, context menu, CLI verb — is a
//! [`Command`] dispatched through [`Ops::dispatch`]. UI layers never touch
//! the database or config directly; they send commands and render the
//! immutable [`Snapshot`] they get back.

use crate::config::AppConfig;
use crate::db::{Db, Snippet, SortMode};
use crate::error::{db_err, CoreError, CoreResult};
use crate::formatter::OutputFormat;
use crate::{indexer, payload};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Rescan,
    CreateSnippet {
        title: String,
        language: String,
        stack: String,
        code: String,
    },
    UpdateSnippet {
        snippet: Snippet,
    },
    DeleteSnippet {
        id: String,
    },
    SetPinned {
        id: String,
        pinned: bool,
    },
    KeepAsManual {
        id: String,
    },
    /// Build a payload for the clipboard. Redacted unless the caller
    /// explicitly passes `redacted: false` (the UI labels that button
    /// "Copy As-Is (Unredacted)").
    CopyPayload {
        ids: Vec<String>,
        format: OutputFormat,
        goal: String,
        redacted: bool,
    },
    /// Build a payload and write it to a file. Always redacted — there is
    /// deliberately no unredacted file-export command.
    ExportToFile {
        ids: Vec<String>,
        format: OutputFormat,
        goal: String,
        path: PathBuf,
    },
    AddWatchPath {
        path: String,
    },
    RemoveWatchPath {
        path: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// A plain status line for the user.
    Message(String),
    /// Text the caller should place on the clipboard.
    ClipboardText(String),
    /// A payload was written to this path.
    WroteFile(PathBuf),
}

/// Immutable view of the library the UI renders from.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub snippets: Vec<Snippet>,
    pub stack_counts: Vec<(String, i64)>,
    pub tags: Vec<String>,
}

/// The operations layer: owns the database and config, executes commands.
pub struct Ops {
    pub db: Db,
    pub config: AppConfig,
}

impl Ops {
    pub fn open() -> CoreResult<Ops> {
        let config = AppConfig::load();
        let db = Db::open(&AppConfig::db_path()).map_err(db_err)?;
        Ok(Ops { db, config })
    }

    pub fn snapshot(
        &self,
        query: &str,
        stack: Option<&str>,
        tag: Option<&str>,
    ) -> CoreResult<Snapshot> {
        // `list` returns stale and fresh alike; the UI badges stale rows.
        let snippets = self
            .db
            .list(query, stack, tag, false, false, SortMode::PinnedRecent)
            .map_err(db_err)?;
        Ok(Snapshot {
            snippets,
            stack_counts: self.db.stack_counts().map_err(db_err)?,
            tags: self.db.all_tags().map_err(db_err)?,
        })
    }

    fn snippets_for(&self, ids: &[String]) -> CoreResult<Vec<Snippet>> {
        let mut out = Vec::new();
        for id in ids {
            match self.db.get(id).map_err(db_err)? {
                Some(s) => out.push(s),
                None => return Err(CoreError::NotFound(id.clone())),
            }
        }
        Ok(out)
    }

    pub fn dispatch(&mut self, cmd: Command) -> CoreResult<Outcome> {
        match cmd {
            Command::Rescan => {
                let (changed, skipped) = indexer::scan_paths(&self.db, &self.config.watch_paths)
                    .map_err(CoreError::Index)?;
                Ok(Outcome::Message(format!(
                    "Rescan done: {changed} added or updated, {skipped} unchanged."
                )))
            }
            Command::CreateSnippet {
                title,
                language,
                stack,
                code,
            } => {
                let s = Snippet::new_manual(&title, &language, &stack, &code);
                self.db.upsert(&s).map_err(db_err)?;
                Ok(Outcome::Message(format!("Created “{title}”.")))
            }
            Command::UpdateSnippet { snippet } => {
                self.db.upsert(&snippet).map_err(db_err)?;
                Ok(Outcome::Message(format!("Saved “{}”.", snippet.title)))
            }
            Command::DeleteSnippet { id } => {
                self.db.delete(&id).map_err(db_err)?;
                Ok(Outcome::Message("Snippet deleted.".to_string()))
            }
            Command::SetPinned { id, pinned } => {
                self.db.set_pinned(&id, pinned).map_err(db_err)?;
                Ok(Outcome::Message(if pinned {
                    "Pinned.".to_string()
                } else {
                    "Unpinned.".to_string()
                }))
            }
            Command::KeepAsManual { id } => {
                self.db.keep_as_manual(&id).map_err(db_err)?;
                Ok(Outcome::Message(
                    "Kept as a manual snippet (source marked stale-safe).".to_string(),
                ))
            }
            Command::CopyPayload {
                ids,
                format,
                goal,
                redacted,
            } => {
                let snippets = self.snippets_for(&ids)?;
                let text = payload::build_outbound(
                    format,
                    &snippets,
                    &goal,
                    &self.config.custom_secret_patterns,
                    redacted,
                );
                if !ids.is_empty() {
                    let used: Vec<String> = ids.clone();
                    let _ = self.db.increment_use(&used);
                }
                Ok(Outcome::ClipboardText(text))
            }
            Command::ExportToFile {
                ids,
                format,
                goal,
                path,
            } => {
                let snippets = self.snippets_for(&ids)?;
                let text = payload::build_outbound(
                    format,
                    &snippets,
                    &goal,
                    &self.config.custom_secret_patterns,
                    true,
                );
                std::fs::write(&path, text)
                    .map_err(|e| CoreError::Export(format!("{}: {e}", path.display())))?;
                Ok(Outcome::WroteFile(path))
            }
            Command::AddWatchPath { path } => {
                if !self.config.watch_paths.contains(&path) {
                    self.config.watch_paths.push(path.clone());
                    self.config.save().map_err(CoreError::Config)?;
                }
                Ok(Outcome::Message(format!("Watching {path}")))
            }
            Command::RemoveWatchPath { path } => {
                self.config.watch_paths.retain(|p| p != &path);
                self.config.save().map_err(CoreError::Config)?;
                Ok(Outcome::Message(format!("Stopped watching {path}")))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_ops() -> Ops {
        Ops {
            db: Db::open_in_memory().expect("db"),
            config: AppConfig::default(),
        }
    }

    #[test]
    fn create_copy_delete_roundtrip_through_dispatch() {
        let mut ops = test_ops();
        ops.dispatch(Command::CreateSnippet {
            title: "Key".into(),
            language: "rust".into(),
            stack: "general".into(),
            code: "let k = \"sk-abcdefghijklmnopqrst\";".into(),
        })
        .expect("create");
        // The library is seeded with starter snippets; find ours by title.
        let snap = ops.snapshot("", None, None).expect("snap");
        let mine: Vec<_> = snap.snippets.iter().filter(|s| s.title == "Key").collect();
        assert_eq!(mine.len(), 1);
        let id = mine[0].id.clone();
        let out = ops
            .dispatch(Command::CopyPayload {
                ids: vec![id.clone()],
                format: OutputFormat::MinimalRaw,
                goal: String::new(),
                redacted: true,
            })
            .expect("copy");
        match out {
            Outcome::ClipboardText(t) => {
                assert!(t.contains("[REDACTED_SECRET]"), "got {t}");
                assert!(!t.contains("sk-abcdefghijklmnopqrst"));
            }
            other => panic!("expected clipboard text, got {other:?}"),
        }
        ops.dispatch(Command::DeleteSnippet { id: id.clone() })
            .expect("delete");
        let snap = ops.snapshot("", None, None).expect("snap2");
        assert!(snap.snippets.iter().all(|s| s.id != id));
    }

    #[test]
    fn export_command_always_redacts() {
        let mut ops = test_ops();
        ops.dispatch(Command::CreateSnippet {
            title: "K".into(),
            language: "rust".into(),
            stack: "general".into(),
            code: "token = \"Xk9Qm2ZvLp8Rt4NwHs7Jd3Fg6Bc1Ay5E\"".into(),
        })
        .expect("create");
        let snap = ops.snapshot("", None, None).expect("snap");
        let id = snap
            .snippets
            .iter()
            .find(|s| s.title == "K")
            .expect("created snippet present")
            .id
            .clone();
        let path = std::env::temp_dir().join(format!("pf-cmd-export-{}.md", std::process::id()));
        let out = ops
            .dispatch(Command::ExportToFile {
                ids: vec![id],
                format: OutputFormat::Markdown,
                goal: String::new(),
                path: path.clone(),
            })
            .expect("export");
        assert!(matches!(out, Outcome::WroteFile(_)));
        let written = std::fs::read_to_string(&path).expect("read");
        assert!(written.contains("[REDACTED_SECRET]"), "got {written}");
        assert!(!written.contains("Xk9Qm2ZvLp8Rt4NwHs7Jd3Fg6Bc1Ay5E"));
        let _ = std::fs::remove_file(path);
    }
}
