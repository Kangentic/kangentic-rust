//! Who printed the last line of a launch nobody can name: the shell, or the agent it started.
//!
//! The shell echoes the line it was handed behind its own prompt, then that line clears the screen. So what
//! stands before the clear shows the prompt, and a last line that starts with the prompt again means that the
//! agent is gone.

use std::ops::Range;
use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::terminal::{FINAL_LINES, FINAL_OUTPUT_TAIL_CHARACTERS, final_lines_of};
use kangentic_pty_output::buffer::spawn_handoff::{
    find_spawn_handoff_clear, strip_designation_escapes,
};
use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::readable_terminal_text;

use super::{CMD_REFUSALS, POWERSHELL_CONCISE_ERROR_POSITION, matches_any, pattern};
use crate::words::words;

words! {
    /// `OtherFrom`: who printed what no shape matches.
    pub enum OtherFrom {
        Shell = "shell",
        AgentExited = "agent_exited",
        AgentRunning = "agent_running",
        Unknown = "unknown",
    }
}

words! {
    /// `OtherUnknownBy`: why that cannot be told.
    pub enum OtherUnknownBy {
        NoHandoff = "no_handoff",
        NoEcho = "no_echo",
        EchoCleared = "echo_cleared",
        ShortPrompt = "short_prompt",
        UserTyped = "user_typed",
    }
}

words! {
    /// `NewestLine`: what kind of line the output ends on.
    pub enum NewestLine {
        Question = "question",
        TypedLine = "typed_line",
        BarePrompt = "bare_prompt",
        Text = "text",
        None = "none",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShellFamily {
    Posix,
    PowerShell,
    Cmd,
}

struct ShellPrompt {
    family: ShellFamily,
    prompt: String,
}

/// A line the shell was handed, and what came after it.
struct TypedLaunch {
    shell: ShellPrompt,
    printed: Vec<String>,
}

impl TypedLaunch {
    fn newest(&self) -> Option<&str> {
        self.printed.last().map(String::as_str)
    }
}

/// `otherFromOfLaunch(rawScrollback)`
pub(super) struct Origin {
    pub from: OtherFrom,
    pub unknown_by: Option<OtherUnknownBy>,
    launch: Option<TypedLaunch>,
}

impl Origin {
    pub(super) const fn unknown(by: OtherUnknownBy) -> Self {
        Self {
            from: OtherFrom::Unknown,
            unknown_by: Some(by),
            launch: None,
        }
    }

    const fn shell() -> Self {
        Self {
            from: OtherFrom::Shell,
            unknown_by: None,
            launch: None,
        }
    }
}

const POSIX_TYPED_LINE_START: &str = "clear; ";
const POWERSHELL_TYPED_LINE_START: &str = "Clear-Host; ";
const CMD_TYPED_LINE_START: &str = "cls & ";
const TYPED_LINE_STARTS: [&str; 3] = [
    POSIX_TYPED_LINE_START,
    POWERSHELL_TYPED_LINE_START,
    CMD_TYPED_LINE_START,
];

static POWERSHELL_ERROR_RECORD_FIELD: LazyLock<JsRegex> =
    pattern!(r"^\+?\s*(?:CategoryInfo|FullyQualifiedErrorId)\s*:");
static POWERSHELL_PARSE_ERROR_HEADER: LazyLock<JsRegex> = pattern!(r"^ParserError:$");
static CMD_FOLDER_PROMPT: LazyLock<JsRegex> = pattern!(r#"^(?:[A-Za-z]:\\|\\\\)[^<>|"*?:/]*>"#);
static CMD_BANNER: LazyLock<JsRegex> = pattern!(r"^Microsoft Windows \[\S+ [\d.]+\]");
static PROMPT_END_MARK: LazyLock<JsRegex> = pattern!(r"[$%#>❯»]$");
/// zsh's mark for output that ended with no line end.
static ZSH_MISSING_NEWLINE_MARK: LazyLock<JsRegex> = pattern!(r"\x1b\[7m[%#]\x1b\[(?:27|0)?m");
/// `[y/N]`
static CHOICE_END: LazyLock<JsRegex> = pattern!(r"[[(]\w{1,6}(?:\/\w{1,6})+[\])]$");
static PERCENTAGE_END: LazyLock<JsRegex> = pattern!(r"\d\s*%$");
static ENDS_ON_NEW_ROW: LazyLock<JsRegex> = pattern!(r"[\r\n]\s*$");

static POSIX_SHELL_DIAGNOSTICS: LazyLock<Vec<JsRegex>> = LazyLock::new(|| {
    super::patterns(&[
        r"^-?(?:[\w./-]*\/)?(?:ba|z|da|k|mk|a|fi|c|tc)?sh:\s",
        r"^\(eval\):\d+:\s",
        r"^Error:\s+nu::",
    ])
});
static POWERSHELL_ERROR_POSITION: LazyLock<JsRegex> = pattern!(r"^\+\s+~+\.?$");

/// `SHELL_REFUSAL_SHAPES`
fn is_shell_refusal(family: ShellFamily, line: &str) -> bool {
    match family {
        ShellFamily::Posix => matches_any(&POSIX_SHELL_DIAGNOSTICS, line),
        ShellFamily::PowerShell => {
            POWERSHELL_ERROR_POSITION.is_match(line)
                || POWERSHELL_CONCISE_ERROR_POSITION.is_match(line)
        }
        ShellFamily::Cmd => matches_any(&CMD_REFUSALS, line),
    }
}

fn readable_lines(text: &str) -> Vec<String> {
    let readable = readable_terminal_text(&strip_designation_escapes(text));
    readable
        .split(['\r', '\n'])
        .map(js::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Takes out each key a shell drew and then stepped back over.
fn without_stepped_back_keys(text: &str) -> String {
    let mut kept: Vec<char> = Vec::with_capacity(text.len());
    for character in text.chars() {
        if character != '\u{8}' {
            kept.push(character);
            continue;
        }
        match kept.pop() {
            None => kept.push(character),
            Some('\u{8}') => kept.extend(['\u{8}', character]),
            // JavaScript takes half an emoji off.
            Some(taken) if taken.len_utf16() == 2 => kept.push('\u{FFFD}'),
            Some(_) => {}
        }
    }
    kept.into_iter().collect()
}

/// What stands before the line that was typed. Empty when the row does not hold one, or starts with it.
fn before_typed_line<'row>(row: &'row str, typed_line_start: &str) -> &'row str {
    row.find(typed_line_start)
        .map_or("", |typed_at| js::trim(&row[..typed_at]))
}

fn powershell_prompt_on(row: &str) -> &str {
    let before = before_typed_line(row, POWERSHELL_TYPED_LINE_START);
    match before.find('>') {
        Some(end) if before.ends_with('>') => &before[..=end],
        _ => "",
    }
}

/// A prompt of one character says too little: any line can start with it.
fn shell_prompt(family: ShellFamily, prompt: &str) -> Option<ShellPrompt> {
    (js::length(prompt) >= 2).then(|| ShellPrompt {
        family,
        prompt: prompt.to_owned(),
    })
}

fn cmd_folder_prompt_on(row: &str) -> Option<&str> {
    CMD_FOLDER_PROMPT.group(row, 0)
}

fn cmd_prompt_of(shell_rows: &[String]) -> Option<ShellPrompt> {
    let prompt = shell_rows.iter().rev().find_map(|row| {
        let prompt = cmd_folder_prompt_on(row)?;
        js::trim_start(&row[prompt.len()..])
            .starts_with(CMD_TYPED_LINE_START)
            .then_some(prompt)
    })?;
    shell_prompt(ShellFamily::Cmd, prompt)
}

fn is_cmd_session(shell_rows: &[String]) -> bool {
    shell_rows.iter().any(|row| CMD_BANNER.is_match(row))
}

/// Windows' own console can clear the echo away, and then a row that is a folder's prompt and nothing else
/// has to do.
fn cmd_prompt_without_echo(shell_rows: &[String], printed: &[String]) -> Option<ShellPrompt> {
    if !is_cmd_session(shell_rows) {
        return None;
    }
    let rows = [shell_rows.last(), printed.last()];
    let row = rows
        .into_iter()
        .flatten()
        .find(|row| cmd_folder_prompt_on(row) == Some(row.as_str()))?;
    shell_prompt(ShellFamily::Cmd, row)
}

fn posix_echoed_prompt(shell_rows: &[String]) -> Option<&str> {
    let mut echoed = shell_rows
        .iter()
        .filter(|row| powershell_prompt_on(row).is_empty())
        .map(|row| before_typed_line(row, POSIX_TYPED_LINE_START))
        .filter(|prompt| !prompt.is_empty());
    let ends_as_prompt = |prompt: &&str| PROMPT_END_MARK.is_match(prompt);
    echoed
        .clone()
        .rev()
        .find(ends_as_prompt)
        .or_else(|| echoed.next_back())
}

fn powershell_echoed_prompt(shell_rows: &[String]) -> Option<&str> {
    let prompts = shell_rows.iter().rev().map(|row| powershell_prompt_on(row));
    prompts.into_iter().find(|prompt| !prompt.is_empty())
}

fn typed_launch_of(
    raw_scrollback: &str,
    handoff: &Range<usize>,
    shell_rows: &[String],
) -> Option<TypedLaunch> {
    let after = &raw_scrollback[handoff.end..];
    let printed = readable_lines(js::last_units(after, FINAL_OUTPUT_TAIL_CHARACTERS));
    let posix = || shell_prompt(ShellFamily::Posix, posix_echoed_prompt(shell_rows)?);
    let powershell = || {
        shell_prompt(
            ShellFamily::PowerShell,
            powershell_echoed_prompt(shell_rows)?,
        )
    };
    let shell = cmd_prompt_of(shell_rows)
        .or_else(posix)
        .or_else(powershell)
        .or_else(|| cmd_prompt_without_echo(shell_rows, &printed))?;
    Some(TypedLaunch { shell, printed })
}

fn missing_prompt_of(shell_rows: &[String]) -> OtherUnknownBy {
    let prompts = [
        posix_echoed_prompt(shell_rows),
        powershell_echoed_prompt(shell_rows),
    ];
    if prompts
        .into_iter()
        .flatten()
        .any(|prompt| js::length(prompt) < 2)
    {
        return OtherUnknownBy::ShortPrompt;
    }
    let is_echoed = shell_rows
        .iter()
        .any(|row| row.contains(CMD_TYPED_LINE_START));
    if is_cmd_session(shell_rows) && !is_echoed {
        OtherUnknownBy::EchoCleared
    } else {
        OtherUnknownBy::NoEcho
    }
}

pub(super) fn origin_of(raw_scrollback: &str) -> Origin {
    let handoff = find_spawn_handoff_clear(raw_scrollback, false);
    let after = handoff.as_ref().map_or(0, |handoff| handoff.end);
    let final_lines = final_lines_of(&raw_scrollback[after..], FINAL_LINES);
    let has_line = |shape: &JsRegex| final_lines.iter().any(|line| shape.is_match(line));
    if has_line(&POWERSHELL_ERROR_RECORD_FIELD) {
        return Origin::shell();
    }
    let Some(handoff) = handoff else {
        if has_line(&POWERSHELL_PARSE_ERROR_HEADER) {
            return Origin::shell();
        }
        return Origin::unknown(OtherUnknownBy::NoHandoff);
    };
    let shell_rows = readable_lines(&without_stepped_back_keys(&raw_scrollback[..handoff.start]));
    let Some(launch) = typed_launch_of(raw_scrollback, &handoff, &shell_rows) else {
        return Origin::unknown(missing_prompt_of(&shell_rows));
    };
    let is_back_at_prompt = launch
        .newest()
        .is_some_and(|newest| newest.starts_with(&launch.shell.prompt));
    let mut earlier = launch.printed.iter().rev().skip(1);
    let from = if !is_back_at_prompt {
        OtherFrom::AgentRunning
    } else if earlier.any(|line| is_shell_refusal(launch.shell.family, line)) {
        OtherFrom::Shell
    } else {
        OtherFrom::AgentExited
    };
    Origin {
        from,
        unknown_by: None,
        launch: Some(launch),
    }
}

/// `otherFromOf(rawScrollback)`
#[must_use]
pub fn other_from_of(raw_scrollback: &str) -> OtherFrom {
    origin_of(raw_scrollback).from
}

/// `shellAtBarePrompt(rawScrollback)`: the agent ended, and a POSIX shell waits for the next line.
#[must_use]
pub fn shell_at_bare_prompt(raw_scrollback: &str) -> bool {
    let origin = origin_of(raw_scrollback);
    origin.from == OtherFrom::AgentExited
        && origin.launch.is_some_and(|launch| {
            launch.shell.family == ShellFamily::Posix
                && launch.newest() == Some(launch.shell.prompt.as_str())
        })
}

/// `newestLineOf(rawScrollback)`
#[must_use]
pub fn newest_line_of(raw_scrollback: &str) -> NewestLine {
    let tail = js::last_units(raw_scrollback, FINAL_OUTPUT_TAIL_CHARACTERS);
    let tail = without_stepped_back_keys(&ZSH_MISSING_NEWLINE_MARK.replace_all(tail, ""));
    let lines = readable_lines(&tail);
    let Some(newest) = lines.last() else {
        return NewestLine::None;
    };
    let typed_at = TYPED_LINE_STARTS
        .iter()
        .filter_map(|start| newest.find(start))
        .min();
    let shown = typed_at.map_or(newest.as_str(), |typed_at| js::trim(&newest[..typed_at]));
    let is_cursor_after =
        || typed_at.is_some() || !ENDS_ON_NEW_ROW.is_match(&readable_terminal_text(&tail));
    if shown.ends_with('?')
        || CHOICE_END.is_match(shown)
        || shown.ends_with(':') && is_cursor_after()
    {
        NewestLine::Question
    } else if typed_at.is_some() {
        NewestLine::TypedLine
    } else if PROMPT_END_MARK.is_match(shown) && !PERCENTAGE_END.is_match(shown) {
        NewestLine::BarePrompt
    } else {
        NewestLine::Text
    }
}

#[cfg(test)]
mod stepped_back_tests {
    use super::without_stepped_back_keys;

    /// The original takes out a key and the backspace after it, and leaves a backspace that has no key before it.
    #[test]
    fn a_backspace_with_no_key_before_it_stays() {
        assert_eq!(without_stepped_back_keys("\u{8}\u{8}ls"), "\u{8}\u{8}ls");
        assert_eq!(without_stepped_back_keys("lx\u{8}s\u{8}\u{8}"), "");
    }
}
