# Changelog

## [0.1.2] — Unreleased

Security pass (audit fixes):

- File export (`INJECT_CONTEXT.md`, CLI `--export`) now redacts secrets by default, exactly like clipboard copy; all outbound paths share one payload builder. The GUI's main Copy button and `Ctrl+Enter` also redact now (they previously copied raw); unredacted copying remains only via the explicitly labelled **Copy As-Is (Unredacted)** button and the new CLI `--no-redact` flag.
- `rusqlite` upgraded 0.32 → 0.43 (bundled SQLite; FTS5 verified by the test suite).
- Guard scanner strengthened: entropy heuristic for unprefixed high-entropy strings, a pluggable rule table, and user-defined regex rules via `custom_secret_patterns` in `config.toml`.
- Clipboard access on Linux/Wayland is bounded by a 3-second worker-thread timeout; a timeout reports a status message instead of freezing the window.
- Instance lock now stores PID + timestamp; stale locks (dead PID, unreadable, or older than 24 hours) are reclaimed with a warning, and `Drop` only removes a lock the process still owns.
- Database open runs `PRAGMA quick_check` and warns (without touching data) on failure; README/SECURITY document protecting the `data/` directory with OS permissions. New `SECURITY.md`.

## [0.1.1] — 2026-12-01

- Layout fix: the editor column no longer overflows the right window edge; Title, Tags, Language, and Stack fields have explicit widths, and the search box and Task Goal field are full, visible inputs with hint text.
- Settings gains a native Windows folder picker (**Browse for Folder...**) for watch paths, alongside typed paths.
- The code editor now syntax-highlights comments, strings, keywords, and numbers in the active theme's palette.
- `Ctrl+S` saves the snippet being edited.

## [0.1.0] — 2026-12-01

- First build: offline Rust snippet manager with SQLite + FTS5 storage, watched-folder indexing with marker and Markdown extraction, Injection Tray with token-budget ring, three deterministic export formats, secret/path guard with redaction, tray icon, and `Ctrl+Alt+Space` global hotkey.
