//! `transcript-cleanup.ts`: what is left of Grok's terminal text once its own screen is taken out.

use std::sync::LazyLock;

use kangentic_agent_common::agent::prompt::handoff::{filter_noise_lines, finalize_transcript};
use kangentic_agent_common::js_regex::JsRegex;

static NOISE_PATTERNS: LazyLock<Vec<JsRegex>> = LazyLock::new(|| {
    [
        (r"Grok Build\s+\d+\.\d+\.\d+", ""),
        (r"Grok\s?[\d.]+\s?is\s?here", "i"),
        (r"Click\s?here\s?to\s?Upgrade", "i"),
        (r"Upgrade\s?for\s?more\s?usage", "i"),
        (r"New worktree\s*ctrl\+w", "i"),
        (r"Resume session\s*ctrl\+s", "i"),
        (r"^\s*Changelog\s*$", ""),
        (r"Quit\s*ctrl\+q", "i"),
        // The logo, which is drawn in braille.
        (r"^[\s\d]*[⠀-⣿]+[\s\d]*$", ""),
        (r"Help\s?improve\s?Grok", "i"),
        (r"\[Opt\s?out\]\s?\[Opt\s?in\]", "i"),
        (r"Opt-?in\s?to\s?allow\s?SpaceXAI", "i"),
        (r"Read\s?Terms\s?and\s?Privacy\s?Policy", "i"),
        (r"◆?\s*Thinking…", ""),
        (r"Th\w*nking…\s*[\d.]+s", ""),
        (r"Thought for\s+[\d.]+s", "i"),
        (r"Responding…\s*[\d.]+s", ""),
        (r"Worked for\s+[\d.]+s", "i"),
        (r"Ctrl\+x\s*:\s*shortcuts", "i"),
        (r"Enter\s*:\s*send", "i"),
        (r"Shift\+Tab\s*:\s*mode", "i"),
        (r"^\s*\[stable\]\s*$", ""),
        (r"^\s*\/\w[\w-]*\s+[A-Z]", ""),
    ]
    .map(|(pattern, flags)| JsRegex::new(pattern, flags))
    .into()
});

/// `cleanGrokTranscript(rawText)`: the last prompt and what follows it, when a prompt is shown.
#[must_use]
pub fn clean_grok_transcript(raw_text: &str) -> Option<String> {
    static PROMPT: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^\s*>\s+\S", ""));
    static PROMPT_MARK: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^\s*>\s+", ""));
    static RESUME: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            r"^\s*(Resume this session with:|grok\s+--resume\s+\S+)\s*$",
            "",
        )
    });
    static BLANK_LINES: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\n{3,}", "g"));

    let mut kept = filter_noise_lines(raw_text.split('\n'), &NOISE_PATTERNS);
    kept.retain(|line| !RESUME.is_match(line));
    let text = BLANK_LINES.replace_all(&kept.join("\n"), "\n\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let Some(prompt) = lines.iter().rposition(|line| PROMPT.is_match(line)) else {
        return finalize_transcript(&text);
    };
    let answer = lines[prompt + 1..].join("\n");
    let prompt = PROMPT_MARK.replace(lines[prompt], "");
    finalize_transcript(&format!("{prompt}\n\n{answer}"))
}
