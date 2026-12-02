# Architecture Audit — Custom, Modular, Self-Contained Engineering Directive

Audit of PromptForge Local v0.2.0 against SEAN's architecture directive
(2026-12-01). Verdict per objective, with evidence in the tree.

## 1. Surgical modularity & isolated failure domains — MET

- Workspace of three crates with strict boundaries:
  `promptforge-core` (engines), `promptforge-platform` (OS bindings),
  `promptforge-local` (UI + CLI shell).
- Core has no UI and no FFI imports; platform has no business logic;
  the app holds presentation state only.
- Failure isolation: directory watching runs on its own threads and can
  only post a message; clipboard and folder-picker failures return
  status text; a lost Direct2D device target is rebuilt, not crashed on;
  the indexer reports through `CoreError::Index`.

## 2. Zero dependency bloat & total ownership — MET, with registered exceptions

- Removed in v0.2.0: eframe, egui, arboard, notify, tray-icon,
  global-hotkey, rfd — plus their transitive trees (the v0.1.2
  `cargo audit` findings in quick-xml/glib/zbus came from that tree and
  are gone with it).
- Remaining dependencies are few, purposeful, and registered in
  `docs/DEPENDENCIES.md` (SQLite via rusqlite, regex, blake3, serde,
  toml, uuid, windows-sys for flat Win32 APIs). Reimplementing SQLite or
  a regex engine in-house would be less safe, not more self-contained.
- Zero telemetry, zero network code, zero accounts — there is no
  networking API anywhere in the dependency set.
- Direct2D/DirectWrite COM vtables are hand-declared in
  `crates/platform/src/d2d.rs` (windows-sys ships none), each slot index
  documented against the SDK headers.

## 3. Headless testability & deterministic diagnostics — MET

- Every engine is exercised by unit tests that run on any OS
  (`cargo test --workspace` on Linux passes; the GUI crate compiles to
  stubs off-Windows).
- The full CLI runs headlessly through the same command registry as the
  GUI, so behaviour is script-verifiable end to end.
- Errors are typed (`CoreError` per module) with plain-English Display
  text; status lines in the UI come from those errors verbatim.

## 4. Cohesive UX & unified command architecture — MET

- Layout, rendering, theming, and the text editor are custom code on
  Direct2D/DirectWrite; both palettes (Gruvbox Red, High Contrast Red)
  are hand-defined token sets.
- One `Command` enum in core is the only way anything mutates the
  library: toolbar buttons, keyboard shortcuts (Ctrl+Enter, Ctrl+S,
  Ctrl+N, Ctrl+F, Ctrl+Shift+E, F5), tray menu items, and every CLI verb
  dispatch through `Ops::dispatch`.
- The UI renders immutable `Snapshot` values returned by core and never
  issues a query or write itself.

## 5. Plugin-like internal extensibility — MET for the seams that exist

- Output formats are a closed enum with one `format_packet` entry point;
  guard rules are a table (`builtin_rules()`) plus user regex rules from
  config; watch folders are data, not code. New scanners/formatters plug
  into those tables without touching the UI.

## Guardrails

- **Narrow interfaces:** UI ↔ core is commands + snapshots only.
- **FFI quarantine:** `grep -r "unsafe" crates/core/src` returns nothing
  outside string literals in seed data; all real `unsafe` lives in
  `crates/platform`.
- **Typed errors:** `CoreError::{Db, Config, Index, Export, NotFound}`;
  no `unwrap`/`expect` on production paths outside tests.

## Known limitations (honest)

- Windows runtime of the new UI is **Unverified** until SEAN runs it —
  the vtable indices are header-checked and the target compiles/links,
  but only a real Windows session proves the drawing paths.
- Editor syntax highlighting is line-based (comment lines tinted);
  token-level highlighting from v0.1.1 has not been re-implemented yet.
- The tray icon uses the stock application icon; the custom `.ico`
  resource from v0.1.x is not wired into the hand-rolled build yet.
