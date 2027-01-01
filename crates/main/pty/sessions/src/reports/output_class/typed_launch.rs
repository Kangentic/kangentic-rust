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
/// A row PowerShell quotes a line on: `+ ...` in an error record, `1 | ...` in the short form of PowerShell 7.
static POWERSHELL_QUOTED_ROW: LazyLock<JsRegex> = pattern!(r"^(?:\+|\d+ \|)\s+(.*)$");
/// What PowerShell puts where it cut a quoted line.
static POWERSHELL_QUOTE_CUTS: LazyLock<JsRegex> = pattern!(r"^\s*(?:\.\.\.|…)|(?:\.\.\.|…)\s*$");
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

/// So that a line reads the same however a terminal wrapped it.
fn without_whitespace(text: &str) -> String {
    text.chars()
        .filter(|character| !js::is_space(*character))
        .collect()
}

/// The shortest piece of the typed line that says a row is part of it.
const TYPED_LINE_PIECE_CHARACTERS: usize = 12;

fn is_piece_of(piece: &str, typed: &str) -> bool {
    js::length(piece) >= TYPED_LINE_PIECE_CHARACTERS && typed.contains(piece)
}

fn typed_line_start_on(row: &str) -> Option<usize> {
    let found = TYPED_LINE_STARTS.iter();
    found.filter_map(|start| row.find(start)).min()
}

/// What stands in front of the typed line when the newest row is part of it, and `None` when it is not. A line
/// that is wider than the terminal goes on over several rows, and its last one can end in anything the task's
/// prompt does. So the rows from its start on are joined and compared with what was typed.
fn before_newest_typed_line<'rows>(
    rows: &'rows [String],
    typed_line_echo: Option<&str>,
) -> Option<&'rows str> {
    let newest = rows.last()?;
    let typed = without_whitespace(typed_line_echo.unwrap_or(""));
    let mut after = String::new();
    for (index, row) in rows.iter().enumerate().rev() {
        if js::length(&after) > js::length(&typed) {
            break;
        }
        // zsh wraps by drawing the next row's first key alone, then the row over it.
        let is_drawn_again = |next: &String| next.starts_with(row.as_str());
        if js::length(row) == 1 && rows.get(index + 1).is_some_and(is_drawn_again) {
            continue;
        }
        if let Some(start) = typed_line_start_on(row)
            && typed.starts_with(&(without_whitespace(&row[start..]) + &after))
        {
            return Some(js::trim(&row[..start]));
        }
        after.insert_str(0, &without_whitespace(row));
    }
    if let Some(start) = typed_line_start_on(newest) {
        return Some(js::trim(&newest[..start]));
    }
    // The line's start is gone from what was kept, and the newest row is still a piece of it.
    is_piece_of(&without_whitespace(newest), &typed).then_some("")
}

/// `newestLineOf(rawScrollback, typedLineEcho)`
#[must_use]
pub fn newest_line_of(raw_scrollback: &str, typed_line_echo: Option<&str>) -> NewestLine {
    // Room for the line with the escapes it is drawn with, else a long one pushes its own start out.
    let room = 4 * typed_line_echo.map_or(0, js::length);
    let tail = js::last_units(raw_scrollback, FINAL_OUTPUT_TAIL_CHARACTERS + room);
    let tail = without_stepped_back_keys(&ZSH_MISSING_NEWLINE_MARK.replace_all(tail, ""));
    let lines = readable_lines(&tail);
    let Some(newest) = lines.last() else {
        return NewestLine::None;
    };
    let before_typed_line = before_newest_typed_line(&lines, typed_line_echo);
    let holds_typed_line = before_typed_line.is_some();
    let shown = before_typed_line.unwrap_or(newest);
    let is_cursor_after =
        || holds_typed_line || !ENDS_ON_NEW_ROW.is_match(&readable_terminal_text(&tail));
    if shown.ends_with('?')
        || CHOICE_END.is_match(shown)
        || shown.ends_with(':') && is_cursor_after()
    {
        NewestLine::Question
    } else if holds_typed_line {
        NewestLine::TypedLine
    } else if PROMPT_END_MARK.is_match(shown) && !PERCENTAGE_END.is_match(shown) {
        NewestLine::BarePrompt
    } else {
        NewestLine::Text
    }
}

/// PowerShell quotes our own line when it could not run it, and then only the part around the error. A quote of
/// anything else is an error of the profile, which can come after our line was echoed.
fn quotes_typed_line(row: &str, typed_line_echo: Option<&str>) -> bool {
    let Some(quoted) = POWERSHELL_QUOTED_ROW.group(row, 1) else {
        return false;
    };
    let piece = || without_whitespace(&POWERSHELL_QUOTE_CUTS.replace_all(quoted, ""));
    let typed = || without_whitespace(typed_line_echo.unwrap_or(""));
    quoted.contains(POWERSHELL_TYPED_LINE_START) || is_piece_of(&piece(), &typed())
}

/// `ShellLineState`: whether a shell that was not seen to run the typed line may still run it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellLineState {
    /// A shell that is busy in its profile can show our line, a banner or nothing.
    Waiting,
    /// It waits at a question or at its bare prompt with our line gone, or it refused the line.
    Stopped,
}

/// `shellLineStateOf(rawScrollback, typedLineEcho)`
#[must_use]
pub fn shell_line_state_of(raw_scrollback: &str, typed_line_echo: Option<&str>) -> ShellLineState {
    // The line ran, so a question after it is the agent's.
    if find_spawn_handoff_clear(raw_scrollback, false).is_some() {
        return ShellLineState::Waiting;
    }
    let is_at_rest = matches!(
        newest_line_of(raw_scrollback, typed_line_echo),
        NewestLine::Question | NewestLine::BarePrompt
    );
    let tail = || readable_lines(js::last_units(raw_scrollback, FINAL_OUTPUT_TAIL_CHARACTERS));
    let is_refused = || {
        let quotes = |row: &String| quotes_typed_line(row, typed_line_echo);
        tail().iter().any(quotes)
    };
    if is_at_rest || is_refused() {
        ShellLineState::Stopped
    } else {
        ShellLineState::Waiting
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
