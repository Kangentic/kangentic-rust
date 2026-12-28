//! `src/main/agent/handoff/transcript-cleanup.ts`: the cleanup every agent's terminal text gets.

use std::sync::LazyLock;

use kangentic_shared_domain::js;

use crate::js_regex;
use crate::js_regex::JsRegex;

/// Lines that are noise whichever agent wrote them.
static SHARED_NOISE_PATTERNS: LazyLock<Vec<JsRegex>> = LazyLock::new(|| {
    let sources = [
        r"^[─━═╌╍┄┅┈┉-]{10,}",
        r"^PS\s+[A-Z]:\\",
        r"^\$\s+.*\.(EXE|exe|cmd)\s+--",
        r#"^\s*&?\s*"?[A-Za-z]:[\\/].*\.(EXE|exe|cmd)"\s+--"#,
        r"Press Ctrl.?C again to exit",
        r"^Resume this session with:",
        r"^[❯›>]\s*$",
    ];
    sources.map(|source| JsRegex::new(source, "")).into()
});

/// `BORDER_ONLY_LINE`: a line that is only spaces and the characters boxes are drawn with.
fn is_border_only(line: &str) -> bool {
    const BORDERS: &str = "─━═╌╍┄┅┈┉-|│┃╎╏┆┇┊┋╭╮╰╯┌┐└┘├┤┬┴┼";
    !line.is_empty()
        && line
            .chars()
            .all(|character| js::is_space(character) || BORDERS.contains(character))
}

/// `filterNoiseLines(lines, agentPatterns)`: the lines that no pattern matches and that are no border.
#[must_use]
pub fn filter_noise_lines<'text>(
    lines: impl IntoIterator<Item = &'text str>,
    agent_patterns: &[JsRegex],
) -> Vec<&'text str> {
    let is_noise = |line: &str| {
        let mut patterns = SHARED_NOISE_PATTERNS.iter().chain(agent_patterns);
        patterns.any(|pattern| pattern.is_match(line)) || is_border_only(line)
    };
    lines.into_iter().filter(|line| !is_noise(line)).collect()
}

/// Drops the paragraphs at the end that an earlier part already holds, as a terminal that draws itself again
/// leaves them.
fn strip_trailing_duplicates(text: String) -> String {
    let paragraphs = js_regex!(r"\n\n+").split(&text);
    if paragraphs.len() < 2 {
        return text;
    }
    let mut joined = paragraphs.join("\n\n");
    // Where the text before the paragraph at hand ends.
    let mut end = joined.len();
    let mut kept = joined.len();
    for paragraph in paragraphs.iter().skip(1).rev() {
        end -= paragraph.len() + 2;
        let paragraph = js::trim(paragraph);
        if !joined[..end].contains(paragraph) {
            break;
        }
        kept = end;
    }
    joined.truncate(kept);
    joined
}

/// `finalizeTranscript(text)`: one empty line between paragraphs, no repeated end, and `None` for nothing.
#[must_use]
pub fn finalize_transcript(text: &str) -> Option<String> {
    let text = strip_trailing_duplicates(js_regex!(r"\n{3,}").replace_all(text, "\n\n"));
    let text = js::trim(&text);
    (!text.is_empty()).then(|| text.to_owned())
}
