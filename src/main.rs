//! PromptForge Local — bootstrap, single-instance guard, CLI parity, and
//! the eframe entry point. 100% offline: no network code anywhere.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod clipboard;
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

/// Single-instance guard: an exclusive lock file in `data/` containing
/// the owning PID and a Unix timestamp. On startup an existing lock is
/// reclaimed when it is unreadable, older than 24 hours, or its PID is
/// no longer running (a crashed run) — with a warning on stderr. A live,
/// fresh lock blocks startup. `Drop` removes the file only when this
/// process still owns it.
struct InstanceGuard {
    path: PathBuf,
    pid: u32,
}

/// Locks older than this are always treated as stale.
const LOCK_STALE_AFTER_SECS: u64 = 24 * 60 * 60;

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(windows)]
fn pid_alive(pid: u32) -> bool {
    std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
        .unwrap_or(false)
}

#[cfg(unix)]
fn pid_alive(pid: u32) -> bool {
    // Linux: /proc is authoritative. Elsewhere on Unix, signal 0 probes.
    let proc_path = format!("/proc/{pid}");
    if std::path::Path::new("/proc").is_dir() {
        return std::path::Path::new(&proc_path).exists();
    }
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(not(any(windows, unix)))]
fn pid_alive(_pid: u32) -> bool {
    true // Unknown platform: never reclaim on liveness alone.
}

impl InstanceGuard {
    fn acquire() -> Result<InstanceGuard, String> {
        let dir = AppConfig::db_path()
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("data"));
        Self::acquire_in(&dir)
    }

    fn acquire_in(dir: &std::path::Path) -> Result<InstanceGuard, String> {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let path = dir.join("instance.lock");
        let pid = std::process::id();
        for attempt in 0..2 {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(mut f) => {
                    let _ = writeln!(f, "{pid}");
                    let _ = writeln!(f, "{}", unix_now());
                    return Ok(InstanceGuard { path, pid });
                }
                Err(_) if attempt == 0 && Self::lock_is_stale(&path) => {
                    eprintln!(
                        "Warning: reclaiming stale instance lock at {}",
                        path.display()
                    );
                    let _ = std::fs::remove_file(&path);
                }
                Err(_) => {
                    return Err(
                        "PromptForge Local is already running. Check the notification area."
                            .to_string(),
                    )
                }
            }
        }
        Err("Could not acquire the instance lock.".to_string())
    }

    /// A lock is stale when its contents cannot be parsed, when it is
    /// older than [`LOCK_STALE_AFTER_SECS`], or when its PID is dead.
    fn lock_is_stale(path: &std::path::Path) -> bool {
        let Ok(text) = std::fs::read_to_string(path) else {
            return true;
        };
        let mut lines = text.lines();
        let pid: u32 = match lines.next().and_then(|l| l.trim().parse().ok()) {
            Some(p) => p,
            None => return true,
        };
        let stamp: u64 = lines
            .next()
            .and_then(|l| l.trim().parse().ok())
            .unwrap_or(0);
        if unix_now().saturating_sub(stamp) > LOCK_STALE_AFTER_SECS {
            return true;
        }
        !pid_alive(pid)
    }
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        // Remove only our own lock: another process may have reclaimed
        // the path and written its own.
        if let Ok(text) = std::fs::read_to_string(&self.path) {
            let owner: Option<u32> = text.lines().next().and_then(|l| l.trim().parse().ok());
            if owner == Some(self.pid) {
                let _ = std::fs::remove_file(&self.path);
            }
        }
    }
}

fn print_help() {
    println!(
        "PromptForge Local — offline snippet manager\n\nUSAGE:\n  promptforge-local                 Launch the window\n  promptforge-local --headless --scan   Rescan watch folders and exit\n  promptforge-local --list [--json]     List snippets\n  promptforge-local --search <query> [--json]\n  promptforge-local --export [--format markdown|xml|raw] [--goal <goal>] [--out <path>] [--ids id1,id2] [--no-redact]\n  promptforge-local --version\n  promptforge-local --help"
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
        // Exports redact by default, exactly like the GUI; --no-redact
        // is the explicit opt-out, mirroring the GUI's Copy As-Is.
        let raw = format_packet(format, &snippets, &goal);
        let text = if args.iter().any(|a| a == "--no-redact") {
            raw
        } else {
            guard::redact_with(&raw, &cfg.custom_secret_patterns)
        };
        let report = guard::scan_with(&text, &cfg.custom_secret_patterns);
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

#[cfg(test)]
mod lock_tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pf-lock-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn write_lock(dir: &std::path::Path, pid: u32, stamp: u64) {
        std::fs::write(dir.join("instance.lock"), format!("{pid}\n{stamp}\n")).expect("write lock");
    }

    #[test]
    fn dead_pid_lock_is_reclaimed() {
        let dir = temp_dir("dead");
        write_lock(&dir, 999_999, unix_now());
        let guard = InstanceGuard::acquire_in(&dir).expect("reclaim dead lock");
        drop(guard);
        assert!(!dir.join("instance.lock").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn live_fresh_lock_blocks() {
        let dir = temp_dir("live");
        write_lock(&dir, std::process::id(), unix_now());
        assert!(InstanceGuard::acquire_in(&dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_lock_is_reclaimed_even_with_live_pid() {
        let dir = temp_dir("old");
        write_lock(
            &dir,
            std::process::id(),
            unix_now() - LOCK_STALE_AFTER_SECS - 60,
        );
        assert!(InstanceGuard::acquire_in(&dir).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn garbage_lock_is_reclaimed() {
        let dir = temp_dir("garbage");
        std::fs::write(dir.join("instance.lock"), "not a lock").expect("write");
        assert!(InstanceGuard::acquire_in(&dir).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn drop_keeps_another_owners_lock() {
        let dir = temp_dir("owner");
        let guard = InstanceGuard::acquire_in(&dir).expect("acquire");
        // Another process reclaims and rewrites the lock.
        write_lock(&dir, 424_242, unix_now());
        drop(guard);
        assert!(dir.join("instance.lock").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
