//! Three-column egui layout, Injection Tray, themes, token-budget ring,
//! and plain-English tooltips on every control.

use crate::config::{AppConfig, ThemeMode, TrayPosition};
use crate::db::{Db, Snippet, SortMode};
use crate::formatter::{format_packet, total_tokens, OutputFormat};
use crate::guard;
use crate::indexer;
use eframe::egui;
use egui::{Color32, Pos2, Rect, Sense, Stroke, Vec2};
#[cfg(windows)]
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::f32::consts::TAU;
#[cfg(windows)]
use tray_icon::menu::{Menu, MenuEvent, MenuId, MenuItem};
#[cfg(windows)]
use tray_icon::{TrayIcon, TrayIconBuilder};

/// Tray / hotkey handles exist only on Windows (the target platform);
/// elsewhere they are unit placeholders so the app still builds and tests.
#[cfg(windows)]
type TrayHandle = TrayIcon;
#[cfg(not(windows))]
type TrayHandle = ();
#[cfg(windows)]
type HotkeyHandle = GlobalHotKeyManager;
#[cfg(not(windows))]
type HotkeyHandle = ();
#[cfg(windows)]
type TrayMenuId = MenuId;
#[cfg(not(windows))]
type TrayMenuId = String;

#[derive(Clone, Copy)]
pub struct Palette {
    pub canvas: Color32,
    pub panel: Color32,
    pub elevated: Color32,
    pub divider: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub ok: Color32,
    pub warn: Color32,
}

pub fn palette(theme: ThemeMode) -> Palette {
    match theme {
        ThemeMode::Gruvbox => Palette {
            canvas: Color32::from_rgb(0x1D, 0x20, 0x21),
            panel: Color32::from_rgb(0x28, 0x28, 0x28),
            elevated: Color32::from_rgb(0x32, 0x30, 0x2F),
            divider: Color32::from_rgb(0x3C, 0x38, 0x36),
            text: Color32::from_rgb(0xEB, 0xDB, 0xB2),
            text_dim: Color32::from_rgb(0xA8, 0x99, 0x84),
            accent: Color32::from_rgb(0xCC, 0x24, 0x1D),
            accent_hover: Color32::from_rgb(0xFB, 0x49, 0x34),
            ok: Color32::from_rgb(0x98, 0x97, 0x1A),
            warn: Color32::from_rgb(0xD7, 0x99, 0x21),
        },
        ThemeMode::Contrast => Palette {
            canvas: Color32::from_rgb(0x0A, 0x0A, 0x0A),
            panel: Color32::from_rgb(0x14, 0x14, 0x14),
            elevated: Color32::from_rgb(0x1F, 0x1F, 0x1F),
            divider: Color32::from_rgb(0x40, 0x40, 0x40),
            text: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            text_dim: Color32::from_rgb(0xB8, 0xB8, 0xB8),
            accent: Color32::from_rgb(0xE5, 0x19, 0x19),
            accent_hover: Color32::from_rgb(0xFF, 0x3B, 0x3B),
            ok: Color32::from_rgb(0x2E, 0xCC, 0x71),
            warn: Color32::from_rgb(0xF1, 0xC4, 0x0F),
        },
    }
}

pub fn apply_theme(ctx: &egui::Context, theme: ThemeMode) {
    let p = palette(theme);
    let mut style = (*ctx.style()).clone();
    style.visuals.panel_fill = p.canvas;
    style.visuals.window_fill = p.panel;
    style.visuals.extreme_bg_color = p.canvas;
    style.visuals.faint_bg_color = p.elevated;
    style.visuals.override_text_color = Some(p.text);
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.divider);
    style.visuals.widgets.inactive.bg_fill = p.elevated;
    style.visuals.widgets.hovered.bg_fill = p.accent_hover;
    style.visuals.widgets.active.bg_fill = p.accent;
    style.visuals.selection.bg_fill = p.accent;
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.window_margin = egui::Margin::same(12.0);
    ctx.set_style(style);
}

/// Draw the circular token-budget ring. Colour: ok < 75%, warn 75–99%,
/// accent at/over 100%.
pub fn token_ring(ui: &mut egui::Ui, used: i64, target: u32, p: &Palette) -> egui::Response {
    let size = Vec2::splat(84.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    let center = rect.center();
    let radius = 34.0;
    let frac = if target == 0 {
        0.0
    } else {
        (used as f32 / target as f32).clamp(0.0, 1.0)
    };
    let color = if used as f32 >= target as f32 {
        p.accent
    } else if frac >= 0.75 {
        p.warn
    } else {
        p.ok
    };
    let painter = ui.painter_at(rect);
    painter.circle_stroke(center, radius, Stroke::new(7.0_f32, p.divider));
    let steps = 64;
    let sweep = frac * TAU;
    let points: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = -std::f32::consts::FRAC_PI_2 + sweep * (i as f32 / steps as f32);
            Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin())
        })
        .collect();
    if points.len() > 1 {
        painter.add(egui::Shape::line(points, Stroke::new(7.0_f32, color)));
    }
    painter.text(
        center + Vec2::new(0.0, -9.0),
        egui::Align2::CENTER_CENTER,
        format!("{used}"),
        egui::FontId::monospace(15.0),
        p.text,
    );
    painter.text(
        center + Vec2::new(0.0, 10.0),
        egui::Align2::CENTER_CENTER,
        format!("/ {target}"),
        egui::FontId::monospace(11.0),
        p.text_dim,
    );
    let _ = Rect::NOTHING;
    resp.on_hover_text("Token budget ring: how many estimated tokens are queued versus your target budget. Green is comfortable, yellow is close, red is at or over budget.")
}

#[cfg(windows)]
fn tray_menu_id(s: &str) -> TrayMenuId {
    MenuId::new(s)
}
#[cfg(not(windows))]
fn tray_menu_id(s: &str) -> TrayMenuId {
    s.to_string()
}

/// Lightweight hand-rolled syntax highlighting: comments, strings, keywords,
/// and numbers get palette colours; everything else stays plain text.
/// No extra crates — a LayoutJob built token by token.
pub fn highlight_job(code: &str, language: &str, p: &Palette) -> egui::text::LayoutJob {
    const KEYWORDS: &[&str] = &[
        "fn",
        "let",
        "mut",
        "pub",
        "struct",
        "enum",
        "impl",
        "trait",
        "for",
        "in",
        "if",
        "else",
        "match",
        "return",
        "use",
        "mod",
        "const",
        "static",
        "where",
        "move",
        "ref",
        "self",
        "Self",
        "true",
        "false",
        "func",
        "var",
        "extends",
        "class_name",
        "signal",
        "await",
        "pass",
        "function",
        "end",
        "local",
        "then",
        "do",
        "while",
        "repeat",
        "until",
        "and",
        "or",
        "not",
        "nil",
        "def",
        "class",
        "import",
        "from",
        "as",
        "with",
        "lambda",
        "None",
        "True",
        "False",
        "new",
        "typeof",
        "async",
        "export",
        "default",
        "switch",
        "case",
        "break",
        "continue",
    ];
    let comment_prefix = match language.to_ascii_lowercase().as_str() {
        "python" | "gdscript" | "toml" => "#",
        "lua" => "--",
        _ => "//",
    };
    let font = egui::FontId::monospace(13.0);
    let fmt = |color: Color32| egui::text::TextFormat {
        font_id: font.clone(),
        color,
        ..Default::default()
    };
    let mut job = egui::text::LayoutJob::default();
    for line in code.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with(comment_prefix) {
            job.append(line, 0.0, fmt(p.text_dim));
            continue;
        }
        // Split keeping separators so spacing survives.
        let mut cur = String::new();
        let mut in_str: Option<char> = None;
        let flush = |job: &mut egui::text::LayoutJob, cur: &mut String, in_str: &Option<char>| {
            if cur.is_empty() {
                return;
            }
            let color = if in_str.is_some() {
                p.warn
            } else if KEYWORDS.contains(&cur.as_str()) {
                p.accent_hover
            } else if cur.chars().all(|c| c.is_ascii_digit() || c == '.')
                && cur.chars().any(|c| c.is_ascii_digit())
            {
                p.ok
            } else {
                p.text
            };
            job.append(cur, 0.0, fmt(color));
            cur.clear();
        };
        for ch in line.chars() {
            if let Some(q) = in_str {
                cur.push(ch);
                if ch == q {
                    flush(&mut job, &mut cur, &in_str);
                    in_str = None;
                }
            } else if ch == '"' || ch == '\'' {
                flush(&mut job, &mut cur, &in_str);
                in_str = Some(ch);
                cur.push(ch);
            } else if ch.is_alphanumeric() || ch == '_' || ch == '.' {
                cur.push(ch);
            } else {
                flush(&mut job, &mut cur, &in_str);
                job.append(&ch.to_string(), 0.0, fmt(p.text_dim));
            }
        }
        flush(&mut job, &mut cur, &in_str);
    }
    job
}

pub struct PromptForgeApp {
    pub db: Db,
    pub config: AppConfig,
    pub search: String,
    pub stack_filter: Option<String>,
    pub tag_filter: Option<String>,
    pub pinned_only: bool,
    pub stale_only: bool,
    pub sort: SortMode,
    pub selected_id: Option<String>,
    pub editor: Option<Snippet>,
    pub tags_text: String,
    pub queue: Vec<String>,
    pub task_goal: String,
    pub format: OutputFormat,
    pub status: String,
    pub show_settings: bool,
    pub show_tray: bool,
    pub sidebar_open: bool,
    pub new_watch_path: String,
    watcher: Option<indexer::FolderWatcher>,
    #[cfg_attr(not(windows), allow(dead_code))]
    tray: Option<TrayHandle>,
    #[cfg_attr(not(windows), allow(dead_code))]
    tray_open_id: TrayMenuId,
    #[cfg_attr(not(windows), allow(dead_code))]
    tray_rescan_id: TrayMenuId,
    #[cfg_attr(not(windows), allow(dead_code))]
    tray_quit_id: TrayMenuId,
    #[cfg_attr(not(windows), allow(dead_code))]
    #[cfg_attr(not(windows), allow(dead_code))]
    hotkey_manager: Option<HotkeyHandle>,
    focus_search: bool,
}

/// The single payload builder every outbound path uses, so clipboard,
/// file export, and the CLI can never diverge: format the packet, then
/// redact unless the caller explicitly asked for the raw text.
pub fn build_outbound(
    format: OutputFormat,
    snippets: &[Snippet],
    goal: &str,
    user_patterns: &[String],
    redacted: bool,
) -> String {
    let text = format_packet(format, snippets, goal);
    if redacted {
        guard::redact_with(&text, user_patterns)
    } else {
        text
    }
}

/// Write text to a file, creating parent directories as needed.
pub fn write_text_file(path: &std::path::Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, text).map_err(|e| e.to_string())
}

impl PromptForgeApp {
    pub fn new(db: Db, config: AppConfig) -> PromptForgeApp {
        let watcher = indexer::watch_paths(&config.watch_paths).ok();
        let first = db.all().ok().and_then(|v| v.first().cloned());
        let mut app = PromptForgeApp {
            db,
            config,
            search: String::new(),
            stack_filter: None,
            tag_filter: None,
            pinned_only: false,
            stale_only: false,
            sort: SortMode::PinnedRecent,
            selected_id: first.as_ref().map(|s| s.id.clone()),
            editor: first,
            tags_text: String::new(),
            queue: Vec::new(),
            task_goal: String::new(),
            format: OutputFormat::Markdown,
            status: "Ready.".to_string(),
            show_settings: false,
            show_tray: true,
            sidebar_open: true,
            new_watch_path: String::new(),
            watcher,
            tray: None,
            tray_open_id: tray_menu_id("open"),
            tray_rescan_id: tray_menu_id("rescan"),
            tray_quit_id: tray_menu_id("quit"),
            hotkey_manager: None,
            focus_search: false,
        };
        app.sync_tags_text();
        app
    }

    fn sync_tags_text(&mut self) {
        if let Some(e) = &self.editor {
            self.tags_text = e.tags.join(", ");
        }
    }

    pub fn select(&mut self, s: Snippet) {
        self.selected_id = Some(s.id.clone());
        self.editor = Some(s);
        self.sync_tags_text();
    }

    pub fn rescan(&mut self) {
        match indexer::scan_paths(&self.db, &self.config.watch_paths) {
            Ok((changed, skipped)) => {
                let _ = self.db.mark_missing_sources_stale();
                self.status =
                    format!("Rescan done: {changed} added or updated, {skipped} unchanged.");
                self.watcher = indexer::watch_paths(&self.config.watch_paths).ok();
            }
            Err(e) => self.status = format!("Rescan failed: {e}"),
        }
    }

    pub fn queued_snippets(&self) -> Vec<Snippet> {
        self.queue
            .iter()
            .filter_map(|id| self.db.get(id).ok().flatten())
            .collect()
    }

    pub fn payload(&self) -> String {
        format_packet(self.format, &self.queued_snippets(), &self.task_goal)
    }

    pub fn copy_payload(&mut self, redacted: bool) {
        let text = build_outbound(
            self.format,
            &self.queued_snippets(),
            &self.task_goal,
            &self.config.custom_secret_patterns,
            redacted,
        );
        match crate::clipboard::set_text(text) {
            Ok(()) => {
                let ids = self.queue.clone();
                let _ = self.db.increment_use(&ids);
                self.status = if redacted {
                    "Copied to clipboard (redacted).".to_string()
                } else {
                    "Copied to clipboard as-is (unredacted).".to_string()
                };
            }
            Err(e) => self.status = e,
        }
    }

    pub fn write_export(&mut self) {
        // File export is always redacted: the file outlives the session
        // and is read by other tools, so it never carries raw secrets.
        let text = build_outbound(
            self.format,
            &self.queued_snippets(),
            &self.task_goal,
            &self.config.custom_secret_patterns,
            true,
        );
        let path = self.config.export_file_path();
        match write_text_file(&path, &text) {
            Ok(()) => {
                let ids = self.queue.clone();
                let _ = self.db.increment_use(&ids);
                self.status = format!("Wrote {} (redacted)", path.display());
            }
            Err(e) => self.status = format!("Write failed: {e}"),
        }
    }

    #[cfg(windows)]
    fn ensure_tray(&mut self) {
        if self.tray.is_some() {
            return;
        }
        let menu = Menu::new();
        let open = MenuItem::with_id(self.tray_open_id.clone(), "Open PromptForge", true, None);
        let rescan = MenuItem::with_id(
            self.tray_rescan_id.clone(),
            "Rescan Indexed Folders",
            true,
            None,
        );
        let quit = MenuItem::with_id(self.tray_quit_id.clone(), "Quit", true, None);
        let _ = menu.append_items(&[&open, &rescan, &quit]);
        let mut rgba = Vec::with_capacity(32 * 32 * 4);
        for _ in 0..(32 * 32) {
            rgba.extend_from_slice(&[0xCC, 0x24, 0x1D, 0xFF]);
        }
        if let Ok(icon) = tray_icon::Icon::from_rgba(rgba, 32, 32) {
            if let Ok(tray) = TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip("PromptForge Local \u{2014} offline snippet manager")
                .with_icon(icon)
                .build()
            {
                self.tray = Some(tray);
            }
        }
    }

    #[cfg(not(windows))]
    fn ensure_tray(&mut self) {}

    #[cfg(windows)]
    fn ensure_hotkey(&mut self) {
        if self.hotkey_manager.is_some() {
            return;
        }
        if let Ok(manager) = GlobalHotKeyManager::new() {
            if let Ok(hotkey) = "Ctrl+Alt+Space".parse::<global_hotkey::hotkey::HotKey>() {
                let _ = manager.register(hotkey);
            }
            self.hotkey_manager = Some(manager);
        }
    }

    #[cfg(not(windows))]
    fn ensure_hotkey(&mut self) {}

    fn poll_system_events(&mut self, ctx: &egui::Context) {
        self.ensure_tray();
        self.ensure_hotkey();
        self.poll_platform_events(ctx);
        if let Some(w) = &self.watcher {
            let mut dirty = false;
            while w.receiver.try_recv().is_ok() {
                dirty = true;
            }
            if dirty {
                let _ = indexer::scan_paths(&self.db, &self.config.watch_paths);
                let _ = self.db.mark_missing_sources_stale();
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) && self.config.minimize_to_tray {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }
    }

    #[cfg(windows)]
    fn poll_platform_events(&mut self, ctx: &egui::Context) {
        if let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id == self.tray_open_id {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                self.focus_search = true;
            } else if event.id == self.tray_rescan_id {
                self.rescan();
            } else if event.id == self.tray_quit_id {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
        if let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            if event.state == HotKeyState::Pressed {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                self.focus_search = true;
            }
        }
    }

    #[cfg(not(windows))]
    fn poll_platform_events(&mut self, _ctx: &egui::Context) {}
}

impl eframe::App for PromptForgeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let theme = self.config.theme_mode;
        apply_theme(ctx, theme);
        let p = palette(theme);
        self.poll_system_events(ctx);

        // Keyboard shortcuts.
        let (copy_shortcut, export_shortcut, find_shortcut) = ctx.input(|i| {
            (
                i.modifiers.ctrl && i.key_pressed(egui::Key::Enter),
                i.modifiers.ctrl && i.modifiers.shift && i.key_pressed(egui::Key::E),
                i.modifiers.ctrl && i.key_pressed(egui::Key::F),
            )
        });
        if copy_shortcut {
            self.copy_payload(true);
        }
        if export_shortcut {
            self.write_export();
        }
        if find_shortcut {
            self.focus_search = true;
        }
        let save_shortcut = ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::S));
        if save_shortcut {
            if let Some(editor) = self.editor.clone() {
                let _ = self.db.upsert(&editor);
                self.status = "Saved.".to_string();
            }
        }

        // Header bar (36px aligned).
        egui::TopBottomPanel::top("header").exact_height(36.0).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("PromptForge Local");
                if ui.button("+ New Snippet").on_hover_text("Create a new snippet by hand. It is saved in the local database only.").clicked() {
                    let s = Snippet::new_manual("Untitled snippet", "rust", "general", "");
                    let _ = self.db.upsert(&s);
                    self.select(s);
                }
                if ui.button("Rescan Folders").on_hover_text("Re-read every watched folder, add new or changed snippets, and mark missing sources as stale instead of deleting them.").clicked() {
                    self.rescan();
                }
                ui.label("Export:");
                let mut export_text = self.config.active_workspace_export_path.clone();
                if ui.text_edit_singleline(&mut export_text).on_hover_text("Where the Write INJECT_CONTEXT.md button writes the formatted packet. A folder gets INJECT_CONTEXT.md added to it.").changed() {
                    self.config.active_workspace_export_path = export_text;
                    let _ = self.config.save();
                }
                let theme_label = format!("Theme: {}", theme.label());
                if ui.button(theme_label).on_hover_text("Switch the colour palette between Gruvbox Dark + Red and High Contrast Dark + Red.").clicked() {
                    self.config.theme_mode = if theme == ThemeMode::Gruvbox { ThemeMode::Contrast } else { ThemeMode::Gruvbox };
                    let _ = self.config.save();
                }
                if ui.button("Settings").on_hover_text("Open or close Settings: watched folders, token budget, tray behaviour, and the summon shortcut.").clicked() {
                    self.show_settings = !self.show_settings;
                }
                if ui.button("Injection Tray").on_hover_text("Show or hide the Injection Tray where queued snippets are formatted and copied.").clicked() {
                    self.show_tray = !self.show_tray;
                }
                if ui.button("Minimize to Tray").on_hover_text("Hide the window to the Windows notification area. Bring it back from the tray icon or with Ctrl+Alt+Space.").clicked() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                }
            });
        });

        egui::TopBottomPanel::bottom("status")
            .exact_height(24.0)
            .show(ctx, |ui| {
                ui.label(&self.status)
                    .on_hover_text("Status messages: what the last action did, in plain words.");
            });

        if self.show_settings {
            let mut settings_open = true;
            let settings_resp = egui::Window::new("Settings")
                .open(&mut settings_open)
                .show(ctx, |ui| {
                    ui.label("Watched folders");
                    let mut remove: Option<usize> = None;
                    for (i, path) in self.config.watch_paths.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(path);
                            if ui.button("Remove").on_hover_text("Stop watching this folder. Snippets already indexed stay in the database.").clicked() {
                                remove = Some(i);
                            }
                        });
                    }
                    if let Some(i) = remove {
                        self.config.watch_paths.remove(i);
                        let _ = self.config.save();
                        self.rescan();
                    }
                    ui.horizontal(|ui| {
                        ui.text_edit_singleline(&mut self.new_watch_path)
                            .on_hover_text("Type or paste a folder path to watch for snippet files.");
                        #[cfg(windows)]
                        if ui
                            .button("Browse for Folder...")
                            .on_hover_text("Pick a folder with the Windows folder picker and put its path in the box.")
                            .clicked()
                        {
                            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                self.new_watch_path = dir.display().to_string();
                            }
                        }
                        if ui.button("Add Folder Path").on_hover_text("Add this folder to the watched list and scan it now.").clicked() && !self.new_watch_path.trim().is_empty() {
                            self.config.watch_paths.push(self.new_watch_path.trim().to_string());
                            self.new_watch_path.clear();
                            let _ = self.config.save();
                            self.rescan();
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Token budget target");
                        let mut budget = self.config.token_budget_target as i32;
                        if ui.add(egui::DragValue::new(&mut budget).range(1000..=32_000)).on_hover_text("The target the token ring measures against, from 1,000 to 32,000 tokens.").changed() {
                            self.config.token_budget_target = budget as u32;
                            self.config.clamp_budget();
                            let _ = self.config.save();
                        }
                    });
                    let mut tray_dock_right = self.config.tray_position == TrayPosition::Right;
                    if ui.checkbox(&mut tray_dock_right, "Dock Injection Tray on the right").on_hover_text("Dock the Injection Tray on the right side instead of along the bottom.").changed() {
                        self.config.tray_position = if tray_dock_right { TrayPosition::Right } else { TrayPosition::Bottom };
                        let _ = self.config.save();
                    }
                    if ui.checkbox(&mut self.config.minimize_to_tray, "Minimize to tray on close").on_hover_text("When on, closing the window hides it to the notification area instead of quitting. Quit from the tray menu.").changed() {
                        let _ = self.config.save();
                    }
                    ui.horizontal(|ui| {
                        ui.label("Global hotkey");
                        ui.label(&self.config.global_hotkey).on_hover_text("The shortcut that summons the window and focuses search. Ctrl+Alt+Space is registered at startup.");
                    });
                });
            if settings_resp.is_some() && !settings_open {
                self.show_settings = false;
            }
        }

        // Left sidebar.
        if self.sidebar_open {
            egui::SidePanel::left("sidebar").exact_width(220.0).show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("Stacks");
                    if ui.button("<<").on_hover_text("Collapse the sidebar to give the snippet list more room.").clicked() {
                        self.sidebar_open = false;
                    }
                });
                let counts = self.db.stack_counts().unwrap_or_default();
                let total: i64 = counts.iter().map(|c| c.1).sum();
                if ui.selectable_label(self.stack_filter.is_none(), format!("All ({total})")).on_hover_text("Show snippets from every stack.").clicked() {
                    self.stack_filter = None;
                }
                for (stack, n) in &counts {
                    if ui.selectable_label(self.stack_filter.as_deref() == Some(stack), format!("{stack} ({n})")).on_hover_text("Show only snippets in this stack (a project or technology group).").clicked() {
                        self.stack_filter = Some(stack.clone());
                    }
                }
                ui.separator();
                ui.heading("Tags");
                for tag in self.db.all_tags().unwrap_or_default() {
                    if ui.selectable_label(self.tag_filter.as_deref() == Some(&tag), format!("#{tag}")).on_hover_text("Filter the snippet list to this tag. Click again from All Tags to clear.").clicked() {
                        self.tag_filter = if self.tag_filter.as_deref() == Some(&tag) { None } else { Some(tag.clone()) };
                    }
                }
                ui.separator();
                ui.checkbox(&mut self.pinned_only, "Pinned Only").on_hover_text("Show only snippets you pinned to the top.");
                ui.checkbox(&mut self.stale_only, "Stale Sources").on_hover_text("Show only snippets whose source file was deleted or moved.");
            });
        } else {
            egui::SidePanel::left("sidebar-mini")
                .exact_width(28.0)
                .show(ctx, |ui| {
                    if ui
                        .button(">>")
                        .on_hover_text("Expand the sidebar with stack and tag filters.")
                        .clicked()
                    {
                        self.sidebar_open = true;
                    }
                });
        }

        // Injection Tray: bottom or right dock.
        if self.show_tray {
            let tray_body = |ui: &mut egui::Ui, app: &mut PromptForgeApp| {
                app.tray_ui(ui, &p);
            };
            match self.config.tray_position {
                TrayPosition::Bottom => {
                    egui::TopBottomPanel::bottom("tray")
                        .resizable(true)
                        .default_height(210.0)
                        .show(ctx, |ui| tray_body(ui, self));
                }
                TrayPosition::Right => {
                    egui::SidePanel::right("tray")
                        .resizable(true)
                        .default_width(300.0)
                        .show(ctx, |ui| tray_body(ui, self));
                }
            }
        }

        // Center + right columns inside the central panel.
        egui::CentralPanel::default().show(ctx, |ui| {
            let avail = ui.available_width();
            let center_w = (avail * 0.42).max(220.0);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    Vec2::new(center_w, ui.available_height()),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        self.center_column(ui);
                    },
                );
                ui.separator();
                let editor_w = (avail - center_w - 24.0).max(240.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(editor_w, ui.available_height()),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        self.editor_column(ui);
                    },
                );
            });
        });
    }
}

impl PromptForgeApp {
    fn center_column(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let search_w = (ui.available_width() - 200.0).max(120.0);
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .desired_width(search_w)
                    .hint_text("Search snippets... (Ctrl+F)"),
            );
            let resp = resp.on_hover_text("Instant full-text search over titles, stacks, tags, notes, and code. Shortcut: Ctrl+F.");
            if self.focus_search {
                resp.request_focus();
                self.focus_search = false;
            }
            egui::ComboBox::from_id_salt("sort")
                .selected_text(self.sort.label())
                .show_ui(ui, |ui| {
                    for mode in [SortMode::PinnedRecent, SortMode::MostUsed, SortMode::Alphabetical] {
                        ui.selectable_value(&mut self.sort, mode, mode.label())
                            .on_hover_text("Choose how the snippet list is ordered.");
                    }
                });
        });
        let snippets = self
            .db
            .list(
                &self.search,
                self.stack_filter.as_deref(),
                self.tag_filter.as_deref(),
                self.pinned_only,
                self.stale_only,
                self.sort,
            )
            .unwrap_or_default();
        egui::ScrollArea::vertical().show(ui, |ui| {
            for s in snippets {
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        if ui.button(&s.title).on_hover_text("Open this snippet in the editor.").clicked() {
                            self.select(s.clone());
                        }
                        ui.label(format!("[{}]", s.stack)).on_hover_text("The stack (project or technology group) this snippet belongs to.");
                        ui.label(format!("~{} tokens", s.token_est)).on_hover_text("Estimated token count for this snippet.");
                        if s.is_stale {
                            ui.label("[Stale Source]").on_hover_text("The source file for this snippet was deleted or moved. Open it to keep it as a manual snippet or remove it.");
                        }
                        let pin_label = if s.pinned { "Unpin" } else { "Pin" };
                        if ui.button(pin_label).on_hover_text("Pin this snippet so it stays at the top of the list.").clicked() {
                            let _ = self.db.set_pinned(&s.id, !s.pinned);
                        }
                        if ui.button("+ Queue").on_hover_text("Add this snippet to the Injection Tray so it is included in the next copy or export.").clicked() && !self.queue.contains(&s.id) {
                            self.queue.push(s.id.clone());
                        }
                    });
                });
            }
        });
    }

    #[allow(clippy::needless_return)] // early return after Delete/Remove stops rendering a gone editor
    fn editor_column(&mut self, ui: &mut egui::Ui) {
        let Some(mut editor) = self.editor.clone() else {
            ui.label("Select a snippet, or press + New Snippet.");
            return;
        };
        ui.heading("Snippet");
        let mut changed = false;
        let field_w = ui.available_width();
        ui.horizontal(|ui| {
            ui.label("Title");
            changed |= ui
                .add(egui::TextEdit::singleline(&mut editor.title).desired_width(field_w - 60.0))
                .on_hover_text("The snippet's name, shown in lists and in the exported packet.")
                .changed();
        });
        ui.horizontal(|ui| {
            ui.label("Language");
            changed |= ui.add(egui::TextEdit::singleline(&mut editor.language).desired_width(120.0)).on_hover_text("The code language, used for the code fence in Markdown output, for example rust, gdscript, lua.").changed();
            ui.label("Stack");
            changed |= ui.add(egui::TextEdit::singleline(&mut editor.stack).desired_width(140.0)).on_hover_text("The stack or project group, for example godot-4.7, win32-egui, wow-addon, userscript, general.").changed();
        });
        ui.horizontal(|ui| {
            ui.label("Tags");
            let resp = ui
                .add(egui::TextEdit::singleline(&mut self.tags_text).desired_width(field_w - 60.0));
            let resp = resp
                .on_hover_text("Comma-separated tags used for filtering, stored as a JSON list.");
            if resp.changed() {
                editor.tags = self
                    .tags_text
                    .split(',')
                    .map(|t| t.trim().to_ascii_lowercase())
                    .filter(|t| !t.is_empty())
                    .collect();
                changed = true;
            }
        });
        ui.label("Rule / Gotcha Note");
        changed |= ui
            .text_edit_multiline(&mut editor.note)
            .on_hover_text(
                "A usage rule or gotcha. It is exported with the snippet so the AI sees it.",
            )
            .changed();
        ui.label("Code");
        let mut code = editor.code.clone();
        let p = palette(self.config.theme_mode);
        let lang = editor.language.clone();
        let mut layouter = |ui: &egui::Ui, text: &str, wrap_width: f32| {
            let mut job = highlight_job(text, &lang, &p);
            job.wrap.max_width = wrap_width;
            ui.fonts(|f| f.layout_job(job))
        };
        let resp = ui.add(
            egui::TextEdit::multiline(&mut code)
                .font(egui::TextStyle::Monospace)
                .desired_rows(14)
                .desired_width(f32::INFINITY)
                .layouter(&mut layouter),
        );
        resp.on_hover_text(
            "The snippet's code. Use a monospace editor; the content is stored exactly as typed.",
        );
        if code != editor.code {
            editor.code = code;
            changed = true;
        }
        if changed {
            editor.refresh_hash_and_tokens();
            self.editor = Some(editor.clone());
        }
        if editor.is_stale {
            ui.horizontal(|ui| {
                ui.label("[Stale Source] The source file is gone.");
                if ui
                    .button("Keep as Manual")
                    .on_hover_text("Keep this snippet and detach it from the missing source file.")
                    .clicked()
                {
                    let _ = self.db.keep_as_manual(&editor.id);
                    editor.source_path = None;
                    editor.is_stale = false;
                    self.editor = Some(editor.clone());
                    self.status = "Kept as a manual snippet.".to_string();
                }
                if ui
                    .button("Remove")
                    .on_hover_text("Delete this snippet from the local database.")
                    .clicked()
                {
                    let _ = self.db.delete(&editor.id);
                    self.editor = None;
                    return;
                }
            });
        }
        ui.horizontal(|ui| {
            if ui
                .button("Save")
                .on_hover_text("Save the edits above into the local database.")
                .clicked()
            {
                let _ = self.db.upsert(&editor);
                self.status = "Saved.".to_string();
            }
            if ui
                .button("Delete")
                .on_hover_text("Delete this snippet from the local database.")
                .clicked()
            {
                let _ = self.db.delete(&editor.id);
                self.editor = None;
                self.selected_id = None;
                return;
            }
            if ui
                .button("Duplicate")
                .on_hover_text("Make a copy of this snippet as a new manual snippet.")
                .clicked()
            {
                let mut copy = editor.clone();
                copy.id = uuid::Uuid::new_v4().to_string();
                copy.title = format!("{} (copy)", copy.title);
                copy.source_path = None;
                copy.refresh_hash_and_tokens();
                let _ = self.db.upsert(&copy);
                self.select(copy);
                return;
            }
            if ui
                .button("+ Add to Injection Tray")
                .on_hover_text("Queue this snippet for the next copy or export.")
                .clicked()
                && !self.queue.contains(&editor.id)
            {
                self.queue.push(editor.id.clone());
            }
        });
        let _ = self.selected_id.clone();
    }

    fn tray_ui(&mut self, ui: &mut egui::Ui, p: &Palette) {
        ui.heading("Injection Tray");
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                let queued = self.queued_snippets();
                for (idx, s) in queued.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(format!("{}. {} (~{} tokens)", idx + 1, s.title, s.token_est))
                            .on_hover_text("A queued snippet. Use the arrows to change the export order.");
                        if ui.button("Up").on_hover_text("Move this snippet earlier in the export order.").clicked() && idx > 0 {
                            self.queue.swap(idx, idx - 1);
                        }
                        if ui.button("Down").on_hover_text("Move this snippet later in the export order.").clicked() && idx + 1 < self.queue.len() {
                            self.queue.swap(idx, idx + 1);
                        }
                        if ui.button("Remove").on_hover_text("Remove this snippet from the tray. The snippet itself is not deleted.").clicked() {
                            self.queue.remove(idx);
                        }
                    });
                }
                ui.horizontal(|ui| {
                    ui.label("Task Goal");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.task_goal)
                            .desired_width(460.0)
                            .hint_text("Optional goal for this packet..."),
                    )
                        .on_hover_text("Optional one-line goal placed at the top of the exported packet so the AI knows the task.");
                });
                egui::ComboBox::from_id_salt("format")
                    .selected_text(self.format.label())
                    .show_ui(ui, |ui| {
                        for f in OutputFormat::all() {
                            ui.selectable_value(&mut self.format, f, f.label())
                                .on_hover_text("Choose the export format: Markdown for chat, Agent XML for coding agents, Minimal Raw for plain concatenation.");
                        }
                    });
                let payload = self.payload();
                let report = guard::scan_with(&payload, &self.config.custom_secret_patterns);
                if report.is_clean() {
                    ui.label("Guard: Clean").on_hover_text("The guard scanned the queued payload and found no API keys, bearer tokens, .env secrets, or user profile paths.");
                } else {
                    ui.colored_label(p.warn, format!(
                        "Guard: {} match(es) — {}",
                        report.count(),
                        report.categories().join(", ")
                    ))
                    .on_hover_text("The guard found possible secrets or private paths in the queued payload. Redact before copying, or copy as-is if you are sure.");
                    if ui.button("Redact & Copy").on_hover_text("Copy with secrets replaced by [REDACTED_SECRET] and user paths replaced by %USERPROFILE%.").clicked() {
                        self.copy_payload(true);
                    }
                }
                ui.horizontal(|ui| {
                    if ui.button("Copy to Clipboard (Ctrl+Enter)").on_hover_text("Format the queued snippets and copy them to the clipboard, with secrets redacted. Each queued snippet's use count goes up by one.").clicked() {
                        self.copy_payload(true);
                    }
                    if ui.button("Copy As-Is (Unredacted)").on_hover_text("Copy exactly as formatted, WITHOUT redaction, even if the guard found matches. Only use this when you are sure the payload contains no secrets.").clicked() {
                        self.copy_payload(false);
                    }
                    if ui.button("Write INJECT_CONTEXT.md (Ctrl+Shift+E)").on_hover_text("Write the formatted packet to the export path so command-line coding agents can read it as INJECT_CONTEXT.md. Exports are always redacted.").clicked() {
                        self.write_export();
                    }
                    if ui.button("Clear Tray").on_hover_text("Remove every snippet from the tray. Nothing is deleted.").clicked() {
                        self.queue.clear();
                    }
                });
            });
            let used = total_tokens(&self.queued_snippets());
            token_ring(ui, used, self.config.token_budget_target, p);
        });
    }
}

#[cfg(test)]
mod export_tests {
    use super::*;

    fn snippet_with_secret() -> Snippet {
        Snippet::new_manual(
            "Deploy helper",
            "rust",
            "general",
            "let key = \"sk-1234567890abcdef\";\nlet other = \"Xk9mQ2vR8wZ4pL7nB3sD6fH1jK\";",
        )
    }

    #[test]
    fn export_to_temp_file_is_redacted() {
        let snippets = vec![snippet_with_secret()];
        let text = build_outbound(OutputFormat::Markdown, &snippets, "goal", &[], true);
        let dir = std::env::temp_dir().join(format!("pf-export-test-{}", std::process::id()));
        let path = dir.join("INJECT_CONTEXT.md");
        write_text_file(&path, &text).expect("write export");
        let written = std::fs::read_to_string(&path).expect("read export");
        assert!(written.contains("[REDACTED_SECRET]"), "got: {written}");
        assert!(!written.contains("sk-1234567890abcdef"));
        assert!(!written.contains("Xk9mQ2vR8wZ4pL7nB3sD6fH1jK"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unredacted_outbound_is_explicit_only() {
        let snippets = vec![snippet_with_secret()];
        let raw = build_outbound(OutputFormat::Markdown, &snippets, "", &[], false);
        assert!(raw.contains("sk-1234567890abcdef"));
    }
}
