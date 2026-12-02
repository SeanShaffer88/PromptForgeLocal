//! Pre-flight secret & sensitive-path scanner. Local regex scan only.
//!
//! Rule set: a small table of named regex rules (see [`builtin_rules`])
//! plus an entropy heuristic for unprefixed high-entropy strings, plus
//! optional user-supplied regex rules from `config.toml`
//! (`custom_secret_patterns`). Adding a built-in rule = adding one entry
//! to the table; the scan/redact walkers pick it up automatically.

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

/// How a matched rule is rewritten by [`redact_with`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rewrite {
    /// Replace the whole match with `[REDACTED_SECRET]`.
    Secret,
    /// Replace with `Bearer [REDACTED_SECRET]`.
    Bearer,
    /// Keep capture group 1 (the key name), replace the value.
    EnvValue,
    /// Replace the whole match with `%USERPROFILE%`.
    UserPath,
}

struct Rule {
    category: &'static str,
    regex: Regex,
    rewrite: Rewrite,
}

fn builtin_rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| {
        vec![
            Rule {
                category: "API key",
                regex: Regex::new(
                    r"(?i)(sk-[A-Za-z0-9\-_]{10,}|ghp_[A-Za-z0-9]{20,}|AIza[A-Za-z0-9\-_]{20,}|AKIA[A-Z0-9]{16})",
                )
                .expect("api key regex"),
                rewrite: Rewrite::Secret,
            },
            Rule {
                category: "Bearer token",
                regex: Regex::new(r"(?i)Bearer\s+[A-Za-z0-9\-_\.=]{10,}").expect("bearer regex"),
                rewrite: Rewrite::Bearer,
            },
            Rule {
                category: ".env secret",
                regex: Regex::new(
                    r"(?:export\s+)?([A-Z][A-Z0-9_]*(?:KEY|TOKEN|SECRET|PASSWORD))\s*=\s*(\S+)",
                )
                .expect("env regex"),
                rewrite: Rewrite::EnvValue,
            },
            Rule {
                category: "User profile path",
                regex: Regex::new(r#"(?i)C:\\Users\\[^\\\s"']+"#).expect("path regex"),
                rewrite: Rewrite::UserPath,
            },
        ]
    })
}

fn token_regex() -> &'static Regex {
    static T: OnceLock<Regex> = OnceLock::new();
    T.get_or_init(|| Regex::new(r"[A-Za-z0-9+/=_\-]{20,}").expect("token regex"))
}

/// Shannon entropy in bits per character.
fn shannon_entropy(s: &str) -> f64 {
    let mut counts = [0u32; 256];
    for b in s.bytes() {
        counts[b as usize] += 1;
    }
    let len = s.len() as f64;
    counts
        .iter()
        .filter(|&&c| c > 0)
        .map(|&c| {
            let p = c as f64 / len;
            -p * p.log2()
        })
        .sum()
}

/// Conservative high-entropy test: long, mixed character classes, high
/// entropy, and not path-like or repetitive. Tuned so ordinary code
/// identifiers and file paths do not trip it.
pub fn looks_like_secret(token: &str) -> bool {
    if token.len() < 20 {
        return false;
    }
    // Path-like tokens (segments, trailing separators, URL pieces).
    if token.contains("//") || token.ends_with('/') || token.matches('/').count() >= 2 {
        return false;
    }
    if token.starts_with("http") || token.contains("www.") {
        return false;
    }
    let (mut upper, mut lower, mut digit, mut symbol) = (false, false, false, false);
    for c in token.chars() {
        match c {
            'A'..='Z' => upper = true,
            'a'..='z' => lower = true,
            '0'..='9' => digit = true,
            _ => symbol = true,
        }
    }
    let classes = [upper, lower, digit, symbol].iter().filter(|&&b| b).count();
    if classes < 3 || !digit {
        return false;
    }
    // Repetition guard: a real secret uses a wide slice of its alphabet.
    let distinct = token
        .chars()
        .collect::<std::collections::HashSet<_>>()
        .len();
    if distinct * 3 < token.len() {
        return false;
    }
    shannon_entropy(token) >= 4.5
}

fn entropy_findings(text: &str) -> Vec<String> {
    token_regex()
        .find_iter(text)
        .map(|m| m.as_str())
        .filter(|t| looks_like_secret(t))
        .map(|t| t.to_string())
        .collect()
}

fn compile_user_rules(patterns: &[String]) -> Vec<Regex> {
    patterns.iter().filter_map(|p| Regex::new(p).ok()).collect()
}

/// Scan with only the built-in rules (convenience wrapper).
#[allow(dead_code)]
pub fn scan(text: &str) -> GuardReport {
    scan_with(text, &[])
}

pub fn scan_with(text: &str, user_patterns: &[String]) -> GuardReport {
    let mut findings = Vec::new();
    for rule in builtin_rules() {
        for m in rule.regex.find_iter(text) {
            findings.push(Finding {
                category: rule.category,
                matched: m.as_str().to_string(),
            });
        }
    }
    for token in entropy_findings(text) {
        findings.push(Finding {
            category: "High-entropy string",
            matched: token,
        });
    }
    for re in compile_user_rules(user_patterns) {
        for m in re.find_iter(text) {
            findings.push(Finding {
                category: "Custom rule",
                matched: m.as_str().to_string(),
            });
        }
    }
    GuardReport { findings }
}

/// Redact with only the built-in rules (convenience wrapper).
#[allow(dead_code)]
pub fn redact(text: &str) -> String {
    redact_with(text, &[])
}

/// Replace secrets with `[REDACTED_SECRET]` and user paths with
/// `%USERPROFILE%`. Applies built-in rules, the entropy heuristic, and
/// any user-supplied regex rules, in that order.
pub fn redact_with(text: &str, user_patterns: &[String]) -> String {
    let mut out = text.to_string();
    for rule in builtin_rules() {
        out = match rule.rewrite {
            Rewrite::Secret => rule
                .regex
                .replace_all(&out, "[REDACTED_SECRET]")
                .into_owned(),
            Rewrite::Bearer => rule
                .regex
                .replace_all(&out, "Bearer [REDACTED_SECRET]")
                .into_owned(),
            Rewrite::EnvValue => rule
                .regex
                .replace_all(&out, |caps: &regex::Captures<'_>| {
                    let key = caps.get(1).map(|m| m.as_str()).unwrap_or("SECRET");
                    format!("{key}=[REDACTED_SECRET]")
                })
                .into_owned(),
            Rewrite::UserPath => rule.regex.replace_all(&out, "%USERPROFILE%").into_owned(),
        };
    }
    // Entropy pass over what is left.
    let tokens = entropy_findings(&out);
    for token in tokens {
        out = out.replace(&token, "[REDACTED_SECRET]");
    }
    for re in compile_user_rules(user_patterns) {
        out = re.replace_all(&out, "[REDACTED_SECRET]").into_owned();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_and_redacts() {
        let text =
            "key sk-1234567890abcdef and path C:\\Users\\sean\\file.rs API_KEY=supersecretvalue";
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

    #[test]
    fn entropy_catches_unprefixed_secret() {
        let secret = "Xk9mQ2vR8wZ4pL7nB3sD6fH1jK";
        assert!(looks_like_secret(secret));
        let text = format!("token = \"{secret}\"");
        let report = scan(&text);
        assert!(
            report.categories().contains(&"High-entropy string"),
            "got {:?}",
            report.findings
        );
        assert!(!redact(&text).contains(secret));
    }

    #[test]
    fn entropy_ignores_common_false_positives() {
        // Long lowercase snake_case identifier.
        assert!(!looks_like_secret("very_long_snake_case_identifier_name"));
        // Repeated characters.
        assert!(!looks_like_secret("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"));
        // Path-like token.
        assert!(!looks_like_secret("some/very/long/filesystem/path/segment"));
        // Ordinary words strung together.
        assert!(!looks_like_secret("thequickbrownfoxjumpsoverthelazydog"));
        // A normal code line stays clean.
        assert!(scan("let total = calculate_invoice_total_for_customer(account);").is_clean());
    }

    #[test]
    fn user_rules_extend_scan_and_redact() {
        let patterns = vec![r"ACME-[0-9]{6}".to_string()];
        let text = "deploy key ACME-123456 here";
        let report = scan_with(text, &patterns);
        assert!(report.categories().contains(&"Custom rule"));
        assert!(!redact_with(text, &patterns).contains("ACME-123456"));
        // Built-ins alone do not know the custom shape.
        assert!(scan(text).is_clean());
    }

    #[test]
    fn invalid_user_rule_is_ignored_not_panicked() {
        let patterns = vec!["([".to_string()];
        assert!(scan_with("anything", &patterns).is_clean());
        assert_eq!(redact_with("anything", &patterns), "anything");
    }
}
