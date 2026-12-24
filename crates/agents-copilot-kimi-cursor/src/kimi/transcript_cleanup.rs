//! Takes Kimi's own lines out of what a terminal showed.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;

static NOISE: LazyLock<Vec<JsRegex>> = LazyLock::new(|| {
    let patterns = [
        (r"^Welcome to Kimi Code!?$", "i"),
        (r"^Send \/help for help information\.?$", "i"),
        (r"^Run \/login or \/provider to get started\.?$", "i"),
        (r"^Directory:\s", ""),
        (r"^Session:\s*\S*$", ""),
        (r"^Model:\s", ""),
        (r"^Version:\s+\d+\.\d+\.\d+\S*$", ""),
        (r"^MCP:\s", ""),
        (r"^No session yet\b", "i"),
        (r"^\s*To resume this session:\s+kimi\s+-r\s+\S+$", "i"),
        (r"^\s*Bye!$", ""),
    ];
    let patterns = patterns.into_iter();
    patterns
        .map(|(source, flags)| JsRegex::new(source, flags))
        .collect()
});

/// `cleanKimiTranscript(rawText)`. What every agent's lines go through is handed in: `filterNoiseLines`, which
/// also takes this agent's patterns, and `finalizeTranscript`.
pub fn clean_kimi_transcript(
    raw_text: &str,
    filter_noise_lines: impl FnOnce(&[&str], &[JsRegex]) -> Vec<String>,
    finalize_transcript: impl FnOnce(&str) -> Option<String>,
) -> Option<String> {
    static BLANK_LINES: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\n{3,}", "g"));
    let lines: Vec<&str> = raw_text.split('\n').collect();
    let text = filter_noise_lines(&lines, &NOISE).join("\n");
    finalize_transcript(&BLANK_LINES.replace_all(&text, "\n\n"))
}
