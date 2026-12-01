# Security

PromptForge Local is 100% offline: no network code, no accounts, no telemetry. This page records the security behaviour that follows from that design.

## Redaction is the default on every outbound path

Anything that leaves the app — clipboard copies and file exports — passes through the guard redactor by default:

- **Copy to Clipboard** (`Ctrl+Enter`) copies the redacted packet.
- **Write INJECT_CONTEXT.md** (`Ctrl+Shift+E`) always writes the redacted packet. There is no unredacted file export.
- **CLI `--export`** redacts by default for both `--out` files and stdout.
- The only unredacted path is the explicitly labelled **Copy As-Is (Unredacted)** button in the Injection Tray, and the CLI's explicit `--no-redact` flag. Both exist for payloads you have personally verified.

Clipboard, file export, and the CLI all build their payload through one shared function, so the paths cannot silently diverge.

## The guard scanner

The guard combines:

- Named regex rules for known shapes: `sk-…` / `ghp_…` / `AIza…` / `AKIA…` API keys, `Bearer …` tokens, `.env`-style `KEY=`/`TOKEN=`/`SECRET=`/`PASSWORD=` assignments, and `C:\Users\<name>` profile paths.
- An entropy heuristic for unprefixed secrets: tokens of 20+ characters with mixed character classes and Shannon entropy ≥ 4.5 bits/char, tuned to ignore long lowercase identifiers, file paths, and repeated characters.
- Your own rules: add regex patterns to `custom_secret_patterns` in `config.toml` and they apply to scanning and redaction everywhere. Invalid patterns are ignored, never fatal.

Redaction replaces secrets with `[REDACTED_SECRET]` and user profile paths with `%USERPROFILE%`.

## Protect the `data/` directory

Snippets can contain sensitive code, and the database is a plain local SQLite file (`data/snippets.db`) with no encryption. Protect it with OS-level permissions:

- Keep the app's folder (and especially `data/`) readable only by your own Windows user account.
- Do not sync `data/` to shared or cloud folders unless you accept that the snippets go with it.
- On database open the app runs SQLite's `PRAGMA quick_check`; a failure logs a warning and leaves the file untouched — it never deletes or rewrites your data on suspicion.

## Instance lock

`data/instance.lock` records the owning PID and a timestamp. A lock left behind by a crash is reclaimed automatically when its PID is no longer running, when it is unreadable, or when it is older than 24 hours; a warning is printed when that happens. A lock held by a live process blocks a second launch. The lock file is removed on exit only by the process that owns it.

## Clipboard timeouts

On Linux/Wayland, clipboard access runs on a worker thread with a 3-second timeout so a misbehaving compositor cannot freeze the window; a timeout surfaces as a status message. Windows clipboard behaviour is unchanged.

## Reporting

Found a security issue? Open a GitHub issue in this repository describing the problem. There is no telemetry or remote endpoint to report to — by design.
