# Known limitations

- Windows runtime behaviour (tray icon, global hotkey, clipboard on a real Windows 11 desktop) is Unverified until a Windows run proves it; the code is gated by tests plus host and Windows-target builds.
- The tray menu and hotkey are polled from the UI loop; if the OS reserves `Ctrl+Alt+Space`, change `global_hotkey` in `config.toml` and restart.
- Token counts are estimates (`ceil(char_count / 3.8)`), not a model tokenizer.
- The guard is a pattern scanner, not a guarantee: review flagged and unflagged payloads before sharing them anywhere.
