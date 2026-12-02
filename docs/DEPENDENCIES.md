# Dependency register

Every external crate, why it is here, and how we would leave it (Elite §6).
v0.2.0 removed the entire UI-framework stack; what remains is the floor.

| Crate | Used for | Licence | Exit sketch |
| :--- | :--- | :--- | :--- |
| `rusqlite` (bundled) | Embedded SQLite + FTS5 storage engine | MIT | Database is a plain SQLite file; any SQLite client can read it. Reimplementing SQLite in-house was rejected as unsafe. |
| `regex` | Guard secret scanner (built-in + user rules) | MIT / Apache-2.0 | Patterns live in core `guard.rs` only; a hand-rolled matcher for this fixed rule set is feasible if ever required. |
| `blake3` | Content hashing / dedupe | Apache-2.0 / CC0 | Hash values are opaque strings in the DB; swapping the hasher only re-indexes. |
| `serde` / `serde_json` / `toml` | Config file + tag serialization, CLI `--json` | MIT / Apache-2.0 | Config format is documented TOML; tags are a JSON array in one column. |
| `uuid` | Snippet IDs | MIT / Apache-2.0 | IDs are opaque strings; a timestamp+counter generator could replace it. |
| `windows-sys` | Flat Win32 APIs only (window, clipboard, tray, hotkey, watcher) — platform crate, Windows-only | MIT / Apache-2.0 | Bindings are mechanical; Direct2D/DirectWrite COM vtables are already hand-declared in `d2d.rs`, so a full hand-rolled binding set is a known-size job. |

## Removed in v0.2.0

`eframe`, `egui`, `arboard`, `notify`, `tray-icon`, `global-hotkey`, `rfd`
— replaced by the hand-written platform crate (Win32 + Direct2D/DirectWrite)
and core-owned scanning. This also removed the transitive tree that carried
the v0.1.2 `cargo audit` findings (quick-xml, glib, zbus family).

No network crates are present, and none may be added: the app is 100% offline by design.
