# Changelog

## [0.2.6] - 2026-12-01

### Fixed
- Snippet rows couldn't be clicked: the list's background hit area was registered after the per-row hits, and hit-testing scans newest-first, so the background shadowed every row and its tray checkbox. The background now registers first and rows win, as intended.

## [0.2.5] - 2026-12-01

### Fixed
- The real crash: the v0.2.3/v0.2.4 builds died inside the first paint. The vtable indices are now extracted mechanically from the SDK headers instead of hand-counted (DrawText 27, DrawTextLayout 28, Clear 47, BeginDraw 48, EndDraw 49, GetSize 53, Resize 58; TextLayout GetMetrics 60, HitTestPoint 64, HitTestTextPosition 65). Two earlier hand-counted maps were each off by one in different places — one produced the blank window, the next produced the crash.

## [0.2.4] - 2026-12-01

### Added
- Session logger: `run.log` beside the exe records timestamped startup milestones, every UI action, errors, and panics — with API keys, passwords, and tokens redacted by the secret guard before anything is written.
- Exit handler: if the program exits due to an error or an unhandled crash, `run.log` opens automatically in your default text editor. A clean exit leaves it on disk unopened.

## [0.2.3] — Unreleased

- **Critical fix:** the v0.2 window opened blank on real hardware — several hand-declared Direct2D/DirectWrite vtable indices were off by one (DrawBitmap sits between FillOpacityMask and DrawText), so `EndDraw` was never actually called and no frame was ever presented. All indices re-counted against the SDK layout (DrawText 28, DrawTextLayout 29, Clear 46, BeginDraw 47, EndDraw 48, GetSize 52, HwndResize 57; TextLayout GetMetrics 45, HitTestPoint 47, HitTestTextPosition 48).
- The app now writes `promptforge.log` beside its config (startup, graphics init, first presented frame, EndDraw failures) so a broken start leaves evidence; render-target creation failures surface in the status line instead of being swallowed.

## [0.2.2] — 2026-12-01

Final release of the v0.2 line: no functional changes. Carries the token-level highlighting and embedded icon from 0.2.1, plus CI maintenance (actions/checkout v5, clearing the Node 20 deprecation warning).

## [0.2.1] — 2026-12-01

- Token-level syntax highlighting in the editor: comments, strings, keywords, and numbers are coloured per theme (Gruvbox / High Contrast), replacing the line-based comment tinting.
- Custom application icon (Gruvbox prompt glyph) embedded into the executable and used for the window and tray icon, with the stock icon as fallback when the resource is not linked.

## [0.2.0] — 2026-12-01

Ground-up rewrite under the Custom, Modular, Self-Contained Engineering directive:

- **Custom UI from scratch:** the egui/eframe front end is gone. The window is hand-drawn Direct2D/DirectWrite on a hand-written Win32 layer — own layout, own text editor (caret, selection, scrolling), own list, own token ring, Gruvbox Red + High Contrast Red palettes. No UI framework.
- **Workspace architecture:** `promptforge-core` (storage, guard, formatter, indexer, config — no UI, no FFI, headless-tested), `promptforge-platform` (every `unsafe` block and OS call quarantined here: window, clipboard, tray, hotkey, folder picker, directory watcher, instance lock), and the app binary.
- **Unified command architecture:** every interaction — buttons, shortcuts, tray menu, CLI verbs — dispatches through one `Command` registry in core; the UI renders immutable snapshots and never touches the database directly.
- **Typed errors:** core reports `CoreError` variants per module instead of stringly errors at the boundary.
- **Dependencies removed:** eframe, egui, arboard, notify, tray-icon, global-hotkey, rfd (and their transitive trees). Direct2D/DirectWrite COM vtables are declared by hand because windows-sys ships none. Remaining dependencies are registered in `docs/DEPENDENCIES.md` with justifications.
- All 0.1.2 security behaviour is preserved: redaction by default on every outbound path, entropy-strengthened guard, quick_check on open, stale-lock reclaim.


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
