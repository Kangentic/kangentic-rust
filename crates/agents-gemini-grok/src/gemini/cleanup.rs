//! `transcript-cleanup.ts`: what is left of Gemini's terminal text once its own screen is taken out.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;

use crate::handoff::HandoffText;

static NOISE_PATTERNS: LazyLock<Vec<JsRegex>> = LazyLock::new(|| {
    [
        // The logo, and a line of its blocks.
        r"[▝▜▄▗▟▀]{2,}",
        r"^[▀▄\s]{10,}$",
        r"^\s*[⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏]\s*Thinking",
        r"^\s*YOLO\s+Ctrl\+Y",
        r"[>*]\s+Type your message",
        r"^\s*workspace\s*\(\/directory\)",
        r"^\s*~\\.*worktrees\\",
        r"^\s*~\\\.{3}\\",
        r"^\s*no sandbox",
        r"^\s*branch\s",
        r"^\s*sandbox\s",
        r"Auto\s*\(Gemini\s*\d",
        r"\/model\s*$",
        r"\?\s*for shortcuts",
        r"^ℹ\s*Positional arguments",
        r"^\s*Authenticated with",
        r"^\s*Tips for getting started",
        r"^\s*\d\.\s*(Create GEMINI\.md|\/help|Ask coding|Be specific)",
        r"Shift\+Tab to accept",
        r"Tip:\s",
        r"esc to cancel",
    ]
    .map(|pattern| JsRegex::new(pattern, ""))
    .into()
});

/// `cleanGeminiTranscript(rawText)`: the last answer with the prompt before it, when they are shown.
#[must_use]
pub fn clean_gemini_transcript(raw_text: &str, handoff: &dyn HandoffText) -> Option<String> {
    static FOOTER: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\?\s*for shortcuts", "g"));
    static BLANK_LINES: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\n{3,}", "g"));
    static PROMPT: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^\s*>\s+\S", ""));
    static RESPONSE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^\s*✦\s", ""));

    let text = FOOTER.replace_all(raw_text, "");
    let kept = handoff.filter_noise_lines(text.split('\n').collect(), &NOISE_PATTERNS);
    let text = BLANK_LINES.replace_all(&kept.join("\n"), "\n\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let Some(response) = lines.iter().rposition(|line| RESPONSE.is_match(line)) else {
        return handoff.finalize_transcript(&text);
    };
    let answer = lines[response..].join("\n");
    let prompt = lines[..response].iter().rfind(|line| PROMPT.is_match(line));
    let shown = prompt.map_or_else(|| answer.clone(), |prompt| format!("{prompt}\n\n{answer}"));
    handoff.finalize_transcript(&shown)
}
