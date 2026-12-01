//! Deterministic output templates and the token estimator.

use crate::db::Snippet;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum OutputFormat {
    Markdown,
    AgentXml,
    MinimalRaw,
}

impl OutputFormat {
    pub fn label(self) -> &'static str {
        match self {
            OutputFormat::Markdown => "Claude / ChatGPT Markdown",
            OutputFormat::AgentXml => "Agent XML",
            OutputFormat::MinimalRaw => "Minimal Raw",
        }
    }
    pub fn parse(s: &str) -> OutputFormat {
        match s.trim().to_ascii_lowercase().as_str() {
            "xml" | "agentxml" | "agent-xml" | "agent xml" => OutputFormat::AgentXml,
            "raw" | "minimal" | "minimalraw" | "minimal raw" => OutputFormat::MinimalRaw,
            _ => OutputFormat::Markdown,
        }
    }
    pub fn all() -> [OutputFormat; 3] {
        [
            OutputFormat::Markdown,
            OutputFormat::AgentXml,
            OutputFormat::MinimalRaw,
        ]
    }
}

/// Token estimate: `ceil(char_count / 3.8)` over Unicode characters.
pub fn estimate_tokens(text: &str) -> i64 {
    let chars = text.chars().count() as f64;
    (chars / 3.8).ceil() as i64
}

pub fn total_tokens(snippets: &[Snippet]) -> i64 {
    snippets.iter().map(|s| s.token_est).sum()
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn comment_prefix(language: &str) -> &'static str {
    match language.to_ascii_lowercase().as_str() {
        "lua" | "sql" => "--",
        "python" | "gdscript" | "toml" | "yaml" | "shell" | "bash" => "#",
        "html" | "xml" | "markdown" => "<!--",
        _ => "//",
    }
}

pub fn format_packet(format: OutputFormat, snippets: &[Snippet], task_goal: &str) -> String {
    let goal = task_goal.trim();
    match format {
        OutputFormat::Markdown => {
            let mut out = format!(
                "## Context Packet ({} snippets | ~{} tokens)\n",
                snippets.len(),
                total_tokens(snippets)
            );
            if !goal.is_empty() {
                out.push_str(&format!("**Goal:** {goal}\n"));
            }
            out.push('\n');
            for (i, s) in snippets.iter().enumerate() {
                out.push_str(&format!("### {}. {} `[{}]`\n", i + 1, s.title, s.stack));
                if !s.note.trim().is_empty() {
                    out.push_str(&format!("> **Rule / Gotcha:** {}\n", s.note.trim()));
                }
                if let Some(p) = &s.source_path {
                    out.push_str(&format!("> **Source:** `{p}`\n"));
                }
                out.push_str(&format!(
                    "\n```{}\n{}\n```\n\n",
                    s.language,
                    s.code.trim_end()
                ));
            }
            out
        }
        OutputFormat::AgentXml => {
            let mut out = format!(
                "<context_packet count=\"{}\" est_tokens=\"{}\">\n",
                snippets.len(),
                total_tokens(snippets)
            );
            if !goal.is_empty() {
                out.push_str(&format!("<goal>{}</goal>\n", xml_escape(goal)));
            }
            for (i, s) in snippets.iter().enumerate() {
                out.push_str(&format!(
                    "  <snippet index=\"{}\" title=\"{}\" stack=\"{}\" language=\"{}\">\n",
                    i + 1,
                    xml_escape(&s.title),
                    xml_escape(&s.stack),
                    xml_escape(&s.language)
                ));
                if !s.note.trim().is_empty() {
                    out.push_str(&format!("    <rule>{}</rule>\n", xml_escape(s.note.trim())));
                }
                if let Some(p) = &s.source_path {
                    out.push_str(&format!("    <source>{}</source>\n", xml_escape(p)));
                }
                out.push_str("    <code>\n");
                out.push_str(s.code.trim_end());
                out.push_str("\n    </code>\n  </snippet>\n");
            }
            out.push_str("</context_packet>\n");
            out
        }
        OutputFormat::MinimalRaw => {
            let mut parts = Vec::new();
            for s in snippets {
                let prefix = comment_prefix(&s.language);
                let closer = if prefix == "<!--" { " -->" } else { "" };
                parts.push(format!(
                    "{prefix} --- {} ---{closer}\n{}",
                    s.title,
                    s.code.trim_end()
                ));
            }
            parts.join("\n\n")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Snippet {
        let mut s = Snippet::new_manual("Hello", "rust", "general", "fn main() {}");
        s.note = "careful".to_string();
        s.refresh_hash_and_tokens();
        s
    }

    #[test]
    fn token_estimator_is_ceil_div_3_8() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("abcd"), 2); // ceil(4/3.8)
        assert_eq!(estimate_tokens("a"), 1);
    }

    #[test]
    fn markdown_packet_shape() {
        let out = format_packet(OutputFormat::Markdown, &[sample()], "Ship it");
        assert!(out.contains("## Context Packet (1 snippets"));
        assert!(out.contains("**Goal:** Ship it"));
        assert!(out.contains("### 1. Hello `[general]`"));
        assert!(out.contains("```rust"));
    }

    #[test]
    fn xml_packet_escapes_and_raw_separates() {
        let xml = format_packet(OutputFormat::AgentXml, &[sample()], "");
        assert!(xml.contains("<context_packet count=\"1\""));
        assert!(xml.contains("<rule>careful</rule>"));
        let raw = format_packet(OutputFormat::MinimalRaw, &[sample(), sample()], "");
        assert!(raw.contains("// --- Hello ---"));
    }
}
