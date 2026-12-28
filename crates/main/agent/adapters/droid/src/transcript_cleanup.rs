//! `transcript-cleanup.ts`: what was said, out of what Droid drew in its terminal.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;

/// What Droid draws around the conversation.
static NOISE: LazyLock<Vec<JsRegex>> = LazyLock::new(|| {
    [
        r"Streaming\.\.\.\s*\(Press ESC to stop\)",
        r"^\s*[\u2800-\u28FF]+\s*$",
        r"Auto\s*\([^)]*\)\s*-\s*all actions require approval",
        r"\[BYOK\]",
        r"\[custom\]",
        r"^\s*>\s*$",
        r#"^\s*>\s*Type\s+["'`]"#,
        r"✓\s+v\d+\.\d+\.\d+(?:\.\d+)?\s+ready",
        r"↓\s+Downloading update",
        r"⟳\s+Verifying update",
        r"^\s*IDE\s+[○◌◐◑◒◓◔◕●]",
        r"\[⏱\s+\d+s\]",
    ]
    .map(|pattern| JsRegex::new(pattern, ""))
    .into()
});

/// The cleanup every agent shares: `filterNoiseLines` and `finalizeTranscript` of `handoff/transcript-cleanup.ts`,
/// which another task ports.
pub trait SharedCleanup {
    /// The lines without those that match a pattern, or one of the patterns every agent has.
    fn filter_noise_lines(&self, lines: Vec<String>, patterns: &[JsRegex]) -> Vec<String>;

    /// The text without repeated paragraphs at its end. `None` when nothing is left.
    fn finalize_transcript(&self, text: &str) -> Option<String>;
}

/// The last answer with the prompt it is for. Droid draws an answer again and again while it grows, so only the last
/// drawing is whole. The prompt is above the first one, because an answer's own lines are above the others.
#[must_use]
pub fn clean_droid_transcript(raw: &str, shared: &impl SharedCleanup) -> Option<String> {
    static RESPONSE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^\s*⛬\s", ""));
    static BLANK_LINES: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\n{3,}", "g"));
    let lines = raw.split('\n').map(str::to_owned).collect();
    let kept = shared.filter_noise_lines(lines, &NOISE).join("\n");
    let text = BLANK_LINES.replace_all(&kept, "\n\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let is_response = |line: &&str| RESPONSE.is_match(line);
    let (Some(first), Some(last)) = (
        lines.iter().position(is_response),
        lines.iter().rposition(is_response),
    ) else {
        return shared.finalize_transcript(&text);
    };
    let response = lines[last..].join("\n");
    let prompt = lines[..first]
        .iter()
        .rfind(|line| !js::trim(line).is_empty());
    match prompt {
        Some(prompt) => shared.finalize_transcript(&format!("{prompt}\n\n{response}")),
        None => shared.finalize_transcript(&response),
    }
}
