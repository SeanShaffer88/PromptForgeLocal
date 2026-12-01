//! `config.toml` load/save. Human-readable, local only, carries a
//! `schema_version` so future versions can migrate it upward.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const CURRENT_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Gruvbox,
    Contrast,
}

impl ThemeMode {
    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::Gruvbox => "Gruvbox Red",
            ThemeMode::Contrast => "High Contrast Red",
        }
    }
    pub fn parse(s: &str) -> ThemeMode {
        match s.trim().to_ascii_lowercase().as_str() {
            "contrast" | "highcontrast" | "high-contrast" => ThemeMode::Contrast,
            _ => ThemeMode::Gruvbox,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrayPosition {
    Bottom,
    Right,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub schema_version: u32,
    pub watch_paths: Vec<String>,
    pub active_workspace_export_path: String,
    pub token_budget_target: u32,
    pub theme_mode: ThemeMode,
    pub minimize_to_tray: bool,
    pub global_hotkey: String,
    pub tray_position: TrayPosition,
    pub window_width: Option<f32>,
    pub window_height: Option<f32>,
    /// Extra secret patterns (regex) for the guard scanner, on top of
    /// the built-in rules. Invalid patterns are ignored, never fatal.
    pub custom_secret_patterns: Vec<String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            watch_paths: Vec::new(),
            active_workspace_export_path: "./INJECT_CONTEXT.md".to_string(),
            token_budget_target: 4000,
            theme_mode: ThemeMode::Gruvbox,
            minimize_to_tray: true,
            global_hotkey: "Ctrl+Alt+Space".to_string(),
            tray_position: TrayPosition::Bottom,
            window_width: None,
            window_height: None,
            custom_secret_patterns: Vec::new(),
        }
    }
}

impl AppConfig {
    pub fn clamp_budget(&mut self) {
        self.token_budget_target = self.token_budget_target.clamp(1000, 32_000);
    }

    /// Directory that holds `config.toml` and `data/` — the executable's
    /// directory when known, otherwise the current directory.
    pub fn base_dir() -> PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."))
    }

    pub fn config_path() -> PathBuf {
        // Tests and the portable layout both work from the working directory
        // when PROMPTFORGE_HOME is set; otherwise sit beside the executable.
        if let Ok(home) = std::env::var("PROMPTFORGE_HOME") {
            if !home.is_empty() {
                return PathBuf::from(home).join("config.toml");
            }
        }
        Self::base_dir().join("config.toml")
    }

    pub fn db_path() -> PathBuf {
        if let Ok(home) = std::env::var("PROMPTFORGE_HOME") {
            if !home.is_empty() {
                return PathBuf::from(home).join("data").join("snippets.db");
            }
        }
        Self::base_dir().join("data").join("snippets.db")
    }

    pub fn load_from(path: &Path) -> AppConfig {
        let mut cfg = match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str::<AppConfig>(&text).unwrap_or_default(),
            Err(_) => AppConfig::default(),
        };
        if cfg.schema_version < CURRENT_SCHEMA_VERSION {
            cfg.schema_version = CURRENT_SCHEMA_VERSION;
        }
        cfg.clamp_budget();
        cfg
    }

    pub fn load() -> AppConfig {
        Self::load_from(&Self::config_path())
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let text = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_to(&Self::config_path())
    }

    /// Resolve the export target: the configured value may be a file path or
    /// a directory, in which case `INJECT_CONTEXT.md` is appended.
    pub fn export_file_path(&self) -> PathBuf {
        let raw = PathBuf::from(&self.active_workspace_export_path);
        if raw.extension().is_some() {
            raw
        } else {
            raw.join("INJECT_CONTEXT.md")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_spec() {
        let c = AppConfig::default();
        assert_eq!(c.token_budget_target, 4000);
        assert_eq!(c.global_hotkey, "Ctrl+Alt+Space");
        assert!(c.minimize_to_tray);
    }

    #[test]
    fn roundtrip_and_budget_clamp() {
        let dir = std::env::temp_dir().join(format!("pf-cfg-{}", uuid::Uuid::new_v4()));
        let path = dir.join("config.toml");
        let mut c = AppConfig {
            token_budget_target: 99_999,
            ..AppConfig::default()
        };
        c.clamp_budget();
        assert_eq!(c.token_budget_target, 32_000);
        c.save_to(&path).expect("save");
        let back = AppConfig::load_from(&path);
        assert_eq!(back.token_budget_target, 32_000);
        let _ = std::fs::remove_dir_all(dir);
    }
}
