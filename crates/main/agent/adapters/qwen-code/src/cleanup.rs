//! `transcript-cleanup.ts`: what is left of Qwen's terminal text once its own screen is taken out.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;

use crate::handoff::HandoffText;
use crate::js;

static NOISE_PATTERNS: LazyLock<Vec<JsRegex>> = LazyLock::new(|| {
    [
        // The logo, and a line of its blocks.
        "[\u{259d}\u{259c}\u{2584}\u{2597}\u{259f}\u{2580}]{2,}",
        "^[\u{2580}\u{2584}\\s]{10,}$",
        concat!(
            r"^\s*[",
            "\u{280b}\u{2819}\u{2839}\u{2838}\u{283c}\u{2834}\u{2826}\u{2827}\u{2807}\u{280f}",
            r"]\s*Thinking"
        ),
        r"^\s*YOLO\s+Ctrl\+Y",
        r"[>*]\s+Type your message",
        r"^\s*workspace\s*\(\/directory\)",
        r"^\s*~\\.*worktrees\\",
        r"^\s*~\\\.{3}\\",
        r"^\s*no sandbox",
        r"^\s*branch\s",
        r"^\s*sandbox\s",
        r"Auto\s*\((?:Gemini|Qwen)\s*\d",
        r"\/model\s*$",
        r"\?\s*for shortcuts",
        "^\u{2139}\\s*Positional arguments",
        r"^\s*Authenticated with",
        r"^\s*Tips for getting started",
        r"^\s*\d\.\s*(?:Create QWEN\.md|Create GEMINI\.md|\/help|Ask coding|Be specific)",
        r"Shift\+Tab to accept",
        r"Tip:\s",
        "esc to cancel",
        "^\\s*I['\u{2019}]m ready\\.?\\s*$",
        r"^\s*Session ID:\s+[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\s*$",
        r"^\s*(?:qwen|gemini)\s+--resume\s+'?[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}'?\s*$",
        r"^\s*Select Auth Method",
        r"^\s*\(Use arrow keys",
        r"^\s*Sign in with Google\s*$",
        r"^\s*Use Gemini API Key\s*$",
        r"^\s*Vertex AI\s*$",
        r"^\s*Login with Qwen\s*$",
        r"^\s*OpenAI Compatible\s*$",
    ]
    .map(|pattern| JsRegex::new(pattern, ""))
    .into()
});

/// `cleanQwenTranscript(rawText)`: the last answer with the prompt before it, when they are shown.
#[must_use]
pub fn clean_qwen_transcript(raw_text: &str, handoff: &dyn HandoffText) -> Option<String> {
    static FOOTER: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\?\s*for shortcuts", "g"));
    static BOXED: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new("^\u{2502}\\s?(.*?)\\s*\u{2502}$", ""));
    static BLANK_LINES: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\n{3,}", "g"));
    static PROMPT: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^\s*>\s+\S", ""));
    static RESPONSE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new("^\\s*\u{2726}\\s", ""));

    let text = FOOTER.replace_all(raw_text, "");
    let unboxed = text
        .split('\n')
        .filter_map(|line| match BOXED.group(line, 1) {
            Some(inner) => Some(js::trim_end(inner)).filter(|inner| !inner.is_empty()),
            None => Some(line),
        });
    let kept = handoff.filter_noise_lines(unboxed.collect(), &NOISE_PATTERNS);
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
