//! `transcript-cleanup.ts`: the last turn of what Aider showed in its terminal.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;

use crate::shared::js_regex;
use kangentic_agent_common::agent::prompt::handoff::{filter_noise_lines, finalize_transcript};

static AIDER_NOISE_PATTERNS: LazyLock<Vec<JsRegex>> = LazyLock::new(|| {
    let sources = [
        (r"^\s*(?:aider|architect)?>\s*$", ""),
        (r"^Tokens:\s", ""),
        (r"^Tokens remaining", ""),
        (r"^Cost:\s", ""),
        (r"^\$[\d.]+\s*$", ""),
        (r"^Repo-map:\s", ""),
        (r"^Added .+ to the chat", ""),
        (r"^Dropped .+ from the chat", ""),
        (r"^Files in chat:", ""),
        (r"^Git repo:\s", ""),
        (r"^Commit [0-9a-f]{7,}", ""),
        (r"^Applied edit to", ""),
        (r"^(?:Main )?[Mm]odel:\s", ""),
        (r"^Weak model:\s", ""),
        (r"^Editor model:\s", ""),
        (r"^aider v[\d.]", ""),
        (r"^Warning:", ""),
        (r"^Aider v[\d.]+ is available", ""),
        (r"^running lint", "i"),
        (r"^Linter output:", ""),
        (r"^Use \/help ", ""),
    ];
    sources
        .map(|(source, flags)| JsRegex::new(source, flags))
        .into()
});

/// `cleanAiderTranscript(rawText)`
#[must_use]
pub fn clean_aider_transcript(raw_text: &str) -> Option<String> {
    let kept = filter_noise_lines(raw_text.split('\n'), &AIDER_NOISE_PATTERNS).join("\n");
    let text = js_regex!(r"\n{3,}").replace_all(&kept, "\n\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let prompt = js_regex!(r"^\s*(?:aider|architect)?>\s+\S");
    match lines.iter().rposition(|line| prompt.is_match(line)) {
        Some(last_prompt) => finalize_transcript(&lines[last_prompt..].join("\n")),
        None => finalize_transcript(&text),
    }
}
