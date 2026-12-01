//! Pre-flight secret & sensitive-path scanner. Local regex scan only.

use regex::Regex;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub category: &'static str,
    pub matched: String,
}

#[derive(Debug, Clone, Default)]
pub struct GuardReport {
    pub findings: Vec<Finding>,
}

impl GuardReport {
    pub fn is_clean(&self) -> bool {
        self.findings.is_empty()
    }
    pub fn count(&self) -> usize {
        self.findings.len()
    }
    pub fn categories(&self) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = Vec::new();
        for f in &self.findings {
            if !out.contains(&f.category) {
                out.push(f.category);
            }
        }
        out
    }
}

struct Patterns {
    api_key: Regex,
    bearer: Regex,
    env_secret: Regex,
    user_path: Regex,
}

fn patterns() -> &'static Patterns {
    static P: OnceLock<Patterns> = OnceLock::new();
    P.get_or_init(|| Patterns {
        api_key: Regex::new(r"(sk-[A-Za-z0-9\-_]{16,}|ghp_[A-Za-z0-9]{20,}|AIza[A-Za-z0-9\-_]{20,}|AKIA[0-9A-Z]{16})")
            .expect("api key regex"),
        bearer: Regex::new(r"(?i)Bearer\s+[A-Za-z0-9\-_\.=]{10,}").expect("bearer regex"),
        env_secret: Regex::new(r#"(?i)(API_KEY|SECRET|TOKEN|PASSWORD)\s*=\s*['"]?[^\s'"]+"#)
            .expect("env regex"),
        user_path: Regex::new(r#"(?i)C:\\Users\\[^\\\s"']+"#).expect("path regex"),
    })
}

pub fn scan(text: &str) -> GuardReport {
    let p = patterns();
    let mut findings = Vec::new();
    for m in p.api_key.find_iter(text) {
        findings.push(Finding {
            category: "API key",
            matched: m.as_str().to_string(),
        });
    }
    for m in p.bearer.find_iter(text) {
        findings.push(Finding {
            category: "Bearer token",
            matched: m.as_str().to_string(),
        });
    }
    for m in p.env_secret.find_iter(text) {
        findings.push(Finding {
            category: ".env secret",
            matched: m.as_str().to_string(),
        });
    }
    for m in p.user_path.find_iter(text) {
        findings.push(Finding {
            category: "User profile path",
            matched: m.as_str().to_string(),
        });
    }
    GuardReport { findings }
}

/// Replace secrets with `[REDACTED_SECRET]` and user paths with `%USERPROFILE%`.
pub fn redact(text: &str) -> String {
    let p = patterns();
    let out = p.api_key.replace_all(text, "[REDACTED_SECRET]");
    let out = p.bearer.replace_all(&out, "Bearer [REDACTED_SECRET]");
    let out = p
        .env_secret
        .replace_all(&out, |caps: &regex::Captures<'_>| {
            let key = caps.get(1).map(|m| m.as_str()).unwrap_or("SECRET");
            format!("{key}=[REDACTED_SECRET]")
        });
    let out = p.user_path.replace_all(&out, "%USERPROFILE%");
    out.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_and_redacts() {
        let text = "key sk-1234567890abcdefghij and path C:\\Users\\sean\\file.rs API_KEY=abc123";
        let report = scan(text);
        assert!(report.count() >= 3, "got {:?}", report.findings);
        let clean = redact(text);
        assert!(clean.contains("[REDACTED_SECRET]"));
        assert!(clean.contains("%USERPROFILE%"));
        assert!(!clean.contains("sk-1234"));
    }

    #[test]
    fn clean_text_passes() {
        assert!(scan("fn main() { println!(\"hi\"); }").is_clean());
    }
}
