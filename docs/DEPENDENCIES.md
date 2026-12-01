# Dependency register

Every external crate, why it is here, and how we would leave it (Elite §6).

| Crate | Used for | Licence | Exit sketch |
| :--- | :--- | :--- | :--- |
| `eframe` / `egui` | Desktop GUI (spec-mandated) | MIT / Apache-2.0 | The whole UI is egui; leaving means a new UI layer over the same `db` / `indexer` / `formatter` / `guard` operations |
| `rusqlite` (bundled) | Embedded SQLite + FTS5 (spec-mandated) | MIT | Database is a plain SQLite file; any SQLite client can read it |
| `notify` | Watched-folder events (spec-mandated) | MIT / Apache-2.0 | Replace with a timed rescan; the scan operation itself is watcher-independent |
| `arboard` | Clipboard (spec-mandated) | MIT / Apache-2.0 | Small surface: one `set_text` call in `ui.rs` |
| `tray-icon` | Windows tray icon (spec-mandated, Windows-only dep) | MIT / Apache-2.0 | Windows-only module in `ui.rs`; removing it drops tray behaviour only |
| `global-hotkey` | `Ctrl+Alt+Space` summon (spec-mandated, Windows-only dep) | MIT / Apache-2.0 | Same seam as `tray-icon` |
| `rfd` | Native folder picker in Settings (Windows-only dep, added v0.1.1) | MIT | One call in Settings; typed paths keep working if it is removed |
| `serde` / `serde_json` / `toml` | Config + tag serialization (spec-mandated) | MIT / Apache-2.0 | Config format is documented TOML; tags are a JSON array in one column |
| `blake3` | Content hashing / dedupe (spec-mandated) | Apache-2.0 / CC0 | Hash values are opaque strings in the DB; swapping the hasher only re-indexes |
| `regex` | Guard scanner (spec-mandated) | MIT / Apache-2.0 | Patterns live in `guard.rs` only |
| `uuid` | Snippet IDs (spec-mandated) | MIT / Apache-2.0 | IDs are opaque strings |

No network crates are present, and none may be added: the app is 100% offline by design.
