//! What OpenCode's terminal shows: `startup-failure.ts` and `transcript-cleanup.ts`.

use std::collections::HashSet;
use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::terminal::{
    FINAL_OUTPUT_TAIL_CHARACTERS, final_lines_of, identify_login_failure,
};
use kangentic_shared_content::error_reporting::user_configuration_error::UserSetupMatch;
use kangentic_shared_domain::terminal::readable_terminal_text;

use crate::handoff::HandoffText;
use crate::js;

/// `identifyOpenCodeUserSetupFailure(finalOutput)`
#[must_use]
pub fn identify_open_code_user_setup_failure(final_output: &str) -> Option<UserSetupMatch> {
    let expired = "Authentication is missing or has expired (the endpoint is likely behind an SSO or identity-aware proxy).";
    identify_login_failure(final_output, |line| line == expired)
}

pub const OPENCODE_1_STARTED_AS_2: &str = "This OpenCode is OpenCode 1, which does not take --standalone. Kangentic could not read its version, so it started it as OpenCode 2.";

const HELP_LINE_COUNT: usize = 120;

/// The terminal breaks the launch line where it is full, so the flag is looked for without line ends.
fn launch_passed_standalone(final_output: &str) -> bool {
    let tail = js::last_units(final_output, FINAL_OUTPUT_TAIL_CHARACTERS);
    let shown = readable_terminal_text(tail);
    shown.replace(['\r', '\n'], "").contains("--standalone")
}

/// `describeOpenCodeStartupFailure(finalOutput, exitCode)`: OpenCode 1 answers a flag of OpenCode 2 with its help.
#[must_use]
pub fn describe_open_code_startup_failure(final_output: &str) -> Option<&'static str> {
    static HELP_LINES: LazyLock<[JsRegex; 2]> = LazyLock::new(|| {
        [
            r"^opencode \[project\]\s+start opencode tui(?:\s|$)",
            r"^--agent\s+agent to use(?:\s|$)",
        ]
        .map(|pattern| JsRegex::new(pattern, ""))
    });
    if !launch_passed_standalone(final_output) {
        return None;
    }
    let lines = final_lines_of(final_output, HELP_LINE_COUNT);
    HELP_LINES
        .iter()
        .all(|shape| lines.iter().any(|line| shape.is_match(line)))
        .then_some(OPENCODE_1_STARTED_AS_2)
}

/// Parts of OpenCode's screen that stand in the same line as the conversation.
const INLINE_CHROME: [(&str, &str); 22] = [
    (r"[█▀▄]{4,}", ""),
    (r"[■⬝]{3,}", ""),
    (
        r"▣\s+\w+\s+·\s+[\w-]+(?:[\s-][\w-]+){0,3}(?:\s+·\s+\d+(?:\.\d+)?s)?",
        "",
    ),
    (r"\w+\s+·\s+[\w-]+(?:\s+[\w-]+){0,3}\s+OpenCode\s+Zen", ""),
    (r"\d+(?:\.\d+)?K\s+\(\d+%\)", ""),
    (r"\d{1,3}(?:,\d{3})+\s+tokens", ""),
    (r"\d+%\s+used", ""),
    (r"\$\d+(?:\.\d+)?\s+spent", ""),
    (r"·\s+\d+(?:\.\d+)?s\b", ""),
    (r"tab\s*agents", "i"),
    (r"ctrl\+p\s+commands", "i"),
    (r"esc\s+interrupt", "i"),
    (r"[●•]\s+Tip[^\n]*", ""),
    (r"Ask\s+anything\.\.\.[^\n]*", "i"),
    (r"⬖\s+Getting\s+started\s*✕?", ""),
    (r"OpenCode\s+includes\s+free\s+models", "i"),
    (r"so\s+you\s+can\s+start\s+immediately\.?", "i"),
    (r"Connect\s+from\s+\d+\+\s+providers\s+to", "i"),
    (r"use\s+other\s+models,\s+including", "i"),
    (r"Claude,\s*GPT,\s*Gemini\s+etc", "i"),
    (r"Connect\s+provider\s+\/connect", "i"),
    (r"█+\s*LSP", ""),
];

/// Lines that are nothing but OpenCode's screen.
const NOISE_LINES: [(&str, &str); 16] = [
    (r"^[\s█▀▄]{8,}$", ""),
    (r"^[\s■⬝]{4,}$", ""),
    (r"^\s*\?\s+for\s+shortcuts", "i"),
    (r"^\s*\d+(?:\.\d+)?K\s+\(\d+%\)\s*$", ""),
    (r"^\s*\d{1,3}(?:,\d{3})*\s+tokens\s*$", ""),
    (r"^\s*\d+%\s+used\s*$", ""),
    (r"^\s*\$\d+(?:\.\d+)?\s+spent\s*$", ""),
    (r"^\s*Context\s*$", ""),
    (r"^\s*\/?~?[\\/].+:[A-Za-z0-9_-]+\s*$", ""),
    (r"^\s*\/?~?[\\/][\w\\.\-/]+[\\/]\s*$", ""),
    (
        r"^\s*\/(?:connect|help|exit|quit|clear|compact|init|model|agent|continue|fork|new|providers|stats|undo|redo|share|memory|status|cost|debug|login|logout)\s*$",
        "i",
    ),
    (
        r"^\s*\/(?:help|exit|quit|clear|compact|init|model|agent|continue|fork|new|providers|stats|undo|redo|share|memory|status|cost|debug|connect|login|logout)\s{2,}\S",
        "i",
    ),
    (r"^\s*[•·]\s*OpenCode\s+\d+\.\d+(?:\.\d+)?\s*$", "i"),
    (r"^\s*session\s+id:\s+ses_[A-Za-z0-9_-]{16,64}\s*$", "i"),
    (r"^\s*sid[\s:=]+ses_[A-Za-z0-9_-]{16,64}\s*$", "i"),
    (r#"^\s*opencode\s+(?:--session|-s)\s+['"]?ses_"#, "i"),
];

/// A longer line that was shown before is the terminal drawing its screen again.
const REPEATED_LINE_LENGTH: usize = 20;

/// `cleanOpenCodeTranscript(rawText)`: the conversation without OpenCode's screen around it.
#[must_use]
pub fn clean_open_code_transcript(raw_text: &str, handoff: &dyn HandoffText) -> Option<String> {
    fn compiled(patterns: &[(&str, &str)]) -> Vec<JsRegex> {
        patterns
            .iter()
            .map(|(pattern, flags)| JsRegex::new(pattern, flags))
            .collect()
    }
    static INLINE: LazyLock<Vec<JsRegex>> = LazyLock::new(|| compiled(&INLINE_CHROME));
    static NOISE: LazyLock<Vec<JsRegex>> = LazyLock::new(|| compiled(&NOISE_LINES));
    static BORDER: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"[┃│]|[─━═▀▄┄┅╌╍╹╺╻]{4,}", ""));
    static SPACES: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\s{2,}", ""));
    static RULE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^[-_=•·●⬝■□◇◆⬖⬗▣▢▪▫]+$", ""));

    let without_chrome = INLINE.iter().fold(raw_text.to_owned(), |text, pattern| {
        pattern.replace_all(&text, " ")
    });
    let expanded = BORDER.replace_all(&without_chrome, "\n");
    let lines = expanded.split('\n').map(js::trim_end).collect();
    let mut seen = HashSet::new();
    let mut kept = Vec::new();
    for line in handoff.filter_noise_lines(lines, &NOISE) {
        let line = SPACES.replace_all(line, " ");
        let line = js::trim(&line);
        let length = js::length(line);
        if length < 3 || RULE.is_match(line) {
            continue;
        }
        if length <= REPEATED_LINE_LENGTH || seen.insert(line.to_owned()) {
            kept.push(line.to_owned());
        }
    }
    handoff.finalize_transcript(&kept.join("\n"))
}
