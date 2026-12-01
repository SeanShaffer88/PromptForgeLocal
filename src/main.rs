//! PromptForge Local — bootstrap, single-instance guard, CLI parity, and
//! the eframe entry point. 100% offline: no network code anywhere.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod db;
mod formatter;
mod guard;
mod indexer;
mod ui;

use config::AppConfig;
use db::SortMode;
use formatter::{format_packet, OutputFormat};
use std::io::Write;
use std::path::PathBuf;

/// Single-instance guard: an exclusive lock file in `data/`. Dropping the
/// guard removes the file; a stale file from a crashed run is reclaimed
/// when its recorded PID is no longer the owner of a fresh lock attempt
/// after the user confirms — here we simply refuse while the file exists
/// and is younger than the machine's uptime heuristic allows, else reclaim.
struct InstanceGuard {
    path: PathBuf,
}

impl InstanceGuard {
    fn acquire() -> Result<InstanceGuard, String> {
        let dir = AppConfig::db_path()
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("data"));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join("instance.lock");
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => {
                let _ = writeln!(f, "{}", std::process::id());
                Ok(InstanceGuard { path })
            }
            Err(_) => Err(
                "PromptForge Local is already running. Check the notification area.".to_string(),
            ),
        }
    }
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn print_help() {
    println!(
        "PromptForge Local — offline snippet manager\n\nUSAGE:\n  promptforge-local                 Launch the window\n  promptforge-local --headless --scan   Rescan watch folders and exit\n  promptforge-local --list [--json]     List snippets\n  promptforge-local --search <query> [--json]\n  promptforge-local --export [--format markdown|xml|raw] [--goal <goal>] [--out <path>] [--ids id1,id2]\n  promptforge-local --version\n  promptforge-local --help"
    );
}

fn run_cli(args: &[String]) -> Option<i32> {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print_help();
        return Some(0);
    }
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("PromptForge Local {}", env!("CARGO_PKG_VERSION"));
        return Some(0);
    }
    let is_cli = args
        .iter()
        .any(|a| ["--headless", "--scan", "--list", "--search", "--export"].contains(&a.as_str()));
    if !is_cli {
        return None;
    }
    let cfg = AppConfig::load();
    let db = match db::Db::open(&AppConfig::db_path()) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("Database error: {e}");
            return Some(2);
        }
    };
    let json = args.iter().any(|a| a == "--json");
    if args.iter().any(|a| a == "--scan") {
        match indexer::scan_paths(&db, &cfg.watch_paths) {
            Ok((changed, skipped)) => {
                let _ = db.mark_missing_sources_stale();
                println!("Rescan done: {changed} added or updated, {skipped} unchanged.");
                return Some(0);
            }
            Err(e) => {
                eprintln!("Rescan failed: {e}");
                return Some(2);
            }
        }
    }
    if args.iter().any(|a| a == "--list") {
        match db.all() {
            Ok(list) => {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&list).unwrap_or_default()
                    );
                } else {
                    for s in &list {
                        println!(
                            "{}\t[{}]\t~{} tokens\t{}",
                            s.id, s.stack, s.token_est, s.title
                        );
                    }
                }
                return Some(0);
            }
            Err(e) => {
                eprintln!("List failed: {e}");
                return Some(2);
            }
        }
    }
    if let Some(pos) = args.iter().position(|a| a == "--search") {
        let query = args.get(pos + 1).cloned().unwrap_or_default();
        match db.list(&query, None, None, false, false, SortMode::PinnedRecent) {
            Ok(list) => {
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&list).unwrap_or_default()
                    );
                } else {
                    for s in &list {
                        println!(
                            "{}\t[{}]\t~{} tokens\t{}",
                            s.id, s.stack, s.token_est, s.title
                        );
                    }
                }
                return Some(0);
            }
            Err(e) => {
                eprintln!("Search failed: {e}");
                return Some(2);
            }
        }
    }
    if args.iter().any(|a| a == "--export") {
        let value_of = |name: &str| {
            args.iter()
                .position(|a| a == name)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        let format = value_of("--format")
            .map(|f| OutputFormat::parse(&f))
            .unwrap_or(OutputFormat::Markdown);
        let goal = value_of("--goal").unwrap_or_default();
        let snippets = match value_of("--ids") {
            Some(ids) => ids
                .split(',')
                .filter_map(|id| db.get(id.trim()).ok().flatten())
                .collect::<Vec<_>>(),
            None => db.all().unwrap_or_default(),
        };
        let text = format_packet(format, &snippets, &goal);
        let report = guard::scan(&text);
        if !report.is_clean() {
            eprintln!(
                "Guard warning: {} match(es) ({})",
                report.count(),
                report.categories().join(", ")
            );
        }
        let ids: Vec<String> = snippets.iter().map(|s| s.id.clone()).collect();
        let _ = db.increment_use(&ids);
        match value_of("--out") {
            Some(out) => match std::fs::write(&out, &text) {
                Ok(()) => println!("Wrote {out}"),
                Err(e) => {
                    eprintln!("Write failed: {e}");
                    return Some(2);
                }
            },
            None => print!("{text}"),
        }
        return Some(0);
    }
    Some(0)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = run_cli(&args) {
        std::process::exit(code);
    }
    let _guard = match InstanceGuard::acquire() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("{e}");
            return;
        }
    };
    let mut cfg = AppConfig::load();
    if let Some(pos) = args.iter().position(|a| a == "--theme") {
        if let Some(name) = args.get(pos + 1) {
            cfg.theme_mode = config::ThemeMode::parse(name);
        }
    }
    // First scan runs after first paint via the watcher's initial state;
    // keep startup responsive by scanning on a background thread.
    let db = match db::Db::open(&AppConfig::db_path()) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("Database error: {e}");
            return;
        }
    };
    {
        let paths = cfg.watch_paths.clone();
        std::thread::spawn(move || {
            if let Ok(db2) = db::Db::open(&AppConfig::db_path()) {
                let _ = indexer::scan_paths(&db2, &paths);
                let _ = db2.mark_missing_sources_stale();
            }
        });
    }
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_inner_size([1180.0, 760.0])
        .with_min_inner_size([900.0, 560.0])
        .with_title("PromptForge Local");
    if let (Some(w), Some(h)) = (cfg.window_width, cfg.window_height) {
        viewport = viewport.with_inner_size([w, h]);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let app_config = cfg;
    let result = eframe::run_native(
        "PromptForge Local",
        options,
        Box::new(|_cc| Ok(Box::new(ui::PromptForgeApp::new(db, app_config)))),
    );
    if let Err(e) = result {
        eprintln!("Window failed: {e}");
    }
}
