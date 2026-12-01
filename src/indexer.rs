//! Watched-folder indexing: recursive walker, `notify` watcher, marker and
//! Markdown extraction, blake3 dedupe, and stale-source handling.

use crate::db::{Db, Snippet};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

pub const SUPPORTED_EXTS: [&str; 9] = ["rs", "gd", "lua", "js", "ts", "py", "toml", "json", "md"];

#[derive(Debug, Clone, PartialEq)]
pub struct Extracted {
    pub title: String,
    pub language: String,
    pub stack: String,
    pub tags: Vec<String>,
    pub note: String,
    pub code: String,
    pub source_path: String,
    pub line_start: i64,
}

fn language_for_ext(ext: &str) -> &'static str {
    match ext {
        "rs" => "rust",
        "gd" => "gdscript",
        "lua" => "lua",
        "js" => "javascript",
        "ts" => "typescript",
        "py" => "python",
        "toml" => "toml",
        "json" => "json",
        "md" => "markdown",
        _ => "text",
    }
}

fn parse_marker_header(header: &str) -> (String, String, Vec<String>, String) {
    // `<Title> | stack=<stack> | tags=<a,b> | note=<note>`
    let mut parts = header.split('|').map(|p| p.trim());
    let title = parts.next().unwrap_or("Untitled snippet").to_string();
    let mut stack = "general".to_string();
    let mut tags = Vec::new();
    let mut note = String::new();
    for part in parts {
        if let Some(v) = part.strip_prefix("stack=") {
            stack = v.trim().to_string();
        } else if let Some(v) = part.strip_prefix("tags=") {
            tags = v
                .split(',')
                .map(|t| t.trim().to_ascii_lowercase())
                .filter(|t| !t.is_empty())
                .collect();
        } else if let Some(v) = part.strip_prefix("note=") {
            note = v.trim().to_string();
        }
    }
    (title, stack, tags, note)
}

/// Extract `@snippet:` blocks and Markdown fenced blocks from file content.
pub fn extract_from_content(path: &Path, content: &str) -> Vec<Extracted> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let source = path.to_string_lossy().to_string();
    if ext == "md" {
        return extract_markdown(&source, content);
    }
    let prefixes: [&str; 3] = ["//", "#", "--"];
    let mut out = Vec::new();
    let lines: Vec<&str> = content.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim();
        let mut header: Option<&str> = None;
        for p in prefixes {
            if let Some(rest) = line.strip_prefix(p) {
                if let Some(h) = rest.trim().strip_prefix("@snippet:") {
                    header = Some(h.trim());
                    break;
                }
            }
        }
        if let Some(h) = header {
            let (title, stack, tags, note) = parse_marker_header(h);
            let start_line = (i + 2) as i64; // first code line, 1-based
            let mut code_lines: Vec<&str> = Vec::new();
            i += 1;
            while i < lines.len() {
                let l = lines[i].trim();
                let is_end = prefixes.iter().any(|p| {
                    l.strip_prefix(p)
                        .map(|r| r.trim().starts_with("@endsnippet"))
                        .unwrap_or(false)
                });
                if is_end {
                    break;
                }
                code_lines.push(lines[i]);
                i += 1;
            }
            let code = code_lines.join("\n").trim_end().to_string();
            if !code.trim().is_empty() {
                out.push(Extracted {
                    title,
                    language: language_for_ext(&ext).to_string(),
                    stack,
                    tags,
                    note,
                    code,
                    source_path: source.clone(),
                    line_start: start_line,
                });
            }
        }
        i += 1;
    }
    out
}

fn extract_markdown(source: &str, content: &str) -> Vec<Extracted> {
    let lines: Vec<&str> = content.lines().collect();
    let mut out = Vec::new();
    let mut title: Option<String> = None;
    let mut note = String::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim();
        if let Some(h) = line.strip_prefix("### ") {
            title = Some(h.trim().to_string());
            note = String::new();
        } else if let Some(n) = line.strip_prefix("> Note:") {
            note = n.trim().to_string();
        } else if line.starts_with("```") && line.len() > 3 {
            let lang = line.trim_start_matches('`').trim().to_string();
            let start = (i + 2) as i64;
            let mut code = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                code.push(lines[i]);
                i += 1;
            }
            if let Some(t) = &title {
                let code_text = code.join("\n").trim_end().to_string();
                if !code_text.trim().is_empty() {
                    out.push(Extracted {
                        title: t.clone(),
                        language: if lang.is_empty() {
                            "markdown".to_string()
                        } else {
                            lang
                        },
                        stack: "general".to_string(),
                        tags: Vec::new(),
                        note: note.clone(),
                        code: code_text,
                        source_path: source.to_string(),
                        line_start: start,
                    });
                }
            }
        }
        i += 1;
    }
    out
}

pub fn walk_files(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            if name.starts_with('.') || name == "target" || name == "node_modules" {
                continue;
            }
            walk_files(&path, out);
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            if SUPPORTED_EXTS.contains(&ext.to_ascii_lowercase().as_str()) {
                out.push(path);
            }
        }
    }
}

/// Scan watch paths, upsert new/changed extracts, mark missing sources stale.
/// Returns `(added_or_updated, skipped_unchanged)`.
pub fn scan_paths(db: &Db, watch_paths: &[String]) -> Result<(usize, usize), String> {
    let mut files = Vec::new();
    for raw in watch_paths {
        let p = PathBuf::from(raw);
        if p.is_file() {
            files.push(p);
        } else if p.is_dir() {
            walk_files(&p, &mut files);
        }
    }
    let mut changed = 0;
    let mut skipped = 0;
    let mut seen_sources: Vec<String> = Vec::new();
    for file in &files {
        let Ok(content) = std::fs::read_to_string(file) else {
            continue;
        };
        let source = file.to_string_lossy().to_string();
        seen_sources.push(source.clone());
        for ex in extract_from_content(file, &content) {
            match db.find_by_source_title(&ex.source_path, &ex.title)? {
                Some(existing) => {
                    let mut probe = existing.clone();
                    probe.code = ex.code.clone();
                    probe.note = ex.note.clone();
                    probe.refresh_hash_and_tokens();
                    if probe.content_hash == existing.content_hash && !existing.is_stale {
                        skipped += 1;
                    } else {
                        let mut updated = existing;
                        updated.code = ex.code;
                        updated.note = ex.note;
                        updated.tags = ex.tags;
                        updated.stack = ex.stack;
                        updated.language = ex.language;
                        updated.line_start = Some(ex.line_start);
                        updated.is_stale = false;
                        updated.refresh_hash_and_tokens();
                        db.upsert(&updated)?;
                        changed += 1;
                    }
                }
                None => {
                    let mut s = Snippet::new_manual(&ex.title, &ex.language, &ex.stack, &ex.code);
                    s.note = ex.note;
                    s.tags = ex.tags;
                    s.source_path = Some(ex.source_path);
                    s.line_start = Some(ex.line_start);
                    s.refresh_hash_and_tokens();
                    db.upsert(&s)?;
                    changed += 1;
                }
            }
        }
    }
    // Any indexed source under a watched root that was not seen is stale.
    for s in db.all()? {
        if let Some(src) = &s.source_path {
            if !seen_sources.contains(src) && !Path::new(src).exists() {
                db.set_stale_for_source(src, true)?;
            }
        }
    }
    Ok((changed, skipped))
}

/// Filesystem watcher over the watch paths. Events arrive on the receiver;
/// the UI polls it and rescans, keeping startup and the UI thread responsive.
pub struct FolderWatcher {
    _watcher: RecommendedWatcher,
    pub receiver: Receiver<Result<notify::Event, notify::Error>>,
}

pub fn watch_paths(watch_paths: &[String]) -> Result<FolderWatcher, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let mut watcher = notify::recommended_watcher(move |res| {
        let _ = tx.send(res);
    })
    .map_err(|e| e.to_string())?;
    for raw in watch_paths {
        let p = PathBuf::from(raw);
        if p.exists() {
            watcher
                .watch(&p, RecursiveMode::Recursive)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(FolderWatcher {
        _watcher: watcher,
        receiver: rx,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marker_extraction() {
        let content = "// @snippet: My Block | stack=win32-egui | tags=rust,win32 | note=watch out\nfn a() {}\nfn b() {}\n// @endsnippet\n";
        let out = extract_from_content(Path::new("x.rs"), content);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].title, "My Block");
        assert_eq!(out[0].stack, "win32-egui");
        assert_eq!(out[0].tags, vec!["rust", "win32"]);
        assert!(out[0].code.contains("fn a()"));
    }

    #[test]
    fn markdown_extraction() {
        let content = "### Title One\n> Note: be careful\n```lua\nprint(1)\n```\n";
        let out = extract_from_content(Path::new("x.md"), content);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].language, "lua");
        assert_eq!(out[0].note, "be careful");
    }

    #[test]
    fn scan_dedupes_and_marks_stale() {
        let dir = std::env::temp_dir().join(format!("pf-idx-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let file = dir.join("a.py");
        std::fs::write(
            &file,
            "# @snippet: Py Block | stack=general\nprint(1)\n# @endsnippet\n",
        )
        .expect("write");
        let db = Db::open_in_memory().expect("db");
        let (changed, _) = scan_paths(&db, &[dir.to_string_lossy().to_string()]).expect("scan");
        assert_eq!(changed, 1);
        let (_, skipped) = scan_paths(&db, &[dir.to_string_lossy().to_string()]).expect("rescan");
        assert_eq!(skipped, 1);
        std::fs::remove_file(&file).expect("rm");
        db.mark_missing_sources_stale().expect("stale");
        let stale = db
            .list(
                "",
                None,
                None,
                false,
                true,
                crate::db::SortMode::PinnedRecent,
            )
            .expect("list");
        assert_eq!(stale.len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
