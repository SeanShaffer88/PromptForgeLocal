//! The single outbound-payload builder. Clipboard copy, file export and
//! the CLI all build payloads here so the paths can never diverge:
//! redaction is applied inside this function, by default.

use crate::db::Snippet;
use crate::formatter::{format_packet, OutputFormat};
use crate::guard;

/// Build the payload for `snippets`. When `redacted` is true (the default
/// everywhere in the app) the whole packet passes through the secret
/// guard before it leaves.
pub fn build_outbound(
    format: OutputFormat,
    snippets: &[Snippet],
    goal: &str,
    user_patterns: &[String],
    redacted: bool,
) -> String {
    let raw = format_packet(format, snippets, goal);
    if redacted {
        guard::redact_with(&raw, user_patterns)
    } else {
        raw
    }
}

/// Scan a payload and return a short human warning, if anything was found.
pub fn guard_warning(payload: &str, user_patterns: &[String]) -> Option<String> {
    let report = guard::scan_with(payload, user_patterns);
    if report.is_clean() {
        None
    } else {
        Some(format!(
            "Guard: {} possible secret(s) ({})",
            report.count(),
            report.categories().join(", ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Snippet;

    #[test]
    fn outbound_redacts_by_default_path() {
        let mut s = Snippet::new_manual(
            "t",
            "rust",
            "general",
            "let k = \"sk-abcdefghijklmnopqrst\";",
        );
        s.id = "x".to_string();
        let out = build_outbound(OutputFormat::MinimalRaw, &[s], "", &[], true);
        assert!(out.contains("[REDACTED_SECRET]"), "got: {out}");
        assert!(!out.contains("sk-abcdefghijklmnopqrst"));
    }

    #[test]
    fn outbound_unredacted_is_explicit() {
        let mut s = Snippet::new_manual(
            "t",
            "rust",
            "general",
            "let k = \"sk-abcdefghijklmnopqrst\";",
        );
        s.id = "x".to_string();
        let out = build_outbound(OutputFormat::MinimalRaw, &[s], "", &[], false);
        assert!(out.contains("sk-abcdefghijklmnopqrst"));
    }
}
