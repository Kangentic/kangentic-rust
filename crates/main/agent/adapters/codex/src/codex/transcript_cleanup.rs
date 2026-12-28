//! `transcript-cleanup.ts`: the conversation in what Codex showed in its terminal.
//!
//! Codex draws its whole screen again at each change, so the terminal holds many copies. A prompt starts with `›`
//! and an answer with `•`, and so does what Codex says about its own work.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;

use crate::handoff::{filter_noise_lines, finalize_transcript};
use crate::shared::js_regex;

static CODEX_NOISE_PATTERNS: LazyLock<Vec<JsRegex>> = LazyLock::new(|| {
    let sources = [
        // What turns while it works.
        (r"^[•◦]\s*Working\s*\(", ""),
        (r"^[•◦]\s*$", ""),
        (r"^[•◦]\w+\s*$", ""),
        (r"^\s*\w{1,8}\s*$", ""),
        // Hints and the status bar.
        (r"^›\s*Use \/\w+", ""),
        (r"^\s*Tip:\s", ""),
        (r"gpt-\S+.*·.*%\s*left", ""),
        (r"\d+%\s*context\s*left", ""),
        ("tab to queu", ""),
        (r"esc\s*to\s*int", ""),
        // The banner.
        (r"^>_\s*OpenAI Codex", ""),
        (r"^model:\s+gpt-", ""),
        (r"^directory:\s", ""),
        // What it says as it exits.
        ("^To continue this session", ""),
        (
            r"^\s*codex resume (?:[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}|thr_\S+)\s*$",
            "",
        ),
        ("^Or run codex resume and select ", ""),
        (r"^Token usage:\s*total=", ""),
        // Lines that go on from the one above.
        (r"^\s*↳\s", ""),
        (r"^\s*└\s", ""),
        (r"^\s*…\s+\+\d+\s+lines", ""),
        // Parts of the handoff prompt.
        ("context is at:", ""),
        (r"\.kangentic\/sessions\/", ""),
        ("Prior work", ""),
        ("Read this file before continuing", ""),
        // What it says about its own work.
        (r"^•\s+I['\u2019]ll\b", ""),
        (r"^•\s+I['\u2019]ve\b", ""),
        (r"^•\s+I['\u2019]m\b", ""),
        (
            r"^•\s+I\s+(?:found|loaded|checked|read|see|noticed|need)\b",
            "i",
        ),
        (r"^•\s+(?:Git|Global)\s", ""),
        (r"^•\s+(?:Ran|Running)\s", ""),
        (r"^•\s+Here['\u2019]s what\b", ""),
        // What its tools printed.
        (r#"^\s+['"]?[A-Z]:[\\/]"#, ""),
        (r#"^\s+.*\.git['"/\\\s]"#, ""),
        (r"^\s+.*safe\.directory", ""),
        (r"^\s+.*Permission denied", ""),
        (r"^\s+.*warning:\s", "i"),
        (r"^\s+.*git config", ""),
        (r"^\s+.*is owned by", ""),
        (r"^\s+.*branch is up to date", ""),
        (r"^\s*<\/?\w+>\s*$", ""),
        (r#"^\s+"[a-z_]+"\s*:"#, ""),
        (r"^\s+[{}]\s*$", ""),
        (r"^\s+tests[/\\]", ""),
        (r"^\s+M\s+\.\w", ""),
        (r"^\s+\?\?\s+\w", ""),
    ];
    sources
        .map(|(source, flags)| JsRegex::new(source, flags))
        .into()
});

/// `CODEX_PROMPT`
fn is_prompt(line: &str) -> bool {
    line.starts_with('›') && js_regex!(r"^›\s+\S").is_match(line)
}

/// `CODEX_CONTENT_RESPONSE`: whether a line of the text starts an answer.
fn has_answer(text: &str) -> bool {
    text.contains('•')
        && js_regex!(
            r"^•\s+(?!I['\u2019](?:ll|ve|m)\b|I\s+(?:found|loaded|checked|read|see|noticed|need)\b|(?:Working|Running|Ran|Git|Global|Here['\u2019]s what)\s)",
            "m"
        )
        .is_match(text)
}

/// `cleanCodexTranscript(rawText)`
#[must_use]
pub fn clean_codex_transcript(raw_text: &str) -> Option<String> {
    let lines = raw_text.split('\n').filter_map(without_box);
    let lines = filter_noise_lines(lines, &CODEX_NOISE_PATTERNS);

    let mut times_shown: HashMap<&str, usize> = HashMap::new();
    for line in lines.iter().filter(|line| is_prompt(line)) {
        *times_shown.entry(line).or_default() += 1;
    }
    // A prompt that shows three times was drawn again, not asked again.
    let is_redrawn = |line: &&str| times_shown.get(line).is_some_and(|times| *times >= 3);
    let kept: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|line| !is_redrawn(line))
        .collect();
    let text = js_regex!(r"\n{3,}").replace_all(&kept.join("\n"), "\n\n");
    let lines: Vec<&str> = text.split('\n').collect();

    let Some(last_answer) = lines.iter().rposition(|line| has_answer(line)) else {
        return finalize_transcript(&text);
    };
    let start = first_turn(&lines, last_answer).unwrap_or(last_answer);
    let conversation = last_answers(&lines[start..]);
    finalize_transcript(&without_repeated_end(&conversation).join("\n"))
}

/// What a line of a box holds, or the line itself. `None` for a box line that holds nothing.
fn without_box(line: &str) -> Option<&str> {
    if !line.starts_with('│') {
        return Some(line);
    }
    match js_regex!(r"^│\s?(.*?)\s*│$").group(line, 1) {
        Some(inner) => Some(js::trim_end(inner)).filter(|inner| !inner.is_empty()),
        None => Some(line),
    }
}

/// The prompt of the first turn of the conversation that ends with `last_answer`.
///
/// Walks back over the prompts, as long as each was answered and is not asked again later.
fn first_turn(lines: &[&str], last_answer: usize) -> Option<usize> {
    let mut start = lines[..last_answer]
        .iter()
        .rposition(|line| is_prompt(line))?;
    while let Some(earlier) = lines[..start].iter().rposition(|line| is_prompt(line)) {
        let was_answered = has_answer(&lines[earlier..start].join("\n"));
        if !was_answered || lines[earlier + 1..].contains(&lines[earlier]) {
            break;
        }
        start = earlier;
    }
    Some(start)
}

/// `deduplicateResponseBlocks(text)`: each prompt with the last answer below it. The answer that is drawn while it
/// streams comes first.
///
/// A bug kept from the original: one answer with no prompt before it is lost when a prompt follows.
fn last_answers<'text>(lines: &[&'text str]) -> Vec<&'text str> {
    let mut kept = Vec::new();
    // The section at hand: its prompt, the answers that ended, and the one that goes on.
    let (mut prompt, mut last_ended, mut current): (Vec<&str>, Vec<&str>, Option<Vec<&str>>) =
        (Vec::new(), Vec::new(), None);
    for line in lines {
        if is_prompt(line) {
            if !prompt.is_empty() || !last_ended.is_empty() {
                kept.append(&mut prompt);
                kept.append(&mut current.take().unwrap_or(std::mem::take(&mut last_ended)));
            }
            prompt = vec![line];
            last_ended.clear();
            current = None;
        } else if has_answer(line) {
            if let Some(ended) = current.replace(vec![line]) {
                last_ended = ended;
            }
        } else {
            current.as_mut().unwrap_or(&mut prompt).push(line);
        }
    }
    kept.append(&mut prompt);
    kept.append(&mut current.unwrap_or(last_ended));
    kept
}

/// `stripTrailingDuplicateLines(text)`: without the lines at the end that show earlier too, or are empty.
fn without_repeated_end<'lines, 'text>(lines: &'lines [&'text str]) -> &'lines [&'text str] {
    let mut seen = HashSet::new();
    let is_new: Vec<bool> = lines
        .iter()
        .map(|line| js::trim(line))
        .map(|line| seen.insert(line) && !line.is_empty())
        .collect();
    // The first line always stays.
    let last_new = is_new.iter().rposition(|is_new| *is_new).unwrap_or(0);
    &lines[..lines.len().min(last_new + 1)]
}
