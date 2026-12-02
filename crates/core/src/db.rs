//! SQLite storage: schema, WAL mode, FTS5 virtual table + sync triggers,
//! CRUD, usage counters, and pin/stale management.

use rusqlite::{params, Connection};
use serde::Serialize;
use std::path::Path;

use crate::formatter::estimate_tokens;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Snippet {
    pub id: String,
    pub title: String,
    pub language: String,
    pub stack: String,
    pub tags: Vec<String>,
    pub note: String,
    pub code: String,
    pub source_path: Option<String>,
    pub line_start: Option<i64>,
    pub token_est: i64,
    pub content_hash: String,
    pub is_stale: bool,
    pub pinned: bool,
    pub use_count: i64,
    pub updated_at: i64,
}

impl Snippet {
    pub fn new_manual(title: &str, language: &str, stack: &str, code: &str) -> Snippet {
        let mut s = Snippet {
            id: uuid::Uuid::new_v4().to_string(),
            title: title.to_string(),
            language: language.to_string(),
            stack: stack.to_string(),
            tags: Vec::new(),
            note: String::new(),
            code: code.to_string(),
            source_path: None,
            line_start: None,
            token_est: 0,
            content_hash: String::new(),
            is_stale: false,
            pinned: false,
            use_count: 0,
            updated_at: now_secs(),
        };
        s.refresh_hash_and_tokens();
        s
    }

    pub fn refresh_hash_and_tokens(&mut self) {
        self.token_est = estimate_tokens(&self.code);
        let mut hasher_input = self.code.clone();
        hasher_input.push('\n');
        hasher_input.push_str(&self.note);
        self.content_hash = blake3::hash(hasher_input.as_bytes()).to_hex().to_string();
        self.updated_at = now_secs();
    }
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortMode {
    PinnedRecent,
    MostUsed,
    Alphabetical,
}

impl SortMode {
    pub fn label(self) -> &'static str {
        match self {
            SortMode::PinnedRecent => "Pinned & Recent",
            SortMode::MostUsed => "Most Used",
            SortMode::Alphabetical => "Alphabetical",
        }
    }
    fn order_sql(self) -> &'static str {
        match self {
            SortMode::PinnedRecent => "pinned DESC, updated_at DESC",
            SortMode::MostUsed => "pinned DESC, use_count DESC, updated_at DESC",
            SortMode::Alphabetical => "pinned DESC, title COLLATE NOCASE ASC",
        }
    }
}

pub struct Db {
    conn: Connection,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS snippets (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    language TEXT NOT NULL,
    stack TEXT NOT NULL DEFAULT 'general',
    tags TEXT NOT NULL DEFAULT '[]',
    note TEXT NOT NULL DEFAULT '',
    code TEXT NOT NULL,
    source_path TEXT NULL,
    line_start INTEGER NULL,
    token_est INTEGER NOT NULL,
    content_hash TEXT NOT NULL,
    is_stale INTEGER NOT NULL DEFAULT 0,
    pinned INTEGER NOT NULL DEFAULT 0,
    use_count INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL
);
CREATE VIRTUAL TABLE IF NOT EXISTS snippets_fts USING fts5(
    title, stack, tags, note, code,
    content='snippets', content_rowid='rowid'
);
CREATE TRIGGER IF NOT EXISTS snippets_ai AFTER INSERT ON snippets BEGIN
    INSERT INTO snippets_fts(rowid, title, stack, tags, note, code)
    VALUES (new.rowid, new.title, new.stack, new.tags, new.note, new.code);
END;
CREATE TRIGGER IF NOT EXISTS snippets_ad AFTER DELETE ON snippets BEGIN
    INSERT INTO snippets_fts(snippets_fts, rowid, title, stack, tags, note, code)
    VALUES ('delete', old.rowid, old.title, old.stack, old.tags, old.note, old.code);
END;
CREATE TRIGGER IF NOT EXISTS snippets_au AFTER UPDATE ON snippets BEGIN
    INSERT INTO snippets_fts(snippets_fts, rowid, title, stack, tags, note, code)
    VALUES ('delete', old.rowid, old.title, old.stack, old.tags, old.note, old.code);
    INSERT INTO snippets_fts(rowid, title, stack, tags, note, code)
    VALUES (new.rowid, new.title, new.stack, new.tags, new.note, new.code);
END;
";

fn row_to_snippet(row: &rusqlite::Row<'_>) -> rusqlite::Result<Snippet> {
    let tags_text: String = row.get("tags")?;
    let tags: Vec<String> = serde_json::from_str(&tags_text).unwrap_or_default();
    Ok(Snippet {
        id: row.get("id")?,
        title: row.get("title")?,
        language: row.get("language")?,
        stack: row.get("stack")?,
        tags,
        note: row.get("note")?,
        code: row.get("code")?,
        source_path: row.get("source_path")?,
        line_start: row.get("line_start")?,
        token_est: row.get("token_est")?,
        content_hash: row.get("content_hash")?,
        is_stale: row.get::<_, i64>("is_stale")? != 0,
        pinned: row.get::<_, i64>("pinned")? != 0,
        use_count: row.get("use_count")?,
        updated_at: row.get("updated_at")?,
    })
}

const COLS: &str = "id,title,language,stack,tags,note,code,source_path,line_start,token_est,content_hash,is_stale,pinned,use_count,updated_at";

impl Db {
    pub fn open(path: &Path) -> Result<Db, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        let db = Db { conn };
        db.init()?;
        if !db.integrity_ok() {
            // Warn only: never delete or rewrite user data on suspicion.
            eprintln!(
                "Warning: database integrity check failed for {}.                  The file was left untouched; consider restoring from a backup.",
                path.display()
            );
        }
        Ok(db)
    }

    /// Lightweight SQLite integrity check (`PRAGMA quick_check`).
    pub fn integrity_ok(&self) -> bool {
        self.conn
            .query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))
            .map(|result| result == "ok")
            .unwrap_or(false)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Db, String> {
        let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
        let db = Db { conn };
        db.init()?;
        Ok(db)
    }

    fn init(&self) -> Result<(), String> {
        self.conn
            .execute_batch("PRAGMA journal_mode=WAL;")
            .map_err(|e| e.to_string())?;
        let count: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='snippets'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let first_creation = count == 0;
        self.conn.execute_batch(SCHEMA).map_err(|e| e.to_string())?;
        if first_creation {
            self.seed()?;
        }
        Ok(())
    }

    fn seed(&self) -> Result<(), String> {
        let seeds: [(&str, &str, &str, &str, &str); 4] = [
            (
                "Rust windows-sys error handling",
                "rust",
                "win32-egui",
                "Check the HRESULT / last error at the boundary and turn it into a plain message; never unwrap a Win32 call in a hot path.",
                "use windows_sys::Win32::Foundation::GetLastError;\n\npub fn last_error_message(action: &str) -> String {\n    let code = unsafe { GetLastError() };\n    format!(\"{action} failed (Windows error {code})\")\n}",
            ),
            (
                "Godot 4.7 safe signal connection",
                "gdscript",
                "godot-4.7",
                "Connect with a Callable and check is_connected first so re-entering a scene never double-connects.",
                "func _ready() -> void:\n    var cb := Callable(self, \"_on_pressed\")\n    if not pressed.is_connected(cb):\n        pressed.connect(cb)\n\nfunc _on_pressed() -> void:\n    pass",
            ),
            (
                "WoW Lua event frame boilerplate",
                "lua",
                "wow-addon",
                "One frame, RegisterEvent per event, SetScript OnEvent with the event name as the second argument.",
                "local frame = CreateFrame(\"Frame\")\nframe:RegisterEvent(\"PLAYER_LOGIN\")\nframe:SetScript(\"OnEvent\", function(self, event, ...)\n    if event == \"PLAYER_LOGIN\" then\n        -- init here\n    end\nend)",
            ),
            (
                "Tampermonkey DOM observer pattern",
                "javascript",
                "userscript",
                "Observe once on document.body with subtree+childList; disconnect in your callback when the target appears to avoid a permanent observer.",
                "const observer = new MutationObserver(() => {\n  const el = document.querySelector('.target');\n  if (el) {\n    observer.disconnect();\n    // work with el here\n  }\n});\nobserver.observe(document.body, { childList: true, subtree: true });",
            ),
        ];
        for (title, lang, stack, note, code) in seeds {
            let mut s = Snippet::new_manual(title, lang, stack, code);
            s.note = note.to_string();
            s.tags = vec!["starter".to_string()];
            s.refresh_hash_and_tokens();
            self.upsert(&s)?;
        }
        Ok(())
    }

    pub fn upsert(&self, s: &Snippet) -> Result<(), String> {
        let tags = serde_json::to_string(&s.tags).map_err(|e| e.to_string())?;
        self.conn
            .execute(
                "INSERT INTO snippets (id,title,language,stack,tags,note,code,source_path,line_start,token_est,content_hash,is_stale,pinned,use_count,updated_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)
                 ON CONFLICT(id) DO UPDATE SET title=excluded.title, language=excluded.language, stack=excluded.stack,
                   tags=excluded.tags, note=excluded.note, code=excluded.code, source_path=excluded.source_path,
                   line_start=excluded.line_start, token_est=excluded.token_est, content_hash=excluded.content_hash,
                   is_stale=excluded.is_stale, pinned=excluded.pinned, use_count=excluded.use_count, updated_at=excluded.updated_at",
                params![s.id, s.title, s.language, s.stack, tags, s.note, s.code, s.source_path, s.line_start,
                        s.token_est, s.content_hash, s.is_stale as i64, s.pinned as i64, s.use_count, s.updated_at],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get(&self, id: &str) -> Result<Option<Snippet>, String> {
        let mut stmt = self
            .conn
            .prepare(&format!("SELECT {COLS} FROM snippets WHERE id=?1"))
            .map_err(|e| e.to_string())?;
        let mut rows = stmt.query(params![id]).map_err(|e| e.to_string())?;
        match rows.next().map_err(|e| e.to_string())? {
            Some(row) => Ok(Some(row_to_snippet(row).map_err(|e| e.to_string())?)),
            None => Ok(None),
        }
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM snippets WHERE id=?1", params![id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn find_by_source_title(
        &self,
        source_path: &str,
        title: &str,
    ) -> Result<Option<Snippet>, String> {
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT {COLS} FROM snippets WHERE source_path=?1 AND title=?2"
            ))
            .map_err(|e| e.to_string())?;
        let mut rows = stmt
            .query(params![source_path, title])
            .map_err(|e| e.to_string())?;
        match rows.next().map_err(|e| e.to_string())? {
            Some(row) => Ok(Some(row_to_snippet(row).map_err(|e| e.to_string())?)),
            None => Ok(None),
        }
    }

    pub fn list(
        &self,
        query: &str,
        stack: Option<&str>,
        tag: Option<&str>,
        pinned_only: bool,
        stale_only: bool,
        sort: SortMode,
    ) -> Result<Vec<Snippet>, String> {
        let mut sql = format!("SELECT {COLS} FROM snippets");
        let mut clauses: Vec<String> = Vec::new();
        let mut args: Vec<String> = Vec::new();
        if !query.trim().is_empty() {
            sql = format!(
                "SELECT {COLS} FROM snippets WHERE rowid IN (SELECT rowid FROM snippets_fts WHERE snippets_fts MATCH ?1)"
            );
            // FTS query: quote each term so user punctuation cannot break MATCH.
            let fts = query
                .split_whitespace()
                .map(|t| format!("\"{}\"", t.replace('"', "")))
                .collect::<Vec<_>>()
                .join(" ");
            args.push(fts);
            if let Some(st) = stack {
                clauses.push(format!("stack='{}'", st.replace('\'', "''")));
            }
        } else if let Some(st) = stack {
            clauses.push(format!("stack='{}'", st.replace('\'', "''")));
        }
        if pinned_only {
            clauses.push("pinned=1".to_string());
        }
        if stale_only {
            clauses.push("is_stale=1".to_string());
        }
        if !clauses.is_empty() {
            if sql.contains("WHERE") {
                sql.push_str(&format!(" AND {}", clauses.join(" AND ")));
            } else {
                sql.push_str(&format!(" WHERE {}", clauses.join(" AND ")));
            }
        }
        sql.push_str(&format!(" ORDER BY {}", sort.order_sql()));
        let mut stmt = self.conn.prepare(&sql).map_err(|e| e.to_string())?;
        let rows = if args.is_empty() {
            stmt.query_map([], row_to_snippet)
        } else {
            stmt.query_map(params![args[0]], row_to_snippet)
        }
        .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            let s = r.map_err(|e| e.to_string())?;
            if let Some(t) = tag {
                if !s.tags.iter().any(|x| x == t) {
                    continue;
                }
            }
            out.push(s);
        }
        Ok(out)
    }

    pub fn all(&self) -> Result<Vec<Snippet>, String> {
        self.list("", None, None, false, false, SortMode::PinnedRecent)
    }

    pub fn stack_counts(&self) -> Result<Vec<(String, i64)>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT stack, COUNT(*) FROM snippets GROUP BY stack ORDER BY stack")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn all_tags(&self) -> Result<Vec<String>, String> {
        let mut tags: Vec<String> = self.all()?.into_iter().flat_map(|s| s.tags).collect();
        tags.sort();
        tags.dedup();
        Ok(tags)
    }

    pub fn increment_use(&self, ids: &[String]) -> Result<(), String> {
        for id in ids {
            self.conn
                .execute(
                    "UPDATE snippets SET use_count = use_count + 1 WHERE id=?1",
                    params![id],
                )
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn set_pinned(&self, id: &str, pinned: bool) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE snippets SET pinned=?2 WHERE id=?1",
                params![id, pinned as i64],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn set_stale_for_source(&self, source_path: &str, stale: bool) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE snippets SET is_stale=?2 WHERE source_path=?1",
                params![source_path, stale as i64],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Mark every indexed snippet whose source file no longer exists as stale.
    pub fn mark_missing_sources_stale(&self) -> Result<usize, String> {
        let all = self.all()?;
        let mut n = 0;
        for s in all {
            if let Some(p) = &s.source_path {
                if !Path::new(p).exists() && !s.is_stale {
                    self.set_stale_for_source(p, true)?;
                    n += 1;
                }
            }
        }
        Ok(n)
    }

    pub fn keep_as_manual(&self, id: &str) -> Result<(), String> {
        self.conn
            .execute(
                "UPDATE snippets SET source_path=NULL, line_start=NULL, is_stale=0 WHERE id=?1",
                params![id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_and_fts_search() {
        let db = Db::open_in_memory().expect("db");
        let all = db.all().expect("list");
        assert_eq!(all.len(), 4);
        let hits = db
            .list(
                "windows-sys",
                None,
                None,
                false,
                false,
                SortMode::PinnedRecent,
            )
            .expect("search");
        assert!(!hits.is_empty());
    }

    #[test]
    fn crud_pin_and_use_count() {
        let db = Db::open_in_memory().expect("db");
        let mut s = Snippet::new_manual("Mine", "rust", "general", "fn x() {}");
        s.tags = vec!["a".to_string()];
        db.upsert(&s).expect("upsert");
        db.set_pinned(&s.id, true).expect("pin");
        db.increment_use(&[s.id.clone()]).expect("use");
        let got = db.get(&s.id).expect("get").expect("some");
        assert!(got.pinned);
        assert_eq!(got.use_count, 1);
        db.delete(&s.id).expect("delete");
        assert!(db.get(&s.id).expect("get").is_none());
    }
}

#[cfg(test)]
mod integrity_tests {
    use super::*;

    #[test]
    fn integrity_ok_on_healthy_db() {
        let db = Db::open_in_memory().expect("open in-memory db");
        assert!(db.integrity_ok());
    }
}
