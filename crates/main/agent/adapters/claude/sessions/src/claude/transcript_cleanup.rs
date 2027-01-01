//! `transcript-cleanup.ts`: the conversation out of what Claude Code showed in its terminal.

use std::sync::LazyLock;

use kangentic_agent_common::agent::prompt::handoff::{filter_noise_lines, finalize_transcript};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;

use crate::pattern;

static NOISE_PATTERNS: LazyLock<Vec<JsRegex>> = LazyLock::new(|| {
    let sources = [
        r"[▐▛▜▌▝█▘]{2,}",
        r"^[▀▄]{10,}$",
        r"^[✶✻✽✢·◐◑◒◓●*]+(?:\w+ing|thinking|main|tg|in|la|bm|ui|Sl|b\b|u\b|S\b|C\b|M\b)",
        r"^(?:✶|✻|✽|✢|·|\*|◐|◑|◒|◓)(?:\s*\w+ing…?)?(?:\s*\(thinking\))*\s*$",
        r"^\s*⏸\s*plan mode",
        r"^\s*◐\s*medium\s*·\s*\/effort",
        r"^\s*\/buddy\s*$",
        r"^claude --resume ",
        r"^[✶✻✽✢·◐◑◒◓*\s]{1,5}$",
        r"^\s*\(thinking\)\s*$",
        r"Press up to edit queued messages",
        r"^\s*⎿\s*Tip:",
        r"^\s*\?\s*for shortcuts",
        r"esc\s*to\s*interrupt",
    ];
    sources.map(|source| JsRegex::new(source, "")).into()
});

pattern!(PROMPT, r"^❯\s+\S");
pattern!(RESPONSE, r"^●\s", "m");
pattern!(EMPTY_LINES, r"\n{3,}");

/// `/^[✶✻✽✢·◐◑◒◓*].{0,25}$/`: a spinner and a few words. JavaScript counts an emoji as two of the 25.
fn is_spinner_line(line: &str) -> bool {
    line.strip_prefix(['✶', '✻', '✽', '✢', '·', '◐', '◑', '◒', '◓', '*'])
        .is_some_and(|words| {
            js::length(words) <= 25 && !words.contains(['\r', '\u{2028}', '\u{2029}'])
        })
}

/// A long line with nearly no spaces, which a screen drawn over itself leaves.
fn is_garbled(line: &str) -> bool {
    let line = js::trim(line);
    let length = js::length(line);
    let spaces = line.bytes().filter(|byte| *byte == b' ').count();
    length >= 30 && (spaces as f64) / (length as f64) < 0.08
}

/// Whether an answer starts within the five lines after a prompt, with nothing before it.
fn is_answered(lines: &[&str], prompt: usize) -> bool {
    let mut after = lines[prompt + 1..]
        .iter()
        .take(5)
        .map(|line| js::trim(line));
    after
        .find(|line| !line.is_empty())
        .is_some_and(|line| RESPONSE.is_match(line))
}

/// `cleanClaudeTranscript(rawText)`: from the first prompt of the last clean drawing on. `None` when nothing is left.
#[must_use]
pub fn clean_claude_transcript(raw_text: &str) -> Option<String> {
    let kept = filter_noise_lines(raw_text.split('\n'), &NOISE_PATTERNS).into_iter();
    let kept: Vec<_> = kept
        .filter(|line| !is_spinner_line(line) && !is_garbled(line))
        .collect();
    let text = EMPTY_LINES.replace_all(&kept.join("\n"), "\n\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let prompts: Vec<usize> = (0..lines.len())
        .filter(|&line| PROMPT.is_match(lines[line]))
        .collect();
    let Some(last) = prompts
        .iter()
        .rposition(|&prompt| is_answered(&lines, prompt))
    else {
        return finalize_transcript(&text);
    };
    // Back over the prompts before it, to one with no answer or one the screen shows again further down.
    let mut start = prompts[last];
    for earlier in (0..last).rev() {
        let (prompt, later) = (prompts[earlier], &prompts[earlier + 1..]);
        let is_drawn_again = later.iter().any(|&line| lines[line] == lines[prompt]);
        if is_drawn_again || !RESPONSE.is_match(&lines[prompt..later[0]].join("\n")) {
            break;
        }
        start = prompt;
    }
    finalize_transcript(&lines[start..].join("\n"))
}
