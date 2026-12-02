# PromptForge Local

## TL;DR

PromptForge Local is a free, 100% offline, zero-telemetry Windows 11 desktop snippet manager written in Rust. It indexes local code blocks from your own folders, keeps them in a local SQLite database with full-text search, and formats queued snippets into a clean context packet you can paste into Claude, Claude Code, ChatGPT, Codex, Cline, or a local Ollama / DeepSeek workflow. No network, no account, no telemetry — ever.


## Architecture (v0.2.0)

Ground-up rewrite under the Custom, Modular, Self-Contained Engineering directive: the UI is hand-drawn Direct2D/DirectWrite on a hand-written Win32 layer (no UI framework), split into `promptforge-core` (headless engines + one command registry for GUI and CLI alike), `promptforge-platform` (all OS/FFI code quarantined), and the app shell. Full audit: `docs/ARCHITECTURE_AUDIT.md`; dependency register: `docs/DEPENDENCIES.md`.

## What it does

- **Manual snippets** — create, edit, duplicate, pin, and delete snippets in the app.
- **Watched folders** — index `.rs`, `.gd`, `.lua`, `.js`, `.ts`, `.py`, `.toml`, `.json`, and `.md` files from folders you choose.
- **Marker extraction** — pull blocks marked `// @snippet:` / `# @snippet:` / `-- @snippet:` … `@endsnippet` out of source files, and fenced code blocks under `### Title` headings out of Markdown.
- **Full-text search** — instant SQLite FTS5 search over title, stack, tags, notes, and code.
- **Injection Tray** — queue snippets, reorder them, add a Task Goal, and watch a circular token-budget ring (default target 4,000 tokens, adjustable 1,000–32,000).
- **Three output formats** — Claude / ChatGPT Markdown, Agent XML (for Claude Code / Codex / Cline), and Minimal Raw.
- **Secret & path guard** — before you copy, a local scan flags API keys, bearer tokens, `.env` secrets, and hard-coded `C:\Users\<name>\` paths, with one-click **Redact & Copy**.
- **Stale-source safety** — if an indexed file is deleted or moved, its snippet is marked `[Stale Source]` instead of being silently deleted. You choose **Keep as Manual** or **Remove**.
- **Tray + hotkey** — minimize to the Windows notification area and summon the app with `Ctrl+Alt+Space`.

## Screenshots

![PromptForge Local running on Windows 11](docs/images/promptforge-main.jpg)

*Real capture from a Windows 11 machine (v0.1.0 UI; the v0.1.1 layout pass widened the search and editor fields).*

## Install

Download `PromptForgeLocal-v0.1.2-x64-Setup.exe` or `PromptForgeLocal-v0.1.2-x64-Portable.zip` from GitHub Releases, or build from source:

```powershell
cargo build --release
```

The portable build is a single executable. It stores its state only in `./data/snippets.db` and `./config.toml` next to the executable.

## Usage

1. Launch the app — four starter snippets are seeded on first run so it is useful immediately.
2. Add watch folders in Settings, or paste snippets manually with **+ New Snippet**.
3. Search, filter by stack or tag, and press **+ Queue** on the snippets you want.
4. In the Injection Tray, set a Task Goal, pick a format, check the guard pill, then:
   - **Copy to Clipboard** — `Ctrl+Enter`
   - **Write INJECT_CONTEXT.md** — `Ctrl+Shift+E` (path configurable in Settings / `config.toml`)

### Command line

Every window capability is also available from the command line:

```text
promptforge-local --help
promptforge-local --headless --scan                 Rescan watch folders and exit
promptforge-local --list [--json]                    List snippets
promptforge-local --search "<query>" [--json]        Full-text search
promptforge-local --export --format markdown|xml|raw [--goal "<goal>"] [--out <path>] [--no-redact]
promptforge-local --version
```

## Configuration

`config.toml` (created next to the executable; see the sample in this repo):

| Key | Meaning |
| :--- | :--- |
| `watch_paths` | Folders indexed for snippets |
| `active_workspace_export_path` | Where **Write INJECT_CONTEXT.md** writes (default `./INJECT_CONTEXT.md`) |
| `token_budget_target` | Token budget ring target, 1,000–32,000 (default 4,000) |
| `theme_mode` | `gruvbox` or `contrast` |
| `minimize_to_tray` | Hide to the notification area on minimize/close |
| `global_hotkey` | Summon shortcut (default `Ctrl+Alt+Space`) |

## Privacy

100% offline. There are no network crates, no HTTP client, no analytics, and no telemetry in the dependency tree. The database and config never leave your machine.

## Architecture

| Module | Responsibility |
| :--- | :--- |
| `src/main.rs` | Bootstrap, single-instance guard, tray + global hotkey lifecycle, CLI |
| `src/config.rs` | `config.toml` load/save with `schema_version` |
| `src/db.rs` | SQLite schema (WAL), FTS5 table + sync triggers, CRUD, seeds |
| `src/indexer.rs` | Folder walker + `notify` watcher, marker / Markdown extraction, dedupe + stale handling |
| `src/formatter.rs` | The three output templates and the token estimator (`ceil(chars / 3.8)`) |
| `src/guard.rs` | Secret / sensitive-path scanner and redaction |
| `src/ui.rs` | Three-column layout, Injection Tray, token ring, themes, tooltips |

## License

MIT — see `LICENSE`.

## Security

- **Redaction by default everywhere:** clipboard copies, `INJECT_CONTEXT.md` exports, and CLI `--export` all pass through the guard redactor. The only unredacted paths are the explicitly labelled **Copy As-Is (Unredacted)** button and the CLI `--no-redact` flag. File exports are always redacted.
- **Guard scanner:** named regex rules for known key/token shapes, an entropy heuristic for unprefixed high-entropy strings, plus your own regex rules via `custom_secret_patterns` in `config.toml`.
- **Protect `data/`:** snippets may contain sensitive code and the SQLite database is unencrypted — keep the app folder readable only by your user account. The app runs a SQLite integrity check on open and only warns on failure; it never deletes your data.
- **Instance lock:** `data/instance.lock` holds the owning PID + timestamp; stale locks (dead PID, unreadable, or older than 24 hours) are reclaimed with a warning instead of blocking startup forever.

Full details: [SECURITY.md](SECURITY.md).
