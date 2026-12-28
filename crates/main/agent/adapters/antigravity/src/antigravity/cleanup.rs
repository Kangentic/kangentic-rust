//! `transcript-cleanup.ts`: what is left of agy's terminal text once its own screen is taken out.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;

use crate::handoff::HandoffText;

static NOISE_PATTERNS: LazyLock<Vec<JsRegex>> = LazyLock::new(|| {
    [
        "[\u{2580}\u{2584}]{2,}",
        "Welcome to the Antigravity CLI",
        r"Signing in\.\.\.",
        r"^\s*Antigravity CLI \d",
        r"\(Antigravity Starter Quota\)",
        r"^\s*[^\s@]+@[^\s@]+\.[^\s@]+\s*$",
        // The frames of its two spinners.
        concat!(
            r"^\s*[",
            "\u{28fe}\u{28f7}\u{28ef}\u{28df}\u{287f}\u{28bf}\u{28fb}\u{28fd}",
            "\u{280b}\u{2819}\u{2839}\u{2838}\u{283c}\u{2834}\u{2826}\u{2827}\u{2807}\u{280f}",
            "]"
        ),
        r"(Generating|Working|Loading)\.\.\.",
        "esc to cancel",
        r"\?\s*for shortcuts",
        r"press ctrl\+c again to exit",
        "\u{b7}.*\u{b7}\\s*(low|medium|high)\\s*$",
        "^\\s*\u{2514}?\\s*Tip: ",
        "\u{2191}/\u{2193} Navigate|enter Select|tab Complete",
        "^\\s*\u{2500}{10,}\\s*$",
        "How's the CLI experience so far",
        r"\[1\] Good\s+\[2\] Fine",
        r"^\s*Resume with -c",
        r"^\s*agy --conversation=",
    ]
    .map(|pattern| JsRegex::new(pattern, ""))
    .into()
});

/// `cleanAntigravityTranscript(rawText)`: from the last prompt on, when one is shown.
#[must_use]
pub fn clean_antigravity_transcript(raw_text: &str, handoff: &dyn HandoffText) -> Option<String> {
    static FOOTER: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\?\s*for shortcuts", "g"));
    static BLANK_LINES: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\n{3,}", "g"));
    static PROMPT: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^\s*>\s+\S", ""));

    let text = FOOTER
        .replace_all(raw_text, "")
        .replace("esc to cancel", "");
    let kept = handoff.filter_noise_lines(text.split('\n').collect(), &NOISE_PATTERNS);
    let text = BLANK_LINES.replace_all(&kept.join("\n"), "\n\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let prompt_start = lines.iter().rposition(|line| PROMPT.is_match(line));
    handoff.finalize_transcript(&lines[prompt_start.unwrap_or(0)..].join("\n"))
}
