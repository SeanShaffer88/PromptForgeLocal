//! PromptForge Local — offline snippet manager.
//!
//! v0.2.0 architecture (per the Custom, Modular, Self-Contained
//! directive): the GUI is hand-drawn Direct2D on a hand-written Win32
//! layer (`promptforge-platform`); all state changes flow through the
//! core command registry (`promptforge_core::Ops::dispatch`); the UI
//! renders immutable snapshots and never touches the database directly.
//! No network, no accounts, no telemetry — ever.

#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
use promptforge_core::config::AppConfig;
use promptforge_core::formatter::OutputFormat;
use promptforge_core::{Command, Ops, Outcome};

#[cfg(windows)]
mod gui {
    use super::*;
    use promptforge_core::config::ThemeMode;
    use promptforge_core::db::Snippet;
    use promptforge_core::formatter::estimate_tokens;
    use promptforge_platform::d2d::{ColorF, D2d, Point2F, RectF, Target, TextFormat};
    use promptforge_platform::{
        pick_folder, register_toggle_hotkey, set_clipboard_text, unregister_toggle_hotkey,
        watch_paths, ClipboardOutcome, Event, Handler, InstanceLock, TrayMenu, Watcher, Window,
    };
    use std::collections::BTreeSet;

    // ------------------------------------------------------------------
    // Palette (Gruvbox Red dark + High Contrast Red).
    // ------------------------------------------------------------------
    #[derive(Clone, Copy)]
    pub struct Palette {
        pub bg: ColorF,
        pub panel: ColorF,
        pub panel_alt: ColorF,
        pub text: ColorF,
        pub muted: ColorF,
        pub faint: ColorF,
        pub accent: ColorF,
        pub accent_dim: ColorF,
        pub border: ColorF,
        pub selection: ColorF,
        pub field: ColorF,
        pub warn: ColorF,
        pub string: ColorF,
        pub keyword: ColorF,
        pub number: ColorF,
    }

    pub fn palette(theme: ThemeMode) -> Palette {
        match theme {
            ThemeMode::Contrast => Palette {
                bg: ColorF::from_hex(0x000000),
                panel: ColorF::from_hex(0x0a0a0a),
                panel_alt: ColorF::from_hex(0x1a1a1a),
                text: ColorF::from_hex(0xffffff),
                muted: ColorF::from_hex(0xd6d6d6),
                faint: ColorF::from_hex(0x9a9a9a),
                accent: ColorF::from_hex(0xff3b30),
                accent_dim: ColorF::from_hex(0x8f1d17),
                border: ColorF::from_hex(0xffffff),
                selection: ColorF::from_hex(0x3d0000),
                field: ColorF::from_hex(0x101010),
                warn: ColorF::from_hex(0xffd60a),
                string: ColorF::from_hex(0x00ff88),
                keyword: ColorF::from_hex(0xffff00),
                number: ColorF::from_hex(0x00ffff),
            },
            _ => Palette {
                bg: ColorF::from_hex(0x1d2021),
                panel: ColorF::from_hex(0x282828),
                panel_alt: ColorF::from_hex(0x32302f),
                text: ColorF::from_hex(0xebdbb2),
                muted: ColorF::from_hex(0xbcbcbc),
                faint: ColorF::from_hex(0x8b8b93),
                accent: ColorF::from_hex(0xfb4934),
                accent_dim: ColorF::from_hex(0xcc241d),
                border: ColorF::from_hex(0x504945),
                selection: ColorF::from_hex(0x3c3836),
                field: ColorF::from_hex(0x1d2021),
                warn: ColorF::from_hex(0xfabd2f),
                string: ColorF::from_hex(0xb8bb26),
                keyword: ColorF::from_hex(0xfe8019),
                number: ColorF::from_hex(0xd3869b),
            },
        }
    }

    // ------------------------------------------------------------------
    // TextEdit: a minimal hand-rolled text editor state. Positions are
    // char indices; conversion to DirectWrite UTF-16 offsets happens at
    // layout time.
    // ------------------------------------------------------------------
    #[derive(Default)]
    pub struct TextEdit {
        pub text: String,
        pub caret: usize, // char index
        pub anchor: Option<usize>,
        pub scroll_y: f32, // pixels (multiline)
    }

    impl TextEdit {
        pub fn set_text(&mut self, text: &str) {
            self.text = text.to_string();
            self.caret = 0;
            self.anchor = None;
            self.scroll_y = 0.0;
        }
        pub fn char_len(&self) -> usize {
            self.text.chars().count()
        }
        fn byte_of(&self, char_idx: usize) -> usize {
            self.text
                .char_indices()
                .nth(char_idx)
                .map(|(b, _)| b)
                .unwrap_or(self.text.len())
        }
        pub fn utf16_of(&self, char_idx: usize) -> u32 {
            self.text
                .chars()
                .take(char_idx)
                .map(|c| c.len_utf16())
                .sum::<usize>() as u32
        }
        pub fn char_of_utf16(&self, utf16_idx: u32) -> usize {
            let mut acc = 0usize;
            for (i, c) in self.text.chars().enumerate() {
                if acc >= utf16_idx as usize {
                    return i;
                }
                acc += c.len_utf16();
            }
            self.char_len()
        }
        pub fn selection(&self) -> Option<(usize, usize)> {
            let a = self.anchor?;
            if a == self.caret {
                None
            } else if a < self.caret {
                Some((a, self.caret))
            } else {
                Some((self.caret, a))
            }
        }
        fn delete_selection(&mut self) -> bool {
            if let Some((lo, hi)) = self.selection() {
                let (b0, b1) = (self.byte_of(lo), self.byte_of(hi));
                self.text.replace_range(b0..b1, "");
                self.caret = lo;
                self.anchor = None;
                true
            } else {
                false
            }
        }
        pub fn insert(&mut self, s: &str) {
            self.delete_selection();
            let b = self.byte_of(self.caret);
            self.text.insert_str(b, s);
            self.caret += s.chars().count();
            self.anchor = None;
        }
        pub fn backspace(&mut self) {
            if self.delete_selection() {
                return;
            }
            if self.caret > 0 {
                let (b0, b1) = (self.byte_of(self.caret - 1), self.byte_of(self.caret));
                self.text.replace_range(b0..b1, "");
                self.caret -= 1;
            }
        }
        pub fn delete_forward(&mut self) {
            if self.delete_selection() {
                return;
            }
            if self.caret < self.char_len() {
                let (b0, b1) = (self.byte_of(self.caret), self.byte_of(self.caret + 1));
                self.text.replace_range(b0..b1, "");
            }
        }
        pub fn move_to(&mut self, pos: usize, extend: bool) {
            if extend {
                if self.anchor.is_none() {
                    self.anchor = Some(self.caret);
                }
            } else {
                self.anchor = None;
            }
            self.caret = pos.min(self.char_len());
        }
        pub fn line_bounds(&self, pos: usize) -> (usize, usize) {
            let chars: Vec<char> = self.text.chars().collect();
            let mut lo = pos.min(chars.len());
            while lo > 0 && chars[lo - 1] != '\n' {
                lo -= 1;
            }
            let mut hi = pos.min(chars.len());
            while hi < chars.len() && chars[hi] != '\n' {
                hi += 1;
            }
            (lo, hi)
        }
        pub fn move_vertical(&mut self, dir: i32, extend: bool) {
            let (lo, _hi) = self.line_bounds(self.caret);
            let col = self.caret - lo;
            let lines: Vec<&str> = self.text.split('\n').collect();
            let mut char_pos = 0usize;
            let mut line_idx = 0usize;
            for (i, line) in lines.iter().enumerate() {
                let line_chars = line.chars().count();
                if char_pos + line_chars >= self.caret {
                    line_idx = i;
                    break;
                }
                char_pos += line_chars + 1;
            }
            let target = line_idx as i32 + dir;
            if target < 0 || target as usize >= lines.len() {
                return;
            }
            let target = target as usize;
            let mut pos = 0usize;
            for line in lines.iter().take(target) {
                pos += line.chars().count() + 1;
            }
            let target_len = lines[target].chars().count();
            self.move_to(pos + col.min(target_len), extend);
        }
    }

    // ------------------------------------------------------------------
    // UI actions: everything clickable maps to one of these; state
    // changes that touch the library become core Commands.
    // ------------------------------------------------------------------
    #[derive(Clone, Debug, PartialEq)]
    pub enum Action {
        FocusSearch,
        FocusGoal,
        FocusTitle,
        SelectStack(Option<String>),
        SelectTag(Option<String>),
        SelectSnippet(String),
        ToggleTray(String),
        Button(&'static str),
        EditorArea,
        ListArea,
    }

    #[derive(Clone, Copy, PartialEq)]
    pub enum Focus {
        None,
        Search,
        Goal,
        Title,
        Code,
    }

    pub struct App {
        pub ops: Ops,
        pub snapshot: promptforge_core::Snapshot,
        pub status: String,
        pub search: TextEdit,
        pub goal: TextEdit,
        pub title: TextEdit,
        pub code: TextEdit,
        pub focus: Focus,
        pub stack_filter: Option<String>,
        pub tag_filter: Option<String>,
        pub selected_id: Option<String>,
        pub tray_ids: BTreeSet<String>,
        pub format: OutputFormat,
        pub list_scroll: f32,
        pub hits: Vec<(RectF, Action)>,
        pub mouse: (f32, f32),
        pub d2d: Option<D2d>,
        pub target: Option<Target>,
        pub fmt_ui: Option<TextFormat>,
        pub fmt_ui_bold: Option<TextFormat>,
        pub fmt_mono: Option<TextFormat>,
        pub fmt_small: Option<TextFormat>,
        pub code_rect: RectF,
        pub list_rect: RectF,
        pub dragging: bool,
        pub tray_icon: Option<TrayMenu>,
        pub watcher: Option<Watcher>,
        /// RAII guard: held for the app's lifetime, removes the lock
        /// file on drop. Never read directly.
        pub _lock: Option<InstanceLock>,
        pub logged_first_frame: bool,
        pub started: bool,
    }

    pub const TRAY_MENU_OPEN: u32 = 1001;
    pub const TRAY_MENU_QUIT: u32 = 1002;
    pub const TIMER_DEBOUNCE: u32 = 7;

    #[derive(Clone, Copy, PartialEq, Debug)]
    pub enum SpanKind {
        Plain,
        Comment,
        Str,
        Keyword,
        Number,
    }

    const KEYWORDS: &[&str] = &[
        "fn",
        "let",
        "mut",
        "pub",
        "struct",
        "enum",
        "impl",
        "trait",
        "use",
        "mod",
        "const",
        "static",
        "if",
        "else",
        "match",
        "for",
        "while",
        "loop",
        "return",
        "in",
        "move",
        "ref",
        "where",
        "type",
        "async",
        "await",
        "self",
        "Self",
        "true",
        "false",
        "function",
        "end",
        "local",
        "then",
        "do",
        "class",
        "extends",
        "var",
        "new",
        "void",
        "int",
        "string",
        "bool",
        "def",
        "import",
        "from",
        "print",
        "nil",
        "null",
        "undefined",
    ];

    /// Split one source line into highlight spans (byte ranges + kind).
    /// Handles // and -- line comments, # comments at line start, quoted
    /// strings with backslash escapes, numbers, and a keyword set shared
    /// by the languages snippets are usually written in.
    pub fn highlight_spans(line: &str) -> Vec<(usize, usize, SpanKind)> {
        let b = line.as_bytes();
        let mut spans: Vec<(usize, usize, SpanKind)> = Vec::new();
        fn push(spans: &mut Vec<(usize, usize, SpanKind)>, from: usize, to: usize, kind: SpanKind) {
            if to > from {
                if let Some(last) = spans.last_mut() {
                    if last.2 == kind && last.1 == from {
                        last.1 = to;
                        return;
                    }
                }
                spans.push((from, to, kind));
            }
        }
        let mut i = 0usize;
        let mut plain_from = 0usize;
        while i < b.len() {
            let c = b[i] as char;
            let comment = (c == '/' && i + 1 < b.len() && b[i + 1] == b'/')
                || (c == '-' && i + 1 < b.len() && b[i + 1] == b'-')
                || (c == '#' && line[..i].trim().is_empty());
            if comment {
                push(&mut spans, plain_from, i, SpanKind::Plain);
                push(&mut spans, i, b.len(), SpanKind::Comment);
                return spans;
            }
            if c == '"' || c == '\'' || c == '`' {
                push(&mut spans, plain_from, i, SpanKind::Plain);
                let quote = b[i];
                let mut j = i + 1;
                while j < b.len() {
                    if b[j] == b'\\' {
                        j += 2;
                        continue;
                    }
                    if b[j] == quote {
                        j += 1;
                        break;
                    }
                    j += 1;
                }
                let end = j.min(b.len());
                push(&mut spans, i, end, SpanKind::Str);
                i = end;
                plain_from = end;
                continue;
            }
            if c.is_ascii_digit()
                && (i == 0 || (!(b[i - 1] as char).is_alphanumeric() && b[i - 1] != b'_'))
            {
                push(&mut spans, plain_from, i, SpanKind::Plain);
                let mut j = i;
                while j < b.len()
                    && ((b[j] as char).is_alphanumeric() || b[j] == b'.' || b[j] == b'_')
                {
                    j += 1;
                }
                push(&mut spans, i, j, SpanKind::Number);
                i = j;
                plain_from = j;
                continue;
            }
            if c.is_alphabetic() || c == '_' {
                let mut j = i;
                while j < b.len() && ((b[j] as char).is_alphanumeric() || b[j] == b'_') {
                    j += 1;
                }
                if KEYWORDS.contains(&&line[i..j]) {
                    push(&mut spans, plain_from, i, SpanKind::Plain);
                    push(&mut spans, i, j, SpanKind::Keyword);
                    plain_from = j;
                }
                i = j;
                continue;
            }
            i += 1;
        }
        push(&mut spans, plain_from, b.len(), SpanKind::Plain);
        spans
    }

    impl App {
        pub fn new(lock: Option<InstanceLock>) -> Result<App, String> {
            let ops = Ops::open().map_err(|e| e.to_string())?;
            let snapshot = ops.snapshot("", None, None).map_err(|e| e.to_string())?;
            Ok(App {
                ops,
                snapshot,
                status: "Ready.".to_string(),
                search: TextEdit::default(),
                goal: TextEdit::default(),
                title: TextEdit::default(),
                code: TextEdit::default(),
                focus: Focus::None,
                stack_filter: None,
                tag_filter: None,
                selected_id: None,
                tray_ids: BTreeSet::new(),
                format: OutputFormat::Markdown,
                list_scroll: 0.0,
                hits: Vec::new(),
                mouse: (0.0, 0.0),
                d2d: None,
                target: None,
                fmt_ui: None,
                fmt_ui_bold: None,
                fmt_mono: None,
                fmt_small: None,
                code_rect: RectF::default(),
                list_rect: RectF::default(),
                dragging: false,
                tray_icon: None,
                watcher: None,
                _lock: lock,
                logged_first_frame: false,
                started: false,
            })
        }

        pub fn refresh(&mut self) {
            let q = self.search.text.clone();
            match self
                .ops
                .snapshot(&q, self.stack_filter.as_deref(), self.tag_filter.as_deref())
            {
                Ok(s) => self.snapshot = s,
                Err(e) => self.status = e.to_string(),
            }
        }

        pub fn run(&mut self, cmd: Command) -> Option<Outcome> {
            match self.ops.dispatch(cmd) {
                Ok(out) => Some(out),
                Err(e) => {
                    self.status = e.to_string();
                    None
                }
            }
        }

        pub fn set_status_from(&mut self, out: Outcome, win: &Window) {
            match out {
                Outcome::Message(m) => self.status = m,
                Outcome::ClipboardText(text) => match set_clipboard_text(&text) {
                    ClipboardOutcome::Set => {
                        self.status = "Copied to clipboard (redacted by default).".to_string()
                    }
                    ClipboardOutcome::Failed(m) => self.status = m,
                },
                Outcome::WroteFile(p) => self.status = format!("Wrote {} (redacted).", p.display()),
            }
            win.invalidate();
        }

        pub fn selected_snippet(&self) -> Option<&Snippet> {
            let id = self.selected_id.as_ref()?;
            self.snapshot.snippets.iter().find(|s| &s.id == id)
        }

        pub fn load_into_editor(&mut self, id: &str) {
            if let Ok(Some(s)) = self.ops.db.get(id) {
                self.title.set_text(&s.title);
                self.code.set_text(&s.code);
                self.selected_id = Some(id.to_string());
            }
        }

        pub fn save_editor(&mut self, win: &Window) {
            if let Some(id) = self.selected_id.clone() {
                if let Ok(Some(mut s)) = self.ops.db.get(&id) {
                    s.title = self.title.text.clone();
                    s.code = self.code.text.clone();
                    s.refresh_hash_and_tokens();
                    if let Some(out) = self.run(Command::UpdateSnippet { snippet: s }) {
                        self.set_status_from(out, win);
                    }
                    self.refresh();
                }
            } else {
                let title = if self.title.text.trim().is_empty() {
                    "Untitled snippet".to_string()
                } else {
                    self.title.text.clone()
                };
                if let Some(out) = self.run(Command::CreateSnippet {
                    title,
                    language: "text".to_string(),
                    stack: "general".to_string(),
                    code: self.code.text.clone(),
                }) {
                    self.set_status_from(out, win);
                }
                self.refresh();
            }
        }

        pub fn tray_total_tokens(&self) -> i64 {
            self.snapshot
                .snippets
                .iter()
                .filter(|s| self.tray_ids.contains(&s.id))
                .map(|s| s.token_est)
                .sum()
        }

        pub fn copy_tray(&mut self, redacted: bool, win: &Window) {
            let ids: Vec<String> = self.tray_ids.iter().cloned().collect();
            if ids.is_empty() {
                self.status = "Injection Tray is empty — tick snippets to add them.".to_string();
                win.invalidate();
                return;
            }
            if let Some(out) = self.run(Command::CopyPayload {
                ids,
                format: self.format,
                goal: self.goal.text.clone(),
                redacted,
            }) {
                self.set_status_from(out, win);
            }
        }

        pub fn export_tray(&mut self, win: &Window) {
            let ids: Vec<String> = self.tray_ids.iter().cloned().collect();
            if ids.is_empty() {
                self.status = "Injection Tray is empty — nothing to export.".to_string();
                win.invalidate();
                return;
            }
            let path = self.ops.config.export_file_path();
            if let Some(out) = self.run(Command::ExportToFile {
                ids,
                format: self.format,
                goal: self.goal.text.clone(),
                path,
            }) {
                self.set_status_from(out, win);
            }
        }

        pub fn button(&mut self, name: &str, win: &Window) {
            log_line(&format!("action: {name}"));
            match name {
                "new" => {
                    self.selected_id = None;
                    self.title.set_text("");
                    self.code.set_text("");
                    self.focus = Focus::Title;
                    self.status =
                        "New snippet — type a title and code, then Save (Ctrl+S).".to_string();
                }
                "rescan" => {
                    if let Some(out) = self.run(Command::Rescan) {
                        self.set_status_from(out, win);
                    }
                    self.refresh();
                }
                "save" => self.save_editor(win),
                "delete" => {
                    if let Some(id) = self.selected_id.clone() {
                        if let Some(out) = self.run(Command::DeleteSnippet { id }) {
                            self.set_status_from(out, win);
                        }
                        self.selected_id = None;
                        self.title.set_text("");
                        self.code.set_text("");
                        self.refresh();
                    }
                }
                "pin" => {
                    if let Some(s) = self.selected_snippet() {
                        let (id, pinned) = (s.id.clone(), !s.pinned);
                        if let Some(out) = self.run(Command::SetPinned { id, pinned }) {
                            self.set_status_from(out, win);
                        }
                        self.refresh();
                    }
                }
                "copy" => self.copy_tray(true, win),
                "copyraw" => self.copy_tray(false, win),
                "export" => self.export_tray(win),
                "addfolder" => {
                    if let Some(folder) = pick_folder() {
                        let p = folder.to_string_lossy().to_string();
                        if let Some(out) = self.run(Command::AddWatchPath { path: p }) {
                            self.set_status_from(out, win);
                        }
                        if let Some(out) = self.run(Command::Rescan) {
                            self.set_status_from(out, win);
                        }
                        self.refresh();
                    }
                }
                "format" => {
                    self.format = match self.format {
                        OutputFormat::Markdown => OutputFormat::AgentXml,
                        OutputFormat::AgentXml => OutputFormat::MinimalRaw,
                        OutputFormat::MinimalRaw => OutputFormat::Markdown,
                    };
                    self.status = format!("Output format: {}", self.format.label());
                }
                "theme" => {
                    self.ops.config.theme_mode = match self.ops.config.theme_mode {
                        ThemeMode::Gruvbox => ThemeMode::Contrast,
                        ThemeMode::Contrast => ThemeMode::Gruvbox,
                    };
                    let _ = self.ops.config.save();
                    self.status = format!("Theme: {}", self.ops.config.theme_mode.label());
                }
                _ => {}
            }
            win.invalidate();
        }

        pub fn ensure_graphics(&mut self, win: &Window) {
            if self.d2d.is_none() {
                match D2d::new() {
                    Ok(d) => {
                        self.fmt_ui = d.text_format("Segoe UI", 14.0, false).ok();
                        self.fmt_ui_bold = d.text_format("Segoe UI", 14.0, true).ok();
                        self.fmt_mono = d.text_format("Cascadia Mono", 13.0, false).ok();
                        self.fmt_small = d.text_format("Segoe UI", 12.0, false).ok();
                        if let Some(f) = &self.fmt_mono {
                            f.set_word_wrapping(false);
                        }
                        self.d2d = Some(d);
                    }
                    Err(e) => {
                        log_line(&format!("Direct2D init failed: {e}"));
                        self.status = e;
                        return;
                    }
                }
            }
            if self.target.is_none() {
                if let Some(d) = &self.d2d {
                    let (w, h) = win.client_size();
                    match d.create_render_target(win.hwnd() as isize, w.max(1), h.max(1)) {
                        Ok(t) => self.target = Some(t),
                        Err(e) => {
                            log_line(&format!("render target creation failed: {e}"));
                            self.status = e;
                        }
                    }
                }
            }
        }
    }

    pub fn run_gui(lock: Option<InstanceLock>) -> Result<(), String> {
        log_line(&format!(
            "PromptForge Local {} starting",
            env!("CARGO_PKG_VERSION")
        ));
        let app = App::new(lock).map_err(|e| {
            log_line(&format!("app init failed: {e}"));
            e
        })?;
        log_line("app created (graphics ready); entering message loop");
        let result = promptforge_platform::run_message_loop(
            "PromptForge Local",
            1280,
            800,
            AppHandler { app },
        );
        match &result {
            Ok(()) => log_line("message loop ended (window closed)"),
            Err(e) => log_line(&format!("message loop failed: {e}")),
        }
        result
    }

    pub struct AppHandler {
        pub app: App,
    }

    /// Session logger: append one timestamped line to `run.log` beside
    /// the exe. Every message passes through the secret guard's
    /// redactor first, so API keys, passwords, and tokens never reach
    /// the log in clear text.
    pub fn log_line(msg: &str) {
        let path = AppConfig::base_dir().join("run.log");
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        // UTC timestamp from the epoch count (no date dependency).
        let days = (secs / 86_400) as i64;
        let tod = secs % 86_400;
        let (y, mo, d) = civil_from_days(days);
        let stamp = format!(
            "{y:04}-{mo:02}-{d:02} {:02}:{:02}:{:02} UTC",
            tod / 3600,
            (tod / 60) % 60,
            tod % 60
        );
        let safe = promptforge_core::guard::redact(msg);
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            use std::io::Write;
            let _ = writeln!(f, "[{stamp}] {safe}");
        }
    }

    /// Days since 1970-01-01 → (year, month, day); Howard Hinnant's
    /// civil-from-days algorithm.
    fn civil_from_days(z: i64) -> (i64, u32, u32) {
        let z = z + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let doe = (z - era * 146_097) as u64;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let y = yoe as i64 + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        (if m <= 2 { y + 1 } else { y }, m, d)
    }

    pub const TIMER_BLINK: u32 = 9;
    pub const WM_LBUTTONUP: u32 = 0x0202;
    pub const WM_RBUTTONUP: u32 = 0x0205;
    pub const WM_LBUTTONDBLCLK: u32 = 0x0203;

    #[allow(clippy::too_many_arguments)]
    fn draw_button(
        app: &mut App,
        t: &Target,
        rect: RectF,
        label: &str,
        name: &'static str,
        pal: &Palette,
        primary: bool,
    ) {
        let hover = rect.contains(app.mouse.0, app.mouse.1);
        let bg = if primary {
            pal.accent_dim
        } else if hover {
            pal.panel_alt
        } else {
            pal.panel
        };
        t.fill_rect(rect, bg);
        t.draw_rect(rect, pal.border, 1.0);
        if let Some(f) = &app.fmt_ui {
            let text_rect = RectF::new(
                rect.left + 8.0,
                rect.top + 3.0,
                rect.right - 4.0,
                rect.bottom,
            );
            t.draw_text(label, f, text_rect, pal.text);
        }
        app.hits.push((rect, Action::Button(name)));
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_field(
        app: &mut App,
        t: &Target,
        rect: RectF,
        edit: &TextEdit,
        focused: bool,
        hint: &str,
        action: Action,
        pal: &Palette,
        mono: bool,
    ) {
        t.fill_rect(rect, pal.field);
        t.draw_rect(rect, if focused { pal.accent } else { pal.border }, 1.0);
        let inner = RectF::new(
            rect.left + 8.0,
            rect.top + 4.0,
            rect.right - 6.0,
            rect.bottom - 2.0,
        );
        let fmt = if mono { &app.fmt_mono } else { &app.fmt_ui };
        if edit.text.is_empty() {
            if let Some(f) = fmt {
                t.draw_text(hint, f, inner, pal.faint);
            }
        } else if let (Some(d), Some(f)) = (&app.d2d, fmt) {
            if let Ok(layout) = d.text_layout(&edit.text, f, inner.width(), inner.height()) {
                // Stateless horizontal scroll: keep the caret visible.
                let (cx, _cy, _ch) = layout.caret_rect(edit.utf16_of(edit.caret), true);
                let shift = if cx > inner.width() - 8.0 {
                    cx - (inner.width() - 8.0)
                } else {
                    0.0
                };
                t.draw_layout(&layout, inner.left - shift, inner.top, pal.text);
                if focused && caret_visible() {
                    let (x, y, h) = layout.caret_rect(edit.utf16_of(edit.caret), true);
                    t.fill_rect(
                        RectF::new(
                            inner.left + x - shift,
                            inner.top + y,
                            inner.left + x - shift + 1.5,
                            inner.top + y + h,
                        ),
                        pal.accent,
                    );
                }
            }
        }
        app.hits.push((rect, action));
    }

    pub fn caret_visible() -> bool {
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        (ms / 530).is_multiple_of(2)
    }

    impl App {
        pub fn paint(&mut self, win: &Window) {
            self.ensure_graphics(win);
            let pal = palette(self.ops.config.theme_mode);
            let (pw, ph) = win.client_size();
            let (w, h) = (pw as f32, ph as f32);
            let s = win.dpi_scale();
            let u = |v: f32| v * s;
            let Some(t) = self.target.take() else {
                return;
            };
            self.hits.clear();
            if !self.logged_first_frame {
                log_line("first paint entered");
            }
            t.begin();
            t.clear(pal.bg);

            // ---- Toolbar -------------------------------------------------
            let bar = RectF::new(0.0, 0.0, w, u(46.0));
            t.fill_rect(bar, pal.panel);
            t.draw_line(
                Point2F { x: 0.0, y: u(46.0) },
                Point2F { x: w, y: u(46.0) },
                pal.border,
                1.0,
            );
            let mut bx = u(10.0);
            let bw = |label: &str| u(26.0) + label.len() as f32 * u(8.0);
            for (label, name, primary) in [
                ("+ New", "new", false),
                ("Rescan", "rescan", false),
                ("Add Folder…", "addfolder", false),
                ("Copy", "copy", true),
                ("Copy As-Is (Unredacted)", "copyraw", false),
                ("Write INJECT_CONTEXT.md", "export", false),
            ] {
                let rect = RectF::new(bx, u(8.0), bx + bw(label), u(38.0));
                draw_button(self, &t, rect, label, name, &pal, primary);
                bx += bw(label) + u(8.0);
            }
            let format_label = format!("Format: {}", self.format.label());
            let fw = bw(&format_label) + u(30.0);
            draw_button(
                self,
                &t,
                RectF::new(bx, u(8.0), bx + fw, u(38.0)),
                &format_label,
                "format",
                &pal,
                false,
            );
            let theme_label = format!("Theme: {}", self.ops.config.theme_mode.label());
            let tw = bw(&theme_label) + u(30.0);
            draw_button(
                self,
                &t,
                RectF::new(w - tw - u(10.0), u(8.0), w - u(10.0), u(38.0)),
                &theme_label,
                "theme",
                &pal,
                false,
            );

            // ---- Columns -------------------------------------------------
            let top = u(46.0);
            let tray_h = u(128.0);
            let status_h = u(26.0);
            let main_bottom = h - tray_h - status_h;
            let left_w = u(200.0);
            let mid_w = u(360.0);

            // Left: stacks + tags.
            t.fill_rect(RectF::new(0.0, top, left_w, main_bottom), pal.panel);
            t.draw_line(
                Point2F { x: left_w, y: top },
                Point2F {
                    x: left_w,
                    y: main_bottom,
                },
                pal.border,
                1.0,
            );
            let mut y = top + u(10.0);
            if let Some(f) = &self.fmt_ui_bold {
                t.draw_text(
                    "Stacks",
                    f,
                    RectF::new(u(12.0), y, left_w - u(8.0), y + u(20.0)),
                    pal.text,
                );
            }
            y += u(24.0);
            let row_h = u(24.0);
            let total: i64 = self.snapshot.stack_counts.iter().map(|(_, c)| *c).sum();
            let mut stack_rows: Vec<(Option<String>, String)> =
                vec![(None, format!("All snippets ({total})"))];
            for (name, count) in &self.snapshot.stack_counts {
                stack_rows.push((Some(name.clone()), format!("{name} ({count})")));
            }
            for (value, label) in stack_rows {
                let rect = RectF::new(u(6.0), y, left_w - u(6.0), y + row_h);
                if self.stack_filter == value {
                    t.fill_rect(rect, pal.selection);
                }
                if let Some(f) = &self.fmt_ui {
                    t.draw_text(
                        &label,
                        f,
                        RectF::new(rect.left + u(6.0), y + u(2.0), rect.right, y + row_h),
                        pal.text,
                    );
                }
                self.hits.push((rect, Action::SelectStack(value)));
                y += row_h;
            }
            y += u(10.0);
            if let Some(f) = &self.fmt_ui_bold {
                t.draw_text(
                    "Tags",
                    f,
                    RectF::new(u(12.0), y, left_w - u(8.0), y + u(20.0)),
                    pal.text,
                );
            }
            y += u(24.0);
            let mut tag_rows: Vec<(Option<String>, String)> = vec![(None, "All tags".to_string())];
            for tag in &self.snapshot.tags {
                tag_rows.push((Some(tag.clone()), format!("#{tag}")));
            }
            for (value, label) in tag_rows {
                if y + row_h > main_bottom {
                    break;
                }
                let rect = RectF::new(u(6.0), y, left_w - u(6.0), y + row_h);
                if self.tag_filter == value {
                    t.fill_rect(rect, pal.selection);
                }
                if let Some(f) = &self.fmt_ui {
                    t.draw_text(
                        &label,
                        f,
                        RectF::new(rect.left + u(6.0), y + u(2.0), rect.right, y + row_h),
                        pal.muted,
                    );
                }
                self.hits.push((rect, Action::SelectTag(value)));
                y += row_h;
            }

            // Middle: search + list.
            let mid_x = left_w;
            let search_rect = RectF::new(
                mid_x + u(10.0),
                top + u(10.0),
                mid_x + mid_w - u(10.0),
                top + u(40.0),
            );
            let search_edit = std::mem::take(&mut self.search);
            draw_field(
                self,
                &t,
                search_rect,
                &search_edit,
                self.focus == Focus::Search,
                "Search snippets…",
                Action::FocusSearch,
                &pal,
                false,
            );
            self.search = search_edit;
            let list_top = top + u(50.0);
            self.list_rect = RectF::new(mid_x, list_top, mid_x + mid_w, main_bottom);
            t.fill_rect(self.list_rect, pal.bg);
            let item_h = u(54.0);
            let mut ly = list_top - self.list_scroll;
            let snippets = self.snapshot.snippets.clone();
            // ListArea goes in FIRST: hit_at scans in reverse, so the
            // per-row hits pushed below must come after it — when the
            // area was pushed last it shadowed every row and checkbox
            // and list clicks did nothing (field report, v0.2.5).
            self.hits.push((self.list_rect, Action::ListArea));
            for snip in &snippets {
                let rect = RectF::new(
                    mid_x + u(4.0),
                    ly,
                    mid_x + mid_w - u(4.0),
                    ly + item_h - u(4.0),
                );
                if ly + item_h >= list_top && ly <= main_bottom {
                    if self.selected_id.as_deref() == Some(snip.id.as_str()) {
                        t.fill_rect(rect, pal.selection);
                    }
                    // Tray checkbox.
                    let cb = RectF::new(
                        rect.left + u(6.0),
                        rect.top + u(8.0),
                        rect.left + u(24.0),
                        rect.top + u(26.0),
                    );
                    t.draw_rect(cb, pal.border, 1.0);
                    if self.tray_ids.contains(&snip.id) {
                        t.fill_rect(
                            RectF::new(
                                cb.left + u(3.0),
                                cb.top + u(3.0),
                                cb.right - u(3.0),
                                cb.bottom - u(3.0),
                            ),
                            pal.accent,
                        );
                    }
                    self.hits.push((cb, Action::ToggleTray(snip.id.clone())));
                    let mut title = snip.title.clone();
                    if snip.pinned {
                        title = format!("📌 {title}");
                    }
                    if let Some(f) = &self.fmt_ui_bold {
                        t.draw_text(
                            &title,
                            f,
                            RectF::new(
                                rect.left + u(32.0),
                                rect.top + u(4.0),
                                rect.right - u(6.0),
                                rect.top + u(24.0),
                            ),
                            pal.text,
                        );
                    }
                    let mut meta = format!(
                        "{} • {} • ~{} tokens • used {}×",
                        snip.stack, snip.language, snip.token_est, snip.use_count
                    );
                    if snip.is_stale {
                        meta.push_str(" • STALE SOURCE");
                    }
                    if let Some(f) = &self.fmt_small {
                        t.draw_text(
                            &meta,
                            f,
                            RectF::new(
                                rect.left + u(32.0),
                                rect.top + u(26.0),
                                rect.right - u(6.0),
                                rect.bottom - u(2.0),
                            ),
                            if snip.is_stale { pal.warn } else { pal.faint },
                        );
                    }
                    self.hits
                        .push((rect, Action::SelectSnippet(snip.id.clone())));
                }
                ly += item_h;
            }

            // Right: editor.
            let ed_x = mid_x + mid_w;
            t.draw_line(
                Point2F { x: ed_x, y: top },
                Point2F {
                    x: ed_x,
                    y: main_bottom,
                },
                pal.border,
                1.0,
            );
            let title_rect = RectF::new(ed_x + u(10.0), top + u(10.0), w - u(10.0), top + u(40.0));
            let title_edit = std::mem::take(&mut self.title);
            draw_field(
                self,
                &t,
                title_rect,
                &title_edit,
                self.focus == Focus::Title,
                "Snippet title",
                Action::FocusTitle,
                &pal,
                false,
            );
            self.title = title_edit;
            if let Some(s) = self.selected_snippet() {
                let meta = match &s.source_path {
                    Some(p) => format!("Source: {p}{}", if s.is_stale { " (stale)" } else { "" }),
                    None => "Manual snippet".to_string(),
                };
                if let Some(f) = &self.fmt_small {
                    t.draw_text(
                        &meta,
                        f,
                        RectF::new(ed_x + u(12.0), top + u(46.0), w - u(10.0), top + u(64.0)),
                        pal.faint,
                    );
                }
            }
            let btn_y = main_bottom - u(40.0);
            self.code_rect = RectF::new(ed_x + u(10.0), top + u(68.0), w - u(10.0), btn_y - u(8.0));
            // Code editor body.
            t.fill_rect(self.code_rect, pal.field);
            t.draw_rect(
                self.code_rect,
                if self.focus == Focus::Code {
                    pal.accent
                } else {
                    pal.border
                },
                1.0,
            );
            if self.code.text.is_empty() {
                if let Some(f) = &self.fmt_mono {
                    t.draw_text(
                        "Write or paste code…",
                        f,
                        RectF::new(
                            self.code_rect.left + u(8.0),
                            self.code_rect.top + u(6.0),
                            self.code_rect.right,
                            self.code_rect.bottom,
                        ),
                        pal.faint,
                    );
                }
            } else if let (Some(d), Some(f)) = (&self.d2d, &self.fmt_mono) {
                // Line-by-line rendering with simple comment highlighting.
                let line_h = u(17.0);
                let mut ly = self.code_rect.top + u(6.0) - self.code.scroll_y;
                for line in self.code.text.split('\n') {
                    if ly + line_h > self.code_rect.top && ly < self.code_rect.bottom {
                        let mut sx = self.code_rect.left + u(8.0);
                        for (from, to, kind) in highlight_spans(line) {
                            let seg = &line[from..to];
                            let color = match kind {
                                SpanKind::Comment => pal.faint,
                                SpanKind::Str => pal.string,
                                SpanKind::Keyword => pal.keyword,
                                SpanKind::Number => pal.number,
                                SpanKind::Plain => pal.text,
                            };
                            let rect =
                                RectF::new(sx, ly, self.code_rect.right - u(4.0), ly + line_h);
                            t.draw_text(seg, f, rect, color);
                            if let Ok(m) = d.text_layout(seg, f, 100000.0, line_h) {
                                sx += m.metrics().width_including_trailing_whitespace;
                            }
                        }
                    }
                    ly += line_h;
                }
                // Selection + caret from a full-text layout (positions are
                // layout-accurate; visual rows match the line rendering
                // because the mono format is no-wrap, fixed pitch).
                if self.focus == Focus::Code {
                    if let Ok(layout) = d.text_layout(&self.code.text, f, 100000.0, 100000.0) {
                        if let Some((lo, hi)) = self.code.selection() {
                            let (x0, y0, h0) = layout.caret_rect(self.code.utf16_of(lo), true);
                            let (x1, y1, _h1) = layout.caret_rect(self.code.utf16_of(hi), false);
                            let ox = self.code_rect.left + u(8.0);
                            let oy = self.code_rect.top + u(6.0) - self.code.scroll_y;
                            if (y1 - y0).abs() < 0.5 {
                                t.fill_rect(
                                    RectF::new(ox + x0, oy + y0, ox + x1, oy + y0 + h0),
                                    ColorF {
                                        a: 0.35,
                                        ..pal.accent
                                    },
                                );
                            } else {
                                t.fill_rect(
                                    RectF::new(
                                        ox + x0,
                                        oy + y0,
                                        self.code_rect.right - u(4.0),
                                        oy + y0 + h0,
                                    ),
                                    ColorF {
                                        a: 0.35,
                                        ..pal.accent
                                    },
                                );
                                t.fill_rect(
                                    RectF::new(ox, oy + y1, ox + x1, oy + y1 + h0),
                                    ColorF {
                                        a: 0.35,
                                        ..pal.accent
                                    },
                                );
                            }
                        }
                        if caret_visible() {
                            let (cx, cy, ch) =
                                layout.caret_rect(self.code.utf16_of(self.code.caret), true);
                            let px = self.code_rect.left + u(8.0) + cx;
                            let py = self.code_rect.top + u(6.0) - self.code.scroll_y + cy;
                            if py >= self.code_rect.top && py + ch <= self.code_rect.bottom {
                                t.fill_rect(RectF::new(px, py, px + 1.5, py + ch), pal.accent);
                            }
                        }
                    }
                }
            }
            self.hits.push((self.code_rect, Action::EditorArea));
            // Editor buttons.
            let mut ex = ed_x + u(10.0);
            for (label, name) in [("Save", "save"), ("Pin", "pin"), ("Delete", "delete")] {
                let rect = RectF::new(ex, btn_y, ex + u(90.0), btn_y + u(30.0));
                draw_button(self, &t, rect, label, name, &pal, name == "save");
                ex += u(98.0);
            }

            // ---- Injection Tray panel ------------------------------------
            let tray_top = main_bottom;
            t.fill_rect(RectF::new(0.0, tray_top, w, tray_top + tray_h), pal.panel);
            t.draw_line(
                Point2F {
                    x: 0.0,
                    y: tray_top,
                },
                Point2F { x: w, y: tray_top },
                pal.border,
                1.0,
            );
            if let Some(f) = &self.fmt_ui_bold {
                t.draw_text(
                    &format!("Injection Tray ({})", self.tray_ids.len()),
                    f,
                    RectF::new(u(12.0), tray_top + u(8.0), u(300.0), tray_top + u(28.0)),
                    pal.text,
                );
            }
            // Chips.
            let mut cx = u(12.0);
            let mut cy = tray_top + u(34.0);
            for snip in &snippets {
                if !self.tray_ids.contains(&snip.id) {
                    continue;
                }
                let chip_w = u(30.0) + snip.title.len() as f32 * u(7.5);
                if cx + chip_w > w - u(220.0) {
                    cx = u(12.0);
                    cy += u(28.0);
                    if cy > tray_top + u(62.0) {
                        break;
                    }
                }
                let chip = RectF::new(cx, cy, cx + chip_w, cy + u(24.0));
                t.fill_rect(chip, pal.panel_alt);
                t.draw_rect(chip, pal.border, 1.0);
                if let Some(f) = &self.fmt_small {
                    t.draw_text(
                        &format!("{} ×", snip.title),
                        f,
                        RectF::new(
                            chip.left + u(6.0),
                            chip.top + u(3.0),
                            chip.right,
                            chip.bottom,
                        ),
                        pal.text,
                    );
                }
                self.hits.push((chip, Action::ToggleTray(snip.id.clone())));
                cx += chip_w + u(6.0);
            }
            // Goal field.
            let goal_rect = RectF::new(
                u(12.0),
                tray_top + u(92.0),
                w - u(230.0),
                tray_top + u(120.0),
            );
            let goal_edit = std::mem::take(&mut self.goal);
            draw_field(
                self,
                &t,
                goal_rect,
                &goal_edit,
                self.focus == Focus::Goal,
                "Task goal (prepended to the packet)…",
                Action::FocusGoal,
                &pal,
                false,
            );
            self.goal = goal_edit;
            // Token ring + totals.
            let total = self.tray_total_tokens() + estimate_tokens(&self.goal.text);
            let budget = self.ops.config.token_budget_target.max(1) as i64;
            let frac = (total as f32 / budget as f32).clamp(0.0, 1.0);
            let ring_c = Point2F {
                x: w - u(170.0),
                y: tray_top + u(64.0),
            };
            let radius = u(38.0);
            let segments = 48;
            let lit = (frac * segments as f32).round() as usize;
            for i in 0..segments {
                let a0 = (i as f32 / segments as f32) * std::f32::consts::TAU
                    - std::f32::consts::FRAC_PI_2;
                let a1 = ((i + 1) as f32 / segments as f32) * std::f32::consts::TAU
                    - std::f32::consts::FRAC_PI_2;
                let p0 = Point2F {
                    x: ring_c.x + radius * a0.cos(),
                    y: ring_c.y + radius * a0.sin(),
                };
                let p1 = Point2F {
                    x: ring_c.x + radius * a1.cos(),
                    y: ring_c.y + radius * a1.sin(),
                };
                let color = if i < lit {
                    if frac > 0.9 {
                        pal.warn
                    } else {
                        pal.accent
                    }
                } else {
                    pal.border
                };
                t.draw_line(p0, p1, color, u(5.0));
            }
            if let Some(f) = &self.fmt_ui_bold {
                t.draw_text(
                    &format!("{total}"),
                    f,
                    RectF::new(
                        ring_c.x - u(30.0),
                        ring_c.y - u(10.0),
                        ring_c.x + u(30.0),
                        ring_c.y + u(10.0),
                    ),
                    pal.text,
                );
            }
            if let Some(f) = &self.fmt_small {
                t.draw_text(
                    &format!("/ {budget} tokens"),
                    f,
                    RectF::new(
                        ring_c.x - u(40.0),
                        ring_c.y + u(46.0),
                        ring_c.x + u(50.0),
                        ring_c.y + u(64.0),
                    ),
                    pal.faint,
                );
            }

            // ---- Status bar ----------------------------------------------
            let status_y = h - status_h;
            t.fill_rect(RectF::new(0.0, status_y, w, h), pal.panel);
            if let Some(f) = &self.fmt_small {
                t.draw_text(
                    &self.status.clone(),
                    f,
                    RectF::new(u(10.0), status_y + u(5.0), w - u(220.0), h),
                    pal.muted,
                );
                let count = format!(
                    "{} snippets • {} in tray",
                    self.snapshot.snippets.len(),
                    self.tray_ids.len()
                );
                t.draw_text(
                    &count,
                    f,
                    RectF::new(w - u(220.0), status_y + u(5.0), w - u(8.0), h),
                    pal.faint,
                );
            }

            match t.end() {
                Ok(()) => {
                    if !self.logged_first_frame {
                        self.logged_first_frame = true;
                        log_line("first frame presented");
                    }
                }
                Err(e) => {
                    log_line(&format!("EndDraw failed: {e}"));
                    // Render target lost (device change etc.) — rebuild.
                    self.target = None;
                    self.paint_after_recreate(win);
                    return;
                }
            }
            self.target = Some(t);
        }

        fn paint_after_recreate(&mut self, win: &Window) {
            let (w, h) = win.client_size();
            if let Some(d) = &self.d2d {
                self.target = d
                    .create_render_target(win.hwnd() as isize, w.max(1), h.max(1))
                    .ok();
            }
            win.invalidate();
        }
    }

    impl Handler for AppHandler {
        fn on_event(&mut self, ev: Event, win: &Window) {
            let app = &mut self.app;
            match ev {
                Event::Paint => {
                    if !app.started {
                        app.started = true;
                        app.tray_icon = Some(TrayMenu::new(win, "PromptForge Local"));
                        register_toggle_hotkey(win);
                        let paths = app.ops.config.watch_paths.clone();
                        if !paths.is_empty() {
                            app.watcher = Some(watch_paths(win.hwnd(), &paths));
                        }
                        win.set_timer(TIMER_BLINK, 530);
                    }
                    app.paint(win);
                }
                Event::Resize { width, height } => {
                    if let Some(t) = &app.target {
                        t.resize(width.max(1), height.max(1));
                    }
                    win.invalidate();
                }
                Event::MouseMove { x, y } => {
                    let s = win.dpi_scale();
                    app.mouse = (x / s * s, y); // platform sends physical px; DIPs == px at 100%
                    app.mouse = (x, y);
                    if app.dragging && app.focus == Focus::Code {
                        app.code_click(x, y, true);
                    }
                    win.invalidate();
                }
                Event::LeftDown { x, y } => {
                    app.mouse = (x, y);
                    app.handle_click(x, y, win);
                }
                Event::LeftUp { .. } => {
                    app.dragging = false;
                }
                Event::DoubleClick { x, y } => {
                    app.handle_click(x, y, win);
                }
                Event::MouseWheel { delta, x, y } => {
                    let step = (delta as f32 / 120.0) * 54.0;
                    if app.list_rect.contains(x, y) {
                        app.list_scroll = (app.list_scroll - step).max(0.0);
                    } else if app.code_rect.contains(x, y) {
                        app.code.scroll_y = (app.code.scroll_y - step).max(0.0);
                    }
                    win.invalidate();
                }
                Event::KeyDown {
                    vk, ctrl, shift, ..
                } => {
                    app.handle_key(vk, ctrl, shift, win);
                }
                Event::Char(c) => {
                    app.handle_char(c, win);
                }
                Event::Hotkey(_) => {
                    if win.is_visible() {
                        win.hide();
                    } else {
                        win.show();
                    }
                }
                Event::TrayIcon(msg) => {
                    if msg == WM_LBUTTONUP || msg == WM_LBUTTONDBLCLK {
                        win.show();
                    } else if msg == WM_RBUTTONUP {
                        if let Some(tray) = &app.tray_icon {
                            tray.show_menu(&[
                                (TRAY_MENU_OPEN, "Open PromptForge"),
                                (0, ""),
                                (TRAY_MENU_QUIT, "Quit"),
                            ]);
                        }
                    }
                }
                Event::TrayMenuCmd(id) => {
                    if id == TRAY_MENU_OPEN {
                        win.show();
                    } else if id == TRAY_MENU_QUIT {
                        win.destroy();
                    }
                }
                Event::Timer(id) => {
                    if id == TIMER_DEBOUNCE {
                        win.kill_timer(TIMER_DEBOUNCE);
                        if let Some(out) = app.run(Command::Rescan) {
                            app.set_status_from(out, win);
                        }
                        app.refresh();
                        win.invalidate();
                    } else if id == TIMER_BLINK && app.focus != Focus::None {
                        win.invalidate();
                    }
                }
                Event::FolderChanged => {
                    win.set_timer(TIMER_DEBOUNCE, 600);
                }
                Event::CloseRequested => {
                    if app.ops.config.minimize_to_tray && app.tray_icon.is_some() {
                        win.hide();
                    } else {
                        win.destroy();
                    }
                }
                Event::Destroy => {
                    unregister_toggle_hotkey(win);
                }
            }
        }
    }

    impl App {
        fn hit_at(&self, x: f32, y: f32) -> Option<Action> {
            self.hits
                .iter()
                .rev()
                .find(|(r, _)| r.contains(x, y))
                .map(|(_, a)| a.clone())
        }

        fn focused_edit(&mut self) -> Option<&mut TextEdit> {
            match self.focus {
                Focus::Search => Some(&mut self.search),
                Focus::Goal => Some(&mut self.goal),
                Focus::Title => Some(&mut self.title),
                Focus::Code => Some(&mut self.code),
                Focus::None => None,
            }
        }

        pub fn code_click(&mut self, x: f32, y: f32, extend: bool) {
            if let (Some(d), Some(f)) = (&self.d2d, &self.fmt_mono) {
                if let Ok(layout) = d.text_layout(&self.code.text, f, 100000.0, 100000.0) {
                    let lx = x - (self.code_rect.left + 8.0);
                    let ly = y - (self.code_rect.top + 6.0 - self.code.scroll_y);
                    let (pos16, trailing) = layout.hit_test_point(lx.max(0.0), ly.max(0.0));
                    let _ = trailing;
                    let pos = self.code.char_of_utf16(pos16);
                    self.code.move_to(pos, extend);
                }
            }
        }

        fn handle_click(&mut self, x: f32, y: f32, win: &Window) {
            let Some(action) = self.hit_at(x, y) else {
                self.focus = Focus::None;
                win.invalidate();
                return;
            };
            match action {
                Action::FocusSearch => self.focus = Focus::Search,
                Action::FocusGoal => self.focus = Focus::Goal,
                Action::FocusTitle => self.focus = Focus::Title,
                Action::EditorArea => {
                    self.focus = Focus::Code;
                    self.code_click(x, y, false);
                    self.dragging = true;
                }
                Action::SelectStack(v) => {
                    self.stack_filter = v;
                    self.list_scroll = 0.0;
                    self.refresh();
                }
                Action::SelectTag(v) => {
                    self.tag_filter = v;
                    self.list_scroll = 0.0;
                    self.refresh();
                }
                Action::SelectSnippet(id) => {
                    self.load_into_editor(&id);
                    self.focus = Focus::Code;
                }
                Action::ToggleTray(id) => {
                    if !self.tray_ids.remove(&id) {
                        self.tray_ids.insert(id);
                    }
                }
                Action::Button(name) => self.button(name, win),
                Action::ListArea => {}
            }
            win.invalidate();
        }

        fn handle_char(&mut self, c: char, win: &Window) {
            let focus = self.focus;
            match focus {
                Focus::None => {}
                Focus::Code => {
                    if c == '\t' {
                        self.code.insert("  ");
                    } else {
                        self.code.insert(&c.to_string());
                    }
                    self.ensure_caret_visible();
                }
                _ => {
                    if let Some(edit) = self.focused_edit() {
                        edit.insert(&c.to_string());
                    }
                    if focus == Focus::Search {
                        self.list_scroll = 0.0;
                        self.refresh();
                    }
                }
            }
            win.invalidate();
        }

        fn ensure_caret_visible(&mut self) {
            if let (Some(d), Some(f)) = (&self.d2d, &self.fmt_mono) {
                if let Ok(layout) = d.text_layout(&self.code.text, f, 100000.0, 100000.0) {
                    let (_x, cy, ch) = layout.caret_rect(self.code.utf16_of(self.code.caret), true);
                    let view_h = self.code_rect.height() - 12.0;
                    if cy - self.code.scroll_y < 0.0 {
                        self.code.scroll_y = cy;
                    } else if cy + ch - self.code.scroll_y > view_h {
                        self.code.scroll_y = cy + ch - view_h;
                    }
                }
            }
        }

        fn handle_key(&mut self, vk: u32, ctrl: bool, shift: bool, win: &Window) {
            const VK_BACK: u32 = 0x08;
            const VK_DELETE: u32 = 0x2E;
            const VK_LEFT: u32 = 0x25;
            const VK_UP: u32 = 0x26;
            const VK_RIGHT: u32 = 0x27;
            const VK_DOWN: u32 = 0x28;
            const VK_HOME: u32 = 0x24;
            const VK_END: u32 = 0x23;
            const VK_RETURN: u32 = 0x0D;
            const VK_ESCAPE: u32 = 0x1B;
            const VK_A: u32 = 0x41;
            const VK_E: u32 = 0x45;
            const VK_F: u32 = 0x46;
            const VK_N: u32 = 0x4E;
            const VK_S: u32 = 0x53;
            const VK_F5: u32 = 0x74;

            if ctrl && vk == VK_RETURN {
                self.copy_tray(true, win);
                return;
            }
            if ctrl && shift && vk == VK_E {
                self.export_tray(win);
                return;
            }
            if ctrl && vk == VK_S {
                self.save_editor(win);
                win.invalidate();
                return;
            }
            if ctrl && vk == VK_N {
                self.button("new", win);
                return;
            }
            if ctrl && vk == VK_F {
                self.focus = Focus::Search;
                win.invalidate();
                return;
            }
            if vk == VK_F5 {
                self.button("rescan", win);
                return;
            }
            if vk == VK_ESCAPE {
                self.focus = Focus::None;
                win.invalidate();
                return;
            }

            let focus = self.focus;
            if focus == Focus::None {
                return;
            }
            if ctrl && vk == VK_A {
                if let Some(edit) = self.focused_edit() {
                    edit.anchor = Some(0);
                    edit.caret = edit.char_len();
                }
                win.invalidate();
                return;
            }
            match vk {
                VK_BACK => {
                    if let Some(edit) = self.focused_edit() {
                        edit.backspace();
                    }
                }
                VK_DELETE => {
                    if let Some(edit) = self.focused_edit() {
                        edit.delete_forward();
                    }
                }
                VK_LEFT => {
                    if let Some(edit) = self.focused_edit() {
                        let c = edit.caret;
                        edit.move_to(c.saturating_sub(1), shift);
                    }
                }
                VK_RIGHT => {
                    if let Some(edit) = self.focused_edit() {
                        let c = edit.caret;
                        edit.move_to(c + 1, shift);
                    }
                }
                VK_HOME => {
                    let edit = self.focused_edit();
                    if let Some(edit) = edit {
                        let (lo, _) = edit.line_bounds(edit.caret);
                        let target = if ctrl { 0 } else { lo };
                        edit.move_to(target, shift);
                    }
                }
                VK_END => {
                    let edit = self.focused_edit();
                    if let Some(edit) = edit {
                        let (_, hi) = edit.line_bounds(edit.caret);
                        let target = if ctrl { edit.char_len() } else { hi };
                        edit.move_to(target, shift);
                    }
                }
                VK_UP => {
                    if focus == Focus::Code {
                        self.code.move_vertical(-1, shift);
                        self.ensure_caret_visible();
                    }
                }
                VK_DOWN => {
                    if focus == Focus::Code {
                        self.code.move_vertical(1, shift);
                        self.ensure_caret_visible();
                    }
                }
                VK_RETURN if focus == Focus::Code => {
                    self.code.insert("\n");
                    self.ensure_caret_visible();
                }
                _ => {}
            }
            if focus == Focus::Search && (vk == VK_BACK || vk == VK_DELETE) {
                self.list_scroll = 0.0;
                self.refresh();
            }
            win.invalidate();
        }
    }
}

// ---------------------------------------------------------------------------
// CLI — full parity with the GUI through the same command registry.
// ---------------------------------------------------------------------------

fn arg_value(args: &[String], flag: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == flag).map(|w| w[1].clone())
}

fn run_cli(args: &[String]) -> i32 {
    if args.iter().any(|a| a == "--version") {
        println!("PromptForge Local {}", env!("CARGO_PKG_VERSION"));
        return 0;
    }
    if args.iter().any(|a| a == "--help") {
        println!(
            "PromptForge Local — offline snippet manager\n\nUSAGE:\n  promptforge-local                 Launch the window\n  promptforge-local --headless --scan   Rescan watch folders and exit\n  promptforge-local --list [--json]     List snippets\n  promptforge-local --search <query> [--json]\n  promptforge-local --export [--format markdown|xml|raw] [--goal <goal>] [--out <path>] [--ids id1,id2] [--no-redact]\n  promptforge-local --version\n  promptforge-local --help"
        );
        return 0;
    }
    let mut ops = match Ops::open() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    if args.iter().any(|a| a == "--scan" || a == "--headless") {
        match ops.dispatch(Command::Rescan) {
            Ok(Outcome::Message(m)) => println!("{m}"),
            Ok(_) => {}
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        }
        if !args
            .iter()
            .any(|a| a == "--list" || a == "--search" || a == "--export")
        {
            return 0;
        }
    }
    if args.iter().any(|a| a == "--export") {
        let format = OutputFormat::parse(&arg_value(args, "--format").unwrap_or_default());
        let goal = arg_value(args, "--goal").unwrap_or_default();
        let ids: Vec<String> = match arg_value(args, "--ids") {
            Some(list) => list.split(',').map(|s| s.trim().to_string()).collect(),
            None => match ops.snapshot("", None, None) {
                Ok(s) => s.snippets.iter().map(|x| x.id.clone()).collect(),
                Err(e) => {
                    eprintln!("{e}");
                    return 1;
                }
            },
        };
        let redacted = !args.iter().any(|a| a == "--no-redact");
        if let Some(out_path) = arg_value(args, "--out") {
            if !redacted {
                eprintln!(
                    "Note: --no-redact has no effect on file export; files are always redacted."
                );
            }
            match ops.dispatch(Command::ExportToFile {
                ids,
                format,
                goal,
                path: std::path::PathBuf::from(&out_path),
            }) {
                Ok(_) => println!("Wrote {out_path}"),
                Err(e) => {
                    eprintln!("{e}");
                    return 1;
                }
            }
        } else {
            match ops.dispatch(Command::CopyPayload {
                ids,
                format,
                goal,
                redacted,
            }) {
                Ok(Outcome::ClipboardText(text)) => {
                    if redacted {
                        if let Some(w) = promptforge_core::payload::guard_warning(
                            &text,
                            &ops.config.custom_secret_patterns,
                        ) {
                            eprintln!("{w} (redacted in output)");
                        }
                    }
                    println!("{text}");
                }
                Ok(_) => {}
                Err(e) => {
                    eprintln!("{e}");
                    return 1;
                }
            }
        }
        return 0;
    }
    let query = if args.iter().any(|a| a == "--search") {
        arg_value(args, "--search").unwrap_or_default()
    } else {
        String::new()
    };
    if args.iter().any(|a| a == "--list" || a == "--search") {
        match ops.snapshot(&query, None, None) {
            Ok(snap) => {
                if args.iter().any(|a| a == "--json") {
                    match serde_json::to_string_pretty(&snap.snippets) {
                        Ok(j) => println!("{j}"),
                        Err(e) => {
                            eprintln!("{e}");
                            return 1;
                        }
                    }
                } else {
                    for s in &snap.snippets {
                        println!(
                            "{}\t[{}]\t~{} tokens\t{}",
                            s.id, s.stack, s.token_est, s.title
                        );
                    }
                }
            }
            Err(e) => {
                eprintln!("{e}");
                return 1;
            }
        }
    }
    0
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cli = args.iter().any(|a| {
        [
            "--headless",
            "--scan",
            "--list",
            "--search",
            "--export",
            "--version",
            "--help",
        ]
        .contains(&a.as_str())
    });
    if cli {
        #[cfg(windows)]
        promptforge_platform::attach_parent_console();
        std::process::exit(run_cli(&args));
    }
    #[cfg(windows)]
    {
        // Exit handler, crash half: release builds abort on panic, so
        // the hook logs the reason (redacted) and pops run.log open in
        // the default text editor before the process dies.
        std::panic::set_hook(Box::new(|info| {
            let where_ = info
                .location()
                .map(|l| format!("{}:{}", l.file(), l.line()))
                .unwrap_or_else(|| "?".into());
            gui::log_line(&format!("PANIC at {where_}: {info}"));
            promptforge_platform::open_text_file(&AppConfig::base_dir().join("run.log"));
        }));
        // Single instance: a second launch exits quietly.
        let lock_path = AppConfig::base_dir().join("promptforge.lock");
        let lock = promptforge_platform::InstanceLock::acquire(lock_path);
        if lock.is_none() {
            return;
        }
        // Exit handler, error half: a failed start/loop also opens
        // run.log; a clean exit leaves it on disk unopened.
        if let Err(e) = gui::run_gui(lock) {
            eprintln!("PromptForge Local failed to start: {e}");
            gui::log_line(&format!("fatal: {e}"));
            promptforge_platform::open_text_file(&AppConfig::base_dir().join("run.log"));
        }
    }
    #[cfg(not(windows))]
    {
        eprintln!(
            "PromptForge Local's window is Windows-only; the CLI works everywhere. Try --help."
        );
        std::process::exit(run_cli(&["--help".to_string()]));
    }
}
