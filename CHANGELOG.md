# Changelog

## [0.1.1] — 2026-12-01

- Layout fix: the editor column no longer overflows the right window edge; Title, Tags, Language, and Stack fields have explicit widths, and the search box and Task Goal field are full, visible inputs with hint text.
- Settings gains a native Windows folder picker (**Browse for Folder...**) for watch paths, alongside typed paths.
- The code editor now syntax-highlights comments, strings, keywords, and numbers in the active theme's palette.
- `Ctrl+S` saves the snippet being edited.

## [0.1.0] — 2026-12-01

- First build: offline Rust snippet manager with SQLite + FTS5 storage, watched-folder indexing with marker and Markdown extraction, Injection Tray with token-budget ring, three deterministic export formats, secret/path guard with redaction, tray icon, and `Ctrl+Alt+Space` global hotkey.
